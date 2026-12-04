//! Clipboard trait: image+path together, or a file drop separately.

use std::path::Path;

use crate::frame::Frame;
use crate::geom::ClipboardError;

/// Write to the system clipboard.
pub trait Clipboard {
    fn write_image_and_path(&self, image: &Frame, path: &Path) -> Result<(), ClipboardError>;
    fn write_file(&self, path: &Path) -> Result<(), ClipboardError>;
}
