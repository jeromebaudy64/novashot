//! Géométrie de pose du widget : les quatre coins d'une zone de travail (lot 2.4).
//!
//! Pure et sans OS : la plateforme rend la zone de travail (`rcWork` sous Windows, c'est-à-dire
//! l'écran **moins** la barre des tâches) et l'échelle du moniteur ; tout le reste se calcule
//! ici. C'est la surface bi-plateforme : macOS posera son Dock de la même façon.

/// Which corner of the work area the widget hugs.
///
/// The settings selector (lot 4.2) passes the chosen variant to `widget::open`, which forwards
/// it to [`widget_origin`]. [`PRODUCT_CORNER`] remains the factory default (`BottomLeft`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Corner {
    /// The next corner in declaration order. The `match` is exhaustive, so a variant cannot be
    /// added without an arm here — chain it, and [`Corner::all`] picks it up on its own.
    const fn next(self) -> Option<Self> {
        match self {
            Self::TopLeft => Some(Self::TopRight),
            Self::TopRight => Some(Self::BottomLeft),
            Self::BottomLeft => Some(Self::BottomRight),
            Self::BottomRight => None,
        }
    }

    /// Every corner, walked through [`Self::next`]. A sweep written against this list stays
    /// complete when a variant is added — provided the new arm chains it in, which a variant
    /// left off-chain would silently skip.
    pub fn all() -> Vec<Self> {
        let mut corners = vec![Self::TopLeft];
        while let Some(next) = corners.last().expect("never empty").next() {
            corners.push(next);
        }
        corners
    }
}

/// Factory default corner (`Prefs::default`, Réinitialiser). The live pose reads prefs.
pub const PRODUCT_CORNER: Corner = Corner::BottomLeft;

/// Widget margin in **logical** pixels (`--ns-s-4`). Physical margin is this times the scale
/// of the monitor the widget lands on.
pub const WIDGET_MARGIN_LOGICAL_PX: u32 = 16;

/// Usable area of a monitor, in virtual-desktop physical pixels: the screen minus whatever the
/// shell reserves (`rcWork` on Windows). `x` and `y` are signed — a monitor may sit left of or
/// above the primary one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkArea {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Size of the widget **frame**, in physical pixels. The corner dots overhang it
/// (`--ns-corner-off`); that overhang is chrome and is removed by the caller, not here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WidgetSize {
    pub width: u32,
    pub height: u32,
}

/// Top-left corner of the widget frame, in virtual-desktop physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Origin {
    pub x: i32,
    pub y: i32,
}

/// Physical margin on a monitor of scale `scale`: 16 logical px, rounded to the nearest pixel.
pub fn widget_margin(scale: f32) -> i32 {
    (f64::from(WIDGET_MARGIN_LOGICAL_PX) * f64::from(scale)).round() as i32
}

/// Widget frame in **logical** pixels (maquette Widget : 256 × 160).
pub const WIDGET_FRAME_LOGICAL: (u32, u32) = (256, 160);

/// The corner dots overhang the frame by this many logical pixels on each side
/// (`--ns-corner-off`).
pub const WIDGET_OVERHANG_LOGICAL: u32 = 7;

/// The widget **window**, in virtual-desktop physical pixels: the frame plus the overhang of
/// the corner dots on each side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WidgetWindow {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// `logical` pixels on a monitor of scale `scale`, rounded to the nearest pixel.
fn physical(logical: u32, scale: f32) -> i64 {
    (f64::from(logical) * f64::from(scale)).round() as i64
}

/// The widget window at `corner` of `work`, for a monitor of scale `scale`: the frame
/// ([`WIDGET_FRAME_LOGICAL`]) placed by [`widget_origin`] with [`widget_margin`], then grown by
/// [`WIDGET_OVERHANG_LOGICAL`] on each side. Every length is logical × `scale`, so the same
/// widget has the same apparent size on every screen.
pub fn widget_window(work: WorkArea, corner: Corner, scale: f32) -> WidgetWindow {
    let (frame_w, frame_h) = WIDGET_FRAME_LOGICAL;
    let side = |logical: u32| u32::try_from(physical(logical, scale)).unwrap_or(u32::MAX);
    let frame = WidgetSize {
        width: side(frame_w),
        height: side(frame_h),
    };
    let placed = widget_origin(work, corner, frame, widget_margin(scale));
    let overhang = i32::try_from(physical(WIDGET_OVERHANG_LOGICAL, scale)).unwrap_or(0);
    WidgetWindow {
        x: placed.x - overhang,
        y: placed.y - overhang,
        width: side(frame_w + 2 * WIDGET_OVERHANG_LOGICAL),
        height: side(frame_h + 2 * WIDGET_OVERHANG_LOGICAL),
    }
}

/// The scale the widget is laid out at: `target`, the scale of the monitor it opens on, when
/// it is finite and positive; else `window`, the scale of the window where it still sits (a
/// reused window may sit on another screen); else 1. Never zero, never NaN.
pub fn widget_scale(target: Option<f32>, window: Option<f64>) -> f32 {
    let sane = |scale: f32| scale.is_finite() && scale > 0.0;
    target
        .filter(|scale| sane(*scale))
        .or_else(|| window.map(|scale| scale as f32).filter(|scale| sane(*scale)))
        .unwrap_or(1.0)
}

/// Where the widget frame sits in `work`, hugging `corner` at `margin` physical pixels.
///
/// Spec § 2.4, verbatim: `TopLeft` → (left + margin, top + margin) · `TopRight` →
/// (right − margin − width, top + margin) · `BottomLeft` → (left + margin,
/// bottom − margin − height) · `BottomRight` → (right − margin − width, bottom − margin −
/// height). `right` and `bottom` are those of the **work area**, so the widget never lands
/// under the taskbar.
pub fn widget_origin(work: WorkArea, corner: Corner, size: WidgetSize, margin: i32) -> Origin {
    let left = work.x + margin;
    let top = work.y + margin;
    let right = work.x + work.width as i32 - margin - size.width as i32;
    let bottom = work.y + work.height as i32 - margin - size.height as i32;
    match corner {
        Corner::TopLeft => Origin { x: left, y: top },
        Corner::TopRight => Origin { x: right, y: top },
        Corner::BottomLeft => Origin { x: left, y: bottom },
        Corner::BottomRight => Origin {
            x: right,
            y: bottom,
        },
    }
}
