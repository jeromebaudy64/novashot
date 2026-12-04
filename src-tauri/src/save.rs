//! Enregistrer: the four save paths share these functions — widget dialog
//! (`save_committed`), editor dialog (`save_annotated`), editor foot (`save_annotated_silent`)
//! and stack (`stack_save`). Copier, Terminé and Glisser never come here: the clipboard and
//! the dragged file stay the original PNG.
//!
//! Silent saves never overwrite: each candidate name — `motif.ext`, then `motif (2).ext` …
//! `motif (999).ext` — is reserved by opening it with `create_new`, so the check and the
//! write are one system call.

use std::io::Write;
use std::path::{Path, PathBuf};

use novashot_core::naming::{candidate_name, one_x_resizes, split_name, MAX_COLLISION_SUFFIX};

use crate::prefs::{ImageFormat, Prefs, ScaleMode};

/// Native save dialog setup: filter label, filter extensions, proposed file name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogPlan {
    pub filter: &'static str,
    pub extensions: &'static [&'static str],
    pub file_name: String,
}

/// Dialog filter and proposed name for the Réglages format.
pub fn dialog_plan(prefs: &Prefs) -> DialogPlan {
    match prefs.format {
        ImageFormat::Png => DialogPlan {
            filter: "PNG",
            extensions: &["png"],
            file_name: "capture.png".into(),
        },
        ImageFormat::Jpeg => DialogPlan {
            filter: "JPEG",
            extensions: &["jpg", "jpeg"],
            file_name: "capture.jpg".into(),
        },
    }
}

/// Encoding of a dialog-chosen path: its own extension wins (never JPEG bytes in a `.png`),
/// else the Réglages format.
pub fn format_for_path(path: &Path, fallback: ImageFormat) -> ImageFormat {
    let ext = path
        .extension()
        .map(|ext| ext.to_string_lossy().to_ascii_lowercase());
    match ext.as_deref() {
        Some("png") => ImageFormat::Png,
        Some("jpg") | Some("jpeg") => ImageFormat::Jpeg,
        _ => fallback,
    }
}

/// Bytes of a saved file from the capture PNG, at `format`, the Réglages quality and scale.
/// `capture_scale` is the origin screen scale of **this** capture. PNG at its origin size
/// returns the source bytes untouched (0 re-encode).
pub fn saved_bytes(
    png: &[u8],
    prefs: &Prefs,
    format: ImageFormat,
    capture_scale: f32,
) -> Result<Vec<u8>, String> {
    let one_x = matches!(prefs.scale, ScaleMode::OneX) && one_x_resizes(capture_scale);
    if format == ImageFormat::Png && !one_x {
        return Ok(png.to_vec());
    }
    encode(png, prefs, format, capture_scale, one_x)
}

#[cfg(windows)]
fn encode(
    png: &[u8],
    prefs: &Prefs,
    format: ImageFormat,
    capture_scale: f32,
    one_x: bool,
) -> Result<Vec<u8>, String> {
    let frame = novashot_windows::frame_from_png(png).map_err(|err| err.0)?;
    let frame = if one_x {
        let (width, height) =
            novashot_core::naming::one_x_size(frame.width, frame.height, capture_scale);
        novashot_windows::resize_frame(&frame, width, height).map_err(|err| err.0)?
    } else {
        frame
    };
    match format {
        ImageFormat::Png => novashot_windows::encode_png(&frame),
        ImageFormat::Jpeg => novashot_windows::encode_jpeg(&frame, prefs.quality.factor()),
    }
    .map_err(|err| err.0)
}

#[cfg(not(windows))]
fn encode(
    _png: &[u8],
    _prefs: &Prefs,
    _format: ImageFormat,
    _capture_scale: f32,
    _one_x: bool,
) -> Result<Vec<u8>, String> {
    Err("Enregistrer re-encoding is Windows-first".into())
}

/// Write `bytes` under the first free name of `first`'s folder: `first` itself, then
/// `stem (2).ext` … `stem (999).ext`. Never replaces a file: each name is reserved by
/// `create_new`. All 999 taken → error, nothing written.
pub fn write_new(first: &Path, bytes: &[u8]) -> Result<PathBuf, String> {
    let dir = first.parent().unwrap_or_else(|| Path::new(""));
    std::fs::create_dir_all(dir).map_err(|err| err.to_string())?;
    let name = first
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .ok_or_else(|| "save path has no file name".to_string())?;
    let (stem, ext) = split_name(&name);
    for n in 1..=MAX_COLLISION_SUFFIX {
        let path = dir.join(candidate_name(stem, ext, n));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                if let Err(err) = file.write_all(bytes).and_then(|()| file.flush()) {
                    drop(file);
                    let _ = std::fs::remove_file(&path);
                    return Err(err.to_string());
                }
                return Ok(path);
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err.to_string()),
        }
    }
    Err(format!(
        "name_exhausted: {stem} (2) … ({MAX_COLLISION_SUFFIX}) are all taken"
    ))
}

/// Silent Enregistrer (editor foot, stack): `prefs.save_dir` / pattern, no dialog.
pub fn save_silent(
    prefs: &Prefs,
    png: &[u8],
    capture_scale: f32,
    date: &str,
    time: &str,
) -> Result<PathBuf, String> {
    let dest = crate::prefs::silent_save_path(
        &prefs.save_dir,
        &prefs.filename_pattern,
        date,
        time,
        prefs.format,
    );
    let bytes = saved_bytes(png, prefs, prefs.format, capture_scale)?;
    write_new(&dest, &bytes)
}

/// Dialog Enregistrer (widget, editor Enregistrer sous…): the path the user confirmed.
/// Windows asked before replacing an existing file, so this writes in place.
pub fn save_chosen(
    prefs: &Prefs,
    png: &[u8],
    capture_scale: f32,
    dest: &Path,
) -> Result<(), String> {
    let format = format_for_path(dest, prefs.format);
    let bytes = saved_bytes(png, prefs, format, capture_scale)?;
    std::fs::write(dest, bytes).map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "novashot-save-{}-{}-{tag}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("temp save dir");
        dir
    }

    fn prefs_in(dir: &Path) -> Prefs {
        let mut prefs = Prefs::default();
        prefs.save_dir = dir.to_path_buf();
        prefs
    }

    /// Point 11 (neutrality guard): default prefs (PNG, Écran d'origine) write the source
    /// bytes as-is under `save_dir` / pattern — no re-encode.
    #[test]
    fn save_silent_default_prefs_writes_the_source_bytes() {
        let dir = unique_dir("neutral");
        let prefs = prefs_in(&dir);
        let png = b"\x89PNG\r\n\x1a\nsource-bytes".to_vec();
        let written = save_silent(&prefs, &png, 2.0, "2026-11-11", "10.42").expect("save");
        assert_eq!(written, dir.join("Capture 2026-11-11 à 10.42.png"));
        assert_eq!(std::fs::read(&written).expect("read back"), png);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ─────────────── Enregistrer — jamais d'écrasement, nom valide, format ───────────────

    use crate::prefs::{JpegQuality, ScaleMode};
    use image::codecs::jpeg::JpegEncoder;
    use image::codecs::png::PngEncoder;
    use image::{ExtendedColorType, ImageEncoder};

    /// A real, noisy, opaque PNG so JPEG qualities give different bytes.
    fn png_of(width: u32, height: u32) -> Vec<u8> {
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        let mut seed = 0x2545_f491u32;
        for _ in 0..width * height {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let [r, g, b, _] = seed.to_le_bytes();
            rgba.extend_from_slice(&[r, g, b, 255]);
        }
        let mut out = Vec::new();
        PngEncoder::new(&mut out)
            .write_image(&rgba, width, height, ExtendedColorType::Rgba8)
            .expect("fixture png");
        out
    }

    /// JPEG of the decoded PNG at `quality`, alpha dropped — the reference encoder.
    fn reference_jpeg(png: &[u8], quality: u8) -> Vec<u8> {
        let rgb = image::load_from_memory(png).expect("decode").to_rgb8();
        let mut out = Vec::new();
        JpegEncoder::new_with_quality(&mut out, quality)
            .write_image(rgb.as_raw(), rgb.width(), rgb.height(), ExtendedColorType::Rgb8)
            .expect("reference jpeg");
        out
    }

    fn decoded(bytes: &[u8]) -> (image::ImageFormat, u32, u32) {
        let format = image::guess_format(bytes).expect("an image");
        let img = image::load_from_memory(bytes).expect("decodable");
        (format, img.width(), img.height())
    }

    fn files_in(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .expect("read dir")
            .map(|entry| entry.expect("entry").file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// Body of `fn {name}` in `src` — the identifier, not a prefix.
    fn fn_block<'a>(src: &'a str, name: &str) -> &'a str {
        let needle = format!("fn {name}");
        let mut from = 0;
        loop {
            let rel = src[from..]
                .find(&needle)
                .unwrap_or_else(|| panic!("{name} missing"));
            let start = from + rel;
            let after = start + needle.len();
            if src[after..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                from = after;
                continue;
            }
            let rest = &src[start..];
            let brace = rest.find('{').expect("opening brace");
            let mut depth = 0i32;
            for (i, ch) in rest.char_indices().skip(brace) {
                match ch {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            return &rest[..=i];
                        }
                    }
                    _ => {}
                }
            }
            panic!("{name}: unclosed");
        }
    }

    /// Point 1 — the spec scenario: « NovaShot 2026-11-11 10.42.png » exists, a capture of the
    /// same minute is saved → « … (2).png », the first file intact (bytes).
    #[test]
    fn save_silent_never_overwrites_a_same_minute_file() {
        let dir = unique_dir("same-minute");
        let mut prefs = prefs_in(&dir);
        prefs.filename_pattern = "NovaShot {date} {heure}".into();
        let first = dir.join("NovaShot 2026-11-11 10.42.png");
        std::fs::write(&first, b"first capture").expect("existing file");
        let png = b"\x89PNG\r\n\x1a\nsecond".to_vec();

        let written = save_silent(&prefs, &png, 1.0, "2026-11-11", "10.42").expect("save");

        assert_eq!(
            written,
            dir.join("NovaShot 2026-11-11 10.42 (2).png"),
            "a same-minute Enregistrer must take the (2) suffix"
        );
        assert_eq!(
            std::fs::read(&first).expect("first still there"),
            b"first capture",
            "the existing file must stay intact"
        );
        assert_eq!(std::fs::read(&written).expect("second"), png);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Point 1 — `(2)` taken too → `(3)`, then `(4)`: the suffixes are walked in order.
    #[test]
    fn write_new_walks_the_suffixes_in_order() {
        let dir = unique_dir("suffixes");
        let first = dir.join("shot.png");
        std::fs::write(&first, b"1").expect("shot.png");
        std::fs::write(dir.join("shot (2).png"), b"2").expect("shot (2).png");

        let third = write_new(&first, b"3").expect("third");
        let fourth = write_new(&first, b"4").expect("fourth");

        assert_eq!(third, dir.join("shot (3).png"));
        assert_eq!(fourth, dir.join("shot (4).png"));
        for (name, bytes) in [
            ("shot.png", b"1"),
            ("shot (2).png", b"2"),
            ("shot (3).png", b"3"),
            ("shot (4).png", b"4"),
        ] {
            assert_eq!(std::fs::read(dir.join(name)).expect(name), bytes, "{name}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Point 2 — swept bound: the name and its 998 suffixes (2)…(999) all taken → error, and
    /// nothing is written or modified (999 files, all their bytes).
    #[test]
    fn write_new_refuses_when_the_999_names_are_taken() {
        let dir = unique_dir("exhausted");
        let first = dir.join("full.png");
        std::fs::write(&first, b"keep").expect("full.png");
        for n in 2..=999 {
            std::fs::write(dir.join(format!("full ({n}).png")), b"keep").expect("suffix");
        }

        let result = write_new(&first, b"new");

        assert!(result.is_err(), "999 names taken must refuse, got {result:?}");
        let names = files_in(&dir);
        assert_eq!(names.len(), 999, "nothing written beyond the 999 names");
        for name in &names {
            assert_eq!(std::fs::read(dir.join(name)).expect("read"), b"keep", "{name}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Point 1 — the upper bound is reached: the name and (2)…(998) taken → ` (999)` is
    /// written, the 998 others intact.
    #[test]
    fn write_new_takes_the_999th_name_when_998_are_taken() {
        let dir = unique_dir("last-suffix");
        let first = dir.join("full.png");
        std::fs::write(&first, b"keep").expect("full.png");
        for n in 2..=998 {
            std::fs::write(dir.join(format!("full ({n}).png")), b"keep").expect("suffix");
        }

        let written = write_new(&first, b"new").expect("(999) is free");

        assert_eq!(written, dir.join("full (999).png"));
        assert_eq!(std::fs::read(&written).expect("read"), b"new");
        let names = files_in(&dir);
        assert_eq!(names.len(), 999, "998 kept + (999)");
        for name in names.iter().filter(|name| name.as_str() != "full (999).png") {
            assert_eq!(std::fs::read(dir.join(name)).expect("read"), b"keep", "{name}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Scenario 3 end to end — save_silent writes the quality of Réglages: the file equals
    /// the reference JPEG at 80 / 90 / 100 (swept over the three segments).
    #[test]
    fn save_silent_writes_the_jpeg_quality_of_the_settings() {
        let png = png_of(24, 16);
        for (quality, factor) in [
            (JpegQuality::Standard, 80u8),
            (JpegQuality::High, 90),
            (JpegQuality::Max, 100),
        ] {
            let dir = unique_dir("quality-e2e");
            let mut prefs = prefs_in(&dir);
            prefs.format = ImageFormat::Jpeg;
            prefs.quality = quality;
            let written = save_silent(&prefs, &png, 1.0, "2026-11-11", "10.42").expect("save");
            assert!(
                std::fs::read(&written).expect("read") == reference_jpeg(&png, factor),
                "{quality:?} must write the reference JPEG at {factor}"
            );
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// Point 3 — N = 16 concurrent saves in the same minute give 16 distinct files, each
    /// with its own bytes. A check-then-write would let two threads pick the same name.
    #[test]
    fn concurrent_same_minute_saves_give_distinct_files() {
        const N: usize = 16;
        let dir = unique_dir("concurrent");
        let prefs = prefs_in(&dir);
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(N));
        let handles: Vec<_> = (0..N)
            .map(|i| {
                let prefs = prefs.clone();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    let bytes = format!("\u{89}PNG shot {i}").into_bytes();
                    barrier.wait();
                    let path = save_silent(&prefs, &bytes, 1.0, "2026-11-11", "10.42");
                    (bytes, path)
                })
            })
            .collect();
        let results: Vec<_> = handles.into_iter().map(|h| h.join().expect("thread")).collect();

        let mut paths = Vec::new();
        for (bytes, path) in &results {
            let path = path.as_ref().unwrap_or_else(|err| panic!("concurrent save failed: {err}"));
            assert_eq!(
                &std::fs::read(path).expect("read back"),
                bytes,
                "{path:?} must hold its own bytes, not another thread's"
            );
            paths.push(path.clone());
        }
        paths.sort();
        paths.dedup();
        assert_eq!(paths.len(), N, "16 saves must give 16 distinct paths: {paths:?}");
        assert_eq!(files_in(&dir).len(), N, "16 files on disk");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Point 3 — the name is reserved by the open itself: `create_new(true)`, never a test of
    /// existence before writing, never `fs::write` / `fs::copy` (both replace).
    #[test]
    fn write_new_reserves_the_name_by_create_new() {
        let prod = include_str!("save.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("prod");
        let body = fn_block(prod, "write_new");
        assert!(
            body.contains("create_new(true)"),
            "write_new must open with create_new(true):\n{body}"
        );
        for banned in ["exists(", "metadata(", "fs::write", "fs::copy", "try_exists"] {
            assert!(
                !body.contains(banned),
                "write_new must not test-then-write or replace ({banned}):\n{body}"
            );
        }
    }

    /// Point 9 — swept over the three segments: Standard / Élevée / Maximale = the reference
    /// JPEG at 80 / 90 / 100, byte for byte.
    #[test]
    fn saved_bytes_jpeg_matches_the_reference_encoder_per_quality() {
        let png = png_of(24, 16);
        let mut seen = Vec::new();
        for (quality, factor) in [
            (JpegQuality::Standard, 80u8),
            (JpegQuality::High, 90),
            (JpegQuality::Max, 100),
        ] {
            let mut prefs = Prefs::default();
            prefs.format = ImageFormat::Jpeg;
            prefs.quality = quality;
            let out = saved_bytes(&png, &prefs, ImageFormat::Jpeg, 1.0).expect("encode");
            let reference = reference_jpeg(&png, factor);
            assert_eq!(
                decoded(&out).0,
                image::ImageFormat::Jpeg,
                "{quality:?} must write JPEG bytes"
            );
            assert!(
                out == reference,
                "{quality:?} must equal the reference JPEG at {factor}"
            );
            seen.push(reference);
        }
        seen.dedup();
        assert_eq!(seen.len(), 3, "the three references differ, the sweep is not degenerate");
    }

    /// Point 10 — `@1x` divides each side by the origin scale, rounded. Swept: 1.0, 1.25, 1.5,
    /// 2.0 on 40×20, for PNG and JPEG. `Écran d'origine` keeps the size (and the PNG bytes).
    #[test]
    fn saved_bytes_one_x_divides_by_the_origin_scale() {
        let png = png_of(40, 20);
        for (scale, want) in [(1.0f32, (40, 20)), (1.25, (32, 16)), (1.5, (27, 13)), (2.0, (20, 10))] {
            for (format, magic) in [
                (ImageFormat::Png, image::ImageFormat::Png),
                (ImageFormat::Jpeg, image::ImageFormat::Jpeg),
            ] {
                let mut prefs = Prefs::default();
                prefs.format = format;
                prefs.scale = ScaleMode::OneX;
                let out = saved_bytes(&png, &prefs, format, scale).expect("encode");
                let (got_format, w, h) = decoded(&out);
                assert_eq!(got_format, magic, "@1x {format:?} at {scale}");
                assert_eq!((w, h), want, "@1x {format:?} at scale {scale}");
            }
            let mut origin = Prefs::default();
            origin.scale = ScaleMode::Origin;
            let out = saved_bytes(&png, &origin, ImageFormat::Png, scale).expect("origin");
            assert_eq!(out, png, "Écran d'origine PNG keeps the source bytes at {scale}");
            origin.format = ImageFormat::Jpeg;
            let out = saved_bytes(&png, &origin, ImageFormat::Jpeg, scale).expect("origin jpeg");
            assert_eq!(
                decoded(&out),
                (image::ImageFormat::Jpeg, 40, 20),
                "Écran d'origine JPEG keeps the size at {scale}"
            );
        }
    }

    /// Point 10 — the spec scenario end to end: JPEG · Standard · @1x on a 200 % screen
    /// (« JPEG qualité 80, échelle 50 % ») → a `.jpg`, half size; again in the minute → (2).
    #[test]
    fn save_silent_jpeg_standard_one_x_writes_a_half_size_jpg() {
        let dir = unique_dir("jpeg-half");
        let mut prefs = prefs_in(&dir);
        prefs.filename_pattern = "NovaShot {date} {heure}".into();
        prefs.format = ImageFormat::Jpeg;
        prefs.quality = JpegQuality::Standard;
        prefs.scale = ScaleMode::OneX;
        let png = png_of(40, 20);

        let first = save_silent(&prefs, &png, 2.0, "2026-11-11", "10.42").expect("first");
        let second = save_silent(&prefs, &png, 2.0, "2026-11-11", "10.42").expect("second");

        assert_eq!(first, dir.join("NovaShot 2026-11-11 10.42.jpg"));
        assert_eq!(second, dir.join("NovaShot 2026-11-11 10.42 (2).jpg"));
        for path in [&first, &second] {
            let bytes = std::fs::read(path).expect("read");
            assert_eq!(decoded(&bytes), (image::ImageFormat::Jpeg, 20, 10), "{path:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Point 12 — the dialog filter and proposed name follow the Réglages format.
    #[test]
    fn dialog_plan_follows_the_format() {
        let mut prefs = Prefs::default();
        prefs.format = ImageFormat::Png;
        assert_eq!(
            dialog_plan(&prefs),
            DialogPlan {
                filter: "PNG",
                extensions: &["png"],
                file_name: "capture.png".into(),
            }
        );
        prefs.format = ImageFormat::Jpeg;
        assert_eq!(
            dialog_plan(&prefs),
            DialogPlan {
                filter: "JPEG",
                extensions: &["jpg", "jpeg"],
                file_name: "capture.jpg".into(),
            }
        );
    }

    /// Point 12 — the encoding follows the extension the dialog returned; other or none →
    /// the Réglages format. Swept over both fallbacks.
    #[test]
    fn format_for_path_follows_the_returned_extension() {
        use ImageFormat::{Jpeg, Png};
        for fallback in [Png, Jpeg] {
            for (path, want) in [
                ("a.png", Png),
                ("a.PNG", Png),
                ("a.jpg", Jpeg),
                ("a.JPG", Jpeg),
                ("a.jpeg", Jpeg),
                ("a.JPEG", Jpeg),
                ("a", fallback),
                ("a.bmp", fallback),
            ] {
                assert_eq!(
                    format_for_path(Path::new(path), fallback),
                    want,
                    "{path} with fallback {fallback:?}"
                );
            }
        }
    }

    /// Point 12 — a `.jpg` chosen in the dialog gets JPEG bytes even if Réglages says PNG,
    /// and a `.png` gets the source PNG even if Réglages says JPEG.
    #[test]
    fn save_chosen_writes_jpeg_bytes_for_a_jpg_path() {
        let dir = unique_dir("chosen");
        let png = png_of(24, 16);
        let mut prefs = Prefs::default();
        prefs.format = ImageFormat::Png;
        let jpg = dir.join("mine.jpg");
        save_chosen(&prefs, &png, 1.0, &jpg).expect("jpg");
        assert_eq!(
            decoded(&std::fs::read(&jpg).expect("read")).0,
            image::ImageFormat::Jpeg,
            "a .jpg path holds JPEG bytes"
        );
        prefs.format = ImageFormat::Jpeg;
        let as_png = dir.join("mine.png");
        save_chosen(&prefs, &png, 1.0, &as_png).expect("png");
        assert_eq!(std::fs::read(&as_png).expect("read"), png, "a .png path holds the PNG");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// D2 guard — the dialog path writes in place: Windows already asked before replacing.
    #[test]
    fn save_chosen_writes_in_place_at_the_confirmed_path() {
        let dir = unique_dir("chosen-in-place");
        let dest = dir.join("confirmed.png");
        std::fs::write(&dest, b"old").expect("existing");
        let png = b"\x89PNG\r\n\x1a\nnew".to_vec();
        save_chosen(&Prefs::default(), &png, 1.0, &dest).expect("save");
        assert_eq!(std::fs::read(&dest).expect("read"), png);
        assert_eq!(files_in(&dir), vec!["confirmed.png".to_string()]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
