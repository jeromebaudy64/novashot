//! Windows capture. Product path `capture_screen` uses a persistent WGC session
//! (`wgc` feature). `Monitor::all` lives in `placements()`, not the hot path.

use std::sync::Mutex;

use novashot_core::{Capture, CaptureError, Frame, MonitorId, PhysicalPx, Region, WindowId};
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
use xcap::{Monitor, Window};

/// xcap `Monitor` holds an `HMONITOR` pointer. The handle is process-wide; we only
/// mutate the list under this mutex.
struct MonitorList(Vec<Monitor>);
unsafe impl Send for MonitorList {}
unsafe impl Sync for MonitorList {}

static MONITORS: Mutex<MonitorList> = Mutex::new(MonitorList(Vec::new()));

fn remember_monitors(monitors: Vec<Monitor>) {
    MONITORS.lock().unwrap_or_else(|err| err.into_inner()).0 = monitors;
}

/// Display metadata for the lot 0.3 bench (physical pixels + scale).
#[derive(Debug, Clone, PartialEq)]
pub struct MonitorInfo {
    pub id: MonitorId,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    pub primary: bool,
}

/// Visible window hit for title-substring lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    pub id: WindowId,
    pub title: String,
}

/// Physical placement of a monitor (origin at the virtual-screen top-left).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MonitorPlacement {
    pub id: MonitorId,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    /// True for the platform's main display. The HUD ranks it 1 (`ÉCRAN PRINCIPAL`).
    /// No screen **label** ever rides along: the rank is the only designation that crosses.
    pub primary: bool,
}

/// Usable area of a monitor in virtual-desktop physical pixels: `rcWork`, the screen **minus**
/// the taskbar and any other reserved band. The widget is placed inside this rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitorWorkArea {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Windows Graphics Capture backend (`xcap` feature `wgc`).
#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsCapture;

impl WindowsCapture {
    pub fn new() -> Self {
        Self
    }

    /// Visible, non-minimized window whose title contains `needle` (case-insensitive).
    pub fn find_window_by_title_substr(needle: &str) -> Result<WindowInfo, CaptureError> {
        let needle = needle.to_lowercase();
        for window in Window::all().map_err(capture_err)? {
            if window.is_minimized().unwrap_or(true) {
                continue;
            }
            let title = window.title().map_err(capture_err)?;
            if title.to_lowercase().contains(&needle) {
                let raw = window.id().map_err(capture_err)?;
                return Ok(WindowInfo {
                    id: WindowId(u64::from(raw)),
                    title,
                });
            }
        }
        Err(CaptureError(format!(
            "no visible window matching {needle:?}"
        )))
    }

    /// Chrome, else Edge, else NovaShot — same search order as the 0.3 bench CLI.
    pub fn find_default_bench_window() -> Result<WindowInfo, CaptureError> {
        let mut errors = Vec::new();
        for needle in ["chrome", "edge", "novashot"] {
            match Self::find_window_by_title_substr(needle) {
                Ok(hit) => return Ok(hit),
                Err(err) => errors.push(err.0),
            }
        }
        Err(CaptureError(format!(
            "no Chrome/Edge/NovaShot window: {}",
            errors.join("; ")
        )))
    }

    /// Arm one WGC triplet per listed monitor. No-op when id/size/count match.
    pub fn arm(placements: &[MonitorPlacement]) -> Result<(), CaptureError> {
        #[cfg(feature = "wgc")]
        {
            crate::wgc::arm_placements(placements)
        }
        #[cfg(not(feature = "wgc"))]
        {
            let _ = placements;
            Ok(())
        }
    }

    /// Enumerate attached monitors and arm sessions (setup + topology change).
    pub fn arm_attached() -> Result<(), CaptureError> {
        let listed = Self::placements()?;
        Self::arm(&listed)
    }

    /// Close every armed session (Quitter): arming on zero screens closes the surplus.
    pub fn disarm() -> Result<(), CaptureError> {
        Self::arm(&[])
    }

    pub fn list_monitors() -> Result<Vec<MonitorInfo>, CaptureError> {
        let monitors = Monitor::all().map_err(capture_err)?;
        remember_monitors(monitors.clone());
        monitors
            .into_iter()
            .map(|monitor| {
                Ok(MonitorInfo {
                    id: MonitorId(monitor.id().map_err(capture_err)?),
                    name: monitor
                        .friendly_name()
                        .or_else(|_| monitor.name())
                        .map_err(capture_err)?,
                    width: monitor.width().map_err(capture_err)?,
                    height: monitor.height().map_err(capture_err)?,
                    scale: monitor.scale_factor().map_err(capture_err)?,
                    primary: monitor.is_primary().unwrap_or(false),
                })
            })
            .collect()
    }

    /// Monitor under the cursor (`GetCursorPos` + `MonitorFromPoint`). One display: that id.
    pub fn monitor_at_cursor() -> Result<MonitorPlacement, CaptureError> {
        let placements = Self::placements()?;
        match match_cursor(&placements) {
            Ok(hit) => Ok(hit),
            Err(_) if placements.len() == 1 => Ok(placements.into_iter().next().expect("len == 1")),
            Err(err) => Err(err),
        }
    }

    /// Work area of the monitor carrying the virtual-desktop point `(x, y)` — pass a monitor's
    /// own top-left corner to get its own.
    ///
    /// `rcWork`, **not** `rcMonitor`: the band the shell reserves (the taskbar) is excluded, so
    /// a widget placed at the bottom of this rectangle sits above the taskbar rather than
    /// behind it. `MONITOR_DEFAULTTONEAREST` keeps a point that has drifted off every screen
    /// resolving to the closest one instead of failing.
    pub fn work_area_at(x: i32, y: i32) -> Result<MonitorWorkArea, CaptureError> {
        let handle = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) };
        if handle.is_invalid() {
            return Err(CaptureError(format!("no monitor at ({x}, {y})")));
        }
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !unsafe { GetMonitorInfoW(handle, &mut info) }.as_bool() {
            return Err(CaptureError(format!("no monitor info at ({x}, {y})")));
        }
        let work = info.rcWork;
        let width = work.right - work.left;
        let height = work.bottom - work.top;
        if width < 1 || height < 1 {
            return Err(CaptureError(format!("empty work area at ({x}, {y})")));
        }
        Ok(MonitorWorkArea {
            x: work.left,
            y: work.top,
            width: width as u32,
            height: height as u32,
        })
    }

    /// Scale of the monitor carrying the virtual-desktop point `(x, y)` (`GetDpiForMonitor`,
    /// effective DPI ÷ 96) — pass a monitor's own top-left corner to get its own, the point
    /// [`Self::work_area_at`] reads too. 1 when no monitor answers.
    pub fn scale_at(x: i32, y: i32) -> Result<f32, CaptureError> {
        dpi_scale_at(x, y)
    }

    /// Every monitor, in a stable order, with its physical bounds on the virtual desktop.
    /// The overlay set of lot 2.1 is built from this list, one window per entry.
    pub fn placements() -> Result<Vec<MonitorPlacement>, CaptureError> {
        let monitors = Monitor::all().map_err(capture_err)?;
        remember_monitors(monitors.clone());
        monitors
            .into_iter()
            .map(|monitor| {
                Ok(MonitorPlacement {
                    id: MonitorId(monitor.id().map_err(capture_err)?),
                    x: monitor.x().map_err(capture_err)?,
                    y: monitor.y().map_err(capture_err)?,
                    width: monitor.width().map_err(capture_err)?,
                    height: monitor.height().map_err(capture_err)?,
                    scale: monitor.scale_factor().map_err(capture_err)?,
                    primary: monitor.is_primary().unwrap_or(false),
                })
            })
            .collect()
    }
}

impl Capture for WindowsCapture {
    fn capture_screen(&self, monitor: MonitorId) -> Result<Frame, CaptureError> {
        #[cfg(feature = "wgc")]
        {
            crate::wgc::grab_screen(monitor)
        }
        #[cfg(not(feature = "wgc"))]
        {
            capture_screen_gdi(monitor)
        }
    }

    fn capture_window(&self, window: WindowId) -> Result<Frame, CaptureError> {
        let window = find_window(window)?;
        frame_from_image(window.capture_image().map_err(capture_err)?)
    }

    fn capture_region(&self, region: Region) -> Result<Frame, CaptureError> {
        let monitor = find_monitor(region.monitor)?;
        let scale = dpi_scale_at(
            monitor.x().map_err(capture_err)?,
            monitor.y().map_err(capture_err)?,
        )?;
        // Trait coords are already physical; xcap Windows is physical too.
        let x = physical_to_xcap(region.x, scale);
        let y = physical_to_xcap(region.y, scale);
        let width = physical_to_xcap(region.width, scale);
        let height = physical_to_xcap(region.height, scale);
        frame_from_image(
            monitor
                .capture_region(x, y, width, height)
                .map_err(capture_err)?,
        )
    }
}

fn capture_err(err: impl std::fmt::Display) -> CaptureError {
    CaptureError(err.to_string())
}

fn match_cursor(placements: &[MonitorPlacement]) -> Result<MonitorPlacement, CaptureError> {
    let mut pt = POINT::default();
    unsafe { GetCursorPos(&mut pt) }.map_err(capture_err)?;
    let handle = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    if !handle.is_invalid() {
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(handle, &mut info) }.as_bool() {
            let left = info.rcMonitor.left;
            let top = info.rcMonitor.top;
            if let Some(hit) = placements.iter().find(|m| m.x == left && m.y == top) {
                return Ok(*hit);
            }
        }
    }
    contain_point(placements, pt.x, pt.y)
}

fn contain_point(
    placements: &[MonitorPlacement],
    x: i32,
    y: i32,
) -> Result<MonitorPlacement, CaptureError> {
    placements
        .iter()
        .copied()
        .find(|m| {
            x >= m.x && y >= m.y && x < m.x + m.width as i32 && y < m.y + m.height as i32
        })
        .ok_or_else(|| CaptureError("no monitor at cursor".into()))
}

#[cfg(not(feature = "wgc"))]
fn capture_screen_gdi(id: MonitorId) -> Result<Frame, CaptureError> {
    let monitor = find_monitor(id)?;
    frame_from_image(monitor.capture_image().map_err(capture_err)?)
}

fn find_monitor(id: MonitorId) -> Result<Monitor, CaptureError> {
    if let Some(found) = cached_monitor(id) {
        return Ok(found);
    }
    ensure_monitor_cache()?;
    cached_monitor(id).ok_or_else(|| CaptureError(format!("monitor {} not found", id.0)))
}

fn cached_monitor(id: MonitorId) -> Option<Monitor> {
    MONITORS
        .lock()
        .unwrap_or_else(|err| err.into_inner())
        .0
        .iter()
        .find(|monitor| monitor.id().ok() == Some(id.0))
        .cloned()
}

fn ensure_monitor_cache() -> Result<(), CaptureError> {
    if !MONITORS
        .lock()
        .unwrap_or_else(|err| err.into_inner())
        .0
        .is_empty()
    {
        return Ok(());
    }
    remember_monitors(Monitor::all().map_err(capture_err)?);
    Ok(())
}

fn find_window(id: WindowId) -> Result<Window, CaptureError> {
    let raw = u32::try_from(id.0).map_err(|_| CaptureError(format!("window {} out of range", id.0)))?;
    Window::all()
        .map_err(capture_err)?
        .into_iter()
        .find(|window| window.id().ok() == Some(raw))
        .ok_or_else(|| CaptureError(format!("window {} not found", id.0)))
}

fn frame_from_image(image: image::RgbaImage) -> Result<Frame, CaptureError> {
    let (width, height) = image.dimensions();
    Ok(Frame {
        width,
        height,
        rgba: image.into_raw(),
    })
}

/// Map a physical-pixel value for xcap. Scale is fetched here so conversion
/// never lives in `novashot-core`. Windows xcap already uses physical pixels,
/// so the multiplier is 1.0 (scale is retained for the DPI query side-effect).
fn physical_to_xcap(px: PhysicalPx, _scale: f32) -> u32 {
    px.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_to_xcap_is_identity_at_150_percent() {
        assert_eq!(physical_to_xcap(PhysicalPx(200), 1.5), 200);
        assert_eq!(physical_to_xcap(PhysicalPx(100), 1.5), 100);
        assert_eq!(physical_to_xcap(PhysicalPx(200), 1.0), 200);
    }

    /// Lot 2.2 — le rang du HUD se calcule à partir du primaire, et `MonitorPlacement` est la
    /// SEULE structure qui traverse la frontière vers `session.rs`.
    ///
    /// La garde est une **liste blanche** de champs, pas une liste noire de mots : elle énumère
    /// les sept champs autorisés et refuse le huitième, quel que soit son nom. Une liste noire
    /// (« pas de `name`, pas de `model` ») raterait `display_id` ou `friendly`. La zone est la
    /// déclaration de la struct, **commentaires retirés** : sans cela, la prose de la docstring
    /// satisfait la recherche — c'est ce qui est arrivé à la première rédaction de cette garde.
    #[test]
    fn monitor_placement_declares_seven_fields_and_no_label() {
        let src = include_str!("capture.rs");
        let header = "pub struct MonitorPlacement {";
        let start = src.find(header).expect("MonitorPlacement must be declared") + header.len();
        let end = src[start..]
            .find("\n}")
            .expect("MonitorPlacement declaration must close")
            + start;
        let fields: Vec<&str> = src[start..end]
            .lines()
            .map(str::trim)
            .filter(|line| !line.starts_with("//"))
            .filter_map(|line| line.strip_prefix("pub "))
            .filter_map(|line| line.split(':').next())
            .collect();

        assert_eq!(
            fields,
            ["id", "x", "y", "width", "height", "scale", "primary"],
            "MonitorPlacement carries geometry, scale and the primary flag — and nothing else. \
             An eighth field is how a screen label would reach session.rs, whatever it is called"
        );

        // Et `placements()` ne lit aucun libellé : `MonitorInfo::name` reste au banc 0.3.
        let body = src
            .split("pub fn placements()")
            .nth(1)
            .expect("placements must exist");
        let body = &body[..body.find("\n    }").expect("placements must close")];
        assert!(
            !body.contains(".name()"),
            "placements() must not read the monitor name"
        );
    }

    /// Lot 2.4 — la zone de travail vient de **`rcWork`**, la partie du moniteur qui reste
    /// au-dessus de la barre des tâches. `rcMonitor` poserait le widget **sous** elle.
    ///
    /// Garde de **motif**, et l'espace y est petit et énumérable : `MONITORINFO` n'expose que
    /// ces deux rectangles, et la garde nomme les deux — celui qu'il faut lire, celui qu'il ne
    /// faut pas. C'est le niveau ② de l'escalier : elle attrape la substitution d'un champ par
    /// l'autre, elle ne mesure pas ce que Windows rend. La mesure est au test voisin.
    #[test]
    fn the_work_area_is_read_from_rc_work_and_never_from_rc_monitor() {
        let src = include_str!("capture.rs");
        let body = src
            .split("pub fn work_area_at")
            .nth(1)
            .expect("work_area_at must exist");
        let body = &body[..body.find("\n}").expect("work_area_at must close")];
        assert!(
            body.contains("rcWork"),
            "the work area is rcWork:\n{body}"
        );
        assert!(
            !body.contains("rcMonitor"),
            "rcMonitor is the whole screen, taskbar included — reading it puts the widget \
             under the taskbar:\n{body}"
        );
    }

    /// Banc réel : chaque moniteur attaché rend une zone de travail non vide, entièrement
    /// contenue dans ses bounds physiques.
    ///
    /// **Ce que ce test ne prouve pas** : que la zone soit *strictement* plus petite que le
    /// moniteur. Une barre des tâches masquée automatiquement rendrait `rcWork == rcMonitor`,
    /// et ce serait correct. La différence réelle mesurée sur ce poste est reportée au rapport
    /// du lot, pas assertée ici — elle dépend du réglage de l'opérateur.
    #[test]
    fn every_monitor_reports_a_work_area_inside_its_bounds() {
        let placements = WindowsCapture::placements().expect("placements");
        for hit in &placements {
            let work = WindowsCapture::work_area_at(hit.x, hit.y)
                .unwrap_or_else(|err| panic!("work area of {hit:?}: {err}"));
            assert!(
                work.width > 0 && work.height > 0,
                "the widget is placed inside this rectangle: {work:?} for {hit:?}"
            );
            assert!(
                work.x >= hit.x
                    && work.y >= hit.y
                    && work.x + work.width as i32 <= hit.x + hit.width as i32
                    && work.y + work.height as i32 <= hit.y + hit.height as i32,
                "the work area never leaves its monitor: {work:?} for {hit:?}"
            );
        }
    }

    /// Banc réel : l'échelle que le widget lit au point haut-gauche d'un moniteur est celle que
    /// le gel a relevée pour ce moniteur — le widget et la capture parlent du même écran.
    ///
    /// **Ce que ce test ne prouve pas** : des échelles mixtes. Il joue les moniteurs attachés à
    /// ce poste, à leurs réglages du moment ; la géométrie à deux échelles est prouvée en pur
    /// (`novashot-core`, `the_widget_window_follows_the_scale_of_its_own_screen`).
    #[test]
    fn the_scale_read_at_a_monitor_corner_is_the_scale_of_that_monitor() {
        let placements = WindowsCapture::placements().expect("placements");
        for hit in &placements {
            let scale = WindowsCapture::scale_at(hit.x, hit.y)
                .unwrap_or_else(|err| panic!("scale of {hit:?}: {err}"));
            assert!(
                (scale - hit.scale).abs() < 0.01,
                "the widget would be laid out at {scale} on a monitor frozen at {}: {hit:?}",
                hit.scale
            );
        }
    }

    /// Banc réel : la liste des moniteurs alimente 1 overlay par entrée (lot 2.1).
    #[test]
    fn placements_are_one_per_monitor_with_a_positive_scale() {
        let placements = WindowsCapture::placements().expect("placements");
        assert!(!placements.is_empty(), "at least one monitor is attached");
        assert!(
            placements.iter().filter(|hit| hit.primary).count() <= 1,
            "Windows reports at most one primary monitor: two would give two rank-1 screens"
        );

        let mut ids: Vec<u32> = placements.iter().map(|hit| hit.id.0).collect();
        let listed = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(
            ids.len(),
            listed,
            "one placement per monitor id: a duplicate would open two overlays on one screen"
        );

        for hit in &placements {
            assert!(
                hit.width > 0 && hit.height > 0,
                "an overlay is sized from these physical bounds: {hit:?}"
            );
            assert!(hit.scale > 0.0, "scale feeds the overlay HUD: {hit:?}");
        }

        let cursor = WindowsCapture::monitor_at_cursor().expect("monitor at cursor");
        assert!(
            placements.iter().any(|hit| hit.id == cursor.id),
            "the cursor monitor must be one of the listed placements"
        );
    }

    /// Banc réel : après arm, `capture_screen` rend un Frame aux dimensions du moniteur.
    #[cfg(feature = "wgc")]
    #[test]
    fn armed_capture_screen_matches_monitor_size() {
        let _desktop = crate::REAL_DESKTOP
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        let listed = WindowsCapture::placements().expect("placements");
        WindowsCapture::arm(&listed).expect("arm WGC");
        let capture = WindowsCapture::new();
        for hit in &listed {
            let frame = capture
                .capture_screen(hit.id)
                .unwrap_or_else(|err| panic!("grab {}: {err}", hit.id.0));
            assert_eq!(
                (frame.width, frame.height),
                (hit.width, hit.height),
                "persistent WGC must return this monitor's pixels: {hit:?}"
            );
            assert_eq!(
                frame.rgba.len(),
                (hit.width as usize) * (hit.height as usize) * 4
            );
        }
    }
}

fn dpi_scale_at(x: i32, y: i32) -> Result<f32, CaptureError> {
    unsafe {
        let handle = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        if handle.is_invalid() {
            return Ok(1.0);
        }
        let mut dpi_x = 0u32;
        let mut dpi_y = 0u32;
        GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y)
            .map_err(capture_err)?;
        Ok(dpi_x as f32 / 96.0)
    }
}

#[cfg(test)]
#[path = "capture_lot3.rs"]
mod lot3;
