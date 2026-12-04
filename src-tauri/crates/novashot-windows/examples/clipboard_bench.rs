//! Banc presse-papiers natif. Appelé depuis `fn main` (thread principal).

use std::env;
use std::path::PathBuf;
use std::time::Instant;

use novashot_core::{Clipboard, Frame};
use novashot_windows::WindowsClipboard;
use windows::core::w;
use windows::Win32::Foundation::HGLOBAL;
use windows::Win32::System::DataExchange::{
    CloseClipboard, EnumClipboardFormats, GetClipboardData, GetClipboardFormatNameW, OpenClipboard,
    RegisterClipboardFormatW,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};

const CF_UNICODETEXT: u32 = 13;
const CF_HDROP: u32 = 15;
const CF_DIBV5: u32 = 17;

fn main() {
    if let Err(err) = run() {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let iters = parse_iters()?;
    let frame = synthetic_frame();
    let path = bench_path();
    std::fs::write(&path, b"novashot-clipboard-bench").map_err(|e| e.to_string())?;

    let started = Instant::now();
    for i in 1..=iters {
        WindowsClipboard
            .write_image_and_path(&frame, &path)
            .map_err(|e| format!("iter {i}: {e}"))?;
    }
    let elapsed = started.elapsed();

    let (formats, text) = readback()?;
    let png = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    if png == 0 {
        return Err("RegisterClipboardFormatW PNG failed".into());
    }
    if !formats.iter().any(|(id, _)| *id == png) {
        return Err(format!("missing PNG in {formats:?}"));
    }
    if !formats.iter().any(|(id, _)| *id == CF_DIBV5) {
        return Err(format!("missing CF_DIBV5 in {formats:?}"));
    }
    if !formats.iter().any(|(id, _)| *id == CF_UNICODETEXT) {
        return Err(format!("missing CF_UNICODETEXT in {formats:?}"));
    }
    if formats.iter().any(|(id, _)| *id == CF_HDROP) {
        return Err(format!("unexpected CF_HDROP in {formats:?}"));
    }
    if text != path.to_string_lossy().as_ref() {
        return Err(format!("unicodetext mismatch: {text:?}"));
    }

    eprintln!("iters={iters} elapsed_ms={}", elapsed.as_millis());
    eprintln!(
        "formats={}",
        formats
            .iter()
            .map(|(id, name)| format!("{name}={id}"))
            .collect::<Vec<_>>()
            .join(",")
    );
    eprintln!("unicodetext={text}");
    println!("ok");
    Ok(())
}

fn parse_iters() -> Result<u32, String> {
    let mut args = env::args().skip(1);
    let mut iters = 1u32;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--iters" => {
                let value = args.next().ok_or("--iters needs a value")?;
                iters = value.parse().map_err(|_| format!("bad --iters {value}"))?;
                if iters == 0 {
                    return Err("--iters must be >= 1".into());
                }
            }
            "--help" | "-h" => {
                eprintln!("clipboard_bench [--iters N]  (default 1; 500 for soak)");
                std::process::exit(0);
            }
            other => return Err(format!("unknown arg {other}")),
        }
    }
    Ok(iters)
}

fn synthetic_frame() -> Frame {
    let mut rgba = Vec::with_capacity(8 * 8 * 4);
    for y in 0..8 {
        for x in 0..8 {
            rgba.extend_from_slice(&[x * 32, y * 32, 200, 255]);
        }
    }
    Frame {
        width: 8,
        height: 8,
        rgba,
    }
}

fn bench_path() -> PathBuf {
    std::env::temp_dir().join(format!("novashot-clip-bench-{}.png", std::process::id()))
}

fn readback() -> Result<(Vec<(u32, String)>, String), String> {
    for _ in 0..50 {
        if unsafe { OpenClipboard(None) }.is_ok() {
            let formats = enum_named();
            let text = read_unicode()?;
            let _ = unsafe { CloseClipboard() };
            return Ok((formats, text));
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    Err("OpenClipboard failed for readback".into())
}

fn enum_named() -> Vec<(u32, String)> {
    let mut out = Vec::new();
    let mut fmt = 0u32;
    loop {
        fmt = unsafe { EnumClipboardFormats(fmt) };
        if fmt == 0 {
            break;
        }
        out.push((fmt, format_name(fmt)));
    }
    out
}

fn format_name(fmt: u32) -> String {
    match fmt {
        1 => "CF_TEXT".into(),
        2 => "CF_BITMAP".into(),
        8 => "CF_DIB".into(),
        13 => "CF_UNICODETEXT".into(),
        14 => "CF_ENHMETAFILE".into(),
        15 => "CF_HDROP".into(),
        16 => "CF_LOCALE".into(),
        17 => "CF_DIBV5".into(),
        _ => {
            let mut buf = [0u16; 64];
            let n = unsafe { GetClipboardFormatNameW(fmt, &mut buf) };
            if n > 0 {
                String::from_utf16_lossy(&buf[..n as usize])
            } else {
                format!("fmt{fmt}")
            }
        }
    }
}

fn read_unicode() -> Result<String, String> {
    let handle = unsafe { GetClipboardData(CF_UNICODETEXT) }.map_err(|e| e.to_string())?;
    let hglobal = HGLOBAL(handle.0);
    let ptr = unsafe { GlobalLock(hglobal) } as *const u16;
    if ptr.is_null() {
        return Err("GlobalLock CF_UNICODETEXT failed".into());
    }
    let mut len = 0usize;
    unsafe {
        while *ptr.add(len) != 0 {
            len += 1;
        }
    }
    let text = unsafe { String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len)) };
    let _ = unsafe { GlobalUnlock(hglobal) };
    Ok(text)
}
