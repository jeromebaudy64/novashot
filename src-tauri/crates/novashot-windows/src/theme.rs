//! Thème de la barre des tâches et taille d'icône système — ce que la zone de notification lit.
//!
//! La barre des tâches et son panneau de débordement suivent `SystemUsesLightTheme` (mode
//! Windows), pas `AppsUseLightTheme` (mode des applications) : un poste peut avoir des
//! applications sombres et une barre claire.

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{ERROR_KEY_DELETED, ERROR_SUCCESS};
use windows::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};
use windows::Win32::System::Registry::{
    RegCloseKey, RegGetValueW, RegNotifyChangeKeyValue, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER,
    KEY_NOTIFY, KEY_QUERY_VALUE, REG_NOTIFY_CHANGE_LAST_SET, REG_NOTIFY_CHANGE_NAME, RRF_RT_ANY,
    RRF_RT_REG_DWORD,
};
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetSystemMetricsForDpi};
use windows::Win32::UI::WindowsAndMessaging::SM_CXSMICON;

/// HKCU key carrying the Windows light / dark mode values.
pub const PERSONALIZE_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
/// 1 = taskbar and notification area light, 0 = dark.
pub const SYSTEM_LIGHT_VALUE: &str = "SystemUsesLightTheme";

/// Reads a DWORD under HKCU; `None` when the key or the value is missing or not a DWORD.
pub fn read_user_dword(subkey: &str, value: &str) -> Option<u32> {
    let subkey = HSTRING::from(subkey);
    let value = HSTRING::from(value);
    let mut data: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            PCWSTR(value.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut data as *mut u32 as *mut core::ffi::c_void),
            Some(&mut size),
        )
    };
    (status == ERROR_SUCCESS).then_some(data)
}

/// `SystemUsesLightTheme` of the current user (`None` when unreadable).
pub fn system_uses_light_theme() -> Option<u32> {
    read_user_dword(PERSONALIZE_KEY, SYSTEM_LIGHT_VALUE)
}

/// Locale name of the Windows display language (`fr-FR`, `en-US`…); `None` when unreadable.
pub fn ui_locale_name() -> Option<String> {
    // 85 = LOCALE_NAME_MAX_LENGTH, zéro final compris.
    let mut name = [0u16; 85];
    let langid = unsafe { GetUserDefaultUILanguage() };
    let written = unsafe { LCIDToLocaleName(u32::from(langid), Some(&mut name), 0) };
    if written <= 1 {
        return None;
    }
    String::from_utf16(&name[..(written as usize - 1)]).ok()
}

/// Small-icon size, in px, at the system DPI (16 at 100 %, 20 at 125 %, … 32 at 200 %).
/// This is the slot the shell gives a notification-area icon.
pub fn small_icon_px() -> u32 {
    let px = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem()) };
    if px > 0 {
        px as u32
    } else {
        16
    }
}

/// Watches `value` under HKCU `subkey` on a dedicated thread: each write to the key wakes the
/// thread, which calls `on_change` when the value differs from the last one seen. The thread
/// ends when the key cannot be opened or watched anymore (deleted key, process exit).
pub fn watch_user_dword<F>(subkey: &str, value: &str, mut on_change: F) -> Result<(), String>
where
    F: FnMut(Option<u32>) + Send + 'static,
{
    let subkey = subkey.to_string();
    let value = value.to_string();
    let wide = HSTRING::from(subkey.as_str());
    let mut key = HKEY::default();
    let opened = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide.as_ptr()),
            None,
            KEY_NOTIFY | KEY_QUERY_VALUE,
            &mut key,
        )
    };
    if opened != ERROR_SUCCESS {
        return Err(format!("cannot watch HKCU\\{subkey}: {opened:?}"));
    }
    // Un HKEY se partage entre fils ; il est fermé par le fil qui le surveille.
    let raw = key.0 as usize;
    std::thread::Builder::new()
        .name("novashot-theme-watch".into())
        .spawn(move || {
            let key = HKEY(raw as *mut core::ffi::c_void);
            let mut last = read_user_dword(&subkey, &value);
            loop {
                // Synchrone : le fil dort jusqu'à la prochaine écriture dans la clé.
                let woke = unsafe {
                    RegNotifyChangeKeyValue(
                        key,
                        false,
                        REG_NOTIFY_CHANGE_LAST_SET | REG_NOTIFY_CHANGE_NAME,
                        None,
                        false,
                    )
                };
                if woke != ERROR_SUCCESS {
                    break;
                }
                let now = read_user_dword(&subkey, &value);
                if now.is_none() && key_gone(key) {
                    break;
                }
                if now != last {
                    last = now;
                    on_change(now);
                }
            }
            unsafe {
                let _ = RegCloseKey(key);
            }
        })
        .map(|_| ())
        .map_err(|err| err.to_string())
}

/// A watched key that was deleted answers every query with `ERROR_KEY_DELETED`.
fn key_gone(key: HKEY) -> bool {
    let mut size = 0u32;
    let status = unsafe {
        RegGetValueW(
            key,
            PCWSTR::null(),
            PCWSTR::null(),
            RRF_RT_ANY,
            None,
            None,
            Some(&mut size),
        )
    };
    status == ERROR_KEY_DELETED
}

/// Calls `on_change` with the new `SystemUsesLightTheme` each time Windows switches mode.
pub fn watch_system_theme<F>(on_change: F) -> Result<(), String>
where
    F: FnMut(Option<u32>) + Send + 'static,
{
    watch_user_dword(PERSONALIZE_KEY, SYSTEM_LIGHT_VALUE, on_change)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    use std::sync::mpsc;
    use std::time::Duration;

    fn reg(args: &[&str]) {
        let status = Command::new("reg").args(args).output().expect("reg.exe");
        assert!(
            status.status.success(),
            "reg {args:?}: {}",
            String::from_utf8_lossy(&status.stderr)
        );
    }

    #[test]
    fn reads_the_taskbar_theme_of_this_session() {
        assert_eq!(
            (PERSONALIZE_KEY, SYSTEM_LIGHT_VALUE),
            (
                r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
                "SystemUsesLightTheme"
            ),
            "the notification area follows the Windows mode, not AppsUseLightTheme"
        );
        let value = system_uses_light_theme();
        assert!(
            matches!(value, Some(0) | Some(1)),
            "Windows 10/11 always carries SystemUsesLightTheme as 0 or 1, got {value:?}"
        );
        assert_eq!(
            read_user_dword(PERSONALIZE_KEY, "NoSuchValueForNovaShot"),
            None,
            "a missing value reads as None"
        );
    }

    #[test]
    fn small_icon_follows_the_system_dpi() {
        let dpi = unsafe { GetDpiForSystem() };
        let px = small_icon_px();
        assert_eq!(
            px,
            (16 * dpi + 48) / 96,
            "SM_CXSMICON scales with the system DPI ({dpi})"
        );
    }

    /// Clé HKCU jetable : une écriture réveille l'observateur avec la nouvelle valeur ; une
    /// écriture d'une **autre** valeur de la clé (comme `AppsUseLightTheme` à côté de
    /// `SystemUsesLightTheme`) le réveille sans le rappeler ; la suppression de la clé arrête le
    /// fil sans rapporter de valeur.
    #[test]
    fn watch_wakes_on_a_write_and_stops_when_the_key_goes() {
        let subkey = format!(r"Software\NovaShotTest\theme-watch-{}", std::process::id());
        let full = format!(r"HKCU\{subkey}");
        reg(&["add", &full, "/v", "Probe", "/t", "REG_DWORD", "/d", "0", "/f"]);
        let (tx, rx) = mpsc::channel();
        watch_user_dword(&subkey, "Probe", move |value| {
            let _ = tx.send(value);
        })
        .expect("watch the test key");
        std::thread::sleep(Duration::from_millis(100));
        reg(&["add", &full, "/v", "Probe", "/t", "REG_DWORD", "/d", "1", "/f"]);
        let first = rx.recv_timeout(Duration::from_secs(5));
        reg(&["add", &full, "/v", "Other", "/t", "REG_DWORD", "/d", "7", "/f"]);
        let neighbour = rx.recv_timeout(Duration::from_millis(800));
        reg(&["add", &full, "/v", "Probe", "/t", "REG_DWORD", "/d", "0", "/f"]);
        let second = rx.recv_timeout(Duration::from_secs(5));
        reg(&["delete", r"HKCU\Software\NovaShotTest", "/f"]);
        assert_eq!(first, Ok(Some(1)), "a write wakes the watcher with the new value");
        assert_eq!(
            neighbour,
            Err(mpsc::RecvTimeoutError::Timeout),
            "another value of the key changed: the watched one did not, nothing is reported"
        );
        assert_eq!(second, Ok(Some(0)), "the next change of the watched value is reported");
        let after = rx.recv_timeout(Duration::from_secs(2));
        assert!(
            matches!(after, Err(mpsc::RecvTimeoutError::Disconnected)),
            "the watcher ends (and drops its callback) once the key is gone, got {after:?}"
        );
    }

    #[test]
    fn watching_a_missing_key_is_an_error() {
        let err = watch_user_dword(r"Software\NovaShotTest\absent-key-for-sure", "Probe", |_| {})
            .expect_err("no key, no watcher");
        assert!(err.contains("cannot watch"), "{err}");
    }
}
