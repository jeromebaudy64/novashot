//! Lot 0.4 guards: no clipboard-rs, no file-drop beside the image, PNG→DIBV5→text.

use std::path::PathBuf;

use novashot_core::{Clipboard, Frame};
use novashot_windows::WindowsClipboard;
use windows::core::w;
use windows::Win32::Foundation::HGLOBAL;
use windows::Win32::System::DataExchange::{
    CloseClipboard, EnumClipboardFormats, GetClipboardData, OpenClipboard,
    RegisterClipboardFormatW,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

const CF_UNICODETEXT: u32 = 13;
const CF_HDROP: u32 = 15;
const CF_DIBV5: u32 = 17;

fn manifest() -> &'static str {
    include_str!("../Cargo.toml")
}

fn clipboard_src() -> &'static str {
    include_str!("../src/clipboard.rs")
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
            .unwrap_or_else(|| panic!("missing {sig} in clipboard.rs"));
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
    panic!("missing {sig} in clipboard.rs");
}

fn hwnd_fn_name(src: &str) -> &'static str {
    if src.contains("fn clipboard_hwnd") {
        "clipboard_hwnd"
    } else if src.contains("fn ensure_hwnd") {
        "ensure_hwnd"
    } else {
        panic!("clipboard.rs must declare clipboard_hwnd or ensure_hwnd (OnceLock HWND)");
    }
}

fn tiny_frame() -> Frame {
    Frame {
        width: 2,
        height: 2,
        rgba: vec![
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
        ],
    }
}

fn proof_path() -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    std::env::temp_dir().join(format!(
        "novashot-clip-{}-{}.png",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ))
}

fn with_clipboard_exclusive<T>(f: impl FnOnce() -> T) -> T {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    f()
}

fn open_clipboard_for_read() {
    for _ in 0..50 {
        if unsafe { OpenClipboard(None) }.is_ok() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("OpenClipboard failed for readback");
}

fn enum_formats() -> Vec<u32> {
    let mut formats = Vec::new();
    let mut fmt = 0u32;
    loop {
        fmt = unsafe { EnumClipboardFormats(fmt) };
        if fmt == 0 {
            break;
        }
        formats.push(fmt);
    }
    formats
}

fn read_unicode_text() -> String {
    let handle = unsafe { GetClipboardData(CF_UNICODETEXT) }.expect("GetClipboardData CF_UNICODETEXT");
    let hglobal = HGLOBAL(handle.0);
    let ptr = unsafe { GlobalLock(hglobal) } as *const u16;
    assert!(!ptr.is_null(), "GlobalLock CF_UNICODETEXT");
    let mut len = 0usize;
    unsafe {
        while *ptr.add(len) != 0 {
            len += 1;
        }
    }
    let text = unsafe { String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len)) };
    let _ = unsafe { GlobalUnlock(hglobal) };
    text
}

fn png_format() -> u32 {
    let fmt = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    assert_ne!(fmt, 0, "RegisterClipboardFormatW PNG");
    fmt
}

fn write_proof_file(path: &std::path::Path) {
    std::fs::write(path, b"novashot-clip-placeholder").expect("proof clipboard path file");
}

fn read_hglobal_bytes(format: u32) -> Vec<u8> {
    let handle = unsafe { GetClipboardData(format) }.expect("GetClipboardData");
    let hglobal = HGLOBAL(handle.0);
    let size = unsafe { GlobalSize(hglobal) };
    let ptr = unsafe { GlobalLock(hglobal) } as *const u8;
    assert!(!ptr.is_null(), "GlobalLock clipboard payload");
    let bytes = unsafe { std::slice::from_raw_parts(ptr, size) }.to_vec();
    let _ = unsafe { GlobalUnlock(hglobal) };
    bytes
}

#[test]
fn manifest_has_no_clipboard_rs() {
    let toml = manifest();
    assert!(
        !toml.contains("clipboard-rs"),
        "novashot-windows must not depend on clipboard-rs"
    );
}

#[test]
fn write_image_and_path_source_has_no_file_drop_formats() {
    let body = fn_body(clipboard_src(), "write_image_and_path");
    for forbidden in ["CF_HDROP", "CFSTR_FILENAME", "FileNameW", "HDROP"] {
        assert!(
            !body.contains(forbidden),
            "write_image_and_path must not mention {forbidden}"
        );
    }
    assert!(
        !body.contains("write_file"),
        "write_image_and_path must not call write_file"
    );
    assert!(
        clipboard_src().contains("fn write_file"),
        "write_file must remain a distinct function"
    );
}

#[test]
fn write_image_and_path_sets_formats_in_png_dibv5_unicodetext_order() {
    let body = fn_body(clipboard_src(), "write_image_and_path");
    assert_eq!(
        body.matches("EmptyClipboard").count(),
        1,
        "one EmptyClipboard at the start, never again in a loop"
    );
    let png = body
        .find("PNG")
        .expect("write_image_and_path must RegisterClipboardFormatW PNG");
    let dib = body
        .find("CF_DIBV5")
        .expect("write_image_and_path must set CF_DIBV5");
    let text = body
        .find("CF_UNICODETEXT")
        .expect("write_image_and_path must set CF_UNICODETEXT");
    assert!(
        png < dib && dib < text,
        "format order must be PNG → CF_DIBV5 → CF_UNICODETEXT, got png={png} dib={dib} text={text}"
    );
    assert!(
        body.matches("SetClipboardData").count() >= 3,
        "expected three SetClipboardData calls (PNG, CF_DIBV5, CF_UNICODETEXT)"
    );
}

#[test]
fn write_image_and_path_roundtrip_png_dibv5_text_without_hdrop() {
    let path = proof_path();
    write_proof_file(&path);
    with_clipboard_exclusive(|| {
        WindowsClipboard
            .write_image_and_path(&tiny_frame(), &path)
            .expect("write_image_and_path");

        open_clipboard_for_read();
        let formats = enum_formats();
        let text = read_unicode_text();
        let _ = unsafe { CloseClipboard() };

        let png = png_format();
        assert!(
            formats.contains(&png),
            "EnumClipboardFormats must include PNG, got {formats:?}"
        );
        assert!(
            formats.contains(&CF_DIBV5),
            "EnumClipboardFormats must include CF_DIBV5, got {formats:?}"
        );
        assert!(
            formats.contains(&CF_UNICODETEXT),
            "EnumClipboardFormats must include CF_UNICODETEXT, got {formats:?}"
        );
        assert!(
            !formats.contains(&CF_HDROP),
            "EnumClipboardFormats must not include CF_HDROP, got {formats:?}"
        );
        assert_eq!(text, path.to_string_lossy().as_ref());
    });
}

/// CA-1-b: clipboard "PNG" is the temp file bytes; write_image_and_path does not encode.
#[test]
fn write_image_and_path_png_is_temp_file_bytes() {
    let path = proof_path();
    let known = b"\x89PNG\r\n\x1a\nCA-1-b-not-a-frame-encode".to_vec();
    std::fs::write(&path, &known).expect("known png bytes");
    with_clipboard_exclusive(|| {
        WindowsClipboard
            .write_image_and_path(&tiny_frame(), &path)
            .expect("write_image_and_path");

        open_clipboard_for_read();
        let got = read_hglobal_bytes(png_format());
        let _ = unsafe { CloseClipboard() };
        assert_eq!(
            got, known,
            "clipboard PNG must be byte-for-byte the temp file, not a second encode of the Frame"
        );
    });
}

/// CA-1-b: no PNG encoder in write_image_and_path; the file is read.
#[test]
fn write_image_and_path_source_does_not_encode_png() {
    let stripped = strip_rust_comments(clipboard_src());
    let body = fn_body(&stripped, "write_image_and_path");
    for forbidden in ["encode_png", "PngEncoder", "ImageFormat::Png"] {
        assert!(
            !body.contains(forbidden),
            "write_image_and_path must not {forbidden}:\n{body}"
        );
    }
    assert!(
        body.contains("fs::read"),
        "write_image_and_path must std::fs::read the temp path:\n{body}"
    );
}

/// CA-1-d: one message-only HWND for the process; Drop only CloseClipboard.
#[test]
fn clipboard_hwnd_is_process_lifetime() {
    let stripped = strip_rust_comments(clipboard_src());
    assert!(
        stripped.contains("OnceLock"),
        "clipboard HWND must live in a OnceLock (or equivalent) for the process"
    );
    let hwnd_fn = hwnd_fn_name(&stripped);
    let hwnd_body = fn_body(&stripped, hwnd_fn);
    assert!(
        hwnd_body.contains("CreateWindowExW"),
        "{hwnd_fn} must CreateWindowExW once:\n{hwnd_body}"
    );
    let write_body = fn_body(&stripped, "write_image_and_path");
    assert!(
        !write_body.contains("CreateWindowExW"),
        "CreateWindowExW must live in {hwnd_fn}, not write_image_and_path:\n{write_body}"
    );
    let acquire_body = fn_body(&stripped, "acquire");
    assert!(
        !acquire_body.contains("CreateWindowExW"),
        "CreateWindowExW must live in {hwnd_fn}, not OpenClip::acquire:\n{acquire_body}"
    );
    let drop_body = fn_body(&stripped, "drop");
    assert!(
        !drop_body.contains("DestroyWindow"),
        "OpenClip::drop must not DestroyWindow (HWND survives the write):\n{drop_body}"
    );
    assert!(
        drop_body.contains("CloseClipboard"),
        "OpenClip::drop must CloseClipboard:\n{drop_body}"
    );
}

#[test]
#[ignore = "Win+V must be opened by the operator; run clipboard_bench --iters 500"]
fn soak_500_writes_still_readable() {
    let path = proof_path();
    write_proof_file(&path);
    let frame = tiny_frame();
    for _ in 0..500 {
        WindowsClipboard
            .write_image_and_path(&frame, &path)
            .expect("write_image_and_path soak");
    }
    open_clipboard_for_read();
    let formats = enum_formats();
    let text = read_unicode_text();
    let _ = unsafe { CloseClipboard() };
    assert!(formats.contains(&png_format()));
    assert!(formats.contains(&CF_DIBV5));
    assert!(formats.contains(&CF_UNICODETEXT));
    assert!(!formats.contains(&CF_HDROP));
    assert_eq!(text, path.to_string_lossy().as_ref());
}
