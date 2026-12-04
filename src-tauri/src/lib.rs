mod drag;
mod editor;
mod exclusion;
mod hotkey;
mod latency;
mod overlay;
mod platform;
mod prefs;
mod purge;
mod save;
mod session;
mod settings;
mod sharedframe;
mod stack;
mod thumb;
mod tray;
mod updater;
mod widget;

use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Lot 0.1 : fenêtre vide, pas d'overlay / widget / éditeur dans lib.rs.
    // Lot 0.2 : les impls OS vivent dans platform, pas ici.
    // Lot 0.5 : raccourci dans hotkey (Rust).
    // Lot 0.6 : drag-out dans drag.rs (mousedown → start_drag_out).
    // Lot 1.1 : overlay runtime dans overlay.rs ; session::begin depuis hotkey.
    // Lot 2.1 : un overlay par moniteur (overlay-<k>), gel des N avant tout affichage.
    // Lot 2.2 : ⏎ prend l'écran du curseur (résolu en Rust) ; barre d'indication 3 segments.
    // Lot 2.3 : mode fenêtre — rectangles anonymes, 0 titre, bbox recoupée contre le gel.
    // Lot 2.4 : zone à cheval composée (stitch), tracé mémorisé et diffusé (zone_trace),
    //           widget posé aux coins d'une zone de travail (rcWork).
    // Lot 3.1 : éditeur `editor-<n>`, Annoter / ⏎, chrome Windows natif, Échap.
    // Lot 4.1 : fenêtre Réglages (chrome Windows), prefs JSON, interrupteurs post-capture.
    // Lot 4.3 : occupation / purge du temp ; tick auto-purge au setup et à chaque Alt+S.
    // Pile des 10 (label `stack`) + icône zone de notification (thème de la barre, menu avec Quitter).
    // Lot 5.2 : updater in-app (plugin + check au setup / tick 30 min, hors Alt+S).
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(hotkey::plugin())
        .plugin(drag::plugin())
        .manage(platform::OsServices::new())
        .manage(hotkey::HotkeyState::new())
        .manage(session::SessionState::new())
        .manage(prefs::PrefsState::new())
        .manage(stack::StackState::new())
        .setup(|app| {
            prefs::load_into(app.handle());
            updater::spawn_background(app.handle());
            purge::tick(app.handle());
            tray::install(app.handle());
            app.handle()
                .state::<hotkey::HotkeyState>()
                .seed_combo(prefs::current(app.handle()).combo);
            hotkey::install(app.handle());
            overlay::prewarm(app.handle());
            #[cfg(windows)]
            {
                let _ = novashot_windows::WindowsCapture::arm_attached();
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            hotkey::hotkey_snapshot,
            hotkey::set_hotkey,
            hotkey::suspend_hotkey,
            hotkey::resume_hotkey,
            drag::start_drag_out,
            session::invoke_cancel_session,
            session::invoke_zone_trace,
            session::invoke_commit_zone,
            session::invoke_commit_fullscreen,
            session::invoke_commit_window,
            session::invoke_window_rects,
            session::invoke_set_mode,
            session::overlay_snapshot,
            session::invoke_overlay_frame,
            session::invoke_overlay_painted,
            session::invoke_focus_overlay,
            session::widget_snapshot,
            session::invoke_close_widget,
            session::invoke_recopy,
            session::invoke_save_committed,
            session::invoke_drag_committed,
            session::invoke_open_editor,
            session::invoke_close_editor,
            session::editor_snapshot,
            session::invoke_copy_annotated,
            session::invoke_finish_editor,
            session::invoke_save_annotated,
            session::invoke_save_annotated_silent,
            session::invoke_drag_annotated,
            settings::invoke_open_settings,
            settings::invoke_close_settings,
            prefs::invoke_prefs_snapshot,
            prefs::invoke_prefs_defaults,
            prefs::invoke_save_prefs,
            prefs::invoke_pick_save_dir,
            purge::invoke_temp_occupation,
            purge::invoke_reveal_temp,
            purge::invoke_purge_temp,
            updater::check_for_update,
            updater::install_update,
            stack::invoke_open_stack,
            stack::invoke_close_stack,
            stack::invoke_stack_snapshot,
            stack::invoke_stack_copy,
            stack::invoke_stack_annotate,
            stack::invoke_stack_save,
            stack::invoke_stack_clear,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
