//! Icône de la zone de notification : la marque de la planche, variante suivant le thème de la
//! barre des tâches, à la taille exacte de l'emplacement ; menu natif à trois items.

use novashot_core::i18n::{text, Lang, Text};
use tauri::image::Image;
use tauri::menu::{IsMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::{AppHandle, Manager, Runtime};

/// Frame sizes shipped, in px: 100, 125, 150, 175 and 200 % of a 16 px slot.
pub const TRAY_FRAMES: [u32; 5] = [16, 20, 24, 28, 32];

/// Menu items as `(id, label)` in `lang`, in display order. Quitter is the operator's decision
/// of 2026-11-11; it stands apart behind a native separator.
pub fn tray_menu(lang: Lang) -> Vec<(&'static str, &'static str)> {
    vec![
        ("settings", text(lang, Text::MenuSettings)),
        ("stack", text(lang, Text::MenuStack)),
        ("quit", text(lang, Text::MenuQuit)),
    ]
}

/// What a menu item does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayAction {
    OpenSettings,
    OpenStack,
    Quit,
}

/// Maps a menu id to its action; an unknown id does nothing.
pub fn menu_action(id: &str) -> Option<TrayAction> {
    match id {
        "settings" => Some(TrayAction::OpenSettings),
        "stack" => Some(TrayAction::OpenStack),
        "quit" => Some(TrayAction::Quit),
        _ => None,
    }
}

/// Theme of the taskbar the icon is drawn on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayTheme {
    Dark,
    Light,
}

/// Taskbar theme from `SystemUsesLightTheme`: non-zero = light; unreadable = the reference
/// mark of the planche, drawn for a dark ground.
pub fn theme_from_registry(system_uses_light_theme: Option<u32>) -> TrayTheme {
    match system_uses_light_theme {
        Some(value) if value != 0 => TrayTheme::Light,
        _ => TrayTheme::Dark,
    }
}

/// Frame for the system small-icon size: the smallest shipped frame that fills the slot,
/// else the largest (the shell scales it up past 200 %).
pub fn tray_frame_px(small_icon_px: u32) -> u32 {
    TRAY_FRAMES
        .iter()
        .copied()
        .find(|&frame| frame >= small_icon_px)
        .unwrap_or(TRAY_FRAMES[TRAY_FRAMES.len() - 1])
}

/// PNG bytes of the tray icon for a theme and a small-icon size. Frames are the planche's
/// `novashot` (dark ground) and `novashot-clair` (light ground), reduced by
/// `scripts/generate-tray-icon.mjs`.
pub fn tray_png(theme: TrayTheme, small_icon_px: u32) -> &'static [u8] {
    match (theme, tray_frame_px(small_icon_px)) {
        (TrayTheme::Dark, 16) => include_bytes!("../icons/tray-on-dark-16.png"),
        (TrayTheme::Dark, 20) => include_bytes!("../icons/tray-on-dark-20.png"),
        (TrayTheme::Dark, 24) => include_bytes!("../icons/tray-on-dark-24.png"),
        (TrayTheme::Dark, 28) => include_bytes!("../icons/tray-on-dark-28.png"),
        (TrayTheme::Dark, _) => include_bytes!("../icons/tray-on-dark-32.png"),
        (TrayTheme::Light, 16) => include_bytes!("../icons/tray-on-light-16.png"),
        (TrayTheme::Light, 20) => include_bytes!("../icons/tray-on-light-20.png"),
        (TrayTheme::Light, 24) => include_bytes!("../icons/tray-on-light-24.png"),
        (TrayTheme::Light, 28) => include_bytes!("../icons/tray-on-light-28.png"),
        (TrayTheme::Light, _) => include_bytes!("../icons/tray-on-light-32.png"),
    }
}

#[cfg(windows)]
fn system_uses_light_theme() -> Option<u32> {
    novashot_windows::system_uses_light_theme()
}

#[cfg(not(windows))]
fn system_uses_light_theme() -> Option<u32> {
    None
}

#[cfg(windows)]
fn small_icon_px() -> u32 {
    novashot_windows::small_icon_px()
}

#[cfg(not(windows))]
fn small_icon_px() -> u32 {
    TRAY_FRAMES[0]
}

/// Place the icon and its menu. Failures are logged: Alt+S must still bind.
pub fn install<R: Runtime>(app: &AppHandle<R>) {
    if let Err(err) = install_inner(app) {
        eprintln!("tray install failed: {err}");
    }
}

/// The native menu in `lang`: product items, a separator, then Quitter.
fn build_menu<R: Runtime>(app: &AppHandle<R>, lang: Lang) -> Result<Menu<R>, String> {
    let mut items = Vec::new();
    for (id, label) in tray_menu(lang) {
        items.push(
            MenuItem::with_id(app, id, label, true, None::<&str>).map_err(|err| err.to_string())?,
        );
    }
    let separator = PredefinedMenuItem::separator(app).map_err(|err| err.to_string())?;
    let (quit, product) = items.split_last().ok_or("empty tray menu")?;
    let mut refs: Vec<&dyn IsMenuItem<R>> =
        product.iter().map(|item| item as &dyn IsMenuItem<R>).collect();
    refs.push(&separator);
    refs.push(quit);
    Menu::with_items(app, &refs).map_err(|err| err.to_string())
}

/// Language switch: the installed icon takes the menu in `lang`. No icon, nothing to do.
pub fn rebuild_menu<R: Runtime>(app: &AppHandle<R>, lang: Lang) {
    let Some(tray) = app.try_state::<TrayIcon<R>>() else {
        return;
    };
    match build_menu(app, lang) {
        Ok(menu) => {
            let _ = tray.set_menu(Some(menu));
        }
        Err(err) => eprintln!("tray menu not rebuilt: {err}"),
    }
}

fn install_inner<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    let menu = build_menu(app, crate::prefs::current(app).language)?;
    let px = small_icon_px();
    let theme = theme_from_registry(system_uses_light_theme());
    let icon = Image::from_bytes(tray_png(theme, px)).map_err(|err| err.to_string())?;
    let tray = TrayIconBuilder::new()
        .icon(icon)
        .menu(&menu)
        .show_menu_on_left_click(true)
        .tooltip("NovaShot")
        .on_menu_event(|app, event| on_menu(app, event.id.as_ref()))
        .build(app)
        .map_err(|err| err.to_string())?;
    follow_theme(tray.clone(), px);
    // Sans handle, l'icône est droppée et quitte la zone de notification.
    app.manage(tray);
    Ok(())
}

/// Swap the icon when Windows switches between light and dark mode, without a restart.
fn follow_theme<R: Runtime>(tray: TrayIcon<R>, px: u32) {
    #[cfg(windows)]
    {
        let watched = novashot_windows::watch_system_theme(move |value| {
            let theme = theme_from_registry(value);
            if let Ok(icon) = Image::from_bytes(tray_png(theme, px)) {
                let _ = tray.set_icon(Some(icon));
            }
        });
        if let Err(err) = watched {
            eprintln!("tray theme not followed: {err}");
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (tray, px);
    }
}

/// Menu event, on the event loop: hand the action to a worker thread. Building a window or
/// calling the global-shortcut plugin from the loop waits on the loop itself (postmortems
/// 2026-09-14 and 2026-11-11).
fn on_menu<R: Runtime>(app: &AppHandle<R>, id: &str) {
    let Some(action) = menu_action(id) else {
        return;
    };
    let app = app.clone();
    std::thread::spawn(move || run_action(&app, action));
}

fn run_action<R: Runtime>(app: &AppHandle<R>, action: TrayAction) {
    match action {
        TrayAction::OpenSettings => {
            let _ = crate::settings::open(app);
        }
        TrayAction::OpenStack => {
            let _ = crate::stack::open(app);
        }
        TrayAction::Quit => quit_app(app),
    }
}

/// Quitter : release Alt+S, close the capture sessions, then end the app (windows destroyed by
/// the runtime). Temporary captures stay: the purge owns them.
fn quit_app<R: Runtime>(app: &AppHandle<R>) {
    crate::hotkey::release_for_exit(app);
    #[cfg(windows)]
    {
        let _ = novashot_windows::WindowsCapture::disarm();
    }
    app.exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prod_source() -> String {
        include_str!("tray.rs")
            .replace("\r\n", "\n")
            .split("#[cfg(test)]")
            .next()
            .expect("prod")
            .to_string()
    }

    /// Text of `fn <name>` from its signature to its closing brace; `None` when absent.
    fn fn_body(src: &str, name: &str) -> Option<String> {
        let start = [format!("fn {name}("), format!("fn {name}<")]
            .iter()
            .filter_map(|needle| src.find(needle.as_str()))
            .min()?;
        let open = start + src[start..].find('{')?;
        let mut depth = 0usize;
        for (offset, ch) in src[open..].char_indices() {
            match ch {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(src[start..open + offset + 1].to_string());
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// Production text with the bodies of the named functions removed.
    fn prod_without(names: &[&str]) -> String {
        let mut prod = prod_source();
        for name in names {
            if let Some(body) = fn_body(&prod, name) {
                prod = prod.replacen(&body, "", 1);
            }
        }
        prod
    }

    // Décision opérateur du 2026-11-11 : « on peut pas quitter ni rien faire d'autre… il faut
    // corriger ça ». Elle annule la règle « exactement deux items, pas de Quitter ».
    #[test]
    fn tray_menu_offers_settings_stack_then_quit() {
        use novashot_core::i18n::Lang;
        assert_eq!(
            tray_menu(Lang::Fr),
            vec![
                ("settings", "Réglages…"),
                ("stack", "Les 10 dernières"),
                ("quit", "Quitter NovaShot"),
            ],
            "clic droit = menu natif : Réglages…, Les 10 dernières, puis Quitter NovaShot"
        );
        assert_eq!(
            tray_menu(Lang::En),
            vec![
                ("settings", "Settings…"),
                ("stack", "Last 10"),
                ("quit", "Quit NovaShot"),
            ],
            "the English menu: same ids, same order, English labels"
        );
    }

    /// Câblage : les libellés viennent du catalogue, dans la langue des préférences, à
    /// l'installation de l'icône.
    #[test]
    fn tray_labels_come_from_the_catalogue_in_the_prefs_language() {
        let prod = prod_source();
        let menu = fn_body(&prod, "tray_menu").expect("fn tray_menu");
        for key in ["Text::MenuSettings", "Text::MenuStack", "Text::MenuQuit"] {
            assert!(menu.contains(key), "tray_menu reads {key} from the catalogue:\n{menu}");
        }
        let install = fn_body(&prod, "install_inner").expect("fn install_inner");
        assert!(
            install.contains("build_menu(app, crate::prefs::current(app).language)"),
            "the menu is built in the language of the prefs:\n{install}"
        );
    }

    #[test]
    fn every_menu_item_has_an_action_and_quit_quits() {
        for (id, label) in tray_menu(novashot_core::i18n::Lang::Fr) {
            assert!(
                menu_action(id).is_some(),
                "menu item {label:?} (id {id:?}) must do something"
            );
        }
        assert_eq!(
            format!("{:?}", menu_action("quit")),
            "Some(Quit)",
            "the quit id maps to the quit action"
        );
        assert_eq!(menu_action("settings"), Some(TrayAction::OpenSettings));
        assert_eq!(menu_action("stack"), Some(TrayAction::OpenStack));
        assert_eq!(menu_action("unknown"), None, "an unknown id does nothing");
    }

    #[test]
    fn right_click_opens_the_attached_menu() {
        let prod = prod_source();
        let install = fn_body(&prod, "install_inner").expect("fn install_inner");
        assert!(
            install.contains(".menu(&menu)"),
            "the menu is attached to the icon at install:\n{install}"
        );
        assert!(
            install.contains("let menu = build_menu(app, crate::prefs::current(app).language)?;"),
            "install attaches the one menu construction, in the prefs language:\n{install}"
        );
        assert!(
            !prod.contains("show_menu_on_right_click(false)"),
            "right click must keep opening the menu"
        );
        // Le menu se construit à un seul endroit (installation et bascule de langue).
        let build = fn_body(&prod, "build_menu").expect("fn build_menu");
        assert!(
            build.contains("PredefinedMenuItem::separator"),
            "Quitter is set apart from the product items by a native separator:\n{build}"
        );
        assert!(
            build.contains("tray_menu(lang)"),
            "the menu items are the catalogue items of the language asked:\n{build}"
        );
        // Garde de structure : le séparateur entre dans le menu, juste avant Quitter, et le
        // menu est construit sur cette liste.
        let separator = build
            .find("refs.push(&separator);")
            .expect("the separator is pushed into the menu");
        let quit = build.find("refs.push(quit);").expect("Quitter is pushed last");
        let built = build
            .find("Menu::with_items(app, &refs)")
            .expect("the menu is built from refs");
        assert!(
            separator < quit && quit < built && build.matches("refs.push(").count() == 2,
            "product items, then the separator, then Quitter, nothing else:\n{build}"
        );
        assert_eq!(
            prod.matches("Menu::with_items(").count(),
            1,
            "one menu construction, shared by install and the language switch"
        );
    }

    /// Bascule de langue : le menu de l'icône installée est remplacé par la même construction,
    /// dans la nouvelle langue ; sans icône installée, rien.
    #[test]
    fn rebuild_menu_swaps_the_menu_of_the_installed_icon() {
        let prod = prod_source();
        let rebuild = fn_body(&prod, "rebuild_menu").expect("fn rebuild_menu");
        for wired in ["try_state::<TrayIcon<R>>()", "build_menu(app, lang)", ".set_menu(Some(menu))"] {
            assert!(rebuild.contains(wired), "rebuild_menu wires {wired}:\n{rebuild}");
        }
    }

    /// Les actions du menu s'exécutent hors de la boucle d'événements : une construction de
    /// fenêtre ou un appel au plugin de raccourci depuis la boucle attend la boucle elle-même
    /// (postmortems 2026-09-14 et 2026-11-11). Balayage : tout ce qui ouvre une fenêtre, touche
    /// le raccourci ou quitte vit dans `run_action` / `quit_app`, que seul un `spawn` atteint.
    #[test]
    fn menu_actions_run_off_the_event_loop() {
        let prod = prod_source();
        let on_menu = fn_body(&prod, "on_menu").expect("fn on_menu (menu event handler)");
        let spawn_at = on_menu
            .find("std::thread::spawn(")
            .expect("on_menu hands the action to a worker thread");
        // Durci après mutation (`spawn(move || {}); run_action(…)` restait vert) : l'appel vit
        // DANS l'argument de `spawn`, délimité par ses parenthèses, et nulle part ailleurs.
        let open = spawn_at + "std::thread::spawn".len();
        let mut depth = 0usize;
        let mut close = None;
        for (i, c) in on_menu[open..].char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(open + i);
                        break;
                    }
                }
                _ => {}
            }
        }
        let close = close.expect("spawn( is closed");
        let closure = &on_menu[open..=close];
        assert!(
            closure.contains("move ||") && closure.contains("run_action("),
            "run_action is called inside the spawned closure:\n{on_menu}"
        );
        let outside = format!("{}{}", &on_menu[..spawn_at], &on_menu[close + 1..]);
        assert!(
            !outside.contains("run_action("),
            "run_action is never called on the event loop, outside spawn:\n{on_menu}"
        );
        let install = fn_body(&prod, "install_inner").expect("fn install_inner");
        assert!(
            install.contains("on_menu_event(") && install.contains("on_menu("),
            "the tray menu event goes through on_menu:\n{install}"
        );
        let run = fn_body(&prod, "run_action").expect("fn run_action");
        for call in ["settings::open(", "stack::open(", "quit_app("] {
            assert!(run.contains(call), "run_action dispatches {call}:\n{run}");
        }
        let rest = prod_without(&["run_action", "quit_app", "on_menu"]);
        for banned in [
            "settings::open(",
            "stack::open(",
            "quit_app(",
            "run_action(",
            ".exit(",
            "unregister_all",
            "release_for_exit(",
            "disarm(",
        ] {
            assert!(
                !rest.contains(banned),
                "{banned} must only be reached from the spawned run_action:\n{rest}"
            );
        }
    }

    #[test]
    fn quit_releases_the_hotkey_and_the_capture_before_exiting() {
        let quit = fn_body(&prod_source(), "quit_app").expect("fn quit_app");
        // Le plugin de raccourci ne s'atteint que depuis `hotkey.rs`, sous le tour
        // (`hotkey::tests::the_turn_and_the_plugin_are_reached_only_from_declared_callers`).
        let hotkey = quit
            .find("crate::hotkey::release_for_exit(app)")
            .expect("Quitter releases the global shortcut through hotkey.rs");
        assert!(
            !quit.contains("global_shortcut("),
            "Quitter never calls the shortcut plugin itself:
{quit}"
        );
        let capture = quit
            .find("WindowsCapture::disarm()")
            .expect("Quitter closes the capture sessions");
        let exit = quit.find(".exit(0)").expect("Quitter ends the app");
        assert!(
            hotkey < exit && capture < exit,
            "release Alt+S and the capture sessions, then exit:\n{quit}"
        );
        for banned in ["purge", "remove_file", "remove_dir"] {
            assert!(
                !quit.contains(banned),
                "Quitter leaves the temporary captures to the purge ({banned}):\n{quit}"
            );
        }
    }

    #[test]
    fn tray_theme_follows_the_taskbar_setting() {
        assert_eq!(theme_from_registry(Some(1)), TrayTheme::Light, "barre claire");
        assert_eq!(theme_from_registry(Some(0)), TrayTheme::Dark, "barre sombre");
        assert_eq!(
            theme_from_registry(Some(2)),
            TrayTheme::Light,
            "any non-zero value reads as light"
        );
        assert_eq!(
            theme_from_registry(None),
            TrayTheme::Dark,
            "unreadable value: the reference mark (sur foncé)"
        );
    }

    /// Borne balayée : 0..=64 px. Attendu : la plus petite trame ≥ demande, sinon 32.
    #[test]
    fn tray_frame_matches_the_system_small_icon() {
        let frames = [16u32, 20, 24, 28, 32];
        for asked in 0..=64u32 {
            let expected = frames.iter().copied().find(|&f| f >= asked).unwrap_or(32);
            assert_eq!(
                tray_frame_px(asked),
                expected,
                "small icon {asked} px → frame {expected} px"
            );
        }
        for (dpi_pct, px) in [(100, 16), (125, 20), (150, 24), (175, 28), (200, 32)] {
            assert_eq!(tray_frame_px(px), px, "{dpi_pct} %: exact {px} px frame");
        }
    }

    #[test]
    fn tray_png_is_the_theme_variant_at_the_frame_size() {
        for px in [16u32, 18, 20, 24, 28, 32, 40] {
            let frame = tray_frame_px(px);
            let dark = tray_png(TrayTheme::Dark, px);
            let light = tray_png(TrayTheme::Light, px);
            for (name, bytes) in [("dark", dark), ("light", light)] {
                let image = Image::from_bytes(bytes).expect("tray PNG decodes");
                assert_eq!(
                    (image.width(), image.height()),
                    (frame, frame),
                    "{name} tray icon for a {px} px slot is {frame}×{frame}"
                );
            }
            assert!(dark != light, "{px} px: one variant per taskbar theme");
            // Appariement thème → fichier, relu sur disque (durci après mutation : les dix bras
            // de `tray_png` intervertis restaient verts). La lisibilité de chaque fichier sur
            // les fonds de son thème est tenue par `check-icons`, fichier par fichier.
            let icons = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("icons");
            for (theme, bytes, file) in [
                ("dark", dark, format!("tray-on-dark-{frame}.png")),
                ("light", light, format!("tray-on-light-{frame}.png")),
            ] {
                let on_disk = std::fs::read(icons.join(&file)).expect("tray frame on disk");
                assert!(
                    bytes == on_disk.as_slice(),
                    "{px} px, {theme} taskbar: tray_png must serve {file}"
                );
            }
        }
    }

    /// Câblage : l'installation lit le thème et la taille du système, et suit le thème à chaud.
    #[test]
    fn install_reads_the_system_and_follows_the_theme() {
        let prod = prod_source();
        let install = fn_body(&prod, "install_inner").expect("fn install_inner");
        for wired in [
            "system_uses_light_theme()",
            "small_icon_px()",
            "theme_from_registry(",
            "tray_png(",
            "follow_theme(",
        ] {
            assert!(
                install.contains(wired),
                "install_inner wires {wired}:\n{install}"
            );
        }
        let follow = fn_body(&prod, "follow_theme").expect("fn follow_theme");
        for wired in [
            "watch_system_theme(",
            "theme_from_registry(",
            "tray_png(",
            "set_icon(",
        ] {
            assert!(
                follow.contains(wired),
                "follow_theme wires {wired}:\n{follow}"
            );
        }
    }

    #[test]
    fn tray_icon_is_the_planche_mark_not_the_ink_or_the_app_icon() {
        let prod = prod_source();
        for theme in ["on-dark", "on-light"] {
            for px in [16, 20, 24, 28, 32] {
                let asset = format!("include_bytes!(\"../icons/tray-{theme}-{px}.png\")");
                assert!(prod.contains(&asset), "the tray embeds {asset}");
            }
        }
        assert!(
            !prod.contains("tray-16.png"),
            "the white ink asset vanished on a light taskbar: retired"
        );
        assert!(
            !prod.contains("32x32.png")
                && !prod.contains("icon.png")
                && !prod.contains("default_window_icon"),
            "the tray loads its own frames, not the app icon"
        );
    }

    #[test]
    fn hiding_the_tray_does_not_unregister_the_hotkey() {
        // Seul Quitter (`quit_app`) libère le raccourci ; masquer l'icône n'y touche jamais.
        let prod = prod_without(&["quit_app"]);
        for banned in [
            "unregister_all",
            "unregister(",
            "release_for_exit",
            "hotkey::install",
            "hotkey::plugin",
        ] {
            assert!(
                !prod.contains(banned),
                "masquer l'icône must not touch Alt+S ({banned}):\n{prod}"
            );
        }
        let lib = include_str!("lib.rs");
        assert!(
            lib.contains("hotkey::install"),
            "Alt+S stays registered from setup, independently of the tray"
        );
        assert!(
            lib.contains("tray::install"),
            "the tray is installed at setup, next to the hotkey, not instead of it"
        );
    }

    #[test]
    fn tray_click_builds_a_menu_not_a_mixed_window() {
        let prod = prod_source();
        assert!(
            prod.contains("Menu::with_items") || prod.contains("Menu::new"),
            "clic = menu, pas une fenêtre qui mélange Réglages et la pile:\n{prod}"
        );
        // Les libellés vivent au catalogue : l'ordre se lit dans `tray_menu`, par clé.
        let menu = fn_body(&prod, "tray_menu").expect("fn tray_menu");
        let settings = menu.find("Text::MenuSettings").expect("Réglages… item");
        let stack = menu.find("Text::MenuStack").expect("Les 10 dernières item");
        let quit = menu.find("Text::MenuQuit").expect("Quitter NovaShot item");
        assert!(
            settings < stack && stack < quit,
            "order: Réglages…, Les 10 dernières, Quitter NovaShot"
        );
    }
}
