//! Settings window: native Windows chrome, stable label `settings`.

use std::time::Duration;

use novashot_core::i18n::{text, Text};
use novashot_core::Clipboard;
use tauri::{AppHandle, Manager, Runtime, WebviewUrl, WebviewWindowBuilder, Window};

/// Webview label. Must match the capability `windows` entry.
pub const SETTINGS_LABEL: &str = "settings";

/// Opening settings never writes the clipboard. Pure so a mock can prove the silence.
pub fn plan_open_settings(_clipboard: &impl Clipboard) {}

fn settings_builder<'a, R: Runtime>(
    app: &'a AppHandle<R>,
) -> WebviewWindowBuilder<'a, R, AppHandle<R>> {
    WebviewWindowBuilder::new(
        app,
        SETTINGS_LABEL,
        WebviewUrl::App("index.html?surface=settings".into()),
    )
    .additional_browser_args(crate::platform::WEBVIEW_BROWSER_ARGS)
    .title(text(crate::prefs::current(app).language, Text::SettingsTitle))
    .decorations(true)
    .resizable(true)
    .inner_size(640.0, 1040.0)
    .visible(false)
}

/// Raise the decorated Windows settings window. Hidden until built, then shown.
pub fn open<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    if let Some(window) = app.get_webview_window(SETTINGS_LABEL) {
        window.show().map_err(|err| err.to_string())?;
        let _ = window.set_focus();
        return Ok(());
    }
    let window = settings_builder(app)
        .build()
        .map_err(|err| err.to_string())?;
    window.show().map_err(|err| err.to_string())?;
    let _ = window.set_focus();
    Ok(())
}

/// Hide the settings window. Destroy happens off the IPC stack (PR #12).
pub fn hide<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(SETTINGS_LABEL) {
        let _ = window.hide();
    }
}

/// Destroy the settings window. Call only off the invoking webview's command.
pub fn close<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(SETTINGS_LABEL) {
        let _ = window.destroy();
    }
}

/// IPC: open Réglages. Never writes the clipboard. Never a side-effect of commit.
#[tauri::command(rename = "open_settings")]
pub async fn invoke_open_settings<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    let os = app.state::<crate::platform::OsServices>();
    plan_open_settings(&os.clipboard);
    open(&app)
}

/// IPC: Terminé — hide this window, destroy off the stack.
#[tauri::command(rename = "close_settings")]
pub fn invoke_close_settings<R: Runtime>(
    app: AppHandle<R>,
    window: Window<R>,
) -> Result<(), String> {
    if window.label() != SETTINGS_LABEL {
        return Ok(());
    }
    hide(&app);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        close(&app);
    });
    Ok(())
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

    #[test]
    fn settings_label_is_the_stable_capability_name() {
        assert_eq!(SETTINGS_LABEL, "settings");
    }

    #[test]
    fn settings_window_uses_native_windows_chrome() {
        let prod = include_str!("settings.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("prod");
        assert!(
            prod.contains("decorations(true)"),
            "DS §07: Windows chrome is native decorations, not drawn dots"
        );
        assert!(
            !prod.contains("decorations(false)"),
            "the settings window is a real window, not a frameless overlay"
        );
        assert!(
            !prod.contains("transparent(true)"),
            "transparent WebView2 windows paint nothing on Windows"
        );
        // Le titre vient du catalogue, dans la langue des préférences : « Réglages » / « Settings ».
        let builder = prod
            .split("fn settings_builder")
            .nth(1)
            .and_then(|rest| rest.split("\n}").next())
            .expect("fn settings_builder");
        assert!(
            builder.contains(".title(text(crate::prefs::current(app).language, Text::SettingsTitle))"),
            "the window title is Réglages, read from the catalogue:\n{builder}"
        );
        use novashot_core::i18n::{text, Lang, Text};
        assert_eq!(text(Lang::Fr, Text::SettingsTitle), "Réglages");
        assert_eq!(text(Lang::En, Text::SettingsTitle), "Settings");
        for fire in ["#ff5f57", "#febc2e", "#28c840"] {
            assert!(
                !prod.contains(fire),
                "macOS traffic light {fire} must not be drawn on the product settings"
            );
        }
    }

    #[test]
    fn plan_open_settings_never_writes_the_clipboard() {
        let log = CallLog::new();
        let clipboard = MockClipboard {
            log: Arc::clone(&log),
        };
        plan_open_settings(&clipboard);
        assert!(
            !log.names().contains(&"write_image_and_path"),
            "open_settings must not write the clipboard"
        );
        assert!(!log.names().contains(&"write_file"));
    }

    #[test]
    fn capability_lists_the_settings_label() {
        let capability: serde_json::Value =
            serde_json::from_str(include_str!("../capabilities/default.json"))
                .expect("capabilities/default.json must parse");
        let windows: Vec<String> = capability["windows"]
            .as_array()
            .expect("windows array")
            .iter()
            .map(|value| value.as_str().expect("string label").to_string())
            .collect();
        assert!(
            windows.contains(&"settings".to_string()),
            "capability windows must list settings, got {windows:?}"
        );
        for kept in ["main", "widget", "overlay-*", "editor-*"] {
            assert!(
                windows.contains(&kept.to_string()),
                "{kept} must keep its capability"
            );
        }
    }
}
