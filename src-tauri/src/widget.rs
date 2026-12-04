//! Runtime widget webview (label `widget`). Not declared in `tauri.conf.json`.

use novashot_core::{widget_scale, widget_window, Corner, WorkArea};
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, Position, Runtime, Size, WebviewUrl,
    WebviewWindowBuilder,
};

use crate::overlay::OverlayBounds;

/// Webview label. Must match the capability `windows` entry.
pub const WIDGET_LABEL: &str = "widget";

/// Usable area of the monitor that carries `bounds`: `rcWork`, so the widget lands **above**
/// the taskbar and not behind it.
///
/// Repli **déclaré** : si la plateforme ne rend pas de zone de travail, on retombe sur les
/// bounds du moniteur — le widget serait alors posé aussi bas que l'écran le permet, ce qui est
/// le comportement de la phase 1. Un widget mal placé vaut mieux qu'un widget absent.
#[cfg(windows)]
fn work_area_of(bounds: OverlayBounds) -> WorkArea {
    match novashot_windows::WindowsCapture::work_area_at(bounds.x, bounds.y) {
        Ok(work) => WorkArea {
            x: work.x,
            y: work.y,
            width: work.width,
            height: work.height,
        },
        Err(_) => whole_monitor(bounds),
    }
}

#[cfg(not(windows))]
fn work_area_of(bounds: OverlayBounds) -> WorkArea {
    whole_monitor(bounds)
}

/// Scale of the monitor that carries `bounds`, read at its top-left corner — the point
/// [`work_area_of`] reads, so the work area and the scale are those of one monitor. `None` when
/// the platform cannot tell; [`widget_scale`] then falls back to the window's own scale.
#[cfg(windows)]
fn target_scale(bounds: OverlayBounds) -> Option<f32> {
    novashot_windows::WindowsCapture::scale_at(bounds.x, bounds.y).ok()
}

#[cfg(not(windows))]
fn target_scale(_bounds: OverlayBounds) -> Option<f32> {
    None
}

fn whole_monitor(bounds: OverlayBounds) -> WorkArea {
    WorkArea {
        x: bounds.x,
        y: bounds.y,
        width: bounds.width,
        height: bounds.height,
    }
}

/// Open a frameless always-on-top widget at `corner` of the monitor's work area.
pub fn open<R: Runtime>(
    app: &AppHandle<R>,
    bounds: OverlayBounds,
    corner: Corner,
) -> Result<(), String> {
    let window = if let Some(existing) = app.get_webview_window(WIDGET_LABEL) {
        existing
    } else {
        WebviewWindowBuilder::new(
            app,
            WIDGET_LABEL,
            WebviewUrl::App("index.html?surface=widget".into()),
        )
        .additional_browser_args(crate::platform::WEBVIEW_BROWSER_ARGS)
        .title("NovaShot")
        .decorations(false)
        .always_on_top(true)
        .resizable(false)
        .skip_taskbar(true)
        .shadow(true)
        .visible(false)
        .focused(false)
        .build()
        .map_err(|err| err.to_string())?
    };

    // L'échelle de l'écran OÙ le widget s'ouvre, pas celle de l'écran que la fenêtre
    // réutilisée quitte : sur deux écrans d'échelles différentes, la taille et la marge
    // suivent l'écran de la capture.
    let scale = widget_scale(target_scale(bounds), window.scale_factor().ok());
    // La géométrie de pose est pure et vit dans `novashot-core` : coin, zone de travail,
    // marge de 16 px logiques × l'échelle, cadre 256 × 160 et débord des pastilles.
    let placed = widget_window(work_area_of(bounds), corner, scale);

    window
        .set_position(Position::Physical(PhysicalPosition::new(placed.x, placed.y)))
        .map_err(|err| err.to_string())?;
    window
        .set_size(Size::Physical(PhysicalSize::new(placed.width, placed.height)))
        .map_err(|err| err.to_string())?;

    #[cfg(windows)]
    {
        if let Ok(hwnd) = window.hwnd() {
            novashot_windows::apply_noactivate(hwnd.0 as isize);
        }
    }
    crate::exclusion::apply(&window);

    window.show().map_err(|err| err.to_string())?;
    // La fenêtre est réutilisée cachée : sans ce signal, elle garderait l'image de la capture
    // précédente (le snapshot n'est lu qu'au montage). Une fenêtre neuve le lit au montage.
    let _ = app.emit_to(WIDGET_LABEL, "widget-refresh", ());
    Ok(())
}

/// Tell the widget, if it exists, to read its capture again. Never shows, builds, places or
/// focuses a window.
pub fn refresh<R: Runtime>(app: &AppHandle<R>) {
    let _ = app.emit_to(WIDGET_LABEL, "widget-refresh", ());
}

/// Hide the widget webview if it exists. The next `open` reuses the same label.
pub fn close<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(WIDGET_LABEL) {
        let _ = window.hide();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn widget_chrome_matches_maquette() {
        let tsx = include_str!("../../src/widget.tsx");
        let css = include_str!("../../src/widget.module.css");
        // Les libellés viennent du catalogue : le tsx rend la clé, le catalogue porte le texte.
        let catalog = include_str!("../../src/i18n.ts");
        for (key, french, english) in [
            ("close", "Fermer", "Close"),
            ("annotate", "Annoter", "Annotate"),
            ("move", "Déplacer", "Move"),
        ] {
            assert!(
                tsx.contains(&format!("title={{t.common.{key}}}")),
                "corner {french} missing"
            );
            assert!(catalog.contains(&format!("{key}: \"{french}\"")), "catalogue fr {french}");
            assert!(catalog.contains(&format!("{key}: \"{english}\"")), "catalogue en {english}");
        }
        // Épingler retiré : le widget ne part plus sur un minuteur, l'épingle ne suspendait rien.
        for gone in ["Épingler", "pinned", "setPinned", "IconPin", "pinBtn"] {
            assert!(!tsx.contains(gone), "the withdrawn pin came back: {gone}");
        }
        assert!(
            !css.contains(".pin"),
            "the withdrawn pin came back: a .pin / .pinBtn rule"
        );
        assert!(
            !tsx.contains("disabled"),
            "Annoter must not be disabled"
        );
        assert!(
            tsx.contains("open_editor"),
            "Annoter / Enter must invoke open_editor"
        );
        assert!(
            tsx.contains("Enter"),
            "Enter must open the editor"
        );
        assert!(tsx.contains("{t.common.copy}") && catalog.contains("copy: \"Copier\""));
        assert!(tsx.contains("{t.common.save}") && catalog.contains("save: \"Enregistrer\""));
        assert!(css.contains("--ns-lift"), "lift tokens on chrome, not on pixels");
        assert!(css.contains("--ns-corner-d"));
        assert!(css.contains("--ns-corner-off"));
        assert!(css.contains("256px"));
        assert!(css.contains("160px"));
        assert!(
            tsx.contains("close_widget"),
            "Fermer must invoke close_widget"
        );
        assert!(tsx.contains("recopy"), "Copier must invoke recopy");
        assert!(
            tsx.contains("drag_committed"),
            "body mousedown must drag the committed file"
        );
        assert!(tsx.contains("startDragging"), "move handle must startDragging");
        assert!(
            !tsx.contains("5000")
                && !tsx.contains("setTimeout")
                && !tsx.contains("setInterval")
                && !tsx.contains("requestAnimationFrame"),
            "the widget must not auto-hide on a timer"
        );
        let shot = css
            .split(".shot")
            .nth(1)
            .and_then(|rest| rest.split('}').next())
            .unwrap_or("");
        assert!(
            !shot.contains("--ns-plasma") && !shot.contains("#ff8a3d"),
            "captured .shot must not use plasma"
        );
    }

    /// The widget window is reused hidden (`open` takes the existing label): a snapshot read at
    /// mount only would show the first capture forever. `open` signals the widget, which reloads
    /// the thumbnail + error of the current capture.
    #[test]
    fn reused_widget_reloads_its_capture() {
        let prod = include_str!("widget.rs").split("#[cfg(test)]").next().unwrap();
        let open = fn_block(prod, "open");
        assert!(
            open.contains("emit_to(WIDGET_LABEL, \"widget-refresh\""),
            "widget::open must signal the (possibly reused) widget to reload its capture"
        );
        let tsx = include_str!("../../src/widget.tsx").replace("\r\n", "\n");
        let at = tsx
            .find("listen(\"widget-refresh\"")
            .expect("widget.tsx must listen to widget-refresh");
        let reload_at = tsx.find("const reload").expect("widget.tsx must define reload");
        let reload = &tsx[reload_at..reload_at + 600.min(tsx.len() - reload_at)];
        assert!(reload.contains("widget_snapshot"), "reload must re-read widget_snapshot");
        assert!(
            reload.contains("setSrc(snap.thumb)"),
            "reload must show the thumbnail of the snapshot, not the full file"
        );
        assert!(
            tsx[at..at + 80.min(tsx.len() - at)].contains("reload"),
            "widget-refresh must call reload"
        );
    }

    /// When « Terminé » replaced the capture it shows, the widget is told — and only the
    /// widget: `emit_to` its label, never a broadcast. The signal raises nothing: no build, no
    /// show, no move, no focus.
    #[test]
    fn refresh_signals_only_the_widget_and_raises_nothing() {
        let prod = include_str!("widget.rs").split("#[cfg(test)]").next().unwrap();
        let refresh = fn_block(prod, "refresh");
        assert!(
            refresh.contains("app.emit_to(WIDGET_LABEL, \"widget-refresh\", ())"),
            "refresh must signal the widget label:\n{refresh}"
        );
        for banned in [
            ".emit(",
            "get_webview_window",
            "WebviewWindowBuilder",
            ".build()",
            ".show()",
            "set_position",
            "set_size",
            "set_focus",
        ] {
            assert!(
                !refresh.contains(banned),
                "refresh must not {banned}:\n{refresh}"
            );
        }
    }

    /// Body of `fn {name}` — the identifier, not a prefix.
    fn fn_block<'a>(src: &'a str, name: &str) -> &'a str {
        let needle = format!("fn {name}");
        let mut from = 0;
        loop {
            let rel = src[from..]
                .find(&needle)
                .unwrap_or_else(|| panic!("{name} missing"));
            let start = from + rel;
            let after = start + needle.len();
            let ident_continue = src[after..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
            if ident_continue {
                from = after;
                continue;
            }
            let rest = &src[start..];
            let brace = rest.find('{').expect("opening brace");
            let mut depth = 0i32;
            for (i, ch) in rest.char_indices().skip(brace) {
                match ch {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            return &rest[..=i];
                        }
                    }
                    _ => {}
                }
            }
            panic!("{name}: unclosed block");
        }
    }

    /// Lot 2.4 — la pose passe par la géométrie pure des quatre coins, et par la **zone de
    /// travail** du moniteur, jamais par ses bounds bruts.
    ///
    /// Lot 4.2 — `open` prend un `Corner` (celui des prefs) et le passe à `widget_origin`.
    /// Les quatre variantes ont un appelant : l'argument, plus `PRODUCT_CORNER` en dur.
    /// La garde 2.4 « TopLeft / TopRight / BottomRight absents du prod » s'inverse ici.
    #[test]
    fn the_widget_is_placed_by_the_pure_corner_geometry_on_the_work_area() {
        let src = include_str!("widget.rs");
        let prod = src.split("#[cfg(test)]").next().expect("prod");
        // `widget_window` (novashot-core) compose `widget_origin` et `widget_margin` : la pose
        // et la marge de 16 px logiques × l'échelle se calculent là, une fois.
        assert!(
            prod.contains("widget_window("),
            "widget::open must place the window through novashot_core::widget_window"
        );
        assert!(
            !prod.contains("widget_origin(") && !prod.contains("widget_margin("),
            "the pose is computed once in novashot-core, not re-derived here"
        );
        let open = fn_block(prod, "open");
        assert!(
            open.contains("work_area_of(bounds)"),
            "open reads rcWork, so the widget sits above the taskbar:\n{open}"
        );
        assert!(
            !open.contains("bounds.height") && !open.contains("bounds.y +"),
            "open must not measure the monitor to place the widget: rcWork is shorter than \
             rcMonitor exactly where the taskbar is:\n{open}"
        );
        assert!(
            !open.contains("PRODUCT_CORNER"),
            "open must pass the prefs Corner into widget_origin, not PRODUCT_CORNER:\n{open}"
        );
        assert!(
            !open.contains("Corner::BottomLeft")
                && !open.contains("Corner::TopLeft")
                && !open.contains("Corner::TopRight")
                && !open.contains("Corner::BottomRight"),
            "open must not hardcode a Corner variant — the four corners have a caller through \
             the argument:\n{open}"
        );
        assert!(
            open.contains("corner,"),
            "open takes a Corner and forwards it to widget_window, so TopLeft / TopRight / \
             BottomRight are no longer unwired:\n{open}"
        );
    }

    /// Le widget se dimensionne à l'échelle de l'écran **où il s'ouvre** : `open` lit l'échelle du
    /// moniteur qui porte `bounds` (`scale_at` au point haut-gauche, celui qui donne aussi la
    /// zone de travail) et la passe, choisie par `widget_scale`, à la géométrie pure. L'échelle de
    /// la fenêtre réutilisée — celle de l'écran qu'elle quitte — n'est qu'un repli.
    /// Position puis taille : changer d'écran redimensionne la fenêtre sous Windows, la taille
    /// posée ensuite est celle de l'écran cible.
    #[test]
    fn open_takes_the_scale_of_the_target_monitor() {
        let prod = include_str!("widget.rs").split("#[cfg(test)]").next().unwrap();
        let open = fn_block(prod, "open");
        assert!(
            open.contains("widget_scale(target_scale(bounds), window.scale_factor().ok())"),
            "open must choose the scale of the target monitor first, the window's as a fallback:\n{open}"
        );
        assert_eq!(
            open.matches("scale_factor()").count(),
            1,
            "the window scale is only the fallback of widget_scale:\n{open}"
        );
        assert!(
            open.contains("widget_window(work_area_of(bounds), corner, scale)"),
            "the chosen scale sizes and places the window:\n{open}"
        );
        let target = fn_block(prod, "target_scale");
        assert!(
            target.contains("WindowsCapture::scale_at(bounds.x, bounds.y)"),
            "the target scale is the scale of the monitor carrying bounds:\n{target}"
        );
        let position = open.find("set_position").expect("set_position");
        let size = open.find("set_size").expect("set_size");
        assert!(position < size, "position first, then size:\n{open}");
    }

    /// Un widget déplacé à la main garde sa place : startDragging ne réécrit pas le coin.
    #[test]
    fn start_dragging_does_not_write_the_corner() {
        let tsx = include_str!("../../src/widget.tsx");
        let start = tsx.find("const onMoveDown").expect("onMoveDown");
        let end = tsx[start..]
            .find("const frameClass")
            .map(|rel| start + rel)
            .unwrap_or(tsx.len());
        let body = &tsx[start..end];
        assert!(
            body.contains("startDragging"),
            "move handle must startDragging:\n{body}"
        );
        assert!(
            !body.contains("save_prefs") && !body.contains("corner"),
            "dragging the widget must not rewrite the corner preference:\n{body}"
        );
        assert!(
            !body.contains("invoke("),
            "startDragging must not invoke a command:\n{body}"
        );
    }

    #[test]
    fn widget_window_is_opaque() {
        let src = include_str!("widget.rs");
        let prod = src.split("#[cfg(test)]").next().expect("prod");
        assert!(
            !prod.contains("transparent(true)"),
            "transparent WebView2 windows paint nothing on Windows"
        );
        assert!(
            prod.contains("scale_factor"),
            "widget size must follow the monitor scale, not 270 physical px"
        );
    }

    /// CA-2-c — close hides the webview; the next open reuses label `widget`.
    #[test]
    fn widget_close_hides_and_does_not_destroy() {
        let src = include_str!("widget.rs");
        let prod = src.split("#[cfg(test)]").next().expect("prod");
        let close = fn_block(prod, "close");
        assert!(
            close.contains(".hide()"),
            "close must hide the widget so the next capture does not cold-start WebView2:\n{close}"
        );
        assert!(
            !close.contains("destroy()"),
            "destroying the widget each time makes the next open a cold WebView2:\n{close}"
        );
    }

    #[test]
    fn widget_open_reuses_the_existing_label() {
        let src = include_str!("widget.rs");
        let prod = src.split("#[cfg(test)]").next().expect("prod");
        let open = fn_block(prod, "open");
        assert!(
            open.contains("get_webview_window"),
            "open must reuse the widget webview when it already exists:\n{open}"
        );
        assert!(
            !open.contains("close(app)"),
            "open must not close/destroy before reuse — hide already did, if anything:\n{open}"
        );
        assert!(
            open.contains("WebviewWindowBuilder::new"),
            "open still builds when the label is missing:\n{open}"
        );
        assert!(
            open.contains("set_position") && open.contains("set_size") && open.contains(".show()"),
            "reuse and build both place, size and show:\n{open}"
        );
    }
}
