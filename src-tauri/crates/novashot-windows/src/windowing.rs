//! Windows surfaces. Product overlay/widget are out of scope for lot 0.2.

use std::sync::atomic::{AtomicU64, Ordering};

use novashot_core::{SurfaceId, SurfaceLevel, Windowing, WindowingError};
use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED};
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowLongPtrW, GetWindowThreadProcessId, IsWindow, IsWindowVisible,
    SetForegroundWindow,
    SetWindowDisplayAffinity, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, HWND_TOPMOST,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, WDA_EXCLUDEFROMCAPTURE,
    WS_EX_NOACTIVATE,
};

/// Best-effort `WS_EX_NOACTIVATE` so the widget does not steal focus.
pub fn apply_noactivate(hwnd_bits: isize) {
    let hwnd = HWND(hwnd_bits as *mut core::ffi::c_void);
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | WS_EX_NOACTIVATE.0 as isize);
    }
}

/// Disable DWM show/hide animations so Alt+S does not play a window-open frame.
pub fn disable_transitions(hwnd_bits: isize) {
    let hwnd = HWND(hwnd_bits as *mut core::ffi::c_void);
    let disable: i32 = 1;
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_TRANSITIONS_FORCEDISABLED,
            std::ptr::from_ref(&disable).cast(),
            std::mem::size_of::<i32>() as u32,
        );
    }
}

/// Put the top-level window `hwnd_bits` at the head of the topmost band. `false` when the OS
/// refused.
///
/// Une fenêtre montrée sans activation garde son rang : une autre fenêtre « toujours
/// au-dessus » levée depuis resterait devant elle. Seul l'ordre z change — ni activation, ni
/// position, ni taille, ni fenêtres propriétaires. Synchrone : appelée depuis un autre fil que
/// celui de la fenêtre, elle attendrait ce fil ; l'appelant la poste donc sur lui.
pub fn raise_topmost(hwnd_bits: isize) -> bool {
    let hwnd = HWND(hwnd_bits as *mut core::ffi::c_void);
    unsafe {
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOOWNERZORDER,
        )
    }
    .is_ok()
}

/// The raw handle of a window, `None` for the null window.
fn handle_of(bits: isize) -> Option<isize> {
    if bits == 0 {
        None
    } else {
        Some(bits)
    }
}

/// Raw handle of the window in the foreground, `None` when there is none. A read: it waits on
/// no other thread.
pub fn foreground_window() -> Option<isize> {
    handle_of(unsafe { GetForegroundWindow() }.0 as isize)
}

/// Give the foreground back to `hwnd_bits`. `false` when nothing was given back: the null
/// handle, a window destroyed or hidden since, or a refusal of the OS. Never an error — a
/// window closed during the selection is a return that cannot happen, not a failure to show.
///
/// `SetForegroundWindow` poste l'activation au fil de la fenêtre cible et ne l'attend pas.
pub fn restore_foreground(hwnd_bits: isize) -> bool {
    let Some(bits) = handle_of(hwnd_bits) else {
        return false;
    };
    let hwnd = HWND(bits as *mut core::ffi::c_void);
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return false;
    }
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return false;
    }
    unsafe { SetForegroundWindow(hwnd) }.as_bool()
}

/// Bring the top-level window `hwnd_bits` of this process ahead of every other application.
/// `false` for the null handle, a destroyed window, or a refusal of the OS.
///
/// Windows ne cède le premier plan qu'au fil qui a reçu la dernière entrée : le fil courant
/// rattache son entrée à celle du fil de la fenêtre au premier plan le temps de la demande, puis
/// s'en détache — toujours, même sur refus ([`with_input_attached`]).
pub fn bring_to_foreground(hwnd_bits: isize) -> bool {
    let Some(bits) = handle_of(hwnd_bits) else {
        return false;
    };
    let hwnd = HWND(bits as *mut core::ffi::c_void);
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return false;
    }
    let current = unsafe { GetCurrentThreadId() };
    let foreground = unsafe { GetWindowThreadProcessId(GetForegroundWindow(), None) };
    with_input_attached(
        current,
        foreground,
        |from, to, attach| unsafe { AttachThreadInput(from, to, attach) }.as_bool(),
        || unsafe { SetForegroundWindow(hwnd) }.as_bool(),
    )
}

/// Run `raise` with the input of thread `current` attached to that of thread `foreground`,
/// then detach the same pair. The detach follows every attach that succeeded, whatever `raise`
/// answers; nothing is attached to the thread itself nor to thread 0 (no foreground window).
/// Returns `raise`'s answer.
fn with_input_attached(
    current: u32,
    foreground: u32,
    mut attach: impl FnMut(u32, u32, bool) -> bool,
    raise: impl FnOnce() -> bool,
) -> bool {
    let attached = foreground != 0 && foreground != current && attach(current, foreground, true);
    let raised = raise();
    if attached {
        // Détaché symétriquement : même paire, même sur refus de la demande.
        let _ = attach(current, foreground, false);
    }
    raised
}

/// First Windows build that honours `WDA_EXCLUDEFROMCAPTURE` (Windows 10 2004).
pub const EXCLUDE_FROM_CAPTURE_MIN_BUILD: u32 = 19041;

/// What [`exclude_from_capture`] did to a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureExclusion {
    /// The window is visible on screen and absent from every capture.
    Applied,
    /// This Windows build does not honour the exclusion: nothing was asked of it.
    Unsupported,
    /// The OS refused the call: the window stays capturable.
    Refused,
}

/// Whether Windows build `build` honours `WDA_EXCLUDEFROMCAPTURE`.
pub fn exclusion_supported(build: u32) -> bool {
    build >= EXCLUDE_FROM_CAPTURE_MIN_BUILD
}

/// The build number of the running Windows, read from the kernel (`RtlGetVersion` does not lie
/// to unmanifested processes, unlike `GetVersionExW`). `0` if it cannot be read.
fn os_build() -> u32 {
    let mut info = OSVERSIONINFOW {
        dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    let status = unsafe { RtlGetVersion(&mut info) };
    if status.is_ok() {
        info.dwBuildNumber
    } else {
        0
    }
}

/// Keep the top-level window `hwnd_bits` of this process out of every capture. Never fails the
/// caller: before Windows 10 2004 nothing is asked of the OS (`WDA_EXCLUDEFROMCAPTURE` would be
/// read as `WDA_MONITOR`, which blacks the window out of every capture), and a refusal leaves
/// the window capturable.
pub fn exclude_from_capture(hwnd_bits: isize) -> CaptureExclusion {
    exclude_from_capture_on(os_build(), hwnd_bits)
}

/// [`exclude_from_capture`] on Windows build `build`.
fn exclude_from_capture_on(build: u32, hwnd_bits: isize) -> CaptureExclusion {
    if !exclusion_supported(build) {
        return CaptureExclusion::Unsupported;
    }
    let hwnd = HWND(hwnd_bits as *mut core::ffi::c_void);
    match unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) } {
        Ok(()) => CaptureExclusion::Applied,
        Err(_) => CaptureExclusion::Refused,
    }
}

// TO WIRE: product overlay and widget windows, phase 1
/// Stub surface ids so the trait compiles without a product overlay.
#[derive(Debug, Default)]
pub struct WindowsWindowing {
    next: AtomicU64,
}

impl WindowsWindowing {
    pub fn new() -> Self {
        Self {
            next: AtomicU64::new(1),
        }
    }

    fn next_id(&self) -> SurfaceId {
        SurfaceId(self.next.fetch_add(1, Ordering::Relaxed))
    }
}

impl Windowing for WindowsWindowing {
    fn create_overlay(&self) -> Result<SurfaceId, WindowingError> {
        Ok(self.next_id())
    }

    fn create_widget(&self) -> Result<SurfaceId, WindowingError> {
        Ok(self.next_id())
    }

    fn set_level(&self, _surface: SurfaceId, _level: SurfaceLevel) -> Result<(), WindowingError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::w;
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetWindow, GetWindowDisplayAffinity, GetWindowRect,
        GW_HWNDPREV, WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WINDOW_EX_STYLE, WS_EX_TOPMOST,
        WS_OVERLAPPEDWINDOW,
    };

    /// A hidden top-level window of this process — never shown, so no pixel of the operator's
    /// screen changes and nothing is captured.
    struct HiddenWindow(HWND);

    impl HiddenWindow {
        fn new() -> HiddenWindow {
            HiddenWindow::with_ex_style(WINDOW_EX_STYLE(0))
        }

        fn with_ex_style(ex_style: WINDOW_EX_STYLE) -> HiddenWindow {
            let hwnd = unsafe {
                CreateWindowExW(
                    ex_style,
                    w!("STATIC"),
                    w!("NovaShotExclusionProbe"),
                    WS_OVERLAPPEDWINDOW,
                    0,
                    0,
                    64,
                    64,
                    None,
                    None,
                    None,
                    None,
                )
            }
            .expect("hidden top-level window");
            HiddenWindow(hwnd)
        }
    }

    impl Drop for HiddenWindow {
        fn drop(&mut self) {
            let _ = unsafe { DestroyWindow(self.0) };
        }
    }

    /// Point 11 — l'appel natif, sur une vraie fenêtre : l'OS relit l'affinité posée.
    #[test]
    fn exclude_from_capture_sets_the_affinity_the_os_reads_back() {
        let window = HiddenWindow::new();
        let outcome = exclude_from_capture(window.0 .0 as isize);
        assert_eq!(
            outcome,
            CaptureExclusion::Applied,
            "this poste runs Windows 11: the exclusion is applied"
        );
        let mut affinity = 0u32;
        unsafe { GetWindowDisplayAffinity(window.0, &mut affinity) }.expect("read affinity");
        assert_eq!(
            affinity, WDA_EXCLUDEFROMCAPTURE.0,
            "the window is visible on screen and absent from every capture"
        );
    }

    /// Point 12 — avant Windows 10 2004, l'OS ramènerait `WDA_EXCLUDEFROMCAPTURE` à
    /// `WDA_MONITOR`, qui noircit la fenêtre dans toute capture : l'exclusion n'y est pas
    /// tentée. Bornes écrites à la main.
    #[test]
    fn exclusion_is_only_attempted_from_windows_10_2004() {
        for (build, supported) in [
            (17763, false),
            (19040, false),
            (19041, true),
            (22631, true),
            (26300, true),
        ] {
            assert_eq!(
                exclusion_supported(build),
                supported,
                "build {build}: WDA_EXCLUDEFROMCAPTURE exists from 19041 (Windows 10 2004)"
            );
        }
        assert_eq!(EXCLUDE_FROM_CAPTURE_MIN_BUILD, 19041);
    }

    /// Point 12 — sur un build antérieur à 19041, rien n'est demandé à l'OS : une vraie
    /// fenêtre garde son affinité d'origine.
    #[test]
    fn an_old_windows_build_asks_nothing_of_the_os() {
        let window = HiddenWindow::new();
        let outcome = exclude_from_capture_on(19040, window.0 .0 as isize);
        assert_eq!(outcome, CaptureExclusion::Unsupported);
        let mut affinity = u32::MAX;
        unsafe { GetWindowDisplayAffinity(window.0, &mut affinity) }.expect("read affinity");
        assert_eq!(
            affinity, WDA_NONE.0,
            "build 19040 would read WDA_EXCLUDEFROMCAPTURE as WDA_MONITOR: nothing is asked"
        );
    }

    /// Point 12 — un refus de l'OS (ici une fenêtre déjà détruite) est rendu, jamais levé :
    /// l'appelant continue et la capture aussi.
    #[test]
    fn a_refused_exclusion_is_reported_not_raised() {
        let window = HiddenWindow::new();
        let destroyed = window.0 .0 as isize;
        drop(window);
        assert_eq!(
            exclude_from_capture_on(EXCLUDE_FROM_CAPTURE_MIN_BUILD, destroyed),
            CaptureExclusion::Refused
        );
    }

    /// Point 12 — la fonction de production décide sur le build **en cours**, lu au noyau :
    /// sur ce poste (Windows 11), il est au moins 19041 ; et `exclude_from_capture` le passe
    /// tel quel à la décision.
    #[test]
    fn exclude_from_capture_decides_on_the_running_build() {
        assert!(
            os_build() >= EXCLUDE_FROM_CAPTURE_MIN_BUILD,
            "this poste runs Windows 11: RtlGetVersion reads a build >= 19041, got {}",
            os_build()
        );
        let source = include_str!("windowing.rs");
        let start = source
            .find(concat!("pub fn exclude_from_capture", "(hwnd_bits"))
            .expect("exclude_from_capture is defined");
        let end = start + source[start..].find("\n}").expect("end of exclude_from_capture");
        let body = &source[start..end];
        assert!(
            body.contains(concat!("exclude_from_capture_on", "(os_build(),")),
            "exclude_from_capture must decide on the running build, got:\n{body}"
        );
    }

    /// Body of `pub fn {name}` in the production part of this file.
    fn prod_body(name: &str) -> &'static str {
        let source = include_str!("windowing.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("production part");
        let start = source
            .find(&format!("pub fn {name}("))
            .unwrap_or_else(|| panic!("pub fn {name} is defined"));
        let end = start + source[start..].find("\n}").expect("end of the function");
        &source[start..end]
    }

    /// True when `upper` sits above `lower` in the z-order: walk from `lower` towards the top.
    fn sits_above(upper: HWND, lower: HWND) -> bool {
        let mut cursor = lower;
        for _ in 0..100_000 {
            match unsafe { GetWindow(cursor, GW_HWNDPREV) } {
                Ok(previous) if !previous.is_invalid() => {
                    if previous == upper {
                        return true;
                    }
                    cursor = previous;
                }
                _ => return false,
            }
        }
        false
    }

    fn is_topmost(hwnd: HWND) -> bool {
        let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
        ex_style & WS_EX_TOPMOST.0 as isize != 0
    }

    fn rect_of(hwnd: HWND) -> (i32, i32, i32, i32) {
        let mut rect = RECT::default();
        unsafe { GetWindowRect(hwnd, &mut rect) }.expect("window rect");
        (rect.left, rect.top, rect.right, rect.bottom)
    }

    /// Point 6 — un overlay réutilisé passe derrière une fenêtre « toujours au-dessus » levée
    /// après lui ; reposé, il repasse devant. Deux fenêtres cachées de ce processus : l'ordre z
    /// est relu à l'OS, aucun pixel de l'écran ne change.
    #[test]
    fn raise_topmost_puts_the_window_ahead_of_a_later_topmost_window() {
        let first = HiddenWindow::with_ex_style(WS_EX_TOPMOST);
        let later = HiddenWindow::with_ex_style(WS_EX_TOPMOST);
        assert!(
            sits_above(later.0, first.0),
            "precondition: a topmost window created later sits ahead of the first one"
        );
        assert!(raise_topmost(first.0 .0 as isize), "the OS accepts the raise");
        assert!(
            sits_above(first.0, later.0),
            "raised, the first window is back at the head of the topmost band"
        );
        assert!(is_topmost(first.0));
    }

    /// Point 6 — reposé, une fenêtre ordinaire devient « toujours au-dessus » ; ni déplacée ni
    /// redimensionnée (les coordonnées passées sont 0, 0, 0, 0).
    #[test]
    fn raise_topmost_marks_a_plain_window_topmost() {
        let window = HiddenWindow::new();
        let before = rect_of(window.0);
        assert!(!is_topmost(window.0), "precondition: a plain window is not topmost");
        assert!(raise_topmost(window.0 .0 as isize));
        assert!(is_topmost(window.0), "the raise marks the window WS_EX_TOPMOST");
        assert_eq!(rect_of(window.0), before, "the raise neither moves nor sizes the window");
    }

    /// Point 6 — un handle détruit est refusé, jamais levé.
    #[test]
    fn raise_topmost_refuses_a_destroyed_window() {
        let window = HiddenWindow::new();
        let destroyed = window.0 .0 as isize;
        drop(window);
        assert!(!raise_topmost(destroyed));
    }

    /// Point 6 — l'activation n'est pas observable sur une fenêtre cachée : les drapeaux sont
    /// épinglés à la source. `NOACTIVATE` laisse le premier plan où il est, `NOOWNERZORDER`
    /// laisse les fenêtres propriétaires.
    #[test]
    fn raise_topmost_never_activates_moves_or_sizes() {
        let body = prod_body("raise_topmost");
        for flag in ["SWP_NOACTIVATE", "SWP_NOMOVE", "SWP_NOSIZE", "SWP_NOOWNERZORDER"] {
            assert!(body.contains(flag), "raise_topmost passes {flag}, got:\n{body}");
        }
        assert!(body.contains("HWND_TOPMOST"), "raise_topmost targets the topmost band");
    }

    /// Point 5 — le handle nul n'est pas une fenêtre ; tout autre handle passe tel quel.
    #[test]
    fn handle_of_drops_only_the_null_window() {
        assert_eq!(handle_of(0), None);
        for bits in [1isize, 0x1234, -1, isize::MAX] {
            assert_eq!(handle_of(bits), Some(bits), "handle {bits:#x} is a window handle");
        }
    }

    /// Point 1 — le relevé lit l'OS et passe par `handle_of`.
    #[test]
    fn foreground_window_reads_the_os() {
        let body = prod_body("foreground_window");
        assert!(
            body.contains("handle_of(") && body.contains("GetForegroundWindow()"),
            "foreground_window reads GetForegroundWindow through handle_of, got:\n{body}"
        );
    }

    /// Point 5 — une fenêtre détruite pendant la sélection n'est pas rendue.
    #[test]
    fn restore_foreground_refuses_a_destroyed_window() {
        let window = HiddenWindow::new();
        let destroyed = window.0 .0 as isize;
        drop(window);
        assert!(!restore_foreground(destroyed));
    }

    /// Point 5 — une fenêtre cachée n'est pas rendue : elle serait active et invisible.
    #[test]
    fn restore_foreground_refuses_a_hidden_window() {
        let window = HiddenWindow::new();
        assert!(!restore_foreground(window.0 .0 as isize));
    }

    /// Point 5 — le handle nul n'est pas rendu.
    #[test]
    fn restore_foreground_refuses_the_null_window() {
        assert!(!restore_foreground(0));
    }

    /// One step of the foreground gesture, as the recording fakes see it.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Step {
        Attach(u32, u32, bool),
        Raise,
    }

    /// Runs `with_input_attached` on fakes: `attach_ok` answers every attach / detach,
    /// `raise_ok` answers the raise. Returns the recorded steps and the result.
    fn gesture(current: u32, foreground: u32, attach_ok: bool, raise_ok: bool) -> (Vec<Step>, bool) {
        let steps = std::cell::RefCell::new(Vec::new());
        let raised = with_input_attached(
            current,
            foreground,
            |from, to, attach| {
                steps.borrow_mut().push(Step::Attach(from, to, attach));
                attach_ok
            },
            || {
                steps.borrow_mut().push(Step::Raise);
                raise_ok
            },
        );
        (steps.into_inner(), raised)
    }

    /// Le geste de premier plan : rattacher le fil courant (7) au fil de premier plan (9),
    /// demander le premier plan, détacher — détaché SYMÉTRIQUEMENT, que la demande réussisse ou
    /// échoue. Balayé sur les deux réponses de `SetForegroundWindow`.
    #[test]
    fn the_foreground_gesture_detaches_symmetrically_even_when_the_raise_fails() {
        for raise_ok in [true, false] {
            let (steps, raised) = gesture(7, 9, true, raise_ok);
            assert_eq!(
                steps,
                [Step::Attach(7, 9, true), Step::Raise, Step::Attach(7, 9, false)],
                "raise_ok = {raise_ok}: attach, raise, detach the same pair"
            );
            assert_eq!(raised, raise_ok, "the result is the raise's");
        }
    }

    /// Rien à rattacher quand le fil courant EST le fil de premier plan, ou quand aucune
    /// fenêtre n'est au premier plan (fil 0) : la demande part seule, rien n'est détaché.
    #[test]
    fn the_foreground_gesture_attaches_nothing_to_itself_or_to_no_thread() {
        for (current, foreground) in [(7, 7), (7, 0)] {
            let (steps, raised) = gesture(current, foreground, true, true);
            assert_eq!(steps, [Step::Raise], "threads ({current}, {foreground})");
            assert!(raised);
        }
    }

    /// Un rattachement refusé n'est pas détaché (il n'y a rien à défaire) ; la demande part
    /// quand même.
    #[test]
    fn a_refused_attach_is_not_detached() {
        let (steps, _) = gesture(7, 9, false, true);
        assert_eq!(steps, [Step::Attach(7, 9, true), Step::Raise]);
    }

    /// Le geste réel n'est pas joué sur une fenêtre vivante (il volerait le premier plan de
    /// l'opérateur) : le handle nul et une fenêtre détruite sont refusés avant tout appel.
    #[test]
    fn bring_to_foreground_refuses_a_null_or_destroyed_window() {
        assert!(!bring_to_foreground(0));
        let window = HiddenWindow::new();
        let destroyed = window.0 .0 as isize;
        drop(window);
        assert!(!bring_to_foreground(destroyed));
    }

    /// La source dit que le geste passe les vrais appels Win32 à `with_input_attached` : le fil
    /// courant, le fil de la fenêtre au premier plan, `AttachThreadInput` et
    /// `SetForegroundWindow`.
    #[test]
    fn bring_to_foreground_wires_the_win32_calls_into_the_symmetric_gesture() {
        let body = prod_body("bring_to_foreground");
        for call in [
            "IsWindow(",
            "GetCurrentThreadId()",
            "GetWindowThreadProcessId(GetForegroundWindow(), None)",
            "with_input_attached(",
            "AttachThreadInput(from, to, attach)",
            "SetForegroundWindow(hwnd)",
        ] {
            assert!(body.contains(call), "bring_to_foreground must use {call}, got:\n{body}");
        }
    }

    /// Point 5 — le succès n'est pas joué (il volerait le premier plan de l'opérateur) : la
    /// source dit que l'OS n'est sollicité qu'après les deux contrôles, dans cet ordre.
    #[test]
    fn restore_foreground_asks_the_os_only_for_a_live_visible_window() {
        let body = prod_body("restore_foreground");
        let live = body.find("IsWindow(").expect("restore_foreground checks IsWindow");
        let visible = body
            .find("IsWindowVisible(")
            .expect("restore_foreground checks IsWindowVisible");
        let ask = body
            .find("SetForegroundWindow(")
            .expect("restore_foreground asks SetForegroundWindow");
        assert!(
            live < visible && visible < ask,
            "the OS is asked only once the window is known live and visible, got:\n{body}"
        );
    }
}
