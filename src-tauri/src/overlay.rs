//! Runtime overlay webviews (labels `overlay-<k>`, one per monitor). Not declared in
//! `tauri.conf.json`: they are created at runtime and reconciled at each Alt+S.

use serde::Serialize;
use tauri::{
    AppHandle, Manager, PhysicalPosition, PhysicalSize, Position, Runtime, Size, WebviewUrl,
    WebviewWindowBuilder,
};

/// Label prefix of every overlay window. `main` and `widget` never carry it.
pub const LABEL_PREFIX: &str = "overlay-";

/// Label of the overlay covering monitor `k` (index of the placement list).
/// There is no upper bound: `capabilities/default.json` covers `overlay-*`, a pattern
/// verified at runtime on 2026-08-23 (a core command is refused on an overlay when the
/// pattern is absent, and accepted on `overlay-1` / `overlay-2` when it is there).
pub fn overlay_label(k: usize) -> String {
    format!("{LABEL_PREFIX}{k}")
}

/// Index of the overlay carrying `label`. `None` for `main`, `widget`, the phase 1 bare
/// label, and anything whose suffix is not a decimal index.
pub fn label_index(label: &str) -> Option<usize> {
    let index = label.strip_prefix(LABEL_PREFIX)?;
    if index.is_empty() || !index.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    index.parse().ok()
}

/// True only for `overlay-<digits>`: `main`, `widget` and the phase 1 bare label are out.
pub fn is_overlay_label(label: &str) -> bool {
    label_index(label).is_some()
}

/// Overlay windows to create, reuse and hide to cover `target` monitors.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reconciliation {
    pub create: Vec<String>,
    pub reuse: Vec<String>,
    pub hide: Vec<String>,
}

/// Plan the overlay set for `target` monitors from the windows that already exist.
/// Windows that are not overlays are left alone: the plan never hides `main` or `widget`.
pub fn reconcile(existing: &[String], target: usize) -> Reconciliation {
    let mut plan = Reconciliation::default();
    for k in 0..target {
        let label = overlay_label(k);
        if existing.iter().any(|found| *found == label) {
            plan.reuse.push(label);
        } else {
            plan.create.push(label);
        }
    }
    for label in existing {
        if !is_overlay_label(label) {
            continue;
        }
        if !plan.reuse.contains(label) {
            plan.hide.push(label.clone());
        }
    }
    plan
}

/// Physical bounds of one monitor, origin at the virtual-desktop top-left.
/// Serialized to the overlay so the front can convert local px to virtual px.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct OverlayBounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

fn overlay_builder<'a, R: Runtime>(
    app: &'a AppHandle<R>,
    label: &str,
) -> WebviewWindowBuilder<'a, R, AppHandle<R>> {
    WebviewWindowBuilder::new(
        app,
        label,
        WebviewUrl::App("index.html?surface=overlay".into()),
    )
    .additional_browser_args(crate::platform::WEBVIEW_BROWSER_ARGS)
    .title("NovaShot")
    .decorations(false)
    .always_on_top(true)
    .resizable(false)
    .skip_taskbar(true)
    .shadow(false)
    .visible(false)
    .focused(false)
}

fn apply_overlay_chrome<R: Runtime>(window: &tauri::WebviewWindow<R>) {
    #[cfg(windows)]
    {
        if let Ok(hwnd) = window.hwnd() {
            novashot_windows::disable_transitions(hwnd.0 as isize);
        }
    }
    crate::exclusion::apply(window);
}

/// Put `window` back at the head of the topmost band, behind its show.
///
/// Les overlays sont réutilisés : construits « toujours au-dessus », montrés sans activation,
/// ils gardent leur rang, et une fenêtre « toujours au-dessus » d'une autre application levée
/// depuis resterait devant eux. La remontée est POSTÉE sur la boucle, qui possède la fenêtre,
/// dans la même file que l'affichage et derrière lui ; elle n'est jamais attendue — l'appui ne
/// s'arrête pas sur la boucle (postmortem 2026-09-14).
fn raise_on_top<R: Runtime>(app: &AppHandle<R>, window: &tauri::WebviewWindow<R>) {
    #[cfg(windows)]
    {
        // Le handle est lu DANS la tâche, sur la boucle : aucun aller-retour depuis ce fil.
        let window = window.clone();
        let _ = app.run_on_main_thread(move || {
            if let Ok(hwnd) = window.hwnd() {
                let bits = hwnd.0 as isize;
                let _ = novashot_windows::raise_topmost(bits);
            }
        });
    }
    #[cfg(not(windows))]
    {
        let _ = (app, window);
    }
}

/// Attach one hidden overlay per listed monitor, already at its physical bounds.
pub fn prewarm<R: Runtime>(app: &AppHandle<R>) {
    #[cfg(windows)]
    {
        match novashot_windows::WindowsCapture::placements() {
            Ok(listed) if !listed.is_empty() => {
                for (k, hit) in listed.iter().enumerate() {
                    prewarm_label(
                        app,
                        &overlay_label(k),
                        Some(OverlayBounds {
                            x: hit.x,
                            y: hit.y,
                            width: hit.width,
                            height: hit.height,
                        }),
                    );
                }
            }
            _ => prewarm_label(app, &overlay_label(0), None),
        }
    }
    #[cfg(not(windows))]
    {
        prewarm_label(app, &overlay_label(0), None);
    }
}

fn prewarm_label<R: Runtime>(app: &AppHandle<R>, label: &str, bounds: Option<OverlayBounds>) {
    if app.get_webview_window(label).is_some() {
        return;
    }
    let Ok(window) = overlay_builder(app, label).build() else {
        return;
    };
    if let Some(m) = bounds {
        let _ = window.set_position(Position::Physical(PhysicalPosition::new(m.x, m.y)));
        let _ = window.set_size(Size::Physical(PhysicalSize::new(m.width, m.height)));
    }
    apply_overlay_chrome(&window);
}

/// Reconcile the overlays with `bounds`: one frameless always-on-top window per monitor,
/// placed and sized in physical pixels — never Tauri's full-screen mode. Surplus overlays
/// are hidden. `focus` is the index that must take the keyboard, so Esc answers at once.
/// Every capture must already be frozen when this runs.
pub fn open_all<R: Runtime>(
    app: &AppHandle<R>,
    bounds: &[OverlayBounds],
    focus: usize,
) -> Result<(), String> {
    let existing: Vec<String> = app.webview_windows().keys().cloned().collect();
    let plan = reconcile(&existing, bounds.len());

    for label in &plan.hide {
        if let Some(window) = app.get_webview_window(label) {
            let _ = window.hide();
        }
    }
    for label in &plan.create {
        let created = overlay_builder(app, label)
            .build()
            .map_err(|err| err.to_string())?;
        apply_overlay_chrome(&created);
    }

    for (k, monitor) in bounds.iter().enumerate() {
        let label = overlay_label(k);
        let window = app
            .get_webview_window(&label)
            .ok_or_else(|| format!("{label} missing"))?;
        window
            .set_position(Position::Physical(PhysicalPosition::new(
                monitor.x, monitor.y,
            )))
            .map_err(|err| err.to_string())?;
        window
            .set_size(Size::Physical(PhysicalSize::new(
                monitor.width,
                monitor.height,
            )))
            .map_err(|err| err.to_string())?;
        apply_overlay_chrome(&window);
        window.show().map_err(|err| err.to_string())?;
        raise_on_top(app, &window);
    }

    let focused = overlay_label(focus.min(bounds.len().saturating_sub(1)));
    if let Some(window) = app.get_webview_window(&focused) {
        let _ = window.set_focus();
    }
    Ok(())
}

/// Hide every overlay. The webviews stay alive so the next Alt+S creates no window.
pub fn hide_all<R: Runtime>(app: &AppHandle<R>) {
    for (label, window) in app.webview_windows() {
        if is_overlay_label(&label) {
            let _ = window.hide();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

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

    #[test]
    fn overlay_labels_are_indexed_one_per_monitor() {
        assert_eq!(overlay_label(0), "overlay-0");
        assert_eq!(overlay_label(1), "overlay-1");
        assert_eq!(overlay_label(7), "overlay-7");
        assert_eq!(overlay_label(42), "overlay-42");
        assert!(is_overlay_label("overlay-0"));
        assert!(is_overlay_label("overlay-1"));
        assert!(
            is_overlay_label("overlay-42"),
            "no upper bound: the 43rd monitor is an overlay like any other"
        );
        assert!(
            !is_overlay_label("overlay"),
            "the phase 1 bare label is gone: a stale window must not pass as an overlay"
        );
        assert!(!is_overlay_label("main"));
        assert!(!is_overlay_label("widget"));
    }

    #[test]
    fn label_index_is_the_inverse_of_overlay_label() {
        for k in [0usize, 1, 2, 7, 8, 42, 1000] {
            assert_eq!(
                label_index(&overlay_label(k)),
                Some(k),
                "overlay-{k} must resolve back to index {k}"
            );
        }
        for foreign in ["main", "widget", "overlay", "overlay-", "overlay-x", "overlay-1x", ""] {
            assert_eq!(
                label_index(foreign),
                None,
                "{foreign} is not an overlay label"
            );
        }
    }

    #[test]
    fn capability_covers_every_overlay_label_by_pattern() {
        let capability: serde_json::Value =
            serde_json::from_str(include_str!("../capabilities/default.json"))
                .expect("capabilities/default.json must parse");
        let windows: Vec<String> = capability["windows"]
            .as_array()
            .expect("windows array")
            .iter()
            .map(|value| value.as_str().expect("string label").to_string())
            .collect();

        let overlay_entries: Vec<&String> = windows
            .iter()
            .filter(|entry| entry.starts_with(LABEL_PREFIX) || *entry == "overlay")
            .collect();
        assert_eq!(
            overlay_entries.len(),
            1,
            "exactly one overlay entry: the glob, never an enumeration, got {overlay_entries:?}"
        );
        let pattern = overlay_entries[0];
        assert_eq!(
            pattern,
            &format!("{LABEL_PREFIX}*"),
            "the capability must carry the overlay-* pattern (runtime-proven 2026-08-23)"
        );

        // Le code peut produire un label pour un index quelconque : le motif doit tous les couvrir.
        for k in [0usize, 1, 2, 7, 8, 42, 1000] {
            assert!(
                glob_matches(pattern, &overlay_label(k)),
                "{pattern} does not cover {}: its plugin invokes would be refused",
                overlay_label(k)
            );
        }
        assert!(
            !glob_matches(pattern, "main") && !glob_matches(pattern, "widget"),
            "the overlay pattern must not swallow main or widget"
        );
        for kept in ["main", "widget"] {
            assert!(
                windows.contains(&kept.to_string()),
                "{kept} must keep its capability"
            );
        }
    }

    #[test]
    fn no_upper_bound_caps_the_overlay_count() {
        let prod = include_str!("overlay.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("prod");
        assert!(
            !prod.contains("MAX_OVERLAYS"),
            "the overlay-* capability lifts the cap: no monitor may be dropped"
        );
        assert!(
            !prod.contains("bounded_count"),
            "no truncation of the monitor list"
        );
        // Campagne de mutation M51 : un plafond peut revenir sans l'un de ces deux noms.
        // `.take(` en est la forme naturelle, et aucune n'est légitime dans ce fichier.
        assert!(
            !prod.contains(".take("),
            "a numeric cap on the overlay loop drops monitors as surely as MAX_OVERLAYS did"
        );
        let plan = reconcile(&[], 12);
        assert_eq!(
            plan.create.len(),
            12,
            "12 monitors ask for 12 overlays, not 8"
        );
        assert_eq!(plan.create.last().map(String::as_str), Some("overlay-11"));
    }

    #[test]
    fn reconcile_creates_the_missing_overlays_when_a_monitor_is_added() {
        let plan = reconcile(&labels(&["overlay-0"]), 3);

        assert_eq!(plan.reuse, labels(&["overlay-0"]));
        assert_eq!(plan.create, labels(&["overlay-1", "overlay-2"]));
        assert!(plan.hide.is_empty(), "nothing to hide when N grows");
    }

    #[test]
    fn reconcile_hides_the_extra_overlays_when_a_monitor_is_removed() {
        let plan = reconcile(&labels(&["overlay-0", "overlay-1", "overlay-2"]), 1);

        assert_eq!(plan.reuse, labels(&["overlay-0"]));
        assert!(plan.create.is_empty());
        assert_eq!(
            plan.hide,
            labels(&["overlay-1", "overlay-2"]),
            "the surplus overlays are hidden, never destroyed (PR #12)"
        );
    }

    #[test]
    fn reconcile_reuses_everything_when_the_count_is_stable() {
        let plan = reconcile(&labels(&["overlay-0", "overlay-1"]), 2);

        assert_eq!(plan.reuse, labels(&["overlay-0", "overlay-1"]));
        assert!(plan.create.is_empty());
        assert!(plan.hide.is_empty());
    }

    #[test]
    fn reconcile_never_touches_main_or_widget() {
        let plan = reconcile(&labels(&["main", "widget", "overlay-0", "overlay-1"]), 1);

        assert_eq!(plan.reuse, labels(&["overlay-0"]));
        assert_eq!(
            plan.hide,
            labels(&["overlay-1"]),
            "only overlay-* windows may be hidden by the reconciliation"
        );
        for kept in ["main", "widget"] {
            assert!(!plan.hide.contains(&kept.to_string()));
            assert!(!plan.create.contains(&kept.to_string()));
            assert!(!plan.reuse.contains(&kept.to_string()));
        }
    }

    #[test]
    fn reconcile_with_zero_monitors_hides_every_overlay() {
        let plan = reconcile(&labels(&["overlay-0", "overlay-1"]), 0);

        assert!(plan.reuse.is_empty());
        assert!(plan.create.is_empty());
        assert_eq!(plan.hide, labels(&["overlay-0", "overlay-1"]));
    }

    #[test]
    fn overlay_surfaces_have_no_plasma_on_captured_pixels() {
        let tsx = include_str!("../../src/overlay.tsx");
        let css = include_str!("../../src/overlay.css");
        for hay in [tsx, css] {
            assert!(
                !hay.contains("--ns-plasma"),
                "plasma token must not tint captured pixels"
            );
            assert!(
                !hay.contains("#ff8a3d"),
                "plasma hex must not tint captured pixels"
            );
        }
        assert!(css.contains("--ns-veil"), "overlay veil must use --ns-veil");
        assert!(tsx.contains("cancel_session"));
    }

    #[test]
    fn overlay_zone_trace_uses_neutral_marquee_and_hud() {
        let tsx = include_str!("../../src/overlay.tsx");
        let css = include_str!("../../src/overlay.css");
        for hay in [tsx, css] {
            assert!(!hay.contains("--ns-plasma"));
            assert!(!hay.contains("#ff8a3d"));
        }
        assert!(tsx.contains("setPointerCapture"));
        assert!(tsx.contains("normalizeRect"));
        assert!(tsx.contains("isCommitSize"));
        assert!(tsx.contains("cancel_session"));
        assert!(
            tsx.contains("commit_zone"),
            "pointerup ≥2×2 must invoke commit_zone"
        );
        assert!(css.contains("--ns-marquee"));
        assert!(css.contains("--ns-hud-bg"));
        assert!(css.contains("--ns-hud-line"));
        assert!(css.contains("--ns-hud-text"));
        assert!(css.contains("box-shadow: 0 0 0 9999px var(--ns-veil)"));
        assert!(css.contains("outline: var(--ns-marquee-w) solid var(--ns-marquee)"));
        assert!(
            tsx.contains("overlay-frozen"),
            "reused overlay must reload the freeze via overlay-frozen"
        );
    }

    #[test]
    fn overlay_hides_instead_of_destroy() {
        let prod = include_str!("overlay.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("prod");
        assert!(
            prod.contains(".hide()"),
            "close must hide the overlay so the next Alt+S does not create a new window"
        );
        assert!(
            !prod.contains(".destroy()"),
            "destroying the overlay each time makes Windows animate a new frame"
        );
        assert!(
            prod.contains("disable_transitions") || prod.contains("TRANSITIONS"),
            "DWM window-open animation must be disabled on the overlay HWND"
        );
        assert!(
            prod.contains("prewarm") || prod.contains("fn ensure"),
            "overlay webview must exist before the first Alt+S"
        );
    }

    /// « Le plasma n'apparaît que sur la barre d'indication, jamais sur le bitmap gelé. »
    ///
    /// Le répertoire `src/` est balayé au RUNTIME, pas énuméré à la main : un fichier neuf qui
    /// teinterait l'overlay tomberait dans le décompte sans qu'on ait à penser à l'ajouter.
    /// Ce que la garde ne dit pas : dans quelle règle CSS de `hintbar.css` la teinte se pose —
    /// c'est `scripts/check-modes.mjs` qui l'épingle au segment actif.
    #[test]
    fn plasma_tints_only_the_indication_bar_stylesheet() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../src");
        let mut scanned: Vec<String> = Vec::new();
        let mut tinted: Vec<String> = Vec::new();
        for entry in std::fs::read_dir(&dir).expect("src/ must be readable") {
            let path = entry.expect("dir entry").path();
            if !path.is_file() {
                continue;
            }
            let Ok(source) = std::fs::read_to_string(&path) else {
                continue;
            };
            let name = path
                .file_name()
                .expect("file name")
                .to_string_lossy()
                .into_owned();
            scanned.push(name.clone());
            if source.contains("--ns-plasma") || source.contains("#ff8a3d") {
                tinted.push(name);
            }
        }
        scanned.sort();
        tinted.sort();

        assert!(
            scanned.contains(&"overlay.tsx".to_string())
                && scanned.contains(&"overlay.css".to_string())
                && scanned.contains(&"hintbar.css".to_string()),
            "the sweep must actually reach the overlay surfaces, got {scanned:?}"
        );
        assert_eq!(
            tinted,
            [
                "editor.css".to_string(),
                "hintbar.css".to_string(),
                "settings.css".to_string(),
                "stack.css".to_string(),
                "tokens.css".to_string(),
                "tools.ts".to_string(),
                "widget.module.css".to_string()
            ],
            "plasma is chrome: indication bar, widget, editor toolbar (.tbtn.on / active stroke), \
             settings group headings, stack newest-age, and the closed swatch list in tools.ts (#ff8a3d is pastille \
             2). It must not appear on overlay.tsx / overlay.css — that would tint what the user \
             is capturing"
        );
    }

    #[test]
    fn overlays_cover_their_monitor_by_physical_bounds_never_by_tauri_fullscreen() {
        let prod = include_str!("overlay.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("prod");
        assert!(
            !prod.contains("fullscreen") && !prod.contains("Fullscreen"),
            "spec 2.1 forbids Tauri fullscreen / Fullscreen::Borderless: one window per monitor, physical bounds"
        );
        assert!(
            prod.contains("PhysicalPosition") && prod.contains("PhysicalSize"),
            "each overlay is placed and sized in physical px"
        );
        assert!(prod.contains("decorations(false)"));
        assert!(
            prod.contains("fn open_all"),
            "one call must reconcile the N overlays"
        );
        assert!(
            prod.contains("fn hide_all"),
            "Esc must hide every overlay, not just the focused one"
        );
    }

    /// Body of `fn {name}` (identifier, not prefix) in the production part of this file.
    fn prod_fn(name: &str) -> &'static str {
        let prod = include_str!("overlay.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("prod");
        let needle = format!("fn {name}<");
        let start = prod
            .find(&needle)
            .unwrap_or_else(|| panic!("fn {name} is defined"));
        let open = start + prod[start..].find('{').expect("opening brace");
        let mut depth = 0i32;
        for (i, ch) in prod[open..].char_indices() {
            match ch {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return &prod[start..=open + i];
                    }
                }
                _ => {}
            }
        }
        panic!("fn {name}: unclosed block");
    }

    /// Point 7 — un overlay réutilisé peut être passé derrière une fenêtre « toujours
    /// au-dessus » levée depuis : chaque affichage le repose en tête de bande. La remontée est
    /// POSTÉE sur la boucle, derrière `show()`, et jamais attendue (postmortem 2026-09-14).
    ///
    /// Ce que la garde épingle : l'unique `.show()` de ce fichier est suivi, dans la boucle de
    /// `open_all`, de `raise_on_top(app, &window)`, qui poste `raise_topmost`. Ce qu'elle laisse
    /// dehors : que l'OS remette réellement l'overlay devant (banc) — la fonction native, elle,
    /// est prouvée sur de vraies fenêtres dans `novashot-windows`.
    #[test]
    fn every_overlay_show_is_followed_by_a_posted_raise() {
        let prod = include_str!("overlay.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("prod");
        assert_eq!(
            prod.matches(".show()").count(),
            1,
            "one place shows an overlay, so one place raises it"
        );
        let open_all = prod_fn("open_all");
        let show = open_all.find("window.show()").expect("open_all shows");
        let raise = open_all
            .find("raise_on_top(app, &window);")
            .expect("open_all raises each shown overlay");
        let loop_end = open_all
            .find("let focused")
            .expect("the focus follows the loop");
        assert!(
            show < raise && raise < loop_end,
            "each overlay is raised after its show, inside the loop, got:\n{open_all}"
        );
        let raise_on_top = prod_fn("raise_on_top");
        let posted = raise_on_top
            .find("app.run_on_main_thread(move ||")
            .expect("the raise is posted on the thread that owns the window");
        let native = raise_on_top
            .find("novashot_windows::raise_topmost(bits)")
            .expect("the raise asks the OS");
        assert!(posted < native, "the native call runs inside the posted task");
        for wait in [".recv(", "block_on", "join()", ".lock("] {
            assert!(
                !raise_on_top.contains(wait),
                "the press never waits on the main thread: no {wait} in raise_on_top"
            );
        }
    }
}

#[cfg(test)]
#[path = "overlay_lot2.rs"]
mod lot2;
