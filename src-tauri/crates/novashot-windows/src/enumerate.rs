//! Z-ordered enumeration of top-level windows, for the window capture mode (lot 2.3).
//!
//! Ce module ne lit **jamais** le titre d'une fenêtre. Il n'en a pas besoin : le mode fenêtre
//! n'affiche que des cotes, et la spec § 2.3 interdit le titre dans le HUD, les events et les
//! logs. La liste des symboles importés ci-dessous est assertée par une garde en **liste
//! blanche** (`tests/enumerate.rs`) : un lecteur de titre devrait y apparaître pour être appelé.
//!
//! Ce que la plateforme donne, et où :
//!   — l'ordre z, par l'ordre d'énumération de `EnumWindows` (avant → arrière) ;
//!   — la bbox **étendue** (ombre portée et marge DWM incluses), par
//!     `DWMWA_EXTENDED_FRAME_BOUNDS` — c'est ce que la spec demande de capturer ;
//!   — les fenêtres masquées, par `DWMWA_CLOAKED` (cas des UWP en arrière-plan) ;
//!   — le chrome de la plateforme, par `WS_EX_TOOLWINDOW`. Mesuré sur ce poste le 2026-08-24 :
//!     `Progman` (le fond du bureau, 8960 × 1661) et `Shell_TrayWnd` (la barre des tâches) le
//!     portent. Sans cette exclusion, survoler le bureau nu allumerait l'écran entier.

use novashot_core::{CaptureError, VirtualRect, WindowCandidate, WindowId, WindowOwner};
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, TRUE};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowLongPtrW, IsIconic, IsWindowVisible, GWL_EXSTYLE, WS_EX_TOOLWINDOW,
};

/// State the enumeration callback writes into.
struct Walk {
    owned: Vec<(isize, WindowOwner)>,
    found: Vec<WindowCandidate>,
}

/// Platform `RECT` → virtual rectangle. Pure, so the clamp is testable without a desktop: a
/// rect whose right edge precedes its left one yields an **empty** rectangle, which the core
/// filter drops — never a one-pixel window that would light up under the cursor.
fn virtual_rect_from(rect: RECT) -> VirtualRect {
    VirtualRect {
        x: rect.left,
        y: rect.top,
        width: (rect.right - rect.left).max(0) as u32,
        height: (rect.bottom - rect.top).max(0) as u32,
    }
}

/// Extended frame bounds of `hwnd`, in virtual physical pixels. A failed query yields an empty
/// rect, which the core filter drops: an unmeasurable window is never a capture target.
fn extended_frame_bounds(hwnd: HWND) -> VirtualRect {
    let mut rect = RECT::default();
    let queried = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            std::ptr::from_mut(&mut rect).cast(),
            std::mem::size_of::<RECT>() as u32,
        )
    };
    if queried.is_err() {
        return virtual_rect_from(RECT::default());
    }
    virtual_rect_from(rect)
}

/// True when DWM hides the window from the user (background UWP apps, virtual desktops).
/// A failed query counts as **not** cloaked: the other filters still apply.
fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    let queried = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            std::ptr::from_mut(&mut cloaked).cast(),
            std::mem::size_of::<u32>() as u32,
        )
    };
    queried.is_ok() && cloaked != 0
}

/// True when the window is platform chrome rather than an application window.
fn is_tool_window(hwnd: HWND) -> bool {
    let ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
    (ex & WS_EX_TOOLWINDOW.0 as isize) != 0
}

/// Who the window belongs to. A handle the caller declared as ours keeps the owner it was
/// declared with; everything else is foreign, unless the platform marks it as chrome.
fn owner_of(hwnd: HWND, owned: &[(isize, WindowOwner)]) -> WindowOwner {
    let bits = hwnd.0 as isize;
    if let Some((_, owner)) = owned.iter().find(|(handle, _)| *handle == bits) {
        return *owner;
    }
    if is_tool_window(hwnd) {
        return WindowOwner::NotAnApp;
    }
    WindowOwner::Foreign
}

unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: `lparam` is the `&mut Walk` handed to EnumWindows just below, alive for the call.
    let walk = &mut *(lparam.0 as *mut Walk);
    let z = walk.found.len() as u32;
    let visible = IsWindowVisible(hwnd).as_bool() && !is_cloaked(hwnd);
    let minimized = IsIconic(hwnd).as_bool();
    walk.found.push(WindowCandidate {
        id: WindowId(hwnd.0 as isize as u64),
        bbox: extended_frame_bounds(hwnd),
        z,
        owner: owner_of(hwnd, &walk.owned),
        minimized,
        visible,
    });
    TRUE
}

/// Every top-level window, front to back, as hit-test candidates.
///
/// `owned` declares the window handles that belong to NovaShot, with the surface each one is —
/// they are classified as ours and never become capture targets. The filtering itself lives in
/// [`novashot_core::hit_testable`]: this function only reports what the platform says.
pub fn list_windows(owned: &[(isize, WindowOwner)]) -> Result<Vec<WindowCandidate>, CaptureError> {
    let mut walk = Walk {
        owned: owned.to_vec(),
        found: Vec::new(),
    };
    unsafe { EnumWindows(Some(visit), LPARAM(std::ptr::from_mut(&mut walk) as isize)) }
        .map_err(|err| CaptureError(err.to_string()))?;
    Ok(walk.found)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Le rabotage des dimensions négatives, exercé **sans** bureau. Trois cas énumérés :
    /// un rectangle inversé, un rectangle nul, un rectangle réel à origine négative. La
    /// campagne de mutation du lot 2.3 avait laissé passer `.max(0)` → `.max(1)`, faute
    /// d'une fenêtre inversée sur le bureau du banc : ce test-ci ne dépend d'aucune fenêtre.
    #[test]
    fn an_inverted_rect_measures_zero_never_one_pixel() {
        let inverted = RECT {
            left: 100,
            top: 50,
            right: 20,
            bottom: 10,
        };
        assert_eq!(
            virtual_rect_from(inverted),
            VirtualRect {
                x: 100,
                y: 50,
                width: 0,
                height: 0
            },
            "a rect whose far edges precede its near ones is empty, so the core filter drops it"
        );
        assert_eq!(
            virtual_rect_from(RECT::default()),
            VirtualRect {
                x: 0,
                y: 0,
                width: 0,
                height: 0
            },
            "an unmeasurable window is empty, never a one-pixel target"
        );
        let real = RECT {
            left: -1920,
            top: -581,
            right: 0,
            bottom: 499,
        };
        assert_eq!(
            virtual_rect_from(real),
            VirtualRect {
                x: -1920,
                y: -581,
                width: 1920,
                height: 1080
            },
            "a monitor left of and above the primary keeps its negative virtual origin"
        );
    }
}
