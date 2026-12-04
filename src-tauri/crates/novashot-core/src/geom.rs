//! Physical geometry, identifiers, and string newtype errors.

/// Physical pixel along one axis. Origin is per-monitor, never logical points.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PhysicalPx(pub u32);

/// Identifier of a display, assigned by the platform implementation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MonitorId(pub u32);

/// Identifier of an OS window, assigned by the platform implementation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WindowId(pub u64);

/// Identifier of an overlay or widget surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SurfaceId(pub u64);

/// Z-order class of a surface created through [`crate::Windowing`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SurfaceLevel {
    Overlay,
    Widget,
    Normal,
}

/// Rectangle in physical pixels, origin at the top-left of `monitor`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Region {
    pub monitor: MonitorId,
    pub x: PhysicalPx,
    pub y: PhysicalPx,
    pub width: PhysicalPx,
    pub height: PhysicalPx,
}

/// Failure from [`crate::Capture`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureError(pub String);

impl std::fmt::Display for CaptureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CaptureError {}

/// Failure from [`crate::Clipboard`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardError(pub String);

impl std::fmt::Display for ClipboardError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ClipboardError {}

/// Failure from [`crate::Windowing`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowingError(pub String);

impl std::fmt::Display for WindowingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for WindowingError {}

/// Failure from [`crate::Files`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilesError(pub String);

impl std::fmt::Display for FilesError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for FilesError {}
