use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use novashot_core::{
    generated_file_name, purge_max_age, DecodeBounds, Files, Frame, GeneratedKind,
    PURGE_DELAY_DAYS,
};
use novashot_windows::{
    frame_from_png, frame_from_png_within, is_inside_root, measure_occupation, purge_all,
    purge_older_than, WindowsFiles,
};

fn files_src() -> &'static str {
    include_str!("../src/files.rs")
}

fn strip_rust_comments(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let bytes = src.as_bytes();
    let mut i = 0;
    let mut in_string = false;
    while i < bytes.len() {
        if in_string {
            out.push(bytes[i] as char);
            if bytes[i] == b'\\' && i + 1 < bytes.len() {
                out.push(bytes[i + 1] as char);
                i += 2;
                continue;
            }
            if bytes[i] == b'"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if bytes[i] == b'"' {
            in_string = true;
            out.push('"');
            i += 1;
            continue;
        }
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}

fn fn_body<'a>(src: &'a str, name: &str) -> &'a str {
    let sig = format!("fn {name}");
    let mut from = 0;
    while from < src.len() {
        let rel = src[from..]
            .find(&sig)
            .unwrap_or_else(|| panic!("missing {sig} in files.rs"));
        let start = from + rel;
        let after = start + sig.len();
        let next = src.as_bytes().get(after).copied().unwrap_or(b' ');
        if (next as char).is_ascii_alphanumeric() || next == b'_' {
            from = after;
            continue;
        }
        let rest = &src[start..];
        let open = rest.find('{').expect("missing function body");
        let bytes = rest.as_bytes();
        let mut depth = 0i32;
        for (i, &b) in bytes.iter().enumerate().skip(open) {
            match b {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        return &rest[open..=i];
                    }
                }
                _ => {}
            }
        }
        panic!("unbalanced braces in {name}");
    }
    panic!("missing {sig} in files.rs");
}

fn unique_root(name: &str) -> PathBuf {
    let root = std::env::temp_dir()
        .join("novashot-files-test")
        .join(format!("{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn sample_frame() -> Frame {
    Frame {
        width: 2,
        height: 2,
        rgba: vec![
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
        ],
    }
}

#[test]
fn write_temp_writes_png_in_root() {
    let root = unique_root("write");
    let files = WindowsFiles::with_root(root.clone());
    let path = files.write_temp(&sample_frame()).unwrap();
    assert!(path.starts_with(&root));
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
}

/// CA-1-a: write_temp names Fast+Adaptive on PngEncoder; no Default save path.
#[test]
fn write_temp_source_names_fast_adaptive_png_encoder() {
    let stripped = strip_rust_comments(files_src());
    let body = fn_body(&stripped, "write_temp");
    assert!(
        body.contains("PngEncoder"),
        "write_temp must encode with PngEncoder, got:\n{body}"
    );
    assert!(
        body.contains("new_with_quality"),
        "write_temp must call PngEncoder::new_with_quality (defaults are not a named Fast+Adaptive):\n{body}"
    );
    assert!(
        body.contains("CompressionType::Fast"),
        "write_temp must name CompressionType::Fast, got:\n{body}"
    );
    assert!(
        body.contains("FilterType::Adaptive"),
        "write_temp must name FilterType::Adaptive, got:\n{body}"
    );
    assert!(
        !body.contains("buffer.save"),
        "write_temp must not call buffer.save (image 0.25 Default):\n{body}"
    );
    assert!(
        !body.contains("write_to"),
        "write_temp must not call write_to (image 0.25 Default PNG):\n{body}"
    );
    assert!(
        !body.contains("ImageFormat::Png"),
        "write_temp must not use ImageFormat::Png via write_to:\n{body}"
    );
}

/// CA-1-e: write_temp encodes from the Frame slice, no rgba.clone().
#[test]
fn write_temp_source_has_no_rgba_clone() {
    let stripped = strip_rust_comments(files_src());
    let body = fn_body(&stripped, "write_temp");
    assert!(
        !body.contains("rgba.clone()"),
        "write_temp must not clone the RGBA buffer:\n{body}"
    );
    assert!(
        !body.contains("image.rgba.clone()"),
        "write_temp must not clone image.rgba:\n{body}"
    );
}

#[test]
fn purge_removes_only_files_in_root() {
    let root = unique_root("purge");
    let sibling = root
        .parent()
        .unwrap()
        .join(format!("sibling-{}", std::process::id()));
    std::fs::create_dir_all(&sibling).unwrap();
    let outside = sibling.join("keep.txt");
    std::fs::write(&outside, b"keep").unwrap();

    let files = WindowsFiles::with_root(root.clone());
    let path = files.write_temp(&sample_frame()).unwrap();
    assert!(path.exists());

    let removed = files.purge().unwrap();
    assert_eq!(removed, 1);
    assert!(!path.exists());
    assert_eq!(std::fs::read(&outside).unwrap(), b"keep");

    let _ = std::fs::remove_file(&outside);
    let _ = std::fs::remove_dir(&sibling);
    let _ = std::fs::remove_dir_all(&root);
}

/// Lot 3.3: Copier / Terminé send a PNG of the annotated canvas. Decoding it
/// must recover the RGBA the clipboard then writes as PNG → DIBV5 → texte.
#[test]
fn frame_from_png_roundtrips_the_rgba() {
    let root = unique_root("from-png");
    let files = WindowsFiles::with_root(root.clone());
    let path = files.write_temp(&sample_frame()).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let frame = novashot_windows::frame_from_png(&bytes).expect("decode annotated png");
    assert_eq!(frame.width, 2);
    assert_eq!(frame.height, 2);
    assert_eq!(frame.rgba, sample_frame().rgba);
    let _ = std::fs::remove_dir_all(&root);
}

fn set_mtime(path: &Path, mtime: SystemTime) {
    let file = std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap();
    file.set_modified(mtime).unwrap();
}

#[test]
fn measure_occupation_counts_files_and_bytes_in_root() {
    let root = unique_root("occ");
    std::fs::write(root.join(capture_name(1)), vec![0u8; 100]).unwrap();
    std::fs::write(root.join(annotated_name(2)), vec![0u8; 250]).unwrap();
    let occ = measure_occupation(&root).unwrap();
    assert_eq!(occ.count, 2, "occupation is a file count, not a mockup");
    assert_eq!(occ.bytes, 350, "occupation is aggregated bytes, not a mockup");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn is_inside_root_rejects_a_pictures_novashot_path() {
    let temp = unique_root("temp-root");
    let pictures = unique_root("Pictures-NovaShot");
    let keep = pictures.join("keep.png");
    std::fs::write(&keep, b"keep").unwrap();
    let files = WindowsFiles::with_root(temp.clone());
    let inside = files.write_temp(&sample_frame()).unwrap();

    assert!(
        is_inside_root(&inside, &temp),
        "a write_temp file is inside the temp root"
    );
    assert!(
        !is_inside_root(&keep, &temp),
        "Pictures/NovaShot is not the temp root — purge must not touch it"
    );
    let _ = std::fs::remove_dir_all(&temp);
    let _ = std::fs::remove_dir_all(&pictures);
}

#[test]
fn purge_all_never_touches_pictures_novashot() {
    let temp = unique_root("purge-all");
    let pictures = unique_root("Pictures-NovaShot-keep");
    let keep = pictures.join("saved.png");
    std::fs::write(&keep, b"saved").unwrap();
    let files = WindowsFiles::with_root(temp.clone());
    let victim = files.write_temp(&sample_frame()).unwrap();

    let removed = purge_all(&temp).unwrap().removed;
    assert_eq!(removed, 1);
    assert!(!victim.exists(), "temp files are deleted");
    assert_eq!(
        std::fs::read(&keep).unwrap(),
        b"saved",
        "a file in Pictures/NovaShot must survive purge_all"
    );
    let _ = std::fs::remove_dir_all(&temp);
    let _ = std::fs::remove_dir_all(&pictures);
}

/// Swept delays {1, 7, 30} days. For each delay, a file older than it is
/// removed, a file younger is kept, and a file in Pictures/NovaShot is
/// never considered.
#[test]
fn purge_older_than_sweeps_the_three_delays_and_spares_the_save_dir() {
    let now = SystemTime::now();
    for days in PURGE_DELAY_DAYS {
        let temp = unique_root(&format!("auto-{days}"));
        let pictures = unique_root(&format!("Pictures-NovaShot-{days}"));
        let keep = pictures.join("saved.png");
        std::fs::write(&keep, b"saved").unwrap();

        let stale = temp.join(capture_name(1));
        let fresh = temp.join(capture_name(2));
        std::fs::write(&stale, b"old").unwrap();
        std::fs::write(&fresh, b"new").unwrap();
        let max_age = purge_max_age(days);
        set_mtime(&stale, now - max_age - Duration::from_secs(60));
        set_mtime(&fresh, now - Duration::from_secs(60));

        let removed = purge_older_than(&temp, true, max_age, now).unwrap().removed;
        assert_eq!(removed, 1, "days={days}: only the stale temp file");
        assert!(!stale.exists(), "days={days}: stale temp file deleted");
        assert!(fresh.exists(), "days={days}: fresh temp file kept");
        assert_eq!(
            std::fs::read(&keep).unwrap(),
            b"saved",
            "days={days}: Pictures/NovaShot is never touched"
        );

        let _ = std::fs::remove_dir_all(&temp);
        let _ = std::fs::remove_dir_all(&pictures);
    }
}

#[test]
fn purge_older_than_off_deletes_nothing() {
    let now = SystemTime::now();
    let temp = unique_root("auto-off");
    let stale = temp.join(capture_name(1));
    std::fs::write(&stale, b"old").unwrap();
    set_mtime(&stale, now - Duration::from_secs(40 * 24 * 3600));
    let removed = purge_older_than(&temp, false, purge_max_age(1), now).unwrap().removed;
    assert_eq!(removed, 0, "OFF = 0 auto");
    assert!(stale.exists(), "OFF leaves the stale temp file");
    let _ = std::fs::remove_dir_all(&temp);
}

// ───────────── Noms générés, liens, échecs comptés ─────────────

fn capture_name(seq: u64) -> String {
    generated_file_name(GeneratedKind::Capture, 1_700_000_000_000_000_000, seq)
}

fn annotated_name(seq: u64) -> String {
    generated_file_name(GeneratedKind::Annotated, 1_700_000_000_000_000_000, seq)
}

/// Names a user (or another program) may leave in the temp folder: none is NovaShot's.
const FOREIGN: [&str; 6] = [
    "notes.txt",
    "photo.png",
    "capture.png",
    "capture-1-2.png.bak",
    "Capture-1-2.png",
    "x-capture-1-2.png",
];

/// Point 11: the purge removes the two generated motifs and nothing else, even a folder
/// that carries a generated name.
#[test]
fn purge_all_removes_only_generated_names() {
    let root = unique_root("only-generated");
    let ours = [root.join(capture_name(1)), root.join(annotated_name(2))];
    for path in &ours {
        std::fs::write(path, b"ours").unwrap();
    }
    for name in FOREIGN {
        std::fs::write(root.join(name), b"keep").unwrap();
    }
    let folder = root.join(capture_name(3));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("inside.txt"), b"keep").unwrap();

    let report = purge_all(&root).unwrap();
    assert_eq!((report.removed, report.failed), (2, 0));
    for path in &ours {
        assert!(!path.exists(), "{path:?}: a generated file is purged");
    }
    for name in FOREIGN {
        assert_eq!(std::fs::read(root.join(name)).unwrap(), b"keep", "{name} is not ours");
    }
    assert_eq!(std::fs::read(folder.join("inside.txt")).unwrap(), b"keep");
    let _ = std::fs::remove_dir_all(&root);
}

/// Point 11: occupation counts what the purge would remove — the generated files only.
#[test]
fn measure_occupation_counts_only_generated_files() {
    let root = unique_root("occ-generated");
    std::fs::write(root.join(capture_name(1)), vec![0u8; 100]).unwrap();
    std::fs::write(root.join(annotated_name(2)), vec![0u8; 250]).unwrap();
    for name in FOREIGN {
        std::fs::write(root.join(name), vec![0u8; 1000]).unwrap();
    }
    let occ = measure_occupation(&root).unwrap();
    assert_eq!((occ.count, occ.bytes), (2, 350));
    let _ = std::fs::remove_dir_all(&root);
}

/// Point 12: a junction with a generated name, pointing out of the root, is neither
/// traversed nor removed, and what it points at survives.
#[test]
fn purge_all_never_follows_a_junction() {
    let root = unique_root("junction");
    let outside = root
        .parent()
        .unwrap()
        .join(format!("outside-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&outside);
    std::fs::create_dir_all(&outside).unwrap();
    let target = outside.join(capture_name(9));
    std::fs::write(&target, b"outside").unwrap();
    let link = root.join(capture_name(3));
    let made = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(&link)
        .arg(&outside)
        .output()
        .expect("mklink");
    assert!(made.status.success(), "junction: {made:?}");
    // Précondition : la jonction se traverse sur ce poste, sinon la garde serait vide.
    assert!(
        link.join(capture_name(9)).exists(),
        "precondition: the junction must be traversable for this test to prove anything"
    );
    let ours = root.join(capture_name(1));
    std::fs::write(&ours, b"ours").unwrap();

    let report = purge_all(&root).unwrap();
    assert_eq!((report.removed, report.failed), (1, 0));
    assert!(!ours.exists());
    assert_eq!(std::fs::read(&target).unwrap(), b"outside", "the junction is not followed");
    assert!(
        std::fs::symlink_metadata(&link).is_ok(),
        "the junction itself is not removed"
    );
    let occ = measure_occupation(&root).unwrap();
    assert_eq!(occ.count, 0, "a junction is not counted");

    let _ = std::fs::remove_dir(&link);
    let _ = std::fs::remove_dir_all(&outside);
    let _ = std::fs::remove_dir_all(&root);
}

/// Opens `path` without any sharing: Windows then refuses to delete it.
fn lock(path: &Path) -> std::fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(path)
        .expect("lock")
}

/// Point 13: a refused deletion neither stops the purge nor goes untold.
#[test]
fn purge_all_counts_a_locked_file_and_goes_on() {
    let root = unique_root("locked");
    let paths: Vec<PathBuf> = (1..=3).map(|seq| root.join(capture_name(seq))).collect();
    for path in &paths {
        std::fs::write(path, b"ours").unwrap();
    }
    let held = lock(&paths[1]);
    let report = purge_all(&root).expect("a locked file is counted, not returned");
    assert_eq!((report.removed, report.failed), (2, 1));
    assert!(!paths[0].exists());
    assert!(paths[1].exists(), "the locked file stays");
    assert!(!paths[2].exists(), "the purge went on after the failure");
    drop(held);
    let _ = std::fs::remove_dir_all(&root);
}

/// Point 13, automatic purge: same count, same continuation.
#[test]
fn purge_older_than_counts_a_locked_file_and_goes_on() {
    let now = SystemTime::now();
    let root = unique_root("locked-auto");
    let max_age = purge_max_age(1);
    let paths: Vec<PathBuf> = (1..=3).map(|seq| root.join(capture_name(seq))).collect();
    for path in &paths {
        std::fs::write(path, b"ours").unwrap();
        set_mtime(path, now - max_age - Duration::from_secs(60));
    }
    let held = lock(&paths[0]);
    let report = purge_older_than(&root, true, max_age, now).expect("counted, not returned");
    assert_eq!((report.removed, report.failed), (2, 1));
    assert!(paths[0].exists(), "the locked file stays");
    assert!(!paths[1].exists());
    assert!(!paths[2].exists(), "the purge went on after the failure");
    drop(held);
    let _ = std::fs::remove_dir_all(&root);
}

/// Point 12, structure: the listing never asks a question that follows a link.
#[test]
fn purge_listing_never_follows_links() {
    let stripped = strip_rust_comments(files_src());
    let listing = fn_body(&stripped, "generated_entries");
    assert!(
        listing.contains("symlink_metadata"),
        "the listing must read entries without following links:\n{listing}"
    );
    assert!(
        listing.contains("is_purgeable"),
        "the listing must decide by is_purgeable:\n{listing}"
    );
    for name in ["generated_entries", "measure_occupation", "purge_all", "purge_older_than"] {
        let body = fn_body(&stripped, name);
        for banned in [".is_file()", "fs::metadata(", ".metadata()", "read_link", ".is_dir()"] {
            assert!(
                !body.contains(banned),
                "{name} must not follow links ({banned}):\n{body}"
            );
        }
    }
    for name in ["measure_occupation", "purge_all", "purge_older_than"] {
        let body = fn_body(&stripped, name);
        assert!(
            body.contains("generated_entries("),
            "{name} must list through generated_entries:\n{body}"
        );
    }
}

// ───────────── Bornes de décodage ─────────────

fn png_of(width: u32, height: u32) -> Vec<u8> {
    let frame = Frame {
        width,
        height,
        rgba: vec![200; (width * height * 4) as usize],
    };
    novashot_windows::encode_png(&frame).expect("encode")
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// A real PNG whose IHDR now declares `width` × `height` (CRC recomputed): the header is
/// valid, the pixel data is not there.
fn png_declaring(width: u32, height: u32) -> Vec<u8> {
    let mut png = png_of(2, 2);
    assert_eq!(&png[12..16], b"IHDR");
    png[16..20].copy_from_slice(&width.to_be_bytes());
    png[20..24].copy_from_slice(&height.to_be_bytes());
    let crc = crc32(&png[12..29]);
    png[29..33].copy_from_slice(&crc.to_be_bytes());
    png
}

/// Point 7: a header past 100 Mpx is refused by the bound, before any decode.
#[test]
fn frame_from_png_refuses_a_header_past_the_pixel_bound() {
    let err = frame_from_png(&png_declaring(10_001, 10_000)).expect_err("past the bound");
    assert!(err.0.starts_with("image_too_large"), "{}", err.0);
    let err = frame_from_png(&png_declaring(u32::MAX >> 1, u32::MAX >> 1)).expect_err("huge");
    assert!(err.0.starts_with("image_too_large"), "{}", err.0);
}

/// Points 6 and 7 on the real decoder, with reduced bounds swept at their edge.
#[test]
fn frame_from_png_within_sweeps_both_bounds() {
    let png = png_of(3, 3);
    let len = png.len();
    let at = |max_bytes: usize, max_pixels: u64| DecodeBounds {
        max_bytes,
        max_pixels,
    };
    let frame = frame_from_png_within(&png, at(len, 9)).expect("exactly at both bounds");
    assert_eq!((frame.width, frame.height, frame.rgba.len()), (3, 3, 36));
    assert!(frame_from_png_within(&png, at(len + 1, 10)).is_ok());
    let err = frame_from_png_within(&png, at(len - 1, 9)).expect_err("one byte too many");
    assert!(err.0.starts_with("image_too_large"), "{}", err.0);
    let err = frame_from_png_within(&png, at(len, 8)).expect_err("one pixel too many");
    assert!(err.0.starts_with("image_too_large"), "{}", err.0);
}

/// Point 8: only PNG is decoded.
#[test]
fn frame_from_png_refuses_what_is_not_a_png() {
    use image::ImageEncoder;
    let rgb = vec![120u8; 4 * 4 * 3];
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
        .write_image(&rgb, 4, 4, image::ExtendedColorType::Rgb8)
        .expect("jpeg");
    let mut bmp = Vec::new();
    image::codecs::bmp::BmpEncoder::new(&mut bmp)
        .write_image(&rgb, 4, 4, image::ExtendedColorType::Rgb8)
        .expect("bmp");
    assert!(image::load_from_memory(&jpeg).is_ok(), "fixture: a decodable JPEG");
    assert!(image::load_from_memory(&bmp).is_ok(), "fixture: a decodable BMP");
    for (what, bytes) in [("jpeg", jpeg), ("bmp", bmp), ("noise", vec![7u8; 64])] {
        let refused = frame_from_png(&bytes).expect_err(what);
        assert!(
            refused.0.starts_with("not a png"),
            "{what} must be refused as not a png, got: {}",
            refused.0
        );
    }
    assert!(frame_from_png(&png_of(2, 2)).is_ok());
}

/// Every Rust file under `dir`, recursively.
fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

/// Point 9, inventory: every image decode of production code goes through the bounded
/// decoder, with one enumerated exception (the tray icon, compiled-in bytes: `tray_png` only
/// returns `include_bytes!` frames — decoded at install and at each taskbar theme switch).
#[test]
fn every_image_decode_goes_through_the_bounded_decoder() {
    const DECODES: [&str; 8] = [
        "load_from_memory",
        "PngDecoder",
        "ImageReader",
        "image::open",
        "from_decoder",
        "Image::from_bytes",
        "Image::from_path",
        "guess_format",
    ];
    let src_tauri = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    rust_files(&src_tauri.join("src"), &mut files);
    for entry in std::fs::read_dir(src_tauri.join("crates")).unwrap() {
        let src = entry.unwrap().path().join("src");
        if src.is_dir() {
            rust_files(&src, &mut files);
        }
    }
    assert!(files.len() >= 30, "the sweep must see the whole tree, saw {}", files.len());
    let mut bounded = 0;
    let mut tray = 0;
    for file in &files {
        let raw = std::fs::read_to_string(file).unwrap().replace("\r\n", "\n");
        let prod = strip_rust_comments(raw.split("#[cfg(test)]").next().unwrap());
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        let unix = file.to_string_lossy().replace('\\', "/");
        let allowed = if unix.contains("novashot-windows/src") && name == "files.rs" {
            fn_body(&prod, "frame_from_png_within").to_string()
        } else {
            String::new()
        };
        for token in DECODES {
            let total = prod.matches(token).count();
            if total == 0 {
                continue;
            }
            let inside = allowed.matches(token).count();
            bounded += inside;
            let tray_only = name == "tray.rs"
                && token == "Image::from_bytes"
                && prod.matches("Image::from_bytes(tray_png(").count() == total;
            if tray_only {
                tray += total;
                continue;
            }
            assert_eq!(
                total,
                inside,
                "{}: {token} outside frame_from_png_within — every decode must be bounded",
                file.display()
            );
        }
    }
    assert!(bounded >= 1, "frame_from_png_within must hold the decoder");
    assert_eq!(
        tray, 2,
        "the only exception is the compiled-in tray icon: install and the theme switch"
    );
}
