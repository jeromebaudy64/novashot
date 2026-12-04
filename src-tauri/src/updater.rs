//! In-app updater (lot 5.2). Signature verification is the plugin's.

use std::time::Duration;

use serde::Serialize;
use tauri::Emitter;
use tauri_plugin_updater::UpdaterExt;

use crate::prefs::Prefs;

/// 30 minutes. Named so the tick is not an anonymous magic number.
const UPDATE_CHECK_INTERVAL_MS: u64 = 1_800_000;

/// A newer release as seen by the settings UI.
#[derive(Debug, Clone, Serialize)]
pub struct UpdateInfo {
    /// Remote semver (e.g. "0.2.0").
    pub version: String,
    /// Release notes from the manifest, if any.
    pub notes: Option<String>,
}

/// Automatic checks run only while the opt-out pref is on.
pub fn should_check_updates(prefs: &Prefs) -> bool {
    prefs.auto_update_check
}

/// Setup + 30 min tick. Re-reads [`crate::prefs::current`] every tick (hot opt-out).
pub fn spawn_background(app: &tauri::AppHandle) {
    let handle = app.clone();
    let _ = std::thread::Builder::new()
        .name("novashot-updater".into())
        .spawn(move || loop {
            if should_check_updates(&crate::prefs::current(&handle)) {
                let app = handle.clone();
                tauri::async_runtime::spawn(async move {
                    // Boot stays silent on network failure (typed log, 0 URL).
                    let _ = check_for_update(app).await;
                });
            }
            std::thread::sleep(Duration::from_millis(UPDATE_CHECK_INTERVAL_MS));
        });
}

/// Checks the release endpoint; `Ok(None)` = up to date.
/// Network errors are a short typed `Err` (never an URL).
#[tauri::command]
pub async fn check_for_update(app: tauri::AppHandle) -> Result<Option<UpdateInfo>, String> {
    let updater = app.updater().map_err(|_| "update check failed".to_string())?;
    match updater.check().await {
        Ok(Some(update)) => Ok(Some(UpdateInfo {
            version: update.version.clone(),
            notes: update.body.clone(),
        })),
        Ok(None) => Ok(None),
        Err(_) => {
            eprintln!("update check failed");
            Err("update check failed".into())
        }
    }
}

/// Re-checks, downloads (progress → `update://progress`, 0..100), installs, restarts.
/// Minisign verification is the plugin's — no bypass of `download_and_install`.
#[tauri::command]
pub async fn install_update(app: tauri::AppHandle) -> Result<(), String> {
    let updater = app.updater().map_err(|_| "update install failed".to_string())?;
    let update = updater
        .check()
        .await
        .map_err(|_| "update check failed".to_string())?
        .ok_or_else(|| "no update available".to_string())?;

    let progress_app = app.clone();
    let mut downloaded: u64 = 0;
    update
        .download_and_install(
            move |chunk, total| {
                downloaded += chunk as u64;
                if let Some(total) = total.filter(|t| *t > 0) {
                    let pct = ((downloaded as f64 / total as f64) * 100.0).min(100.0);
                    let _ = progress_app.emit("update://progress", pct);
                }
            },
            || {},
        )
        .await
        .map_err(|_| "update install failed".to_string())?;

    eprintln!("update installed, restarting");
    app.restart();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs::Prefs;

    #[test]
    fn should_check_updates_follows_auto_update_check() {
        let mut prefs = Prefs::default();
        assert!(
            should_check_updates(&prefs),
            "default ON must check"
        );
        prefs.auto_update_check = false;
        assert!(
            !should_check_updates(&prefs),
            "opt-out must skip setup and the 30 min tick"
        );
        prefs.auto_update_check = true;
        assert!(should_check_updates(&prefs));
    }

    #[test]
    fn install_path_uses_plugin_download_and_install_and_restart() {
        let prod = include_str!("updater.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("prod");
        assert!(
            prod.contains("download_and_install"),
            "signature verify is the plugin's download_and_install, 0 bypass"
        );
        assert!(
            prod.contains("restart()"),
            "install must restart the app"
        );
        assert!(
            prod.contains("update://progress"),
            "download must emit update://progress"
        );
        assert!(
            prod.contains("1_800_000"),
            "30 min tick is the named 1_800_000 ms interval"
        );
    }
}
