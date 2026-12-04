//! macOS implementations of the four NovaShot OS traits (`todo!()` in lot 0.2).

// TO WIRE: real macOS capture/clipboard/files/windowing after Windows proofs, ticket lot 0.3+

use std::path::{Path, PathBuf};

use novashot_core::{
    Capture, CaptureError, Clipboard, ClipboardError, Files, FilesError, Frame, MonitorId, Region,
    SurfaceId, SurfaceLevel, WindowId, Windowing, WindowingError,
};

/// macOS capture. Real ScreenCaptureKit work is later.
#[derive(Debug, Default, Clone, Copy)]
pub struct MacosCapture;

impl Capture for MacosCapture {
    fn capture_screen(&self, _monitor: MonitorId) -> Result<Frame, CaptureError> {
        todo!("macOS capture is not implemented")
    }

    fn capture_window(&self, _window: WindowId) -> Result<Frame, CaptureError> {
        todo!("macOS capture is not implemented")
    }

    fn capture_region(&self, _region: Region) -> Result<Frame, CaptureError> {
        todo!("macOS capture is not implemented")
    }
}

/// macOS clipboard. Native pasteboard write is later.
#[derive(Debug, Default, Clone, Copy)]
pub struct MacosClipboard;

impl Clipboard for MacosClipboard {
    fn write_image_and_path(&self, _image: &Frame, _path: &Path) -> Result<(), ClipboardError> {
        todo!("macOS clipboard is not implemented")
    }

    fn write_file(&self, _path: &Path) -> Result<(), ClipboardError> {
        todo!("macOS clipboard is not implemented")
    }
}

/// macOS overlay/widget surfaces. Product windows are later.
#[derive(Debug, Default, Clone, Copy)]
pub struct MacosWindowing;

impl Windowing for MacosWindowing {
    fn create_overlay(&self) -> Result<SurfaceId, WindowingError> {
        todo!("macOS windowing is not implemented")
    }

    fn create_widget(&self) -> Result<SurfaceId, WindowingError> {
        todo!("macOS windowing is not implemented")
    }

    fn set_level(&self, _surface: SurfaceId, _level: SurfaceLevel) -> Result<(), WindowingError> {
        todo!("macOS windowing is not implemented")
    }
}

/// macOS temp files. Real paths are later.
#[derive(Debug, Default, Clone, Copy)]
pub struct MacosFiles;

impl Files for MacosFiles {
    fn write_temp(&self, _image: &Frame) -> Result<PathBuf, FilesError> {
        todo!("macOS files is not implemented")
    }

    fn purge(&self) -> Result<u32, FilesError> {
        todo!("macOS files is not implemented")
    }
}
