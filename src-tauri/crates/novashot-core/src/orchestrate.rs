//! Hotkey orchestrator: capture → temp file → clipboard image+path.

use std::path::{Path, PathBuf};

use crate::capture::Capture;
use crate::clipboard::Clipboard;
use crate::files::Files;
use crate::frame::{CropError, Frame};
use crate::geom::{CaptureError, ClipboardError, FilesError, MonitorId, Region};

/// Failure from [`on_hotkey`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrchestrateError(pub String);

impl std::fmt::Display for OrchestrateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for OrchestrateError {}

impl From<CaptureError> for OrchestrateError {
    fn from(value: CaptureError) -> Self {
        Self(value.0)
    }
}

impl From<FilesError> for OrchestrateError {
    fn from(value: FilesError) -> Self {
        Self(value.0)
    }
}

impl From<ClipboardError> for OrchestrateError {
    fn from(value: ClipboardError) -> Self {
        Self(value.0)
    }
}

impl From<CropError> for OrchestrateError {
    fn from(value: CropError) -> Self {
        Self(value.0)
    }
}

/// The two ways a copy fails. Each is told to the user apart, by its stable code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyFailure {
    /// The capture file could not be written: nothing is copied.
    WriteFailed,
    /// The file is written; the clipboard refused it or stayed locked.
    ClipboardRefused,
}

impl CopyFailure {
    /// Every failure, in declaration order: the closed list the UI translates.
    pub const ALL: [CopyFailure; 2] = [CopyFailure::WriteFailed, CopyFailure::ClipboardRefused];

    /// Stable code a command rejects with.
    pub fn code(self) -> &'static str {
        match self {
            CopyFailure::WriteFailed => "write_failed",
            CopyFailure::ClipboardRefused => "clipboard_refused",
        }
    }
}

/// A failed commit: which failure, and the file it wrote when it got that far.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitError {
    pub failure: CopyFailure,
    pub written: Option<PathBuf>,
    pub detail: String,
}

impl From<CommitError> for OrchestrateError {
    fn from(value: CommitError) -> Self {
        Self(value.detail)
    }
}

/// Capture one monitor. Product freeze path (lot 1.1); `on_hotkey` stays for phase 0 tests.
pub fn freeze_screen(
    capture: &impl Capture,
    monitor: MonitorId,
) -> Result<Frame, OrchestrateError> {
    Ok(capture.capture_screen(monitor)?)
}

/// Write an already-cut image: PNG on disk, then image **and** path to the clipboard.
/// Never calls Capture. The single write path of every commit — zone, window, fullscreen.
pub fn commit_frame(
    image: &Frame,
    files: &impl Files,
    clipboard: &impl Clipboard,
) -> Result<PathBuf, CommitError> {
    let path = files.write_temp(image).map_err(|err| CommitError {
        failure: CopyFailure::WriteFailed,
        written: None,
        detail: err.0,
    })?;
    if let Err(err) = clipboard.write_image_and_path(image, &path) {
        return Err(CommitError {
            failure: CopyFailure::ClipboardRefused,
            written: Some(path),
            detail: err.0,
        });
    }
    Ok(path)
}

/// Crop the frozen frame, then write it through [`commit_frame`]. Never calls Capture.
pub fn commit_crop(
    frozen: &Frame,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    files: &impl Files,
    clipboard: &impl Clipboard,
) -> Result<PathBuf, OrchestrateError> {
    Ok(commit_frame(&frozen.crop(x, y, width, height)?, files, clipboard)?)
}

/// Replay `write_image_and_path` for an already committed crop. Never calls Capture.
pub fn recopy_image(
    image: &Frame,
    path: &Path,
    clipboard: &impl Clipboard,
) -> Result<(), OrchestrateError> {
    clipboard.write_image_and_path(image, path)?;
    Ok(())
}

/// Capture a region, write the PNG, then copy image and path (never `write_file`).
pub fn on_hotkey(
    capture: &impl Capture,
    files: &impl Files,
    clipboard: &impl Clipboard,
    region: Region,
) -> Result<PathBuf, OrchestrateError> {
    let frame = capture.capture_region(region)?;
    let path = files.write_temp(&frame)?;
    clipboard.write_image_and_path(&frame, &path)?;
    Ok(path)
}
