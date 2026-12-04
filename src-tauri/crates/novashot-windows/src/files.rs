//! Temp PNG files under `%LOCALAPPDATA%/NovaShot/temp` (injectable root).

use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{DynamicImage, ExtendedColorType, ImageDecoder, ImageEncoder};
use novashot_core::{
    auto_purge_wanted, check_dimensions, check_encoded_len, generated_file_name, is_generated_name,
    is_purgeable, occupation_from_sizes, older_than, DecodeBounds, DecodeRefusal, EntryKind, Files,
    FilesError, Frame, GeneratedKind, Occupation, PurgeReport,
};

static SEQ: AtomicU64 = AtomicU64::new(0);

/// File backend. `root` is the only directory `purge` may touch.
#[derive(Debug, Clone)]
pub struct WindowsFiles {
    root: PathBuf,
}

impl WindowsFiles {
    pub fn new() -> Self {
        Self {
            root: default_root(),
        }
    }

    pub fn with_root(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn root(&self) -> &PathBuf {
        &self.root
    }
}

impl Default for WindowsFiles {
    fn default() -> Self {
        Self::new()
    }
}

impl Files for WindowsFiles {
    fn write_temp(&self, image: &Frame) -> Result<PathBuf, FilesError> {
        std::fs::create_dir_all(&self.root).map_err(files_err)?;
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = self
            .root
            .join(generated_file_name(GeneratedKind::Capture, nanos, seq));
        let expected = (image.width as usize)
            .checked_mul(image.height as usize)
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| FilesError("frame dimensions overflow".into()))?;
        if image.rgba.len() != expected {
            return Err(FilesError(
                "frame byte length does not match dimensions".into(),
            ));
        }
        let file = std::fs::File::create(&path).map_err(files_err)?;
        let encoder = PngEncoder::new_with_quality(
            file,
            CompressionType::Fast,
            FilterType::Adaptive,
        );
        encoder
            .write_image(
                &image.rgba,
                image.width,
                image.height,
                ExtendedColorType::Rgba8,
            )
            .map_err(files_err)?;
        Ok(path)
    }

    fn purge(&self) -> Result<u32, FilesError> {
        purge_all(&self.root).map(|report| report.removed)
    }
}

/// Canonical whitelist: `path` must resolve under `root`. Never a "not Documents" motif.
pub fn is_inside_root(path: &Path, root: &Path) -> bool {
    let Ok(root) = root.canonicalize() else {
        return false;
    };
    let Ok(path) = path.canonicalize() else {
        return false;
    };
    path.starts_with(&root)
}

/// The regular files with a generated name directly in `root`, each read **without**
/// following links, and the count of entries that could not be read. A missing root is empty.
fn generated_entries(root: &Path) -> Result<(Vec<(PathBuf, Metadata)>, u32), FilesError> {
    let mut owned = Vec::new();
    let mut unreadable = 0u32;
    if !root.exists() {
        return Ok((owned, unreadable));
    }
    for entry in std::fs::read_dir(root).map_err(files_err)? {
        let Ok(entry) = entry else {
            unreadable += 1;
            continue;
        };
        let path = entry.path();
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        let meta = match std::fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(_) => {
                if is_generated_name(name) {
                    unreadable += 1;
                }
                continue;
            }
        };
        if is_purgeable(name, entry_kind(&meta)) {
            owned.push((path, meta));
        }
    }
    Ok((owned, unreadable))
}

/// Kind of an entry from metadata read without following links. Any reparse point —
/// symbolic link, junction, or other — is a link.
fn entry_kind(meta: &Metadata) -> EntryKind {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    let kind = meta.file_type();
    if kind.is_symlink() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        EntryKind::Link
    } else if kind.is_dir() {
        EntryKind::Directory
    } else if kind.is_file() {
        EntryKind::File
    } else {
        EntryKind::Link
    }
}

/// Count and bytes of the generated files of `root` — what a purge would remove.
pub fn measure_occupation(root: &Path) -> Result<Occupation, FilesError> {
    let (owned, _) = generated_entries(root)?;
    Ok(occupation_from_sizes(owned.iter().map(|(_, meta)| meta.len())))
}

/// « Purger maintenant » : delete every generated file of `root`, whatever its age. A file
/// that refuses is counted and the purge goes on.
pub fn purge_all(root: &Path) -> Result<PurgeReport, FilesError> {
    let (owned, unreadable) = generated_entries(root)?;
    let mut report = PurgeReport {
        removed: 0,
        failed: unreadable,
    };
    for (path, _) in owned {
        remove_counted(&path, &mut report);
    }
    Ok(report)
}

/// Delete the generated files of `root` older than `max_age` when auto-purge is ON. OFF = 0
/// deletion. A file that refuses is counted and the purge goes on.
pub fn purge_older_than(
    root: &Path,
    enabled: bool,
    max_age: Duration,
    now: SystemTime,
) -> Result<PurgeReport, FilesError> {
    if !enabled {
        return Ok(PurgeReport::default());
    }
    let (owned, unreadable) = generated_entries(root)?;
    let mut report = PurgeReport {
        removed: 0,
        failed: unreadable,
    };
    for (path, meta) in owned {
        let Ok(mtime) = meta.modified() else {
            report.failed += 1;
            continue;
        };
        if auto_purge_wanted(enabled, older_than(mtime, now, max_age)) {
            remove_counted(&path, &mut report);
        }
    }
    Ok(report)
}

fn remove_counted(path: &Path, report: &mut PurgeReport) {
    match std::fs::remove_file(path) {
        Ok(()) => report.removed += 1,
        Err(_) => report.failed += 1,
    }
}

/// Decode a PNG (a temp file, the annotated canvas export) into an RGBA8 frame, held to the
/// product bounds.
pub fn frame_from_png(bytes: &[u8]) -> Result<Frame, FilesError> {
    frame_from_png_within(bytes, DecodeBounds::PRODUCT)
}

/// Decode a PNG into an RGBA8 frame, refused past `bounds`. The one decoder of the product.
///
/// Only PNG is read. The byte bound is checked before the header is parsed, the pixel bound
/// on the header before any buffer is allocated; past either, `image_too_large: …`.
pub fn frame_from_png_within(bytes: &[u8], bounds: DecodeBounds) -> Result<Frame, FilesError> {
    check_encoded_len(bytes.len(), bounds).map_err(|refusal| too_large(refusal, bounds))?;
    let (width, height) = png_header_dimensions(bytes)
        .ok_or_else(|| FilesError("not a png: no PNG signature and IHDR header".into()))?;
    check_dimensions(width, height, bounds).map_err(|refusal| too_large(refusal, bounds))?;
    let decoder =
        image::codecs::png::PngDecoder::new(std::io::Cursor::new(bytes)).map_err(files_err)?;
    if decoder.dimensions() != (width, height) {
        return Err(FilesError("png header and decoder disagree on the size".into()));
    }
    let rgba = DynamicImage::from_decoder(decoder)
        .map_err(files_err)?
        .into_rgba8();
    Ok(Frame {
        width,
        height,
        rgba: rgba.into_raw(),
    })
}

/// Width and height an IHDR declares, read from the first 24 bytes before any decoder runs:
/// the PNG signature, then the IHDR chunk (always first). `None` when either is missing.
fn png_header_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let header = bytes.get(..24)?;
    if header[..8] != SIGNATURE || &header[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes(header[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(header[20..24].try_into().ok()?);
    Some((width, height))
}

fn too_large(refusal: DecodeRefusal, bounds: DecodeBounds) -> FilesError {
    FilesError(match refusal {
        DecodeRefusal::TooManyBytes => {
            format!("image_too_large: more than {} bytes", bounds.max_bytes)
        }
        DecodeRefusal::TooManyPixels => {
            format!("image_too_large: more than {} pixels", bounds.max_pixels)
        }
    })
}

/// PNG of `image`, same Fast + Adaptive settings as the temp file (Enregistrer at `@1x`).
pub fn encode_png(image: &Frame) -> Result<Vec<u8>, FilesError> {
    check_frame_len(image)?;
    let mut out = Vec::new();
    PngEncoder::new_with_quality(&mut out, CompressionType::Fast, FilterType::Adaptive)
        .write_image(
            &image.rgba,
            image.width,
            image.height,
            ExtendedColorType::Rgba8,
        )
        .map_err(files_err)?;
    Ok(out)
}

/// JPEG of `image` at `quality` (1–100), alpha dropped: JPEG has no alpha channel.
pub fn encode_jpeg(image: &Frame, quality: u8) -> Result<Vec<u8>, FilesError> {
    check_frame_len(image)?;
    let rgb: Vec<u8> = image
        .rgba
        .chunks_exact(4)
        .flat_map(|px| [px[0], px[1], px[2]])
        .collect();
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, quality)
        .write_image(&rgb, image.width, image.height, ExtendedColorType::Rgb8)
        .map_err(files_err)?;
    Ok(out)
}

/// `image` resized to `width` × `height` (triangle filter). Same size = a copy.
pub fn resize_frame(image: &Frame, width: u32, height: u32) -> Result<Frame, FilesError> {
    if (width, height) == (image.width, image.height) {
        return Ok(image.clone());
    }
    let buffer = image::RgbaImage::from_raw(image.width, image.height, image.rgba.clone())
        .ok_or_else(|| FilesError("frame byte length does not match dimensions".into()))?;
    let out = image::imageops::resize(
        &buffer,
        width,
        height,
        image::imageops::FilterType::Triangle,
    );
    Ok(Frame {
        width,
        height,
        rgba: out.into_raw(),
    })
}

fn check_frame_len(image: &Frame) -> Result<(), FilesError> {
    let expected = (image.width as usize)
        .checked_mul(image.height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| FilesError("frame dimensions overflow".into()))?;
    if image.rgba.len() != expected {
        return Err(FilesError(
            "frame byte length does not match dimensions".into(),
        ));
    }
    Ok(())
}

fn default_root() -> PathBuf {
    match std::env::var_os("LOCALAPPDATA") {
        Some(dir) => PathBuf::from(dir).join("NovaShot").join("temp"),
        None => std::env::temp_dir().join("NovaShot"),
    }
}

fn files_err(err: impl std::fmt::Display) -> FilesError {
    FilesError(err.to_string())
}
