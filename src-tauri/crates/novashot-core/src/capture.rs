//! Screen capture trait. Coordinates are physical pixels, origin per monitor.

use crate::frame::Frame;
use crate::geom::{CaptureError, MonitorId, Region, WindowId};

/// Capture a full monitor, a window, or a region in physical pixels.
pub trait Capture {
    fn capture_screen(&self, monitor: MonitorId) -> Result<Frame, CaptureError>;
    fn capture_window(&self, window: WindowId) -> Result<Frame, CaptureError>;
    fn capture_region(&self, region: Region) -> Result<Frame, CaptureError>;
}
