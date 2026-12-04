//! NovaShot core: OS-agnostic capture traits and orchestrator.

pub mod capture;
pub mod clipboard;
pub mod decode;
pub mod files;
pub mod frame;
pub mod geom;
pub mod hittest;
pub mod i18n;
pub mod multi;
pub mod naming;
pub mod orchestrate;
pub mod place;
pub mod stack;
pub mod stitch;
pub mod thumb;
pub mod windowing;

pub use capture::Capture;
pub use clipboard::Clipboard;
pub use decode::{
    check_dimensions, check_encoded_len, DecodeBounds, DecodeRefusal, MAX_DECODE_BYTES,
    MAX_DECODE_PIXELS,
};
pub use files::{
    auto_purge_wanted, generated_file_name, is_generated_name, is_purgeable, occupation_from_sizes,
    older_than, purge_max_age, EntryKind, Files, GeneratedKind, Occupation, PurgeReport,
    PURGE_DELAY_DAYS,
};
pub use frame::{CropError, Frame};
pub use geom::{
    CaptureError, ClipboardError, FilesError, MonitorId, PhysicalPx, Region, SurfaceId,
    SurfaceLevel, WindowId, WindowingError,
};
pub use hittest::{hit_testable, WindowCandidate, WindowOwner, WindowRect};
pub use multi::{
    clip_to_local, freeze_all_then_show, screen_ranks, whole_shot_at, widget_shot_for,
    FrozenShot, LocalRect, Placement, VirtualRect,
};
pub use orchestrate::{
    commit_crop, commit_frame, freeze_screen, on_hotkey, recopy_image, CommitError, CopyFailure,
    OrchestrateError,
};
pub use place::{
    widget_margin, widget_origin, widget_scale, widget_window, Corner, Origin, WidgetSize,
    WidgetWindow, WorkArea, PRODUCT_CORNER, WIDGET_FRAME_LOGICAL, WIDGET_MARGIN_LOGICAL_PX,
    WIDGET_OVERHANG_LOGICAL,
};
pub use stack::{
    clear_stack, push_stack, stack_age_label, stack_is_fresh, stack_size_label, CaptureKind,
    StackEntry, STACK_CAP,
};
pub use stitch::{stitch, stitch_plan, stitch_size, StitchPiece, StitchPlan};
pub use thumb::{
    png_data_url, thumb_size, thumb_size_within, thumbnail, thumbnail_within, THUMB_MAX_SIDE,
};
pub use windowing::Windowing;
