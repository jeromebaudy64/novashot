//! Windowing trait (spec slot `windows` — renamed to avoid the `windows` crate).

use crate::geom::{SurfaceId, SurfaceLevel, WindowingError};

/// Overlay, widget, and z-order. Product surfaces are out of scope for lot 0.2.
pub trait Windowing {
    fn create_overlay(&self) -> Result<SurfaceId, WindowingError>;
    fn create_widget(&self) -> Result<SurfaceId, WindowingError>;
    fn set_level(&self, surface: SurfaceId, level: SurfaceLevel) -> Result<(), WindowingError>;
}
