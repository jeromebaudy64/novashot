//! Which NovaShot windows leave the pixels of every capture (`WDA_EXCLUDEFROMCAPTURE`).
//!
//! La session WGC garde la dernière image arrivée : une image prise quand le widget ou un
//! overlay était à l'écran pourrait sinon être gelée à l'appui suivant. Overlays et widget
//! restent visibles à l'écran mais sortent de toute capture — la nôtre comme celle des autres
//! applications. L'éditeur, Réglages, la pile et `main` restent capturables : ce sont des
//! fenêtres que l'utilisateur peut vouloir capturer.

use tauri::{Runtime, WebviewWindow};

/// Every kind of NovaShot window, by its label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowKind {
    Main,
    Overlay,
    Widget,
    Editor,
    Settings,
    Stack,
}

/// The closed enumeration of the window kinds: [`kind_of`] only ever returns one of these.
pub const WINDOW_KINDS: [WindowKind; 6] = [
    WindowKind::Main,
    WindowKind::Overlay,
    WindowKind::Widget,
    WindowKind::Editor,
    WindowKind::Settings,
    WindowKind::Stack,
];

impl WindowKind {
    /// Whether `label` is a window of this kind.
    fn carries(self, label: &str) -> bool {
        match self {
            WindowKind::Main => label == "main",
            WindowKind::Overlay => crate::overlay::is_overlay_label(label),
            WindowKind::Widget => label == crate::widget::WIDGET_LABEL,
            WindowKind::Editor => crate::editor::is_editor_label(label),
            WindowKind::Settings => label == crate::settings::SETTINGS_LABEL,
            WindowKind::Stack => label == crate::stack::STACK_LABEL,
        }
    }
}

/// The kind of the window labelled `label`; `None` for a label NovaShot does not create.
pub fn kind_of(label: &str) -> Option<WindowKind> {
    WINDOW_KINDS.into_iter().find(|kind| kind.carries(label))
}

/// Whether windows of `kind` leave the pixels of every capture.
pub fn excluded_from_capture(kind: WindowKind) -> bool {
    // Match exhaustif, sans bras par défaut : une sorte ajoutée ne compile pas sans décision.
    match kind {
        WindowKind::Overlay | WindowKind::Widget => true,
        WindowKind::Main | WindowKind::Editor | WindowKind::Settings | WindowKind::Stack => false,
    }
}

/// Whether the window labelled `label` leaves the pixels of every capture. An unknown label
/// never does.
pub fn label_excluded(label: &str) -> bool {
    kind_of(label).is_some_and(excluded_from_capture)
}

/// Poses on `window` the capture exclusion its label calls for — call it before `show`.
///
/// L'affinité se pose depuis le fil principal, qui possède la fenêtre. `run_on_main_thread`
/// et `show` passent par la même file d'événements, dans l'ordre : l'exclusion précède
/// l'affichage. Un refus ou un Windows antérieur à 10 2004 laisse la fenêtre capturable, sans
/// jamais faire échouer l'ouverture (déclaré dans la spec de branche).
pub fn apply<R: Runtime>(window: &WebviewWindow<R>) {
    apply_with(window.label(), || {
        #[cfg(windows)]
        {
            let target = window.clone();
            let _ = window.run_on_main_thread(move || {
                if let Ok(hwnd) = target.hwnd() {
                    let _ = novashot_windows::exclude_from_capture(hwnd.0 as isize);
                }
            });
        }
    });
}

/// Runs `pose` — the native exclusion — only for a window whose label calls for it.
fn apply_with(label: &str, pose: impl FnOnce()) {
    if label_excluded(label) {
        pose();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Labels the app really produces for `kind`, from the constructors of each surface.
    fn sample_labels(kind: WindowKind) -> Vec<String> {
        match kind {
            WindowKind::Main => vec!["main".into()],
            WindowKind::Overlay => vec![
                crate::overlay::overlay_label(0),
                crate::overlay::overlay_label(2),
                crate::overlay::overlay_label(42),
            ],
            WindowKind::Widget => vec![crate::widget::WIDGET_LABEL.into()],
            WindowKind::Editor => vec![crate::editor::editor_label(1), crate::editor::editor_label(17)],
            WindowKind::Settings => vec![crate::settings::SETTINGS_LABEL.into()],
            WindowKind::Stack => vec![crate::stack::STACK_LABEL.into()],
        }
    }

    /// Point 10 — garde d'énumération fermée (`/forge:enum-guard`) : chaque sorte de fenêtre
    /// est classée exclue ou non. La table attendue est la décision du produit, écrite à la
    /// main — jamais dérivée de `excluded_from_capture`.
    #[test]
    fn every_window_kind_has_its_capture_exclusion() {
        let expected: [(WindowKind, bool); 6] = [
            (WindowKind::Main, false),
            (WindowKind::Overlay, true),
            (WindowKind::Widget, true),
            (WindowKind::Editor, false),
            (WindowKind::Settings, false),
            (WindowKind::Stack, false),
        ];
        assert_eq!(
            WINDOW_KINDS.len(),
            6,
            "a 7th window kind must be added to the expected table below, with its decision"
        );
        for kind in WINDOW_KINDS {
            let (_, want) = expected
                .iter()
                .find(|(listed, _)| *listed == kind)
                .unwrap_or_else(|| panic!("{kind:?} has no capture-exclusion decision"));
            assert_eq!(
                excluded_from_capture(kind),
                *want,
                "{kind:?}: overlays and widget leave every capture; editor, main, settings and \
                 stack never do"
            );
            for label in sample_labels(kind) {
                assert_eq!(kind_of(&label), Some(kind), "label {label} is a {kind:?}");
                assert_eq!(
                    label_excluded(&label),
                    *want,
                    "label {label} ({kind:?}) gets the decision of its kind"
                );
            }
        }
        for foreign in ["", "overlay", "overlay-", "overlay-x", "editor", "editor-", "Main", "widget-2"] {
            assert_eq!(kind_of(foreign), None, "{foreign:?} is not a NovaShot window");
            assert!(
                !label_excluded(foreign),
                "an unknown label is never excluded: {foreign:?}"
            );
        }
    }

    /// Point 13 bis — `apply` pose l'exclusion native sur les seules fenêtres que la table
    /// exclut : une fois par overlay ou widget, jamais pour l'éditeur, `main`, Réglages, la pile
    /// ni un label inconnu. Compte attendu écrit à la main. Le câblage `apply` →
    /// `apply_with(window.label(), …)` est gardé par le balayage des sources ci-dessous.
    #[test]
    fn apply_poses_the_native_exclusion_only_where_the_table_excludes() {
        let expected: [(WindowKind, usize); 6] = [
            (WindowKind::Main, 0),
            (WindowKind::Overlay, 1),
            (WindowKind::Widget, 1),
            (WindowKind::Editor, 0),
            (WindowKind::Settings, 0),
            (WindowKind::Stack, 0),
        ];
        for (kind, want) in expected {
            for label in sample_labels(kind) {
                let mut posed = 0;
                apply_with(&label, || posed += 1);
                assert_eq!(
                    posed, want,
                    "label {label} ({kind:?}): the native exclusion is posed {want} time(s)"
                );
            }
        }
        for foreign in ["", "overlay-x", "editor", "widget-2"] {
            let mut posed = 0;
            apply_with(foreign, || posed += 1);
            assert_eq!(posed, 0, "an unknown label {foreign:?} is never excluded");
        }
    }

    /// `src` without its `//` and `/* */` comments. The markers are spelled with `concat!` so
    /// that this file's own literals are not taken for comments.
    fn strip_comments(src: &str) -> String {
        let (line, open, close) = (concat!("/", "/"), concat!("/", "*"), concat!("*", "/"));
        let mut out = String::with_capacity(src.len());
        let mut rest = src;
        while !rest.is_empty() {
            if let Some(after) = rest.strip_prefix(line) {
                rest = after.find('\n').map_or("", |at| &after[at..]);
            } else if let Some(after) = rest.strip_prefix(open) {
                rest = after.find(close).map_or("", |at| &after[at + 2..]);
            } else {
                let ch = rest.chars().next().expect("non-empty");
                out.push(ch);
                rest = &rest[ch.len_utf8()..];
            }
        }
        out
    }

    /// Every `src/*.rs`, production text only, by file name: each `#[cfg(test)]` item skipped
    /// by structure (`platform::tests::production`), never cut at a marker — a test literal of
    /// another file (the builder sweep of `platform.rs`) is not a window. Comments removed.
    fn sources() -> Vec<(String, String)> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut sources: Vec<(String, String)> = std::fs::read_dir(&dir)
            .expect("src dir")
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
            .map(|path| {
                let name = path.file_name().expect("name").to_string_lossy().into_owned();
                let src = std::fs::read_to_string(&path).expect("read source");
                (name, strip_comments(&crate::platform::tests::production(&src)))
            })
            .collect();
        sources.sort();
        sources
    }

    /// Body of the first `fn {name}` (identifier, not prefix) of `src`.
    fn body_of<'a>(src: &'a str, name: &str) -> &'a str {
        let needle = format!("fn {name}");
        let mut from = 0;
        loop {
            let at = from + src[from..].find(&needle).unwrap_or_else(|| panic!("fn {name}"));
            let after = at + needle.len();
            if src[after..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                from = after;
                continue;
            }
            let open = at + src[at..].find('{').expect("{");
            let mut depth = 0i32;
            for (i, ch) in src[open..].char_indices() {
                match ch {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            return &src[open..=open + i];
                        }
                    }
                    _ => {}
                }
            }
            panic!("fn {name}: unclosed");
        }
    }

    /// Point 13 — chaque fenêtre que NovaShot construit est recensée, et l'exclusion n'est
    /// posée qu'aux deux sites qui la demandent, avant `show`. Balayage du dossier `src/`
    /// entier (une fenêtre ajoutée dans un fichier neuf rougit ici) ; tables écrites à la main.
    #[test]
    fn every_window_builder_is_classified_and_only_overlay_and_widget_exclude() {
        let builder = concat!("WebviewWindow", "Builder::new(");
        let applies = concat!("exclusion", "::apply(");
        let sources = sources();
        assert!(
            sources.len() >= 15,
            "the sweep reads the whole src/ folder, got {} files",
            sources.len()
        );
        let builders: Vec<(&str, usize)> = sources
            .iter()
            .map(|(name, src)| (name.as_str(), src.matches(builder).count()))
            .filter(|(_, count)| *count > 0)
            .collect();
        assert_eq!(
            builders,
            vec![
                ("editor.rs", 1),
                ("overlay.rs", 1),
                ("settings.rs", 1),
                ("stack.rs", 1),
                ("widget.rs", 1),
            ],
            "every window NovaShot builds has a WindowKind and a capture-exclusion decision: a \
             new builder site must be classified in exclusion.rs first"
        );
        let applying: Vec<&str> = sources
            .iter()
            .filter(|(_, src)| src.contains(applies))
            .map(|(name, _)| name.as_str())
            .collect();
        assert_eq!(
            applying,
            vec!["overlay.rs", "widget.rs"],
            "the exclusion is posed on overlays and on the widget, nowhere else"
        );
        let source = |file: &str| {
            sources
                .iter()
                .find(|(name, _)| name == file)
                .map(|(_, src)| src.as_str())
                .unwrap_or_else(|| panic!("{file}"))
        };
        assert!(
            !source("editor.rs").contains(concat!("exclusion", "::")),
            "the editor is never excluded from capture"
        );
        assert!(
            body_of(source("exclusion.rs"), "apply").contains(concat!("apply_with", "(window.label()")),
            "apply decides on the label of the window it was given"
        );

        let overlay = source("overlay.rs");
        assert!(
            body_of(overlay, "apply_overlay_chrome").contains(applies),
            "every overlay chrome pass poses the exclusion"
        );
        assert!(
            body_of(overlay, "prewarm_label").contains("apply_overlay_chrome("),
            "a prewarmed overlay gets its chrome (and its exclusion)"
        );
        let open_all = body_of(overlay, "open_all");
        let chrome = open_all
            .rfind("apply_overlay_chrome(&window)")
            .expect("open_all re-applies the chrome to each shown overlay");
        let show = open_all.find("window.show()").expect("open_all shows");
        assert!(chrome < show, "the exclusion is posed before the overlay is shown");
        assert!(
            open_all.contains("apply_overlay_chrome(&created)"),
            "a created overlay gets its chrome (and its exclusion)"
        );

        let widget_open = body_of(source("widget.rs"), "open");
        let excluded = widget_open
            .find(applies)
            .expect("widget::open poses the exclusion");
        let shown = widget_open.find("window.show()").expect("widget::open shows");
        assert!(excluded < shown, "the widget is excluded before it is shown");
    }
}
