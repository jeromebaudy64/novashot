//! Runtime editor webviews (labels `editor-<n>`). Not declared in `tauri.conf.json`.

use novashot_core::i18n::{fill, text, Lang, Text};
use novashot_core::WorkArea;
use tauri::{
    AppHandle, LogicalSize, Manager, PhysicalPosition, PhysicalSize, Position, Runtime, Size,
    WebviewUrl, WebviewWindowBuilder,
};

/// Label prefix of every editor window. `main`, `widget` and `overlay-<k>` never carry it.
pub const LABEL_PREFIX: &str = "editor-";

/// Label of the editor window `n` (monotonic index, never reused in a process).
pub fn editor_label(n: usize) -> String {
    format!("{LABEL_PREFIX}{n}")
}

/// Index of the editor carrying `label`. `None` for `main`, `widget`, overlays,
/// the bare `editor` label, and anything whose suffix is not a decimal index.
pub fn label_index(label: &str) -> Option<usize> {
    let index = label.strip_prefix(LABEL_PREFIX)?;
    if index.is_empty() || !index.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    index.parse().ok()
}

/// True only for `editor-<digits>`.
pub fn is_editor_label(label: &str) -> bool {
    label_index(label).is_some()
}

/// Next editor index. The counter is monotonic so two openings cannot share a label.
pub fn take_editor_index(next: &mut usize) -> usize {
    let n = *next;
    *next = next.saturating_add(1);
    n
}

/// What an open editor's title is made of, kept to retitle it in another language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorStamp {
    pub date: String,
    pub time: String,
    pub width: u32,
    pub height: u32,
}

/// Window title in `lang`: date + time + physical size. Never a file path.
pub fn editor_title(lang: Lang, date: &str, time: &str, width: u32, height: u32) -> String {
    fill(
        text(lang, Text::EditorTitle),
        &[
            ("date", date),
            ("time", time),
            ("width", &width.to_string()),
            ("height", &height.to_string()),
        ],
    )
}

/// Local calendar date and clock as the title wants them (`YYYY-MM-DD`, `HH.MM`).
#[cfg(windows)]
pub fn local_stamp() -> (String, String) {
    #[repr(C)]
    struct SystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }
    extern "system" {
        fn GetLocalTime(lp_system_time: *mut SystemTime);
    }
    let mut stamp = SystemTime {
        year: 0,
        month: 0,
        day_of_week: 0,
        day: 0,
        hour: 0,
        minute: 0,
        second: 0,
        milliseconds: 0,
    };
    unsafe { GetLocalTime(&mut stamp) };
    (
        format!("{:04}-{:02}-{:02}", stamp.year, stamp.month, stamp.day),
        format!("{:02}.{:02}", stamp.hour, stamp.minute),
    )
}

#[cfg(not(windows))]
pub fn local_stamp() -> (String, String) {
    ("1970-01-01".into(), "00.00".into())
}

/// How an editor opening was asked for. Closed: the foreground gesture follows from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorOpening {
    /// Annoter / ⏎ from the widget, Annoter from the stack: the user asked for this editor,
    /// it comes ahead of the other applications.
    Explicit,
    /// After a capture, per the setting: the editor opens with a plain focus request, no
    /// forced foreground.
    Automatic,
}

impl EditorOpening {
    /// True when this opening brings the editor ahead of the other applications.
    pub fn forces_foreground(self) -> bool {
        match self {
            EditorOpening::Explicit => true,
            EditorOpening::Automatic => false,
        }
    }
}

/// Where an editor window lands on a screen, in virtual-desktop physical pixels: `x` / `y`
/// are the top-left of the **outer** window, `width` / `height` its **client** area.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditorFrame {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Client width of every editor, in logical px of the screen it opens on.
pub const EDITOR_LOGICAL_WIDTH: f64 = 1100.0;

/// Client height of every editor, in logical px of the screen it opens on.
pub const EDITOR_LOGICAL_HEIGHT: f64 = 750.0;

/// The editor on the screen whose work area is `work` and scale `scale`: a fixed client of
/// [`EDITOR_LOGICAL_WIDTH`] × [`EDITOR_LOGICAL_HEIGHT`] logical px, whatever the capture.
/// `chrome` is the outer-minus-client size of the window (title bar and borders). `None` when
/// the screen is unusable: the opening then falls back to [`fallback_size`].
pub fn editor_frame(work: WorkArea, scale: f64, chrome: (u32, u32)) -> Option<EditorFrame> {
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let (chrome_w, chrome_h) = chrome;
    let room_w = work.width.checked_sub(chrome_w).filter(|room| *room > 0)?;
    let room_h = work.height.checked_sub(chrome_h).filter(|room| *room > 0)?;
    // La taille fixe à l'échelle de CET écran, puis bornée à la zone de travail moins l'habillage.
    let side = |logical: f64, room: u32| ((logical * scale).round() as u32).clamp(1, room);
    let width = side(EDITOR_LOGICAL_WIDTH, room_w);
    let height = side(EDITOR_LOGICAL_HEIGHT, room_h);
    let centred = |origin: i32, area: u32, outer: u32| {
        origin.saturating_add(i32::try_from((area - outer) / 2).unwrap_or(0))
    };
    Some(EditorFrame {
        x: centred(work.x, work.width, width + chrome_w),
        y: centred(work.y, work.height, height + chrome_h),
        width,
        height,
    })
}

/// Client size of the editor when the pointer's screen cannot be read: the same fixed size,
/// in the window's own logical px. Its position is left to the OS.
pub fn fallback_size() -> LogicalSize<f64> {
    LogicalSize::new(EDITOR_LOGICAL_WIDTH, EDITOR_LOGICAL_HEIGHT)
}

/// Work area (`rcWork`) and scale of the screen under the pointer, read now. `None` when it
/// cannot be read: the editor then opens where the OS puts it.
#[cfg(windows)]
fn pointer_screen() -> Option<(WorkArea, f64)> {
    let screen = novashot_windows::WindowsCapture::monitor_at_cursor().ok()?;
    let work = novashot_windows::WindowsCapture::work_area_at(screen.x, screen.y).ok()?;
    Some((
        WorkArea {
            x: work.x,
            y: work.y,
            width: work.width,
            height: work.height,
        },
        f64::from(screen.scale),
    ))
}

#[cfg(not(windows))]
fn pointer_screen() -> Option<(WorkArea, f64)> {
    None
}

/// Outer-minus-client size of `window` (title bar and borders), `(0, 0)` when unreadable.
fn chrome_of<R: Runtime>(window: &tauri::WebviewWindow<R>) -> (u32, u32) {
    match (window.outer_size(), window.inner_size()) {
        (Ok(outer), Ok(inner)) => (
            outer.width.saturating_sub(inner.width),
            outer.height.saturating_sub(inner.height),
        ),
        _ => (0, 0),
    }
}

fn editor_builder<'a, R: Runtime>(
    app: &'a AppHandle<R>,
    label: &str,
    title: &str,
) -> WebviewWindowBuilder<'a, R, AppHandle<R>> {
    WebviewWindowBuilder::new(
        app,
        label,
        WebviewUrl::App("index.html?surface=editor".into()),
    )
    .additional_browser_args(crate::platform::WEBVIEW_BROWSER_ARGS)
    .title(title)
    .decorations(true)
    .resizable(true)
    .visible(false)
}

/// Bring `window` ahead of the other applications (attach / `SetForegroundWindow` / detach).
/// A refusal of the OS is ignored: the focus request that follows still runs.
#[cfg(windows)]
fn bring_ahead<R: Runtime>(window: &tauri::WebviewWindow<R>) {
    if let Ok(hwnd) = window.hwnd() {
        let _ = novashot_windows::bring_to_foreground(hwnd.0 as isize);
    }
}

#[cfg(not(windows))]
fn bring_ahead<R: Runtime>(_window: &tauri::WebviewWindow<R>) {}

/// Raise a decorated Windows editor window at the fixed editor size, whatever the capture.
/// Hidden until sized, then shown; an explicit `opening` then brings it ahead of the other
/// applications before the focus request.
pub fn open<R: Runtime>(
    app: &AppHandle<R>,
    label: &str,
    title: &str,
    opening: EditorOpening,
) -> Result<(), String> {
    let window = editor_builder(app, label, title)
        .build()
        .map_err(|err| err.to_string())?;
    // Sur l'écran du pointeur : d'abord y poser la fenêtre (changer d'écran d'une autre échelle
    // la redimensionne), puis sa taille cliente, puis sa position centrée. La fenêtre ne bouge
    // que si cet écran donne un cadre : sinon le repli la trouve où l'OS l'a mise.
    let placed = pointer_screen()
        .filter(|&(work, scale)| editor_frame(work, scale, (0, 0)).is_some())
        .and_then(|(work, scale)| {
            let _ = window.set_position(Position::Physical(PhysicalPosition::new(work.x, work.y)));
            editor_frame(work, scale, chrome_of(&window)).or_else(|| editor_frame(work, scale, (0, 0)))
        });
    if let Some(frame) = placed {
        window
            .set_size(Size::Physical(PhysicalSize::new(frame.width, frame.height)))
            .map_err(|err| err.to_string())?;
        window
            .set_position(Position::Physical(PhysicalPosition::new(frame.x, frame.y)))
            .map_err(|err| err.to_string())?;
    } else {
        // Repli : la même taille fixe en logiques de la fenêtre, position laissée à l'OS.
        window
            .set_size(Size::Logical(fallback_size()))
            .map_err(|err| err.to_string())?;
    }
    window.show().map_err(|err| err.to_string())?;
    // « Annoter » : l'éditeur passe devant l'application au premier plan. L'ouverture après
    // capture garde le seul appel de focus.
    if opening.forces_foreground() {
        bring_ahead(&window);
    }
    let _ = window.set_focus();
    Ok(())
}

/// Hide the labelled editor. Destroy happens off the IPC stack.
pub fn hide<R: Runtime>(app: &AppHandle<R>, label: &str) {
    if let Some(window) = app.get_webview_window(label) {
        let _ = window.hide();
    }
}

/// Destroy the labelled editor. Call only from `schedule_after_ipc`, never from
/// the invoking webview's command (PR #12).
pub fn close<R: Runtime>(app: &AppHandle<R>, label: &str) {
    if let Some(window) = app.get_webview_window(label) {
        let _ = window.destroy();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Motif glob minimal, pour opposer le label produit au motif déclaré dans la capability.
    /// Le vrai moteur est `glob::Pattern` côté tauri-utils, prouvé au runtime (banc 2026-08-23).
    fn glob_matches(pattern: &str, label: &str) -> bool {
        match pattern.split_once('*') {
            Some((head, tail)) => {
                label.len() >= head.len() + tail.len()
                    && label.starts_with(head)
                    && label.ends_with(tail)
            }
            None => pattern == label,
        }
    }

    fn prod_source() -> &'static str {
        include_str!("editor.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("prod source")
    }

    /// Two openings allocate `editor-0` then `editor-1`. Swept at
    /// `n ∈ {0, 1, 2, 7, 8, 42}` — the spec's two-window scenario plus a few more so a
    /// cap of 2 would fail. This does not close the space of N: a cap above the largest
    /// swept size would still pass.
    #[test]
    fn two_openings_allocate_editor_0_then_editor_1() {
        let mut next = 0usize;
        assert_eq!(
            editor_label(take_editor_index(&mut next)),
            "editor-0",
            "the first Annoter raises editor-0"
        );
        assert_eq!(
            editor_label(take_editor_index(&mut next)),
            "editor-1",
            "a second capture + Annoter raises editor-1: 0 tab, 0 overwrite"
        );
        assert_eq!(next, 2);
        for n in [0usize, 1, 2, 7, 8, 42] {
            assert_eq!(
                editor_label(n),
                format!("editor-{n}"),
                "editor-{n} must be produced for index {n}"
            );
            assert!(
                is_editor_label(&editor_label(n)),
                "editor-{n} is an editor label"
            );
        }
        for foreign in ["main", "widget", "overlay-0", "editor", "editor-", "editor-x", ""] {
            assert!(
                !is_editor_label(foreign),
                "{foreign} is not an editor-<n> label"
            );
        }
    }

    #[test]
    fn editor_title_is_date_time_and_physical_size_never_a_path() {
        use novashot_core::i18n::Lang;
        assert_eq!(
            editor_title(Lang::Fr, "2026-08-19", "14.02", 1284, 812),
            "Capture 2026-08-19 à 14.02 — 1284 × 812"
        );
        assert_eq!(
            editor_title(Lang::En, "2026-08-19", "14.02", 1284, 812),
            "Screenshot 2026-08-19 at 14.02 — 1284 × 812"
        );
        for lang in Lang::ALL {
            let title = editor_title(lang, "2026-08-24", "09.07", 1920, 1080);
            assert!(title.contains("2026-08-24") && title.contains("09.07"), "{title}");
            assert!(title.ends_with("— 1920 × 1080"), "{title}");
            for leak in ['\\', '/'] {
                assert!(
                    !title.contains(leak),
                    "the title must not carry a file path separator {leak:?}: {title}"
                );
            }
            assert!(
                !title.contains(".png") && !title.contains("novashot-"),
                "the title must not carry a file name: {title}"
            );
        }
    }

    /// Câblage : les deux entrées qui ouvrent un éditeur (widget, pile) titrent la fenêtre
    /// dans la langue des préférences, et gardent l'horodatage pour la retitrer.
    #[test]
    fn editor_titles_are_built_in_the_prefs_language() {
        let session = include_str!("session.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("session prod");
        assert!(
            session.contains(
                "plan_open_editor(shot, &date, &time, crate::prefs::current(app).language, &os.clipboard)"
            ),
            "widget Annoter titles the editor in the prefs language"
        );
        let stack = include_str!("stack.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("stack prod");
        assert!(
            stack.contains(
                "title: crate::editor::editor_title(crate::prefs::current(&app).language, &date, &time, width, height)"
            ),
            "stack Annoter titles the editor in the prefs language"
        );
    }

    /// L'horodatage du titre suit l'éditeur ouvert : posé à l'ouverture (depuis le plan), relu
    /// par label pour retitrer la fenêtre à la bascule de langue.
    #[test]
    fn editor_stamp_is_kept_from_the_plan_and_read_by_label() {
        let session = include_str!("session.rs")
            .replace("\r\n", "\n")
            .split("#[cfg(test)]")
            .next()
            .expect("session prod")
            .to_string();
        assert!(
            session.contains("date: plan.date.clone(),") && session.contains("time: plan.time.clone(),"),
            "raise_editor_from keeps the plan's stamp in the open editor"
        );
        let at = session
            .find("pub fn editor_stamp<R: Runtime>(app: &AppHandle<R>, label: &str) -> Option<EditorStamp>")
            .expect("session::editor_stamp");
        let body = &session[at..at + session[at..].find("\n}").expect("closes")];
        for wired in ["editors.get(label)", "date: shot.date.clone()", "width: shot.width"] {
            assert!(body.contains(wired), "editor_stamp reads {wired}:\n{body}");
        }
    }

    #[test]
    fn capability_covers_every_editor_label_by_pattern() {
        let capability: serde_json::Value =
            serde_json::from_str(include_str!("../capabilities/default.json"))
                .expect("capabilities/default.json must parse");
        let windows: Vec<String> = capability["windows"]
            .as_array()
            .expect("windows array")
            .iter()
            .map(|value| value.as_str().expect("string label").to_string())
            .collect();

        let editor_entries: Vec<&String> = windows
            .iter()
            .filter(|entry| entry.starts_with(LABEL_PREFIX) || *entry == "editor")
            .collect();
        assert_eq!(
            editor_entries.len(),
            1,
            "exactly one editor entry: the glob, never an enumeration, got {editor_entries:?}"
        );
        let pattern = editor_entries[0];
        assert_eq!(pattern, &format!("{LABEL_PREFIX}*"));

        for n in [0usize, 1, 2, 7, 8, 42] {
            assert!(
                glob_matches(pattern, &editor_label(n)),
                "{pattern} does not cover {}",
                editor_label(n)
            );
        }
        for kept in ["main", "widget", "overlay-*"] {
            assert!(
                windows.contains(&kept.to_string()),
                "{kept} must keep its capability"
            );
            assert!(
                !glob_matches(pattern, kept) || kept.contains('*'),
                "the editor pattern must not swallow {kept}"
            );
        }
    }

    #[test]
    fn editor_window_uses_native_windows_chrome() {
        let prod = prod_source();
        assert!(
            prod.contains("decorations(true)"),
            "DS §07: Windows chrome is native decorations, not drawn dots"
        );
        assert!(
            !prod.contains("decorations(false)"),
            "the editor is a real window, not a frameless overlay"
        );
        assert!(
            !prod.contains("transparent(true)"),
            "transparent WebView2 windows paint nothing on Windows"
        );
        for fire in ["#ff5f57", "#febc2e", "#28c840"] {
            assert!(
                !prod.contains(fire),
                "macOS traffic light {fire} must not be drawn on the product editor"
            );
        }
    }

    #[test]
    fn editor_surface_has_no_macos_traffic_lights_and_no_plasma_on_pixels() {
        let tsx = include_str!("../../src/editor.tsx");
        let css = include_str!("../../src/editor.css");
        for hay in [tsx, css] {
            for fire in ["#ff5f57", "#febc2e", "#28c840"] {
                assert!(
                    !hay.contains(fire),
                    "macOS traffic light {fire} must not appear in the editor front"
                );
            }
        }
        assert!(
            css.contains("--ns-canvas"),
            "the aire is --ns-canvas"
        );
        assert!(tsx.contains("<img"), "the capture is an <img>");
        assert!(
            tsx.contains("editor_snapshot"),
            "the front pulls its PNG, it does not send a path"
        );
        assert!(
            tsx.contains("close_editor"),
            "Escape must invoke close_editor"
        );
        let shot = css
            .split(".ns-editor-shot")
            .nth(1)
            .and_then(|rest| rest.split('}').next())
            .unwrap_or("");
        assert!(
            !shot.contains("--ns-plasma") && !shot.contains("#ff8a3d"),
            "captured .ns-editor-shot must not use plasma"
        );
    }

    /// The front must load the closed enumerations and resolve keys 1–4 locally.
    /// Pattern guard on editor.tsx — the value assertions live in check-editor.mjs.
    #[test]
    fn editor_front_loads_the_closed_tool_model_and_local_digit_keys() {
        let tsx = include_str!("../../src/editor.tsx");
        assert!(
            tsx.contains("from \"./tools\"") || tsx.contains("from './tools'"),
            "the bar enumerations live in src/tools.ts"
        );
        assert!(
            tsx.contains("toolByKey"),
            "keys 1–4 are resolved by toolByKey, local to this window"
        );
        assert!(
            tsx.contains("TOOLS"),
            "the four tool buttons come from TOOLS"
        );
        assert!(
            tsx.contains("SWATCHES"),
            "the six swatches come from SWATCHES"
        );
        assert!(
            tsx.contains("STROKES"),
            "the three thicknesses come from STROKES"
        );
        for banned in ["Ellipse", "Surligneur", "Highlighter"] {
            assert!(
                !tsx.contains(banned),
                "v2 tool {banned} must not appear in the editor"
            );
        }
    }

    #[test]
    fn editor_toolbar_floats_with_e3_plasma_on_tool_and_stroke_not_on_swatch() {
        let css = include_str!("../../src/editor.css");
        assert!(css.contains(".tbar"), "the bar is the DS .tbar component");
        assert!(
            css.contains("--ns-e3"),
            "the bar floats with --ns-e3 (App §02)"
        );
        assert!(
            css.contains(".tbtn.on"),
            "the one active tool is .tbtn.on"
        );
        assert!(
            css.contains(".dot.on"),
            "the active swatch is .dot.on (light ink, not a plasma ring)"
        );
        assert!(
            css.contains(".tbar-stroke.on"),
            "the active thickness is .tbar-stroke.on (plasma)"
        );
        let shot = css
            .split(".ns-editor-shot")
            .nth(1)
            .and_then(|rest| rest.split('}').next())
            .unwrap_or("");
        assert!(
            !shot.contains("--ns-plasma") && !shot.contains("#ff8a3d"),
            "captured .ns-editor-shot must not use plasma"
        );
    }

    #[test]
    fn editor_open_and_hide_never_destroy_from_this_module_on_the_ipc_path() {
        let prod = prod_source();
        let open = fn_block(prod, "open");
        assert!(
            !open.contains(".destroy()"),
            "open must not destroy any webview from this call:\n{open}"
        );
        let hide = fn_block(prod, "hide");
        assert!(
            hide.contains(".hide()"),
            "hide must hide the labelled editor"
        );
        assert!(
            !hide.contains(".destroy()"),
            "hide is hide, not destroy (PR #12)"
        );
    }

    /// Lot 3.3: Copier / Enregistrer / Terminé and the local Ctrl shortcuts.
    /// Value assertions live in check-editor.mjs; this pins the wiring.
    #[test]
    fn editor_front_wires_copy_save_done_and_local_ctrl_shortcuts() {
        let tsx = include_str!("../../src/editor.tsx");
        assert!(tsx.contains("copy_annotated"), "Copier invokes copy_annotated");
        assert!(
            tsx.contains("save_annotated"),
            "Enregistrer sous… / Ctrl+S invoke save_annotated"
        );
        assert!(
            tsx.contains("save_annotated_silent"),
            "Enregistrer (foot) invokes save_annotated_silent"
        );
        assert!(
            tsx.contains("saveSilent"),
            "the foot helper is saveSilent, distinct from saveAnnotated"
        );
        assert!(tsx.contains("finish_editor"), "Terminé invokes finish_editor");
        // Les libellés viennent du catalogue : le tsx rend la clé, le catalogue porte le texte.
        let catalog = include_str!("../../src/i18n.ts");
        for (key, french, english) in [
            ("t.editor.saveAs", "saveAs: \"Enregistrer sous…\"", "saveAs: \"Save as…\""),
            ("t.common.done", "done: \"Terminé\"", "done: \"Done\""),
            ("t.common.copied", "copied: \"Copié\"", "copied: \"Copied\""),
        ] {
            assert!(tsx.contains(&format!("{{{key}}}")), "the editor renders {{{key}}}");
            assert!(catalog.contains(french), "catalogue fr {french}");
            assert!(catalog.contains(english), "catalogue en {english}");
        }
        assert!(tsx.contains("ctrlKey"), "⌘ → Ctrl, local to this window");
        assert!(
            tsx.contains("rasterizeAnnotated"),
            "marks are rasterized once for Copier / Terminé / Enregistrer"
        );
        assert!(
            !tsx.contains("save_committed"),
            "the editor must not reuse the widget save of the original capture"
        );
        assert!(
            !tsx.contains("metaKey") || tsx.contains("ctrlKey"),
            "Windows shortcuts are Ctrl, not metaKey alone"
        );
    }

    /// CA-4-a: the annotated PNG crosses IPC as a raw Uint8Array, never JSON number[].
    #[test]
    fn editor_sends_annotated_png_as_raw_bytes_not_number_array() {
        let tsx = include_str!("../../src/editor.tsx");
        assert!(
            !tsx.contains("Array.from(new Uint8Array"),
            "CA-4-a: rasterizeAnnotated must not Array.from(new Uint8Array (JSON number[])"
        );
        assert!(
            !tsx.contains("Promise<number[]>"),
            "CA-4-a: rasterizeAnnotated must not return number[]"
        );
        assert!(
            !tsx.contains("{ png }"),
            "CA-4-a: invoke must not pass {{ png }} JSON — send the Uint8Array as the raw body"
        );
        assert!(
            tsx.contains("Promise<Uint8Array>") || tsx.contains("Promise<ArrayBuffer>"),
            "CA-4-a: rasterizeAnnotated must return Promise<Uint8Array> or Promise<ArrayBuffer>"
        );
        for cmd in [
            "copy_annotated",
            "finish_editor",
            "save_annotated",
            "save_annotated_silent",
            "drag_annotated",
        ] {
            let needle = format!("invoke(\"{cmd}\", png)");
            assert!(
                tsx.contains(&needle),
                "CA-4-a: {needle} must pass the Uint8Array as the raw body"
            );
        }
    }

    /// Lot 3.4: zoom is a view factor; Glisser drags the annotated file.
    /// Value assertions live in check-editor.mjs; this pins the wiring.
    #[test]
    fn editor_front_wires_zoom_and_drag_out() {
        let tsx = include_str!("../../src/editor.tsx");
        let css = include_str!("../../src/editor.css");
        let catalog = include_str!("../../src/i18n.ts");
        assert!(tsx.contains("{t.editor.drag}"), "foot handle Glisser");
        assert!(tsx.contains("{t.editor.fit}"), "Ajuster fits the capture in the area");
        for value in ["drag: \"Glisser\"", "fit: \"Ajuster\"", "drag: \"Drag\"", "fit: \"Fit\""] {
            assert!(catalog.contains(value), "catalogue {value}");
        }
        assert!(
            tsx.contains("from \"./zoom\"") || tsx.contains("from './zoom'"),
            "view zoom lives in src/zoom.ts"
        );
        assert!(tsx.contains("drag_annotated"), "Glisser invokes drag_annotated");
        assert!(tsx.contains("dragme"), "the handle is .dragme (App §03)");
        assert!(
            !tsx.contains("drag_committed"),
            "drag_committed drags the original capture"
        );
        assert!(
            !tsx.contains("start_drag_out"),
            "start_drag_out is the Banc probe PNG"
        );
        assert!(
            !tsx.contains("setDragImage"),
            "the thumbnail that follows the cursor is the system's"
        );
        assert!(css.contains(".dragme.on"), "plasma during the gesture");
        assert!(
            css.contains("--ns-plasma-soft") && css.contains("--ns-plasma-line"),
            ".dragme.on uses --ns-plasma-soft / --ns-plasma-line"
        );
    }

    fn work(x: i32, y: i32, width: u32, height: u32) -> WorkArea {
        WorkArea {
            x,
            y,
            width,
            height,
        }
    }

    /// The editor opens at a FIXED client of 1100 × 750 logical px of the pointer's screen
    /// (× that screen's scale), centred in its work area, bounded to the work area minus the
    /// chrome. Swept and declared bounds (expected values written by hand):
    ///
    /// - scales 1, 1.25, 1.5, 2 on work areas large enough not to bind (1.25 pins the rounding:
    ///   750 × 1.25 = 937.5 → 938);
    /// - a 1024 × 700 logical work area at scales 1, 1.5, 2 (both sides bound);
    /// - a 1280 × 680 work area at scale 1 (only the height binds).
    ///
    /// Captures 400 × 300, 1920 × 1080 and 3840 × 2160 are not an input any more: neither
    /// `editor_frame` nor `open` takes a capture size (signature guarded below), and
    /// `raise_editor_from` in session.rs hands none of them to `editor::open` (guarded there,
    /// swept over those three captures). A capture-dependent term added inside `editor_frame`
    /// would have nothing to read.
    #[test]
    fn editor_frame_is_1100_by_750_logical_at_the_scale_of_its_screen() {
        // (work area, scale, chrome) → expected frame, all hand-computed.
        let table: [(WorkArea, f64, (u32, u32), EditorFrame); 4] = [
            // 1100 × 750, outer 1116 × 789: x = -1920 + (1920 - 1116) / 2, y = (1040 - 789) / 2.
            (
                work(-1920, 0, 1920, 1040),
                1.0,
                (16, 39),
                EditorFrame { x: -1518, y: 125, width: 1100, height: 750 },
            ),
            // 1375 × 938, outer 1395 × 986: x = (1920 - 1395) / 2, y = (1020 - 986) / 2.
            (
                work(0, 0, 1920, 1020),
                1.25,
                (20, 48),
                EditorFrame { x: 262, y: 17, width: 1375, height: 938 },
            ),
            // 1650 × 1125, outer 1674 × 1183: x = (2560 - 1674) / 2, y = (1368 - 1183) / 2.
            (
                work(0, 0, 2560, 1368),
                1.5,
                (24, 58),
                EditorFrame { x: 443, y: 92, width: 1650, height: 1125 },
            ),
            // 2200 × 1500, outer 2232 × 1578: x = 2560 + (3840 - 2232) / 2, y = -200 + (2064 - 1578) / 2.
            (
                work(2560, -200, 3840, 2064),
                2.0,
                (32, 78),
                EditorFrame { x: 3364, y: 43, width: 2200, height: 1500 },
            ),
        ];
        for (area, scale, chrome, expected) in table {
            assert_eq!(
                editor_frame(area, scale, chrome),
                Some(expected),
                "a {area:?} screen at {scale} opens the editor at 1100 × 750 logical, centred"
            );
        }
    }

    /// Small screen: a 1024 × 700 logical work area at scales 1, 1.5, 2 — the window, chrome
    /// included, takes the whole work area and never more. Plus a 1280 × 680 work area at
    /// scale 1, where only the height binds. Expected values written by hand.
    #[test]
    fn editor_frame_is_bounded_to_a_small_work_area() {
        let table: [(WorkArea, f64, (u32, u32), EditorFrame); 4] = [
            // room 1008 × 661 < 1100 × 750.
            (
                work(0, 0, 1024, 700),
                1.0,
                (16, 39),
                EditorFrame { x: 0, y: 0, width: 1008, height: 661 },
            ),
            // room 1512 × 992 < 1650 × 1125.
            (
                work(-1536, 0, 1536, 1050),
                1.5,
                (24, 58),
                EditorFrame { x: -1536, y: 0, width: 1512, height: 992 },
            ),
            // room 2016 × 1322 < 2200 × 1500.
            (
                work(2560, 40, 2048, 1400),
                2.0,
                (32, 78),
                EditorFrame { x: 2560, y: 40, width: 2016, height: 1322 },
            ),
            // room 1264 × 641: the width keeps 1100, the height binds; x = (1280 - 1116) / 2.
            (
                work(0, 0, 1280, 680),
                1.0,
                (16, 39),
                EditorFrame { x: 82, y: 0, width: 1100, height: 641 },
            ),
        ];
        for (area, scale, chrome, expected) in table {
            assert_eq!(
                editor_frame(area, scale, chrome),
                Some(expected),
                "a {area:?} screen at {scale} bounds the editor to its work area"
            );
        }
    }

    /// Unreadable screen: the editor opens at 1100 × 750 logical, position left to the OS.
    #[test]
    fn the_fallback_opening_is_1100_by_750_logical() {
        assert_eq!(fallback_size(), LogicalSize::new(1100.0, 750.0));
        let open = fn_block(prod_source(), "open");
        let fallback = open
            .split("} else {")
            .nth(1)
            .unwrap_or_else(|| panic!("open must keep a fallback branch:\n{open}"));
        let fallback = &fallback[..fallback.find(".show()").unwrap_or(fallback.len())];
        assert!(
            fallback.contains("Size::Logical(fallback_size())"),
            "the fallback sizes the editor at fallback_size():\n{fallback}"
        );
        assert!(
            !fallback.contains("set_position("),
            "the fallback leaves the position to the OS:\n{fallback}"
        );
        assert!(
            !fallback.contains("scale_factor()") && !fallback.contains(".clamp("),
            "the fallback no longer derives its size from the capture:\n{fallback}"
        );
    }

    /// The capture size is no input of the frame: `editor_frame` takes the screen and the
    /// chrome, `open` takes no size at all. The dead bounds of the old capture-sized frame
    /// (480 / 320 / 1600 / 1000) are gone from the production source.
    #[test]
    fn the_editor_frame_never_reads_the_capture_size() {
        let prod = prod_source();
        let params = |name: &str| -> Vec<String> {
            let body = fn_block(prod, name);
            let open = body.find('(').expect("parameter list");
            let close = body.find(") ->").expect("parameter list closes before the return type");
            // Un type tuple `(u32, u32)` se coupe aussi aux virgules : seul un morceau qui porte
            // `:` nomme un paramètre.
            body[open + 1..close]
                .split(',')
                .filter(|part| part.contains(':'))
                .map(|part| part.trim().split(':').next().unwrap_or("").trim().to_string())
                .filter(|name| !name.is_empty())
                .collect()
        };
        assert_eq!(params("editor_frame"), ["work", "scale", "chrome"]);
        assert_eq!(params("open"), ["app", "label", "title", "opening"]);
        for dead in [
            "480.0",
            "320.0",
            "1600.0",
            "1000.0",
            "capture_width",
            "capture_height",
            "physical_width",
            "physical_height",
        ] {
            assert!(
                !prod.contains(dead),
                "{dead}: the capture-sized frame is gone, its bounds with it"
            );
        }
    }

    /// Point 2: the window, frame included, never leaves the work area — a small screen at a
    /// high scale clamps the client to the work area minus the chrome.
    #[test]
    fn editor_frame_never_spills_out_of_the_work_area() {
        let cases = [
            (work(0, 0, 1280, 680), 1.5, (24, 58)),
            (work(-1920, -200, 1920, 1040), 1.0, (16, 39)),
            (work(2560, 0, 1600, 860), 2.0, (32, 78)),
            (work(0, 0, 1920, 1040), 1.0, (16, 39)),
        ];
        for (area, scale, (cx, cy)) in cases {
            let frame = editor_frame(area, scale, (cx, cy))
                .unwrap_or_else(|| panic!("{area:?} at {scale} places the editor"));
            let right = i64::from(frame.x) + i64::from(frame.width) + i64::from(cx);
            let bottom = i64::from(frame.y) + i64::from(frame.height) + i64::from(cy);
            assert!(frame.x >= area.x && frame.y >= area.y, "{frame:?} left of / above {area:?}");
            assert!(
                right <= i64::from(area.x) + i64::from(area.width),
                "{frame:?} + chrome spills right of {area:?}"
            );
            assert!(
                bottom <= i64::from(area.y) + i64::from(area.height),
                "{frame:?} + chrome spills below {area:?}"
            );
        }
        let tight = editor_frame(work(0, 0, 1280, 680), 1.5, (24, 58)).unwrap();
        assert_eq!(
            (tight.width, tight.height),
            (1256, 622),
            "clamped to the work area minus the chrome, not to the whole screen"
        );
    }

    /// Point 3: the outer window is centred in the work area, left / above the primary too.
    #[test]
    fn editor_frame_centres_the_window_in_the_work_area() {
        let left = editor_frame(work(-1920, 0, 1920, 1040), 1.0, (16, 39)).unwrap();
        // client 1100 × 750, outer 1116 × 789.
        assert_eq!(
            left,
            EditorFrame {
                x: -1920 + (1920 - 1116) / 2,
                y: (1040 - 789) / 2,
                width: 1100,
                height: 750,
            }
        );
        let right = editor_frame(work(2560, 200, 1600, 860), 1.25, (20, 48)).unwrap();
        // logical 1100 × 750 → client 1375 × 938, height bound to 860 - 48 = 812;
        // outer 1395 × 860.
        assert_eq!(
            right,
            EditorFrame {
                x: 2560 + (1600 - 1395) / 2,
                y: 200,
                width: 1375,
                height: 812,
            }
        );
    }

    /// Point 4: an unusable screen gives no frame — the opening falls back to the OS.
    #[test]
    fn editor_frame_is_none_without_a_usable_screen() {
        let fine = work(0, 0, 1920, 1040);
        assert!(editor_frame(fine, 1.0, (16, 39)).is_some());
        assert_eq!(editor_frame(work(0, 0, 0, 1040), 1.0, (16, 39)), None);
        assert_eq!(editor_frame(work(0, 0, 1920, 0), 1.0, (16, 39)), None);
        for scale in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                editor_frame(fine, scale, (16, 39)),
                None,
                "scale {scale} is not a screen scale"
            );
        }
        assert_eq!(
            editor_frame(work(0, 0, 10, 10), 1.0, (16, 39)),
            None,
            "a work area smaller than the chrome leaves no client"
        );
    }

    /// The opening is a closed choice: only an explicit one forces the foreground. Swept over
    /// both values with an exhaustive match — a third value would not compile here until its
    /// answer is written down.
    #[test]
    fn only_an_explicit_opening_forces_the_foreground() {
        for opening in [EditorOpening::Explicit, EditorOpening::Automatic] {
            let expected = match opening {
                EditorOpening::Explicit => true,
                EditorOpening::Automatic => false,
            };
            assert_eq!(
                opening.forces_foreground(),
                expected,
                "{opening:?}: Annoter comes ahead, the after-capture opening keeps its focus"
            );
        }
    }

    /// `open` shows the window, then — explicit opening only — brings it ahead through the
    /// Win32 gesture, then asks the focus once, for both openings (the automatic one keeps
    /// exactly that call).
    #[test]
    fn open_brings_an_explicit_editor_ahead_between_show_and_focus() {
        let prod = prod_source();
        let open = fn_block(prod, "open");
        let show = open
            .find(".show()")
            .unwrap_or_else(|| panic!("open must show the editor:\n{open}"));
        let gate = open
            .find("if opening.forces_foreground()")
            .unwrap_or_else(|| panic!("the gesture must be gated by the opening:\n{open}"));
        let gesture = open
            .find("bring_ahead(&window)")
            .unwrap_or_else(|| panic!("open must bring an explicit editor ahead:\n{open}"));
        let focus = open
            .find(".set_focus()")
            .unwrap_or_else(|| panic!("open must ask the focus:\n{open}"));
        assert!(
            show < gate && gate < gesture && gesture < focus,
            "show, then the gated gesture, then the focus:\n{open}"
        );
        assert_eq!(
            open.matches("bring_ahead(").count(),
            1,
            "one gesture, under the gate:\n{open}"
        );
        assert_eq!(
            open.matches(".set_focus()").count(),
            1,
            "one focus call, the same for both openings:\n{open}"
        );
        let ahead = fn_block(prod, "bring_ahead");
        assert!(
            ahead.contains("novashot_windows::bring_to_foreground(hwnd.0 as isize)"),
            "the gesture is the attach / SetForegroundWindow / detach of novashot-windows:\n{ahead}"
        );
    }

    /// Points 1, 4 and 5: `open` reads the pointer's screen at the opening, positions on it
    /// before sizing, and falls back to 1100 × 750 logical when the screen cannot be read.
    #[test]
    fn open_places_the_editor_on_the_pointer_screen() {
        let prod = prod_source();
        let pointer = fn_block(prod, "pointer_screen");
        assert!(
            pointer.contains("monitor_at_cursor()"),
            "the screen is the one under the pointer:\n{pointer}"
        );
        assert!(
            pointer.contains("work_area_at("),
            "bounded by its work area (rcWork):\n{pointer}"
        );
        let open = fn_block(prod, "open");
        assert!(open.contains("pointer_screen()"), "open reads the pointer's screen:\n{open}");
        assert!(open.contains("editor_frame("), "open sizes through editor_frame:\n{open}");
        let first_position = open
            .find("set_position(")
            .unwrap_or_else(|| panic!("open must position the editor:\n{open}"));
        let physical_size = open
            .find("Size::Physical(")
            .unwrap_or_else(|| panic!("open must size the client in physical px:\n{open}"));
        let last_position = open.rfind("set_position(").expect("position");
        assert!(
            first_position < physical_size && physical_size < last_position,
            "position on the screen, then size, then the final position:\n{open}"
        );
        assert!(
            open.contains("Size::Logical(fallback_size())"),
            "the fallback opens at 1100 × 750 logical:\n{open}"
        );
        // Point 4: the window is moved onto the screen only once that screen is known to give
        // a frame — the fallback must find it where the OS put it, not at the work area origin.
        let usable = open
            .find("editor_frame(work, scale, (0, 0))")
            .unwrap_or_else(|| panic!("open must check the screen gives a frame first:\n{open}"));
        assert!(
            usable < first_position,
            "the usability check comes before the window is moved:\n{open}"
        );
    }

    fn fn_block<'a>(src: &'a str, name: &str) -> &'a str {
        let needle = format!("fn {name}");
        let start = src
            .find(&needle)
            .unwrap_or_else(|| panic!("{name} missing"));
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
