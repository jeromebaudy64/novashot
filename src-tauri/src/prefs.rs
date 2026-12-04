//! User preferences: one JSON file in the app data dir, one [`Default`].

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use novashot_core::i18n::{text, Lang, Text};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, EventTarget, Manager, Runtime};
use tauri_plugin_dialog::DialogExt;

/// PNG (default) or JPEG. Quality is live only for JPEG.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageFormat {
    Png,
    Jpeg,
}

impl ImageFormat {
    /// Extension of a saved file, without the dot.
    pub fn extension(self) -> &'static str {
        match self {
            ImageFormat::Png => "png",
            ImageFormat::Jpeg => "jpg",
        }
    }
}

/// JPEG quality segment: Standard · Élevée · Maximale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JpegQuality {
    Standard,
    High,
    Max,
}

impl JpegQuality {
    /// JPEG quality factor of the segment: 80 · 90 · 100.
    pub fn factor(self) -> u8 {
        match self {
            JpegQuality::Standard => 80,
            JpegQuality::High => 90,
            JpegQuality::Max => 100,
        }
    }
}

/// `@1x` or the origin screen scale (default).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScaleMode {
    #[serde(rename = "1x")]
    OneX,
    #[serde(rename = "origin")]
    Origin,
}

/// Widget corner stored from 4.1 so 4.2 can mutate JSON. UI selector is 4.2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WidgetCorner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// What a capture commit must raise. The two bools are independent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AfterCapture {
    pub widget: bool,
    pub open_editor: bool,
}

/// Product preferences. [`Default`] is the unique constructor of the enumerated
/// factory values — `Réinitialiser` restores this, not an unnamed "usine".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub widget: bool,
    pub open_editor: bool,
    pub format: ImageFormat,
    pub quality: JpegQuality,
    pub scale: ScaleMode,
    pub corner: WidgetCorner,
    pub purge_days: u32,
    pub purge_enabled: bool,
    pub filename_pattern: String,
    pub save_dir: PathBuf,
    pub combo: String,
    pub auto_update_check: bool,
    #[serde(
        default = "os_language",
        serialize_with = "serialize_language",
        deserialize_with = "deserialize_language"
    )]
    pub language: Lang,
}

/// Locale name of the Windows display language; `None` when unreadable.
#[cfg(windows)]
fn ui_locale() -> Option<String> {
    novashot_windows::ui_locale_name()
}

#[cfg(not(windows))]
fn ui_locale() -> Option<String> {
    None
}

/// Language of a fresh install or of prefs without a readable choice: the Windows rule.
pub fn os_language() -> Lang {
    Lang::from_locale(ui_locale().as_deref())
}

fn serialize_language<S: serde::Serializer>(lang: &Lang, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(lang.code())
}

/// Any JSON value: a known code is kept, anything else takes the OS rule — an unknown
/// language never resets the other prefs.
fn deserialize_language<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Lang, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(value
        .as_str()
        .and_then(Lang::from_code)
        .unwrap_or_else(os_language))
}

impl Default for Prefs {
    fn default() -> Self {
        let prefs = Self {
            widget: true,
            open_editor: false,
            format: ImageFormat::Png,
            quality: JpegQuality::High,
            scale: ScaleMode::Origin,
            corner: WidgetCorner::BottomLeft,
            purge_days: 7,
            purge_enabled: true,
            filename_pattern: String::new(),
            save_dir: default_save_dir(&user_home()),
            combo: "Alt+S".into(),
            auto_update_check: true,
            language: os_language(),
        };
        Self {
            filename_pattern: default_pattern(prefs.language).into(),
            ..prefs
        }
    }
}

/// File name pattern of a user who never chose one, in `lang`.
pub fn default_pattern(lang: Lang) -> &'static str {
    text(lang, Text::FilenamePattern)
}

/// True for a pattern equal to the default of either language: such a pattern was never
/// chosen (an existing `prefs.json` carries the French default without any marker).
pub fn is_default_pattern(pattern: &str) -> bool {
    Lang::ALL.into_iter().any(|lang| pattern == default_pattern(lang))
}

/// `prefs` with a never-chosen pattern moved to the default of its language. A custom
/// pattern is never rewritten.
pub fn with_language_pattern(mut prefs: Prefs) -> Prefs {
    if is_default_pattern(&prefs.filename_pattern) {
        prefs.filename_pattern = default_pattern(prefs.language).into();
    }
    prefs
}

impl From<WidgetCorner> for novashot_core::Corner {
    fn from(value: WidgetCorner) -> Self {
        match value {
            WidgetCorner::TopLeft => Self::TopLeft,
            WidgetCorner::TopRight => Self::TopRight,
            WidgetCorner::BottomLeft => Self::BottomLeft,
            WidgetCorner::BottomRight => Self::BottomRight,
        }
    }
}

/// Fill `{date}` / `{heure}` and keep a file name Windows writes as given (no path
/// separator, no forbidden character, no reserved device name), extension of `format`.
pub fn filename_from_pattern(pattern: &str, date: &str, time: &str, format: ImageFormat) -> String {
    let stem = novashot_core::naming::pattern_stem(pattern, date, time);
    format!("{stem}.{}", format.extension())
}

/// Destination of a silent Enregistrer: `save_dir` / filled pattern.
pub fn silent_save_path(
    save_dir: &Path,
    pattern: &str,
    date: &str,
    time: &str,
    format: ImageFormat,
) -> PathBuf {
    save_dir.join(filename_from_pattern(pattern, date, time, format))
}

/// Quality segment is visible always, enabled only for JPEG.
pub fn quality_enabled(format: ImageFormat) -> bool {
    matches!(format, ImageFormat::Jpeg)
}

/// Post-capture actions from the two switches. Swept over the four bool pairs.
pub fn after_capture(prefs: &Prefs) -> AfterCapture {
    AfterCapture {
        widget: prefs.widget,
        open_editor: prefs.open_editor,
    }
}

/// `<home>/Pictures/NovaShot` — Windows user Images folder, never a macOS example.
pub fn default_save_dir(home: &Path) -> PathBuf {
    home.join("Pictures").join("NovaShot")
}

pub fn user_home() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
}

pub fn prefs_path(config_dir: &Path) -> PathBuf {
    config_dir.join("prefs.json")
}

pub fn load_from(config_dir: &Path) -> Prefs {
    match std::fs::read_to_string(prefs_path(config_dir)) {
        Ok(json) => with_language_pattern(serde_json::from_str(&json).unwrap_or_default()),
        Err(_) => Prefs::default(),
    }
}

pub fn save_to(config_dir: &Path, prefs: &Prefs) -> Result<(), String> {
    let path = prefs_path(config_dir);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    let json = serde_json::to_string_pretty(prefs).map_err(|err| err.to_string())?;
    std::fs::write(path, json).map_err(|err| err.to_string())
}

pub struct PrefsState(pub Mutex<Prefs>);

impl PrefsState {
    pub fn new() -> Self {
        Self(Mutex::new(Prefs::default()))
    }
}

fn config_dir<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
    app.path().app_config_dir().map_err(|err| err.to_string())
}

pub fn current<R: Runtime>(app: &AppHandle<R>) -> Prefs {
    app.state::<PrefsState>()
        .0
        .lock()
        .expect("prefs")
        .clone()
}

pub fn load_into<R: Runtime>(app: &AppHandle<R>) {
    if let Ok(dir) = config_dir(app) {
        *app.state::<PrefsState>().0.lock().expect("prefs") = load_from(&dir);
    }
}

#[tauri::command(rename = "prefs_snapshot")]
pub fn invoke_prefs_snapshot<R: Runtime>(app: AppHandle<R>) -> Prefs {
    current(&app)
}

#[tauri::command(rename = "prefs_defaults")]
pub fn invoke_prefs_defaults() -> Prefs {
    let prefs = Prefs::default();
    debug_assert!(!quality_enabled(prefs.format));
    prefs
}

/// What Enregistrer wrote, and why the asked combo is not in it, when it is not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    pub prefs: Prefs,
    pub refusal: Option<crate::hotkey::ComboRefusal>,
}

/// Writes `prefs` to `config_dir` once `apply` has put `prefs.combo` in force. The combo
/// written is the one the rebind kept: a refused combo never reaches `prefs.json`.
pub fn save_with(
    config_dir: &Path,
    mut prefs: Prefs,
    apply: impl FnOnce(&str) -> crate::hotkey::Rebind,
) -> Result<Saved, String> {
    prefs = with_language_pattern(prefs);
    let outcome = apply(&prefs.combo);
    prefs.combo = outcome.combo;
    save_to(config_dir, &prefs)?;
    Ok(Saved {
        prefs,
        refusal: outcome.refusal,
    })
}

/// What `save_prefs` answers: the prefs written, or the code of the refusal Réglages shows
/// (`taken`…) — the other prefs are written all the same, with the combo kept.
pub fn save_reply(saved: Saved) -> Result<Prefs, String> {
    match saved.refusal {
        Some(refusal) => Err(refusal.code().to_string()),
        None => Ok(saved.prefs),
    }
}

// ─────────────── Bascule de langue en direct ───────────────

/// Event each open webview receives when the interface language changes; payload: the code.
pub const LANGUAGE_EVENT: &str = "language-changed";

/// What a language switch touches. Production is [`AppLanguageSink`]; a mock proves the
/// switch reaches every window by its label.
pub trait LanguageSink {
    /// Labels of the open webview windows.
    fn open_windows(&self) -> Vec<String>;
    /// Title stamp of the editor `label`, when it is one.
    fn editor_stamp(&self, label: &str) -> Option<crate::editor::EditorStamp>;
    /// Tell the webview `label`, and it alone, the new language.
    fn emit_language(&self, label: &str, lang: Lang);
    /// Native title of the window `label`.
    fn set_title(&self, label: &str, title: &str);
    /// Notification-area menu in `lang`.
    fn rebuild_tray(&self, lang: Lang);
}

/// The language to switch to once prefs are saved; `None` when it did not change.
pub fn language_switch(before: Lang, after: Lang) -> Option<Lang> {
    (before != after).then_some(after)
}

/// Native title of the window `label` in `lang`; `None` for windows without a visible title
/// (main, widget, overlays) and for an editor whose stamp is unknown.
pub fn native_title(
    label: &str,
    lang: Lang,
    stamp: Option<&crate::editor::EditorStamp>,
) -> Option<String> {
    if label == crate::settings::SETTINGS_LABEL {
        return Some(text(lang, Text::SettingsTitle).to_string());
    }
    if label == crate::stack::STACK_LABEL {
        return Some(text(lang, Text::StackTitle).to_string());
    }
    if crate::editor::is_editor_label(label) {
        return stamp.map(|s| {
            crate::editor::editor_title(lang, &s.date, &s.time, s.width, s.height)
        });
    }
    None
}

/// Switch every open window to `lang` without a restart: targeted signal, native titles,
/// then the notification-area menu.
pub fn apply_language(sink: &impl LanguageSink, lang: Lang) {
    for label in sink.open_windows() {
        sink.emit_language(&label, lang);
        let stamp = sink.editor_stamp(&label);
        if let Some(title) = native_title(&label, lang, stamp.as_ref()) {
            sink.set_title(&label, &title);
        }
    }
    sink.rebuild_tray(lang);
}

/// The running app as a [`LanguageSink`].
pub struct AppLanguageSink<'a, R: Runtime>(pub &'a AppHandle<R>);

impl<R: Runtime> LanguageSink for AppLanguageSink<'_, R> {
    fn open_windows(&self) -> Vec<String> {
        self.0.webview_windows().into_keys().collect()
    }

    fn editor_stamp(&self, label: &str) -> Option<crate::editor::EditorStamp> {
        crate::session::editor_stamp(self.0, label)
    }

    fn emit_language(&self, label: &str, lang: Lang) {
        let _ = self.0.emit_to(EventTarget::webview_window(label), LANGUAGE_EVENT, lang.code());
    }

    fn set_title(&self, label: &str, title: &str) {
        if let Some(window) = self.0.get_webview_window(label) {
            let _ = window.set_title(title);
        }
    }

    fn rebuild_tray(&self, lang: Lang) {
        crate::tray::rebuild_menu(self.0, lang);
    }
}

// Async on purpose: the rebind waits on the global-shortcut plugin, which round-trips to the
// event-loop thread a sync command runs on (2026-09-14 release freeze). The language switch
// builds a menu and sets titles: off the event loop too.
#[tauri::command(rename = "save_prefs")]
pub async fn invoke_save_prefs<R: Runtime>(
    app: AppHandle<R>,
    prefs: Prefs,
) -> Result<Prefs, String> {
    let dir = config_dir(&app)?;
    let before = current(&app).language;
    let saved = save_with(&dir, prefs, |combo| crate::hotkey::apply_combo(&app, combo))?;
    *app.state::<PrefsState>().0.lock().expect("prefs") = saved.prefs.clone();
    if let Some(lang) = language_switch(before, saved.prefs.language) {
        apply_language(&AppLanguageSink(&app), lang);
    }
    save_reply(saved)
}

#[tauri::command(rename = "pick_save_dir")]
pub fn invoke_pick_save_dir<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    let handle = app.clone();
    app.dialog().file().pick_folder(move |folder| {
        if let Some(path) = folder {
            if let Ok(dir) = path.into_path() {
                let _ = handle.emit("save-dir-picked", dir.to_string_lossy().into_owned());
            }
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    /// Swept pairs: (widget, open_editor) ∈ {(true, false), (true, true),
    /// (false, true), (false, false)} — the closed product square, not a
    /// sample of bools.
    #[test]
    fn after_capture_enumerates_the_four_widget_editor_cases() {
        let cases = [
            (true, false),
            (true, true),
            (false, true),
            (false, false),
        ];
        for (widget, open_editor) in cases {
            let mut prefs = Prefs::default();
            prefs.widget = widget;
            prefs.open_editor = open_editor;
            assert_eq!(
                after_capture(&prefs),
                AfterCapture {
                    widget,
                    open_editor
                },
                "widget={widget} open_editor={open_editor}"
            );
        }
    }

    #[test]
    fn prefs_default_enumerates_the_product_defaults() {
        let prefs = Prefs::default();
        assert_eq!(prefs.widget, true, "Afficher le widget flottant ON");
        assert_eq!(prefs.open_editor, false, "Ouvrir l'éditeur après la capture OFF");
        assert_eq!(prefs.format, ImageFormat::Png, "PNG");
        assert_eq!(prefs.scale, ScaleMode::Origin, "Écran d'origine");
        assert_eq!(
            prefs.corner,
            WidgetCorner::BottomLeft,
            "coin field present from 4.1 so 4.2 can mutate JSON"
        );
        assert_eq!(prefs.purge_days, 7, "purge delay 7 days (UI in 4.3)");
        assert_eq!(
            prefs.filename_pattern,
            default_pattern(prefs.language),
            "a fresh install takes the default pattern of its language"
        );
        assert_eq!(
            prefs.save_dir,
            default_save_dir(&user_home()),
            "save dir is Pictures/NovaShot under the user profile"
        );
        assert_eq!(
            default_save_dir(Path::new(r"D:\Profiles\alex")),
            PathBuf::from(r"D:\Profiles\alex\Pictures\NovaShot"),
            "Windows: <home>/Pictures/NovaShot, never ~/Library/..."
        );
        assert_eq!(prefs.quality, JpegQuality::High);
        assert_eq!(prefs.purge_enabled, true);
        assert_eq!(prefs.combo, "Alt+S");
        assert_eq!(
            prefs.auto_update_check, true,
            "Vérifier automatiquement ON (opt-out)"
        );
    }

    #[test]
    fn auto_update_check_json_roundtrip_keeps_a_false_opt_out() {
        let mut prefs = Prefs::default();
        prefs.auto_update_check = false;
        let json = serde_json::to_string(&prefs).expect("serialize");
        assert!(
            json.contains("auto_update_check"),
            "JSON must name auto_update_check, got {json}"
        );
        let back: Prefs = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back.auto_update_check, false);
        assert_eq!(back, prefs);
    }

    #[test]
    fn missing_auto_update_check_in_old_json_falls_back_to_true() {
        let json = serde_json::json!({
            "widget": true,
            "open_editor": false,
            "format": "png",
            "quality": "high",
            "scale": "origin",
            "corner": "BottomLeft",
            "purge_days": 7,
            "purge_enabled": true,
            "filename_pattern": "Capture {date} à {heure}",
            "save_dir": r"D:\Profiles\alex\Pictures\NovaShot",
            "combo": "Alt+S"
        });
        let loaded: Prefs = serde_json::from_value(json).expect("old prefs JSON without the field");
        assert_eq!(
            loaded.auto_update_check, true,
            "missing auto_update_check must fall back to true via #[serde(default)]"
        );
    }

    #[test]
    fn reset_via_prefs_default_restores_auto_update_check_true() {
        let dir = unique_config_dir("auto-update-reset");
        let mut prefs = Prefs::default();
        prefs.auto_update_check = false;
        save_to(&dir, &prefs).expect("persist opt-out");
        assert_eq!(load_from(&dir).auto_update_check, false);
        save_to(&dir, &Prefs::default()).expect("Réinitialiser");
        assert_eq!(
            load_from(&dir).auto_update_check,
            true,
            "Réinitialiser / Prefs::default() ramène auto_update_check à true"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn should_check_updates_is_false_when_opted_out() {
        let mut prefs = Prefs::default();
        assert!(
            crate::updater::should_check_updates(&prefs),
            "default ON must check"
        );
        prefs.auto_update_check = false;
        assert!(
            !crate::updater::should_check_updates(&prefs),
            "setup and the 30 min tick must call should_check_updates, not a frozen true"
        );
        prefs.auto_update_check = true;
        assert!(crate::updater::should_check_updates(&prefs));
    }

    #[test]
    fn quality_is_disabled_for_png_and_enabled_for_jpeg() {
        assert_eq!(Prefs::default().format, ImageFormat::Png);
        assert!(
            !quality_enabled(ImageFormat::Png),
            "PNG: quality segment visible and disabled"
        );
        assert!(
            quality_enabled(ImageFormat::Jpeg),
            "JPEG: quality Standard · Élevée · Maximale is live"
        );
    }

    #[test]
    fn prefs_json_roundtrip_keeps_every_default() {
        let prefs = Prefs::default();
        let json = serde_json::to_string(&prefs).expect("serialize");
        let back: Prefs = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(prefs, back, "JSON and Prefs::default() are the same struct");
    }

    fn unique_config_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "novashot-prefs-{}-{}-{tag}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("temp config dir");
        dir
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

    /// File roundtrip, not serde-in-memory. A no-op `save_to` cannot hide behind
    /// `load_from`'s missing-file fallback: the fixture differs from Default.
    #[test]
    fn save_to_then_load_from_roundtrip_a_mutated_prefs_on_disk() {
        let dir = unique_config_dir("roundtrip");
        let mut prefs = Prefs::default();
        prefs.widget = false;
        prefs.open_editor = true;
        prefs.filename_pattern = "mutated-{date}".into();
        prefs.save_dir = PathBuf::from(r"D:\Profiles\alex\Pictures\Elsewhere");
        prefs.combo = "Control+Shift+S".into();
        save_to(&dir, &prefs).expect("save_to must write");
        let path = prefs_path(&dir);
        assert!(
            path.is_file(),
            "save_to must create prefs.json, got missing {path:?}"
        );
        let json = std::fs::read_to_string(&path).expect("prefs.json readable");
        assert!(
            json.contains("mutated-{date}"),
            "prefs.json must contain the mutated filename_pattern, got {json}"
        );
        let loaded = load_from(&dir);
        assert_eq!(
            loaded, prefs,
            "load_from must equal the Prefs save_to wrote, not Prefs::default()"
        );
        assert_ne!(
            loaded,
            Prefs::default(),
            "the roundtrip fixture must differ from Default so a no-op save_to cannot hide behind load_from's missing-file fallback"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Lot raccourci (2026-11-11), spec point 9: Enregistrer applies the combo through the
    /// rebind and never writes a combo the rebind refused — the kept one is written instead.
    #[test]
    fn save_with_applies_the_combo_and_never_writes_a_refused_one() {
        use crate::hotkey::{ComboRefusal, Rebind};
        let dir = unique_config_dir("save-with-refused");
        let mut prefs = Prefs::default();
        prefs.combo = "Control+Shift+X".into();
        let mut asked = Vec::new();
        let saved = save_with(&dir, prefs, |combo| {
            asked.push(combo.to_string());
            Rebind {
                combo: "Alt+S".into(),
                refusal: Some(ComboRefusal::Taken),
            }
        });
        assert_eq!(
            asked,
            vec!["Control+Shift+X".to_string()],
            "save_prefs must really apply prefs.combo (the set_hotkey future was never awaited)"
        );
        let saved = saved.expect("the other prefs are written");
        assert_eq!(saved.prefs.combo, "Alt+S");
        assert_eq!(saved.refusal, Some(ComboRefusal::Taken));
        assert_eq!(
            load_from(&dir).combo,
            "Alt+S",
            "a refused combo must never reach prefs.json"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Spec point 9: an accepted combo is applied, then written.
    #[test]
    fn save_with_writes_the_combo_the_rebind_kept() {
        use crate::hotkey::Rebind;
        let dir = unique_config_dir("save-with-accepted");
        let mut prefs = Prefs::default();
        prefs.combo = "Control+Shift+X".into();
        let mut asked = Vec::new();
        let saved = save_with(&dir, prefs, |combo| {
            asked.push(combo.to_string());
            Rebind {
                combo: combo.to_string(),
                refusal: None,
            }
        })
        .expect("saved");
        assert_eq!(asked, vec!["Control+Shift+X".to_string()]);
        assert_eq!(saved.refusal, None);
        assert_eq!(load_from(&dir).combo, "Control+Shift+X");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Spec point 11: `save_prefs` touches the global-shortcut plugin (through `apply_combo`),
    /// so it is an async command — a sync one runs on the event-loop thread (PR #34).
    #[test]
    fn save_prefs_applies_the_combo_from_an_async_command() {
        let prod = include_str!("prefs.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("prod");
        assert!(
            prod.contains("pub async fn invoke_save_prefs"),
            "save_prefs must be async: it waits on the global-shortcut plugin"
        );
        assert!(
            !prod.contains("pub fn invoke_save_prefs"),
            "save_prefs must not keep a sync (event-loop thread) variant"
        );
        let body = fn_block(prod, "invoke_save_prefs");
        assert!(
            body.contains("save_with(") && body.contains("crate::hotkey::apply_combo"),
            "save_prefs must save through save_with with the real rebind:\n{body}"
        );
        assert!(
            !body.contains("set_hotkey("),
            "an async command called without .await is a dropped future:\n{body}"
        );
        // Contre-passe de revue : la réponse de la commande EST celle de save_reply.
        assert_eq!(
            body.lines().rev().nth(1).map(str::trim),
            Some("save_reply(saved)"),
            "save_prefs must answer through save_reply (the refusal code reaches Réglages):\n{body}"
        );
    }

    /// Spec point 9: a refused combo makes `save_prefs` answer the refusal code Réglages shows
    /// (the other prefs are written all the same); an accepted one answers the prefs written.
    #[test]
    fn save_reply_answers_the_refusal_code() {
        use crate::hotkey::ComboRefusal;
        let prefs = Prefs::default();
        for (refusal, code) in [
            (ComboRefusal::Taken, "taken"),
            (ComboRefusal::CtrlAlt, "ctrl_alt"),
        ] {
            assert_eq!(
                save_reply(Saved {
                    prefs: prefs.clone(),
                    refusal: Some(refusal),
                }),
                Err(code.to_string()),
                "Terminé must learn why the combo was refused"
            );
        }
        assert_eq!(
            save_reply(Saved {
                prefs: prefs.clone(),
                refusal: None,
            }),
            Ok(prefs)
        );
    }

    #[test]
    fn save_to_then_load_from_keeps_prefs_default() {
        let dir = unique_config_dir("default");
        save_to(&dir, &Prefs::default()).expect("save_to must write");
        assert!(
            prefs_path(&dir).is_file(),
            "save_to must create prefs.json for Prefs::default()"
        );
        assert_eq!(
            load_from(&dir),
            Prefs::default(),
            "file roundtrip of Prefs::default(), not serde-in-memory"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pick_save_dir_opens_a_folder_dialog() {
        let prod = include_str!("prefs.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("prod");
        let body = fn_block(prod, "invoke_pick_save_dir");
        assert!(
            body.contains(".pick_folder("),
            "Choisir… must open a folder dialog via pick_folder, not pick_file:\n{body}"
        );
        assert!(
            !body.contains(".pick_file("),
            "Choisir… must not call pick_file:\n{body}"
        );
    }

    /// Swept: the four WidgetCorner variants map onto the four place::Corner
    /// variants, in `Corner::all` order. A mapping that pins BottomLeft on
    /// every arm would pass a sample of one.
    #[test]
    fn widget_corner_maps_onto_every_place_corner() {
        use novashot_core::Corner;
        let mapped = [
            WidgetCorner::TopLeft,
            WidgetCorner::TopRight,
            WidgetCorner::BottomLeft,
            WidgetCorner::BottomRight,
        ]
        .map(Corner::from);
        assert_eq!(
            mapped.as_slice(),
            Corner::all().as_slice(),
            "Prefs.corner must convert onto novashot_core::Corner so widget::open can pass it"
        );
        assert_eq!(
            Corner::from(WidgetCorner::BottomLeft),
            novashot_core::PRODUCT_CORNER,
            "the product default stays BottomLeft"
        );
    }

    /// Value: the silent-save name is the pattern with {date} / {heure}, plus
    /// `.png` when the pattern has no image extension. Path separators collapse
    /// to a file name so a motif cannot escape save_dir.
    #[test]
    fn filename_from_pattern_fills_date_and_time_and_stays_a_file_name() {
        let png = ImageFormat::Png;
        assert_eq!(
            filename_from_pattern("Capture {date} à {heure}", "2026-08-24", "17.30", png),
            "Capture 2026-08-24 à 17.30.png"
        );
        assert_eq!(
            filename_from_pattern("shot-{date}", "2026-01-01", "00.00", png),
            "shot-2026-01-01.png"
        );
        assert_eq!(
            filename_from_pattern("already.png", "2026-01-01", "00.00", png),
            "already.png"
        );
        assert_eq!(
            filename_from_pattern(r"..\..\Windows\{date}", "2026-08-24", "17.30", png),
            "2026-08-24.png",
            "a motif with separators must not escape save_dir"
        );
    }

    #[test]
    fn silent_save_path_joins_save_dir_and_the_filled_pattern() {
        let dest = silent_save_path(
            Path::new(r"D:\Profiles\alex\Pictures\NovaShot"),
            "Capture {date} à {heure}",
            "2026-08-24",
            "17.30",
            ImageFormat::Png,
        );
        assert_eq!(
            dest,
            PathBuf::from(r"D:\Profiles\alex\Pictures\NovaShot\Capture 2026-08-24 à 17.30.png")
        );
    }

    // ─────────────── Enregistrer — jamais d'écrasement, nom valide, format ───────────────

    /// Characters Windows refuses in a file name (written here, not imported: the test
    /// must not trust the list it checks).
    const FORBIDDEN: [char; 9] = ['\\', '/', ':', '*', '?', '"', '<', '>', '|'];
    const CONTROLS: [char; 5] = ['\0', '\t', '\n', '\x1f', '\x7f'];
    /// Windows reserved device names: 4 + COM0–9 + COM¹²³ + LPT0–9 + LPT¹²³ = 30.
    const RESERVED: [&str; 30] = [
        "CON", "PRN", "AUX", "NUL", "COM0", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6",
        "COM7", "COM8", "COM9", "COM¹", "COM²", "COM³", "LPT0", "LPT1", "LPT2", "LPT3", "LPT4",
        "LPT5", "LPT6", "LPT7", "LPT8", "LPT9", "LPT¹", "LPT²", "LPT³",
    ];
    const FORMATS: [ImageFormat; 2] = [ImageFormat::Png, ImageFormat::Jpeg];

    fn ext_of(format: ImageFormat) -> &'static str {
        match format {
            ImageFormat::Png => ".png",
            ImageFormat::Jpeg => ".jpg",
        }
    }

    /// Point 4 — swept: the 9 forbidden characters and 5 controls never reach the name.
    /// `\` `/` keep their meaning (last segment); the others become `_`.
    #[test]
    fn filename_from_pattern_never_keeps_a_forbidden_char() {
        for format in FORMATS {
            for c in FORBIDDEN.iter().chain(CONTROLS.iter()).copied() {
                let pattern = format!("a{c}b {{date}}");
                let name = filename_from_pattern(&pattern, "2026-11-11", "10.42", format);
                assert!(
                    !name.chars().any(|n| FORBIDDEN.contains(&n) || n.is_control()),
                    "{c:?} must not reach the name, got {name:?}"
                );
                let want = if c == '\\' || c == '/' {
                    format!("b 2026-11-11{}", ext_of(format))
                } else {
                    format!("a_b 2026-11-11{}", ext_of(format))
                };
                assert_eq!(name, want, "pattern {pattern:?}");
            }
        }
    }

    /// Point 5 — swept: the 30 reserved names, upper and lower case, bare, with an extension
    /// in the pattern, with trailing spaces: the written stem is never a device name.
    #[test]
    fn filename_from_pattern_never_writes_a_reserved_device_name() {
        for reserved in RESERVED {
            let lower = reserved.to_lowercase();
            for pattern in [
                reserved.to_string(),
                lower.clone(),
                format!("{reserved}.tar"),
                format!("{lower}.png"),
                format!("{reserved} "),
                format!("{reserved}  .log"),
            ] {
                for format in FORMATS {
                    let name = filename_from_pattern(&pattern, "2026-11-11", "10.42", format);
                    let head = name.split('.').next().unwrap_or(&name).trim_end();
                    assert!(
                        !RESERVED.iter().any(|r| head.eq_ignore_ascii_case(r)),
                        "pattern {pattern:?} wrote the device name {name:?}"
                    );
                    assert!(name.ends_with(ext_of(format)), "{name:?}");
                }
            }
        }
        for kept in ["CONSOLE", "COM10", "LPTX", "NULL", "AUXILIAIRE"] {
            assert_eq!(
                filename_from_pattern(kept, "2026-11-11", "10.42", ImageFormat::Png),
                format!("{kept}.png"),
                "{kept} is not reserved and stays as written"
            );
        }
    }

    /// Point 6 — trailing dots and spaces go (Windows drops them); nothing left → `capture`.
    #[test]
    fn filename_from_pattern_trims_trailing_dots_and_spaces() {
        for format in FORMATS {
            let ext = ext_of(format);
            for (pattern, want) in [
                ("shot...", "shot"),
                ("shot . ", "shot"),
                ("shot  ", "shot"),
                ("", "capture"),
                (".", "capture"),
                ("..", "capture"),
                ("   ", "capture"),
                (" . ", "capture"),
            ] {
                assert_eq!(
                    filename_from_pattern(pattern, "2026-11-11", "10.42", format),
                    format!("{want}{ext}"),
                    "pattern {pattern:?}"
                );
            }
        }
    }

    /// Point 7 — swept bound: the stem is at most 200 UTF-16 units (199, 200, 201, 500 chars,
    /// BMP and astral), so stem + ` (999)` + extension stays under NTFS's 255.
    #[test]
    fn filename_from_pattern_bounds_the_stem_length() {
        for n in [199usize, 200, 201, 500] {
            for unit in ["a", "é", "😀"] {
                let pattern = unit.repeat(n);
                let name = filename_from_pattern(&pattern, "2026-11-11", "10.42", ImageFormat::Png);
                let stem = name.strip_suffix(".png").expect("png");
                let units = stem.encode_utf16().count();
                let full = pattern.encode_utf16().count();
                assert_eq!(
                    units,
                    if full <= 200 { full } else { 200 - 200 % unit.encode_utf16().count() },
                    "{n} × {unit:?}"
                );
                assert!(
                    units + " (999).jpeg".encode_utf16().count() <= 255,
                    "{n} × {unit:?}: {units} units"
                );
            }
        }
        // Un radical réservé à la borne : le préfixe `_` ne doit pas le pousser au-delà de 200.
        for tail in [194usize, 195, 196, 197, 300] {
            let pattern = format!("CON.{}", "a".repeat(tail));
            let name = filename_from_pattern(&pattern, "2026-11-11", "10.42", ImageFormat::Png);
            let stem = name.strip_suffix(".png").expect("png");
            let units = stem.encode_utf16().count();
            assert!(units <= 200, "CON.+{tail}: {units} units in {stem:?}");
            assert!(stem.starts_with("_CON."), "CON.+{tail} stays prefixed: {stem:?}");
        }
    }

    /// Point 8 — the extension is the format's: `.png` / `.jpg`; an image extension already in
    /// the pattern is replaced, never doubled.
    #[test]
    fn filename_from_pattern_takes_the_extension_of_the_format() {
        let jpeg = ImageFormat::Jpeg;
        let png = ImageFormat::Png;
        for (pattern, format, want) in [
            ("Capture {date} à {heure}", jpeg, "Capture 2026-08-24 à 17.30.jpg"),
            ("Capture {date} à {heure}", png, "Capture 2026-08-24 à 17.30.png"),
            ("already.png", jpeg, "already.jpg"),
            ("already.JPG", png, "already.png"),
            ("x.jpeg", jpeg, "x.jpg"),
            ("x.JPEG", png, "x.png"),
            ("x.jpg", jpeg, "x.jpg"),
        ] {
            assert_eq!(
                filename_from_pattern(pattern, "2026-08-24", "17.30", format),
                want,
                "{pattern:?} in {format:?}"
            );
        }
        assert_eq!(
            silent_save_path(Path::new(r"C:\s"), "shot", "d", "t", jpeg),
            PathBuf::from(r"C:\s\shot.jpg")
        );
    }

    // ─────────────── Langue de l'interface — préférence fermée, défaut Windows ───────────────

    /// Écrit `json` tel quel dans `prefs.json`, comme un utilisateur existant l'aurait laissé.
    fn config_with_json(tag: &str, json: &serde_json::Value) -> PathBuf {
        let dir = unique_config_dir(tag);
        std::fs::write(prefs_path(&dir), json.to_string()).expect("write raw prefs.json");
        dir
    }

    /// Borne balayée et déclarée : `fr-FR`, `fr-CA`, `fr` nu, `fr_FR`, casse haute, puis
    /// `en-US`, `de-DE`, `fur-IT` (frioulan : commence par « f », pas le français) et les
    /// illisibles (absent, vide, blancs, caractères de remplacement, sous-étiquette vide
    /// `-FR`). Attendus écrits à la main : le français pour une langue d'affichage française,
    /// l'anglais pour tout le reste.
    #[test]
    fn language_from_locale_is_french_only_for_a_french_display_language() {
        use novashot_core::i18n::Lang;
        for (locale, want) in [
            (Some("fr-FR"), Lang::Fr),
            (Some("fr-CA"), Lang::Fr),
            (Some("fr"), Lang::Fr),
            (Some("fr_FR"), Lang::Fr),
            (Some("FR-BE"), Lang::Fr),
            (Some("en-US"), Lang::En),
            (Some("de-DE"), Lang::En),
            (Some("fur-IT"), Lang::En),
            (Some(""), Lang::En),
            (Some("   "), Lang::En),
            (Some("\u{fffd}\u{fffd}"), Lang::En),
            (Some("-FR"), Lang::En),
            (None, Lang::En),
        ] {
            assert_eq!(Lang::from_locale(locale), want, "locale {locale:?}");
        }
    }

    /// Le domaine est fermé à deux valeurs, chacune avec son code JSON.
    #[test]
    fn language_codes_are_the_closed_pair_fr_en() {
        use novashot_core::i18n::Lang;
        assert_eq!(Lang::ALL, [Lang::Fr, Lang::En]);
        assert_eq!(Lang::Fr.code(), "fr");
        assert_eq!(Lang::En.code(), "en");
        for lang in Lang::ALL {
            assert_eq!(Lang::from_code(lang.code()), Some(lang));
        }
        for unknown in ["", "FR", "de", "en-US", "français"] {
            assert_eq!(Lang::from_code(unknown), None, "{unknown:?} is not a language code");
        }
    }

    /// Câblage de production : le défaut de `Prefs` et le repli du chargement passent par
    /// `os_language`, qui lit la langue d'affichage de Windows — jamais une langue figée.
    #[test]
    fn default_language_reads_the_windows_display_language() {
        use novashot_core::i18n::Lang;
        assert_eq!(Prefs::default().language, os_language());
        assert_eq!(os_language(), Lang::from_locale(ui_locale().as_deref()));
        let prod = include_str!("prefs.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("prod");
        let body = fn_block(prod, "os_language");
        assert!(
            body.contains("Lang::from_locale(ui_locale().as_deref())"),
            "the default language is the rule applied to the Windows display language:\n{body}"
        );
        let ui = fn_block(prod, "ui_locale");
        assert!(
            ui.contains("novashot_windows::ui_locale_name()"),
            "Windows: the display language comes from the OS:\n{ui}"
        );
        let default = fn_block(prod, "default");
        assert!(
            default.contains("language: os_language()"),
            "Prefs::default takes the OS rule:\n{default}"
        );
    }

    /// Chargement de production (`load_from`) : une langue absente, inconnue ou mal typée prend
    /// la règle par défaut, et **ne réinitialise jamais** les autres préférences.
    #[test]
    fn missing_or_unknown_language_takes_the_os_rule_and_keeps_the_other_prefs() {
        use novashot_core::i18n::Lang;
        let cases: [(Option<serde_json::Value>, Lang); 8] = [
            (None, os_language()),
            (Some(serde_json::json!("de")), os_language()),
            (Some(serde_json::json!("")), os_language()),
            (Some(serde_json::json!("FR")), os_language()),
            (Some(serde_json::json!(42)), os_language()),
            (Some(serde_json::Value::Null), os_language()),
            (Some(serde_json::json!("fr")), Lang::Fr),
            (Some(serde_json::json!("en")), Lang::En),
        ];
        for (i, (value, want)) in cases.into_iter().enumerate() {
            let mut json = serde_json::json!({
                "widget": false,
                "combo": "Control+Shift+X",
                "filename_pattern": "shot-{date}"
            });
            if let Some(value) = value.clone() {
                json["language"] = value;
            }
            let dir = config_with_json(&format!("language-{i}"), &json);
            let loaded = load_from(&dir);
            assert_eq!(loaded.language, want, "language {value:?}");
            assert_eq!(
                (loaded.widget, loaded.combo.as_str(), loaded.filename_pattern.as_str()),
                (false, "Control+Shift+X", "shot-{date}"),
                "language {value:?} must not reset the other prefs"
            );
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// Jetons `{…}` d'un texte du catalogue, triés. `{heure}` se lit `{time}` : les deux motifs
    /// par défaut nomment l'heure chacun dans sa langue, et `naming` remplit les deux.
    fn placeholders(template: &str) -> Vec<String> {
        let mut found = Vec::new();
        let mut rest = template;
        while let Some(open) = rest.find('{') {
            let Some(close) = rest[open..].find('}') else {
                break;
            };
            let token = &rest[open..open + close + 1];
            found.push(if token == "{heure}" { "{time}".to_string() } else { token.to_string() });
            rest = &rest[open + close + 1..];
        }
        found.sort();
        found
    }

    /// Catalogue Rust : chaque clé a un texte en `fr` ET en `en`, non vide, avec les mêmes
    /// jetons ; les deux langues diffèrent, sauf les clés énumérées ici (aucune à ce jour).
    #[test]
    fn rust_catalogue_has_the_same_keys_in_fr_and_en() {
        use novashot_core::i18n::{text, Lang, Text};
        const SAME_IN_BOTH: [Text; 0] = [];
        assert!(!Text::ALL.is_empty());
        for (i, key) in Text::ALL.iter().enumerate() {
            assert!(
                !Text::ALL[..i].contains(key),
                "{key:?} is listed twice in Text::ALL"
            );
            let fr = text(Lang::Fr, *key);
            let en = text(Lang::En, *key);
            assert!(!fr.trim().is_empty() && !en.trim().is_empty(), "{key:?}: empty text");
            assert_eq!(placeholders(fr), placeholders(en), "{key:?}: {fr:?} / {en:?}");
            if !SAME_IN_BOTH.contains(key) {
                assert_ne!(fr, en, "{key:?} is not translated");
            }
        }
    }

    /// Valeurs du catalogue que l'interface native montre : écrites à la main, dans les deux
    /// langues (menu de notification, titres natifs, pile, occupation).
    #[test]
    fn rust_catalogue_values_are_the_product_texts() {
        use novashot_core::i18n::{text, Lang, Text};
        for (key, fr, en) in [
            (Text::MenuSettings, "Réglages…", "Settings…"),
            (Text::MenuStack, "Les 10 dernières", "Last 10"),
            (Text::MenuQuit, "Quitter NovaShot", "Quit NovaShot"),
            (Text::SettingsTitle, "Réglages", "Settings"),
            (Text::StackTitle, "Les 10 dernières", "Last 10"),
            (Text::AgeNow, "à l'instant", "just now"),
            (Text::AgeYesterday, "hier", "yesterday"),
        ] {
            assert_eq!(text(Lang::Fr, key), fr, "{key:?} fr");
            assert_eq!(text(Lang::En, key), en, "{key:?} en");
        }
        assert_eq!(
            novashot_core::i18n::fill("{n} min · {n}", &[("n", "4")]),
            "4 min · 4",
            "fill replaces every occurrence of a token"
        );
    }

    // ─────────────── Bascule de langue en direct ───────────────

    /// Ce que la bascule a fait, dans l'ordre.
    #[derive(Debug, Clone, PartialEq, Eq)]
    enum Touched {
        Emit(String, Lang),
        Title(String, String),
        Tray(Lang),
    }

    struct MockSink {
        windows: Vec<&'static str>,
        stamps: Vec<(&'static str, crate::editor::EditorStamp)>,
        log: std::cell::RefCell<Vec<Touched>>,
    }

    impl LanguageSink for MockSink {
        fn open_windows(&self) -> Vec<String> {
            self.windows.iter().map(|w| w.to_string()).collect()
        }
        fn editor_stamp(&self, label: &str) -> Option<crate::editor::EditorStamp> {
            self.stamps
                .iter()
                .find(|(l, _)| *l == label)
                .map(|(_, stamp)| stamp.clone())
        }
        fn emit_language(&self, label: &str, lang: Lang) {
            self.log.borrow_mut().push(Touched::Emit(label.into(), lang));
        }
        fn set_title(&self, label: &str, title: &str) {
            self.log
                .borrow_mut()
                .push(Touched::Title(label.into(), title.into()));
        }
        fn rebuild_tray(&self, lang: Lang) {
            self.log.borrow_mut().push(Touched::Tray(lang));
        }
    }

    fn stamp() -> crate::editor::EditorStamp {
        crate::editor::EditorStamp {
            date: "2026-12-04".into(),
            time: "10.42".into(),
            width: 1920,
            height: 1080,
        }
    }

    /// Balayé sur les six sortes de fenêtres ouvertes (main, settings, stack, un éditeur,
    /// un overlay, le widget) : chacune reçoit le signal **par son label** ; Réglages, la pile
    /// et l'éditeur sont retitrés ; le menu de notification est reconstruit une fois.
    #[test]
    fn apply_language_reaches_every_open_window_by_label_and_rebuilds_the_tray() {
        let sink = MockSink {
            windows: vec!["main", "settings", "stack", "editor-3", "overlay-0", "widget"],
            stamps: vec![("editor-3", stamp())],
            log: Default::default(),
        };
        apply_language(&sink, Lang::En);
        let log = sink.log.into_inner();
        for label in ["main", "settings", "stack", "editor-3", "overlay-0", "widget"] {
            assert!(
                log.contains(&Touched::Emit(label.into(), Lang::En)),
                "{label} must receive the language signal:\n{log:?}"
            );
        }
        let titles: Vec<&Touched> = log.iter().filter(|t| matches!(t, Touched::Title(..))).collect();
        assert_eq!(
            titles,
            vec![
                &Touched::Title("settings".into(), "Settings".into()),
                &Touched::Title("stack".into(), "Last 10".into()),
                &Touched::Title(
                    "editor-3".into(),
                    "Screenshot 2026-12-04 at 10.42 — 1920 × 1080".into()
                ),
            ],
            "only the windows with a visible native title are retitled"
        );
        assert_eq!(
            log.iter().filter(|t| matches!(t, Touched::Tray(_))).collect::<Vec<_>>(),
            vec![&Touched::Tray(Lang::En)],
            "the tray menu is rebuilt once, in the new language"
        );
    }

    /// Titre natif par fenêtre, dans les deux langues ; aucun pour main, widget, overlays, ni
    /// pour un éditeur dont l'horodatage est inconnu.
    #[test]
    fn native_titles_are_the_catalogue_titles_of_settings_stack_and_editors() {
        let s = stamp();
        for (label, stamp, fr, en) in [
            ("settings", None, Some("Réglages"), Some("Settings")),
            ("stack", None, Some("Les 10 dernières"), Some("Last 10")),
            (
                "editor-7",
                Some(&s),
                Some("Capture 2026-12-04 à 10.42 — 1920 × 1080"),
                Some("Screenshot 2026-12-04 at 10.42 — 1920 × 1080"),
            ),
            ("editor-7", None, None, None),
            ("main", None, None, None),
            ("widget", None, None, None),
            ("overlay-0", None, None, None),
        ] {
            assert_eq!(native_title(label, Lang::Fr, stamp).as_deref(), fr, "{label} fr");
            assert_eq!(native_title(label, Lang::En, stamp).as_deref(), en, "{label} en");
        }
    }

    /// Domaine fermé 2 × 2 : la bascule ne part que sur un changement.
    #[test]
    fn language_switch_fires_only_on_a_change() {
        for before in Lang::ALL {
            for after in Lang::ALL {
                assert_eq!(
                    language_switch(before, after),
                    (before != after).then_some(after),
                    "{before:?} → {after:?}"
                );
            }
        }
    }

    /// Entrée de production : `save_prefs` met l'état à jour, PUIS bascule la langue par le
    /// puits de l'application quand elle a changé, et répond toujours par `save_reply`.
    #[test]
    fn save_prefs_switches_the_language_live_from_the_production_entry() {
        let prod = include_str!("prefs.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("prod");
        let body = fn_block(prod, "invoke_save_prefs");
        let before = body
            .find("let before = current(&app).language;")
            .unwrap_or_else(|| panic!("save_prefs reads the language before saving:\n{body}"));
        let saved = body.find("save_with(").expect("save_with");
        let stored = body.find("PrefsState>().0.lock()").expect("state update");
        let switch = body
            .find("if let Some(lang) = language_switch(before, saved.prefs.language)")
            .unwrap_or_else(|| panic!("save_prefs decides the switch:\n{body}"));
        let apply = body
            .find("apply_language(&AppLanguageSink(&app), lang);")
            .unwrap_or_else(|| panic!("save_prefs applies the switch to the app:\n{body}"));
        assert!(
            before < saved && saved < stored && stored < switch && switch < apply,
            "read, save, store, then switch — a webview reloading prefs reads the new language:\n{body}"
        );
    }

    /// Le signal est ciblé fenêtre par fenêtre (`emit_to`), jamais diffusé (`emit`) ; le puits
    /// de production retitre par `set_title`, reconstruit le menu par `tray::rebuild_menu` et lit
    /// l'horodatage des éditeurs dans la session.
    #[test]
    fn the_app_sink_targets_each_window_and_never_broadcasts() {
        let prod = include_str!("prefs.rs")
            .replace("\r\n", "\n")
            .split("#[cfg(test)]")
            .next()
            .expect("prod")
            .to_string();
        for (method, wired) in [
            ("open_windows", "self.0.webview_windows()"),
            ("editor_stamp", "crate::session::editor_stamp(self.0, label)"),
            (
                "emit_language",
                "self.0.emit_to(EventTarget::webview_window(label), LANGUAGE_EVENT, lang.code())",
            ),
            ("set_title", ".set_title(title)"),
            ("rebuild_tray", "crate::tray::rebuild_menu(self.0, lang)"),
        ] {
            let impl_block = prod
                .split("impl<R: Runtime> LanguageSink for AppLanguageSink<'_, R>")
                .nth(1)
                .expect("impl LanguageSink for AppLanguageSink");
            let body = fn_block(impl_block, method);
            assert!(body.contains(wired), "AppLanguageSink::{method} wires {wired}:\n{body}");
        }
        for banned in [".emit(LANGUAGE_EVENT", ".emit(\"language-changed\""] {
            assert!(!prod.contains(banned), "the language signal is never broadcast ({banned})");
        }
        assert_eq!(LANGUAGE_EVENT, "language-changed", "the event the webviews listen to");
    }

    // ─────────────── Motif de nom : défaut suivant la langue, personnalisé intact ───────────────

    #[test]
    fn default_pattern_follows_the_language() {
        use novashot_core::i18n::Lang;
        assert_eq!(default_pattern(Lang::Fr), "Capture {date} à {heure}");
        assert_eq!(default_pattern(Lang::En), "Screenshot {date} at {time}");
    }

    /// Chargement de production : un motif égal à l'un des deux défauts est « jamais choisi »
    /// (cas de l'utilisateur existant dont le JSON porte déjà le défaut français) et suit la
    /// langue ; tout autre motif est rendu tel quel, dans les deux langues. Balayé : les deux
    /// défauts × les deux langues, l'absence de motif, et cinq motifs personnalisés dont trois
    /// voisins d'un défaut.
    #[test]
    fn load_keeps_a_custom_pattern_and_moves_a_never_chosen_one_to_the_language() {
        use novashot_core::i18n::Lang;
        let customs = [
            "shot-{date}",
            "Capture {date}",
            "Capture {date} à {heure} ",
            "capture {date} à {heure}",
            "Screenshot {date} at {heure}",
        ];
        let mut i = 0;
        for lang in Lang::ALL {
            let mut cases: Vec<(Option<&str>, String)> = vec![
                (None, default_pattern(lang).to_string()),
                (Some("Capture {date} à {heure}"), default_pattern(lang).to_string()),
                (Some("Screenshot {date} at {time}"), default_pattern(lang).to_string()),
            ];
            cases.extend(customs.iter().map(|c| (Some(*c), c.to_string())));
            for (stored, want) in cases {
                let mut json = serde_json::json!({ "language": lang.code() });
                if let Some(stored) = stored {
                    json["filename_pattern"] = serde_json::json!(stored);
                }
                let dir = config_with_json(&format!("pattern-load-{i}"), &json);
                i += 1;
                assert_eq!(
                    load_from(&dir).filename_pattern,
                    want,
                    "{lang:?}, stored {stored:?}"
                );
                let _ = std::fs::remove_dir_all(&dir);
            }
        }
    }

    /// Enregistrement de production (`save_with`) : passer à l'anglais avec le défaut français
    /// écrit le défaut anglais ; un motif personnalisé est écrit tel quel.
    #[test]
    fn save_moves_a_never_chosen_pattern_to_the_language_and_never_rewrites_a_custom_one() {
        use crate::hotkey::Rebind;
        use novashot_core::i18n::Lang;
        let keep = |combo: &str| Rebind {
            combo: combo.to_string(),
            refusal: None,
        };
        for (lang, stored, want) in [
            (Lang::En, "Capture {date} à {heure}", "Screenshot {date} at {time}"),
            (Lang::Fr, "Screenshot {date} at {time}", "Capture {date} à {heure}"),
            (Lang::En, "Screenshot {date} at {time}", "Screenshot {date} at {time}"),
            (Lang::En, "mes captures {date}", "mes captures {date}"),
            (Lang::Fr, "shot {time}", "shot {time}"),
        ] {
            let dir = unique_config_dir("pattern-save");
            let mut prefs = Prefs::default();
            prefs.language = lang;
            prefs.filename_pattern = stored.into();
            let saved = save_with(&dir, prefs, keep).expect("saved");
            assert_eq!(saved.prefs.filename_pattern, want, "{lang:?}, {stored:?}");
            assert_eq!(load_from(&dir).filename_pattern, want, "{lang:?}, {stored:?} on disk");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// `{heure}` et `{time}` sont remplis tous deux, quel que soit le motif (spec CA9).
    #[test]
    fn filename_fills_heure_and_time_in_both_languages() {
        use novashot_core::i18n::Lang;
        let png = ImageFormat::Png;
        assert_eq!(
            filename_from_pattern(default_pattern(Lang::En), "2026-12-04", "10.42", png),
            "Screenshot 2026-12-04 at 10.42.png"
        );
        assert_eq!(
            filename_from_pattern(default_pattern(Lang::Fr), "2026-12-04", "10.42", png),
            "Capture 2026-12-04 à 10.42.png"
        );
        assert_eq!(
            filename_from_pattern("{date} {heure} {time}", "2026-12-04", "10.42", png),
            "2026-12-04 10.42 10.42.png"
        );
    }

    /// Fichier réel : la langue choisie est écrite sous son code et relue au démarrage suivant.
    #[test]
    fn language_roundtrips_through_prefs_json() {
        use novashot_core::i18n::Lang;
        for lang in Lang::ALL {
            let dir = unique_config_dir(&format!("language-roundtrip-{}", lang.code()));
            let mut prefs = Prefs::default();
            prefs.language = lang;
            save_to(&dir, &prefs).expect("save_to");
            let json = std::fs::read_to_string(prefs_path(&dir)).expect("prefs.json");
            assert!(
                json.contains(&format!("\"language\": \"{}\"", lang.code())),
                "prefs.json names the language by its code, got {json}"
            );
            assert_eq!(load_from(&dir).language, lang);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
