//! Native Windows clipboard: PNG + CF_DIBV5 + CF_UNICODETEXT in one transaction.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use novashot_core::{Clipboard, ClipboardError, Frame};
use windows::core::w;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::Graphics::Gdi::{BITMAPV5HEADER, BI_BITFIELDS};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
};

/// Standard clipboard format ids (winuser.h). `CF_HDROP` is only for [`Clipboard::write_file`].
const CF_UNICODETEXT: u32 = 13;
const CF_HDROP: u32 = 15;
const CF_DIBV5: u32 = 17;

/// Native clipboard. Call from the window/main thread, never a Tokio worker.
#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsClipboard;

impl Clipboard for WindowsClipboard {
    /// One `EmptyClipboard`, then `"PNG"` → `CF_DIBV5` → `CF_UNICODETEXT`.
    ///
    /// Must run on the thread that created the process windows (Tauri:
    /// `AppHandle::run_on_main_thread`). The `clipboard_bench` example calls this from `fn main`.
    fn write_image_and_path(&self, image: &Frame, path: &Path) -> Result<(), ClipboardError> {
        let _lock = clipboard_lock();
        let png = hglobal_from_bytes(&std::fs::read(path).map_err(clip_err)?)?;
        let dib = hglobal_from_bytes(&encode_dibv5(image)?)?;
        let text = hglobal_from_bytes(&encode_utf16_path(path)?)?;
        let png_fmt = unsafe { RegisterClipboardFormatW(w!("PNG")) };
        if png_fmt == 0 {
            free_hglobal(png);
            free_hglobal(dib);
            free_hglobal(text);
            return Err(ClipboardError("RegisterClipboardFormatW PNG failed".into()));
        }
        let _open = match OpenClip::acquire() {
            Ok(open) => open,
            Err(err) => {
                free_hglobal(png);
                free_hglobal(dib);
                free_hglobal(text);
                return Err(err);
            }
        };
        unsafe {
            EmptyClipboard().map_err(clip_err)?;
            SetClipboardData(png_fmt, Some(HANDLE(png.0))).map_err(clip_err)?;
            SetClipboardData(CF_DIBV5, Some(HANDLE(dib.0))).map_err(clip_err)?;
            SetClipboardData(CF_UNICODETEXT, Some(HANDLE(text.0))).map_err(clip_err)?;
        }
        Ok(())
    }

    fn write_file(&self, path: &Path) -> Result<(), ClipboardError> {
        let _lock = clipboard_lock();
        let mem = hglobal_from_bytes(&encode_dropfiles(path)?)?;
        let _open = match OpenClip::acquire() {
            Ok(open) => open,
            Err(err) => {
                free_hglobal(mem);
                return Err(err);
            }
        };
        unsafe {
            EmptyClipboard().map_err(clip_err)?;
            SetClipboardData(CF_HDROP, Some(HANDLE(mem.0))).map_err(clip_err)?;
        }
        Ok(())
    }
}

fn clipboard_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

struct OpenClip;

impl OpenClip {
    fn acquire() -> Result<Self, ClipboardError> {
        let hwnd = clipboard_hwnd()?;
        for _ in 0..50 {
            if unsafe { OpenClipboard(Some(hwnd)) }.is_ok() {
                return Ok(Self);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Err(ClipboardError("OpenClipboard failed".into()))
    }
}

impl Drop for OpenClip {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

/// HWND message-only, un par thread (OpenClipboard exige le thread créateur).
/// Sur le thread UI produit : un seul CreateWindowExW pour la vie du process.
/// OpenClipboard(NULL) + EmptyClipboard fait échouer SetClipboardData.
fn clipboard_hwnd() -> Result<HWND, ClipboardError> {
    thread_local! {
        static HWND_BITS: OnceLock<isize> = OnceLock::new();
    }
    HWND_BITS.with(|slot| {
        if let Some(&bits) = slot.get() {
            return Ok(hwnd_from_bits(bits));
        }
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("NovaShotClipboard"),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
        }
        .map_err(clip_err)?;
        match slot.set(hwnd.0 as isize) {
            Ok(()) => Ok(hwnd),
            Err(_) => {
                let _ = unsafe { DestroyWindow(hwnd) };
                Ok(hwnd_from_bits(*slot.get().expect("clipboard hwnd set")))
            }
        }
    })
}

fn hwnd_from_bits(bits: isize) -> HWND {
    HWND(bits as *mut core::ffi::c_void)
}

fn encode_dibv5(image: &Frame) -> Result<Vec<u8>, ClipboardError> {
    let pixels = image.width as usize * image.height as usize;
    if image.rgba.len() != pixels * 4 {
        return Err(ClipboardError("frame byte length does not match dimensions".into()));
    }
    let header = BITMAPV5HEADER {
        bV5Size: std::mem::size_of::<BITMAPV5HEADER>() as u32,
        bV5Width: image.width as i32,
        bV5Height: -(image.height as i32),
        bV5Planes: 1,
        bV5BitCount: 32,
        bV5Compression: BI_BITFIELDS,
        bV5SizeImage: (pixels * 4) as u32,
        bV5RedMask: 0x00FF_0000,
        bV5GreenMask: 0x0000_FF00,
        bV5BlueMask: 0x0000_00FF,
        bV5AlphaMask: 0xFF00_0000,
        bV5CSType: 0x7352_4742,
        bV5Intent: 4,
        ..Default::default()
    };
    let header_size = std::mem::size_of::<BITMAPV5HEADER>();
    let mut buf = vec![0u8; header_size + pixels * 4];
    unsafe {
        std::ptr::copy_nonoverlapping(
            (&raw const header).cast::<u8>(),
            buf.as_mut_ptr(),
            header_size,
        );
    }
    for (dst, src) in buf[header_size..]
        .chunks_exact_mut(4)
        .zip(image.rgba.chunks_exact(4))
    {
        dst[0] = src[2];
        dst[1] = src[1];
        dst[2] = src[0];
        dst[3] = src[3];
    }
    Ok(buf)
}

fn encode_utf16_path(path: &Path) -> Result<Vec<u8>, ClipboardError> {
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide.is_empty() {
        return Err(ClipboardError("empty clipboard path".into()));
    }
    wide.push(0);
    Ok(u16_bytes(&wide))
}

fn encode_dropfiles(path: &Path) -> Result<Vec<u8>, ClipboardError> {
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide.is_empty() {
        return Err(ClipboardError("empty drop path".into()));
    }
    wide.push(0);
    wide.push(0);
    let mut buf = vec![0u8; 20 + wide.len() * 2];
    buf[0..4].copy_from_slice(&20u32.to_le_bytes());
    buf[16..20].copy_from_slice(&1i32.to_le_bytes());
    buf[20..].copy_from_slice(&u16_bytes(&wide));
    Ok(buf)
}

fn u16_bytes(wide: &[u16]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(wide.len() * 2);
    for unit in wide {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

fn hglobal_from_bytes(bytes: &[u8]) -> Result<HGLOBAL, ClipboardError> {
    if bytes.is_empty() {
        return Err(ClipboardError("empty clipboard payload".into()));
    }
    unsafe {
        let handle = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).map_err(clip_err)?;
        let ptr = GlobalLock(handle);
        if ptr.is_null() {
            free_hglobal(handle);
            return Err(ClipboardError("GlobalLock failed".into()));
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.cast::<u8>(), bytes.len());
        let _ = GlobalUnlock(handle);
        Ok(handle)
    }
}

fn free_hglobal(handle: HGLOBAL) {
    let _ = unsafe { GlobalFree(Some(handle)) };
}

fn clip_err(err: impl std::fmt::Display) -> ClipboardError {
    ClipboardError(err.to_string())
}
