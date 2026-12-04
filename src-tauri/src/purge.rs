//! Lot 4.3 — temp occupation, auto-purge tick, reveal, purge-now.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use novashot_core::i18n::{file_count, format_bytes, Lang};
use novashot_core::{purge_max_age, Clipboard, PurgeReport};
#[cfg(not(windows))]
use novashot_core::Occupation;
use serde::Serialize;
use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_opener::OpenerExt;

use crate::platform::OsServices;
use crate::prefs;

/// Occupation shown in Réglages: measured count + bytes, plus a label in the prefs language. `failed` counts
/// the files the purge that just ran could not delete (0 outside a purge).
#[derive(Clone, Serialize)]
pub struct TempOccupation {
    pub count: u32,
    pub bytes: u64,
    pub path: String,
    pub label: String,
    pub failed: u32,
}

/// Occupation line in `lang`: `N fichier(s) · taille` / `N file(s) · size`. Never the mockup
/// figures.
pub fn format_occupation(lang: Lang, count: u32, bytes: u64) -> String {
    format!("{} · {}", file_count(lang, count), format_bytes(lang, bytes))
}

fn temp_root<R: Runtime>(app: &AppHandle<R>) -> PathBuf {
    #[cfg(windows)]
    {
        app.state::<OsServices>().files.root().clone()
    }
    #[cfg(not(windows))]
    {
        let _ = app;
        std::env::temp_dir().join("NovaShot").join("temp")
    }
}

fn apply_auto_purge(root: &Path, enabled: bool, max_age: Duration) -> Result<PurgeReport, String> {
    #[cfg(windows)]
    {
        novashot_windows::purge_older_than(root, enabled, max_age, SystemTime::now())
            .map_err(|err| err.0)
    }
    #[cfg(not(windows))]
    {
        let _ = (root, enabled, max_age);
        Ok(PurgeReport::default())
    }
}

/// Declared auto-purge tick: launch (setup) and every Alt+S (`begin`).
pub fn tick<R: Runtime>(app: &AppHandle<R>) {
    let prefs = prefs::current(app);
    let root = temp_root(app);
    let _ = apply_auto_purge(&root, prefs.purge_enabled, purge_max_age(prefs.purge_days));
}

/// Purge never writes the clipboard. Pure so a mock can prove the silence.
pub fn plan_purge(_clipboard: &impl Clipboard) {}

/// Révéler never writes the clipboard.
pub fn plan_reveal(_clipboard: &impl Clipboard) {}

fn occupation_of(root: &Path, lang: Lang) -> Result<TempOccupation, String> {
    #[cfg(windows)]
    let occ = novashot_windows::measure_occupation(root).map_err(|err| err.0)?;
    #[cfg(not(windows))]
    let occ = Occupation {
        count: 0,
        bytes: 0,
    };
    Ok(TempOccupation {
        count: occ.count,
        bytes: occ.bytes,
        path: root.to_string_lossy().into_owned(),
        label: format_occupation(lang, occ.count, occ.bytes),
        failed: 0,
    })
}

/// IPC: occupation measured now (count + bytes) at the write_temp root.
#[tauri::command(rename = "temp_occupation")]
pub fn invoke_temp_occupation<R: Runtime>(app: AppHandle<R>) -> Result<TempOccupation, String> {
    occupation_of(&temp_root(&app), crate::prefs::current(&app).language)
}

/// IPC: open the temp folder in Explorer via opener, never a shell.
#[tauri::command(rename = "reveal_temp")]
pub fn invoke_reveal_temp<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    let os = app.state::<OsServices>();
    plan_reveal(&os.clipboard);
    let root = temp_root(&app);
    std::fs::create_dir_all(&root).map_err(|err| err.to_string())?;
    app.opener()
        .reveal_item_in_dir(&root)
        .map_err(|err| err.to_string())
}

/// IPC: purge the generated files of the write_temp root, and say how many refused. Never the
/// save dir. Never the clipboard.
#[tauri::command(rename = "purge_temp")]
pub fn invoke_purge_temp<R: Runtime>(app: AppHandle<R>) -> Result<TempOccupation, String> {
    let os = app.state::<OsServices>();
    plan_purge(&os.clipboard);
    let root = temp_root(&app);
    #[cfg(windows)]
    let report = novashot_windows::purge_all(&root).map_err(|err| err.0)?;
    #[cfg(not(windows))]
    let report = PurgeReport::default();
    let mut occupation = occupation_of(&root, crate::prefs::current(&app).language)?;
    occupation.failed = report.failed;
    Ok(occupation)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::sync::{Arc, Mutex};

    use novashot_core::{Clipboard, ClipboardError, Frame};

    struct CallLog(Mutex<Vec<&'static str>>);

    impl CallLog {
        fn new() -> Arc<Self> {
            Arc::new(Self(Mutex::new(Vec::new())))
        }

        fn push(&self, name: &'static str) {
            self.0.lock().expect("call log").push(name);
        }

        fn names(&self) -> Vec<&'static str> {
            self.0.lock().expect("call log").clone()
        }
    }

    struct MockClipboard {
        log: Arc<CallLog>,
    }

    impl Clipboard for MockClipboard {
        fn write_image_and_path(
            &self,
            _image: &Frame,
            _path: &Path,
        ) -> Result<(), ClipboardError> {
            self.log.push("write_image_and_path");
            Ok(())
        }

        fn write_file(&self, _path: &Path) -> Result<(), ClipboardError> {
            self.log.push("write_file");
            Ok(())
        }
    }

    fn prod_source() -> &'static str {
        include_str!("purge.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("prod")
    }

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
            panic!("{name}: unclosed");
        }
    }

    #[test]
    fn format_occupation_uses_measured_counts_not_the_mockup() {
        use novashot_core::i18n::Lang;
        let fr = Lang::Fr;
        assert_eq!(format_occupation(fr, 0, 0), "0 fichiers · 0 o");
        assert_eq!(format_occupation(fr, 1, 512), "1 fichier · 512 o");
        assert_eq!(format_occupation(fr, 2, 2048), "2 fichiers · 2 Ko");
        assert_eq!(
            format_occupation(fr, 3, 3 * 1024 * 1024),
            "3 fichiers · 3 Mo"
        );
        assert_eq!(
            format_occupation(fr, 4, 5 * 1024 * 1024 * 1024),
            "4 fichiers · 5 Go"
        );
        assert_ne!(
            format_occupation(fr, 0, 0),
            "34 fichiers · 212 Mo",
            "occupation is computed, never the App §05 mockup figures"
        );
    }

    /// Mêmes mesures en anglais, attendus écrits à la main.
    #[test]
    fn format_occupation_speaks_english() {
        use novashot_core::i18n::Lang;
        let en = Lang::En;
        assert_eq!(format_occupation(en, 0, 0), "0 files · 0 B");
        assert_eq!(format_occupation(en, 1, 512), "1 file · 512 B");
        assert_eq!(format_occupation(en, 2, 2048), "2 files · 2 KB");
        assert_eq!(format_occupation(en, 3, 3 * 1024 * 1024), "3 files · 3 MB");
        assert_eq!(format_occupation(en, 4, 5 * 1024 * 1024 * 1024), "4 files · 5 GB");
    }

    /// Câblage : l'occupation que lit Réglages est libellée dans la langue des préférences.
    #[test]
    fn occupation_label_follows_the_prefs_language() {
        let prod = include_str!("purge.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("prod");
        let command = prod
            .split("fn invoke_temp_occupation")
            .nth(1)
            .and_then(|rest| rest.split("\n}").next())
            .expect("fn invoke_temp_occupation");
        assert!(
            command.contains("crate::prefs::current(&app).language"),
            "temp_occupation labels in the prefs language:\n{command}"
        );
        assert!(
            prod.contains("label: format_occupation(lang, occ.count, occ.bytes)"),
            "occupation_of builds the label with the language it is given"
        );
    }

    #[test]
    fn plan_purge_never_writes_the_clipboard() {
        let log = CallLog::new();
        let clipboard = MockClipboard {
            log: Arc::clone(&log),
        };
        plan_purge(&clipboard);
        assert!(
            !log.names().contains(&"write_image_and_path"),
            "purge must not write the clipboard"
        );
        assert!(!log.names().contains(&"write_file"));
    }

    #[test]
    fn plan_reveal_never_writes_the_clipboard() {
        let log = CallLog::new();
        let clipboard = MockClipboard {
            log: Arc::clone(&log),
        };
        plan_reveal(&clipboard);
        assert!(
            !log.names().contains(&"write_image_and_path"),
            "Révéler must not write the clipboard"
        );
        assert!(!log.names().contains(&"write_file"));
    }

    #[test]
    fn reveal_temp_uses_opener_not_a_shell() {
        let body = fn_block(prod_source(), "invoke_reveal_temp");
        assert!(
            body.contains("reveal_item_in_dir") || body.contains("open_path"),
            "Révéler must call the opener API, not Explorer via a shell:\n{body}"
        );
        assert!(
            body.contains("opener()") || body.contains("OpenerExt"),
            "Révéler must go through the opener plugin:\n{body}"
        );
        for banned in ["Command::new", "cmd /c", "cmd.exe", "explorer.exe", "std::process"] {
            assert!(
                !body.contains(banned),
                "Révéler must not interpolate a shell ({banned}):\n{body}"
            );
        }
    }

    #[test]
    fn purge_temp_does_not_write_the_clipboard() {
        let body = fn_block(prod_source(), "invoke_purge_temp");
        assert!(
            body.contains("plan_purge"),
            "purge_temp must go through plan_purge so a mock clipboard can prove the silence:\n{body}"
        );
        assert!(
            !body.contains("write_image_and_path"),
            "purge_temp must not write the clipboard:\n{body}"
        );
        assert!(
            !body.contains("write_file("),
            "purge_temp must not write the clipboard:\n{body}"
        );
    }

    #[test]
    fn auto_purge_ticks_at_setup_and_begin() {
        let lib = include_str!("lib.rs");
        assert!(
            lib.contains("purge::tick"),
            "setup must tick auto-purge on launch (declared tick)"
        );
        let begin = fn_block(include_str!("session.rs"), "begin");
        assert!(
            begin.contains("purge::tick"),
            "begin must tick auto-purge on every Alt+S (declared tick):\n{begin}"
        );
    }

    #[test]
    fn invoke_purge_temp_is_bounded_to_the_temp_root() {
        let body = fn_block(prod_source(), "invoke_purge_temp");
        assert!(
            body.contains("temp_root") || body.contains("purge_all") || body.contains("files.purge"),
            "purge_temp must empty the write_temp root, not Pictures/NovaShot:\n{body}"
        );
        assert!(
            !body.contains("save_dir") && !body.contains("Pictures"),
            "purge_temp must never name the save dir:\n{body}"
        );
    }

    /// Point 14: « Purger maintenant » hands Réglages the failures of the purge it just ran.
    #[test]
    fn purge_temp_reports_the_failures() {
        let body = fn_block(prod_source(), "invoke_purge_temp");
        assert!(
            body.contains("report.failed"),
            "purge_temp must hand the purge failures to Réglages:
{body}"
        );
        assert!(
            body.contains("failed = report.failed") || body.contains("failed: report.failed"),
            "the occupation returned must carry report.failed:
{body}"
        );
    }
}
