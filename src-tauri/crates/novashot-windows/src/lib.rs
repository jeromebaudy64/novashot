//! Windows implementations of the four NovaShot OS traits.

mod bench;
mod capture;
mod clipboard;
mod enumerate;
mod files;
#[cfg(any(feature = "wgc", test))]
mod live;
mod theme;
#[cfg(feature = "wgc")]
mod wgc;
mod windowing;
mod yellow;

/// Serializes the tests that arm the real desktop's WGC sessions: two concurrent armings would
/// each open the sessions, the second replacing the first.
#[cfg(all(test, feature = "wgc"))]
pub(crate) static REAL_DESKTOP: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub use bench::run_capture_bench;
pub use capture::{MonitorInfo, MonitorPlacement, MonitorWorkArea, WindowInfo, WindowsCapture};
pub use enumerate::list_windows;
pub use theme::{
    read_user_dword, small_icon_px, system_uses_light_theme, ui_locale_name, watch_system_theme,
    watch_user_dword,
};
pub use clipboard::WindowsClipboard;
pub use files::{
    encode_jpeg, encode_png, frame_from_png, frame_from_png_within, is_inside_root,
    measure_occupation, purge_all, purge_older_than, resize_frame, WindowsFiles,
};
#[cfg(feature = "wgc")]
pub use wgc::session_serial;
pub use windowing::{
    apply_noactivate, bring_to_foreground, disable_transitions, exclude_from_capture,
    exclusion_supported, foreground_window, raise_topmost, restore_foreground, CaptureExclusion,
    WindowsWindowing,
    EXCLUDE_FROM_CAPTURE_MIN_BUILD,
};
pub use yellow::{scan_wgc_yellow_border, YellowBorderScan};
