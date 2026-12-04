//! Hand a frozen frame to an overlay webview through WebView2 shared memory.
//!
//! Le corps d'une réponse IPC transite par un flux que le moteur lit morceau par morceau :
//! ~95 Mo/s mesurés en release (un écran 5120 × 1440 = 29,5 Mo ≈ 310 ms). Un tampon partagé,
//! lui, est une seule copie dans une mémoire que le moteur projette telle quelle.

use tauri::{Runtime, Webview};

/// How long the command waits for the event loop to post the buffer before replying raw.
#[cfg(windows)]
const POST_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

/// Post `bytes` to `webview` as a read-only shared buffer, tagged with `tag` (JSON).
///
/// `Err(bytes)` gives the bytes back when the frame could not be posted — a runtime without the
/// shared buffer API, a webview gone, an event loop that did not answer within [`POST_WAIT`]:
/// the caller then replies with them raw, so no frame is ever lost to the transport.
///
/// Blocks the calling thread until the event loop has posted (or [`POST_WAIT`]): never call it
/// from the event loop itself.
#[cfg(windows)]
pub fn post<R: Runtime>(webview: &Webview<R>, bytes: Vec<u8>, tag: String) -> Result<(), Vec<u8>> {
    use std::sync::{mpsc, Arc};

    let shared = Arc::new(bytes);
    let source = Arc::clone(&shared);
    let (done, outcome) = mpsc::channel::<bool>();
    // Les objets WebView2 n'acceptent que le fil de leur boucle : la copie et l'envoi s'y font.
    let scheduled = webview.with_webview(move |platform| {
        // SAFETY: run by the event loop on the webview's own thread; `source` outlives the copy.
        let posted = unsafe { post_on_ui_thread(&platform, &source, &tag) }.is_ok();
        drop(source);
        let _ = done.send(posted);
    });
    let posted = scheduled.is_ok() && outcome.recv_timeout(POST_WAIT).unwrap_or(false);
    if posted {
        return Ok(());
    }
    Err(Arc::try_unwrap(shared).unwrap_or_else(|still| (*still).clone()))
}

/// No shared memory outside WebView2: the bytes go back for a raw reply.
#[cfg(not(windows))]
pub fn post<R: Runtime>(_webview: &Webview<R>, bytes: Vec<u8>, _tag: String) -> Result<(), Vec<u8>> {
    Err(bytes)
}

/// Create a shared buffer, copy `bytes` into it, post it read-only to the page, then close the
/// app side at once: the page keeps its own view until it releases the buffer.
#[cfg(windows)]
unsafe fn post_on_ui_thread(
    platform: &tauri::webview::PlatformWebview,
    bytes: &[u8],
    tag: &str,
) -> windows_core::Result<()> {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Environment12, ICoreWebView2_17, COREWEBVIEW2_SHARED_BUFFER_ACCESS_READ_ONLY,
    };
    use windows_core::{Interface, HSTRING};

    let environment: ICoreWebView2Environment12 = platform.environment().cast()?;
    let buffer = environment.CreateSharedBuffer(bytes.len() as u64)?;
    let mut target: *mut u8 = std::ptr::null_mut();
    let posted = buffer.Buffer(&mut target).and_then(|()| {
        // SAFETY: `CreateSharedBuffer` mapped exactly `bytes.len()` writable bytes at `target`.
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), target, bytes.len());
        let core: ICoreWebView2_17 = platform.controller().CoreWebView2()?.cast()?;
        core.PostSharedBufferToScript(
            &buffer,
            COREWEBVIEW2_SHARED_BUFFER_ACCESS_READ_ONLY,
            &HSTRING::from(tag),
        )
    });
    let _ = buffer.Close();
    posted
}
