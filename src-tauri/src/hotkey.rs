//! Lot 0.5 global shortcut: Rust handler, never JS.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutEvent, ShortcutState};

/// Default NovaShot combo (`⌥S` = `Alt+S`).
pub const DEFAULT_COMBO: &str = "Alt+S";

/// Safety net of the suspension: closing Réglages by its cross while it listens does not
/// unmount the page, so the combo comes back by itself after this lease.
const SUSPEND_LEASE: Duration = Duration::from_secs(60);

/// UI-facing registration status. Failed must never be presented as active.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyStatus {
    Active,
    Failed,
}

/// Maps `is_registered` after `register` to the exposed status.
pub fn hotkey_status(registered: bool) -> HotkeyStatus {
    if registered {
        HotkeyStatus::Active
    } else {
        HotkeyStatus::Failed
    }
}

/// Shared hit counter and current combo.
pub struct HotkeyState {
    hits: AtomicU64,
    combo: Mutex<String>,
    /// Claimed once by the first binder. Never a lock: `bind` round-trips to the event-loop
    /// thread, and that thread can itself reach `ensure_bound` through the `hotkey_snapshot`
    /// IPC while it is still inside `setup` (WebView2 creation pumps messages).
    ready: AtomicBool,
    /// Serializes rebind, suspension and resumption so a resume never lands inside a rebind.
    /// Held across plugin calls, so it is only ever taken off the event-loop thread: async
    /// commands (tokio pool), the `install` thread, the lease thread — never a sync command.
    turn_lock: Mutex<()>,
    /// Lease generation: a newer suspension, or any resume, voids the pending lease.
    lease: AtomicU64,
}

impl HotkeyState {
    pub fn new() -> Self {
        Self {
            hits: AtomicU64::new(0),
            combo: Mutex::new(DEFAULT_COMBO.to_string()),
            ready: AtomicBool::new(false),
            turn_lock: Mutex::new(()),
            lease: AtomicU64::new(0),
        }
    }

    /// The turn of one rebind / suspend / resume. Never from the event-loop thread.
    pub fn turn(&self) -> MutexGuard<'_, ()> {
        self.turn_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Claims the one-time bind: `true` for the first caller only. Never blocks — a caller
    /// on the event-loop thread must not wait on a thread that is waiting on that loop.
    pub fn claim_bind(&self) -> bool {
        !self.ready.swap(true, Ordering::SeqCst)
    }

    /// Marks the shortcut as bound (explicit re-bind through `set_hotkey`).
    pub fn mark_bound(&self) {
        self.ready.store(true, Ordering::SeqCst);
    }

    /// The combo in force.
    fn current(&self) -> String {
        self.combo.lock().expect("hotkey combo").clone()
    }

    /// Records the combo in force — the one a rebind kept, never a refused one.
    fn store(&self, combo: &str) {
        *self.combo.lock().expect("hotkey combo") = combo.to_string();
    }

    /// Seed the combo from prefs before [`install`] binds it.
    pub fn seed_combo(&self, combo: String) {
        let combo = combo.trim().to_string();
        if combo.is_empty() {
            return;
        }
        *self.combo.lock().expect("hotkey combo") = combo;
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HotkeySnapshot {
    pub combo: String,
    pub hits: u64,
    pub registered: bool,
    /// Code of the refusal of the last rebind (`taken`, `ctrl_alt`…), read by Réglages.
    pub refusal: Option<&'static str>,
}

#[derive(Clone, Serialize)]
struct HotkeyHit {
    hits: u64,
    combo: String,
}

#[derive(Clone, Serialize)]
struct HotkeyFailed {
    combo: String,
    reason: String,
}

/// Why a combo is not the one in force. [`ComboRefusal::code`] is the key Réglages translates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComboRefusal {
    Empty,
    ContainsSpace,
    CtrlAlt,
    NoModifier,
    Taken,
}

impl ComboRefusal {
    pub fn code(self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::ContainsSpace => "contains_space",
            Self::CtrlAlt => "ctrl_alt",
            Self::NoModifier => "no_modifier",
            Self::Taken => "taken",
        }
    }
}

/// Modifiers in their canonical order.
const MODIFIERS: [&str; 4] = ["ctrl", "alt", "shift", "super"];

/// One accelerator token, modifier aliases folded (`Control` = `Ctrl`, `Meta` = `Super`).
fn canonical_token(token: &str) -> String {
    let lower = token.trim().to_lowercase();
    match lower.as_str() {
        "ctrl" | "control" | "cmdorctrl" | "commandorcontrol" => "ctrl".into(),
        "alt" | "option" | "altgr" => "alt".into(),
        "shift" | "maj" => "shift".into(),
        "super" | "meta" | "win" | "cmd" | "command" => "super".into(),
        _ => lower,
    }
}

/// Canonical tokens — modifiers sorted and deduplicated, keys after — or `None` when a token
/// is blank or no key follows the modifiers.
fn canonical(combo: &str) -> Option<Vec<String>> {
    let tokens: Vec<String> = combo.split('+').map(canonical_token).collect();
    if tokens.iter().any(String::is_empty) {
        return None;
    }
    let mut modifiers: Vec<String> = tokens
        .iter()
        .filter(|t| MODIFIERS.contains(&t.as_str()))
        .cloned()
        .collect();
    modifiers.sort_by_key(|m| MODIFIERS.iter().position(|o| o == m));
    modifiers.dedup();
    let keys: Vec<String> = tokens
        .into_iter()
        .filter(|t| !MODIFIERS.contains(&t.as_str()))
        .collect();
    if keys.is_empty() {
        return None;
    }
    modifiers.extend(keys);
    Some(modifiers)
}

/// Whether two combos name the same keys (case, aliases and modifier order ignored).
fn same_combo(a: &str, b: &str) -> bool {
    matches!((canonical(a), canonical(b)), (Some(a), Some(b)) if a == b)
}

/// Judges a combo before the OS sees it — Réglages is not the only frontier. Refusal order:
/// empty, Space, Ctrl + Alt (AltGr on AZERTY), then none of Ctrl, Alt or Win (Shift plus a
/// key is an ordinary keystroke a global shortcut would steal from every application).
pub fn judge_combo(combo: &str) -> Result<(), ComboRefusal> {
    let tokens = canonical(combo.trim()).ok_or(ComboRefusal::Empty)?;
    let has = |name: &str| tokens.iter().any(|t| t == name);
    if has("space") {
        return Err(ComboRefusal::ContainsSpace);
    }
    if has("ctrl") && has("alt") {
        return Err(ComboRefusal::CtrlAlt);
    }
    if !(has("ctrl") || has("alt") || has("super")) {
        return Err(ComboRefusal::NoModifier);
    }
    Ok(())
}

/// OS side of the global shortcut: the plugin in production, a mock in tests. There is no
/// `unregister_all`: NovaShot withdraws its own combo, one at a time.
pub trait ComboRegistrar {
    fn register(&self, combo: &str) -> Result<(), String>;
    fn unregister(&self, combo: &str);
    fn is_registered(&self, combo: &str) -> bool;
}

/// Registers `combo` and confirms it through [`hotkey_status`].
fn register_now(registrar: &impl ComboRegistrar, combo: &str) -> bool {
    if registrar.register(combo).is_err() {
        return false;
    }
    let registered = registrar.is_registered(combo);
    hotkey_status(registered) == HotkeyStatus::Active
}

/// Outcome of a rebind: the combo in force, and why the wanted one is not, when it is not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rebind {
    pub combo: String,
    pub refusal: Option<ComboRefusal>,
}

/// Replaces `previous` by `wanted` at the OS. Validated first; `previous` withdrawn alone;
/// an OS refusal registers `previous` back (rollback) and keeps it as the combo in force. A
/// rebind ends a suspension: whatever the outcome, the combo in force is given back.
pub fn rebind(registrar: &impl ComboRegistrar, previous: &str, wanted: &str) -> Rebind {
    let wanted = wanted.trim();
    let keep_previous = |refusal: ComboRefusal| {
        if !registrar.is_registered(previous) {
            let _ = registrar.register(previous);
        }
        Rebind {
            combo: previous.to_string(),
            refusal: Some(refusal),
        }
    };
    if let Err(refusal) = judge_combo(wanted) {
        return keep_previous(refusal);
    }
    if same_combo(previous, wanted) {
        let in_force = registrar.is_registered(previous) || register_now(registrar, previous);
        return Rebind {
            combo: previous.to_string(),
            refusal: (!in_force).then_some(ComboRefusal::Taken),
        };
    }
    if registrar.is_registered(previous) {
        registrar.unregister(previous);
    }
    if register_now(registrar, wanted) {
        return Rebind {
            combo: wanted.to_string(),
            refusal: None,
        };
    }
    // Retour arrière : l'ancien redevient actif.
    keep_previous(ComboRefusal::Taken)
}

/// Withdraws `combo` from the OS while Réglages listens for a new one: its keystroke then
/// reaches the page instead of starting a capture.
pub fn suspend(registrar: &impl ComboRegistrar, combo: &str) {
    if registrar.is_registered(combo) {
        registrar.unregister(combo);
    }
}

/// Gives `combo` back to the OS once Réglages stops listening. `true` when it is registered.
pub fn resume(registrar: &impl ComboRegistrar, combo: &str) -> bool {
    registrar.is_registered(combo) || register_now(registrar, combo)
}

/// What `set_hotkey` answers: the snapshot after the rebind, with the refusal code.
pub fn rebind_reply(outcome: &Rebind, snapshot: HotkeySnapshot) -> HotkeySnapshot {
    HotkeySnapshot {
        refusal: outcome.refusal.map(ComboRefusal::code),
        ..snapshot
    }
}

/// The plugin as [`ComboRegistrar`]. Every call round-trips to the event-loop thread: never
/// from that thread, never from a sync command (2026-09-14 release freeze).
struct PluginRegistrar<'a, R: Runtime>(&'a AppHandle<R>);

impl<R: Runtime> ComboRegistrar for PluginRegistrar<'_, R> {
    fn register(&self, combo: &str) -> Result<(), String> {
        self.0
            .global_shortcut()
            .on_shortcut(combo, on_hit::<R>)
            .map_err(|err| err.to_string())
    }

    fn unregister(&self, combo: &str) {
        let _ = self.0.global_shortcut().unregister(combo);
    }

    fn is_registered(&self, combo: &str) -> bool {
        self.0.global_shortcut().is_registered(combo)
    }
}

/// Plugin 2.3.2, handler registered later from Rust (not JS).
pub fn plugin<R: Runtime>() -> tauri::plugin::TauriPlugin<R> {
    tauri_plugin_global_shortcut::Builder::new().build()
}

/// Quitter (tray): withdraws the combo in force, under the turn so no rebind, suspension or
/// resumption lands inside. Off the event-loop thread only: the tray's worker thread.
pub fn release_for_exit<R: Runtime>(app: &AppHandle<R>) {
    let state = app.state::<HotkeyState>();
    let _turn = state.turn();
    withdraw_on(&state, &PluginRegistrar(app));
}

/// Withdraws the combo in force alone — NovaShot never calls `unregister_all`.
fn withdraw_on(state: &HotkeyState, registrar: &impl ComboRegistrar) {
    registrar.unregister(&state.current());
}

/// Bind `Alt+S` off the main thread so `run_on_main_thread` inside the plugin does not deadlock.
pub fn install<R: Runtime>(app: &AppHandle<R>) {
    let handle = app.clone();
    std::thread::spawn(move || {
        ensure_bound(&handle);
    });
}

fn ensure_bound<R: Runtime>(app: &AppHandle<R>) {
    let state = app.state::<HotkeyState>();
    if !state.claim_bind() {
        return;
    }
    let _turn = state.turn();
    let registrar = PluginRegistrar(app);
    let combo = state.current();
    let outcome = bind(&state, &registrar, &combo);
    notify_if_dead(app, &registrar, &outcome);
}

/// Previous combo from `state`, rebind through `registrar`, the kept combo stored, any pending
/// lease voided. The caller holds the turn.
fn bind(state: &HotkeyState, registrar: &impl ComboRegistrar, combo: &str) -> Rebind {
    let previous = state.current();
    let outcome = rebind(registrar, &previous, combo);
    state.store(&outcome.combo);
    state.lease.fetch_add(1, Ordering::SeqCst);
    outcome
}

/// What `registrar` and `state` say now.
fn snapshot_on(state: &HotkeyState, registrar: &impl ComboRegistrar) -> HotkeySnapshot {
    let combo = state.current();
    let registered = registrar.is_registered(&combo);
    HotkeySnapshot {
        combo,
        hits: state.hits.load(Ordering::SeqCst),
        registered,
        refusal: None,
    }
}

/// Body of `set_hotkey` (the caller holds the turn): rebind, then the reply with the refusal.
fn set_hotkey_on(
    state: &HotkeyState,
    registrar: &impl ComboRegistrar,
    combo: &str,
) -> HotkeySnapshot {
    let outcome = bind(state, registrar, combo);
    state.mark_bound();
    rebind_reply(&outcome, snapshot_on(state, registrar))
}

/// Body of `suspend_hotkey` (the caller holds the turn): the combo leaves the OS; returns the
/// generation of the lease that will give it back.
fn suspend_on(state: &HotkeyState, registrar: &impl ComboRegistrar) -> u64 {
    suspend(registrar, &state.current());
    state.lease.fetch_add(1, Ordering::SeqCst) + 1
}

/// Gives the current combo back to the OS and voids the pending lease (turn held).
fn give_back(state: &HotkeyState, registrar: &impl ComboRegistrar) {
    state.lease.fetch_add(1, Ordering::SeqCst);
    resume(registrar, &state.current());
}

/// The lease thread, once [`SUSPEND_LEASE`] has elapsed (turn held): gives the combo back
/// unless a newer suspension, a resume or a rebind voided `generation`.
fn lease_expired_on(state: &HotkeyState, registrar: &impl ComboRegistrar, generation: u64) {
    if state.lease.load(Ordering::SeqCst) == generation {
        give_back(state, registrar);
    }
}

/// Emits `hotkey-failed` only when nothing is active any more: a refusal rolled back leaves
/// the previous combo in service, and the command's reply carries the refusal.
fn notify_if_dead<R: Runtime>(
    app: &AppHandle<R>,
    registrar: &impl ComboRegistrar,
    outcome: &Rebind,
) {
    if let Some(refusal) = outcome.refusal {
        if !registrar.is_registered(&outcome.combo) {
            emit_failed(app, &outcome.combo, refusal.code());
        }
    }
}

/// Rebinds to `combo` and marks the shortcut bound — what Enregistrer (`save_prefs`) applies.
/// Off the event-loop thread only.
pub fn apply_combo<R: Runtime>(app: &AppHandle<R>, combo: &str) -> Rebind {
    let state = app.state::<HotkeyState>();
    let _turn = state.turn();
    let registrar = PluginRegistrar(app);
    let outcome = bind(&state, &registrar, combo);
    state.mark_bound();
    notify_if_dead(app, &registrar, &outcome);
    outcome
}

fn on_hit<R: Runtime>(app: &AppHandle<R>, _shortcut: &Shortcut, event: ShortcutEvent) {
    if event.state != ShortcutState::Pressed {
        return;
    }
    // L'appui est horodaté ici, avant tout changement de fil : le journal de latence en part.
    let pressed = Instant::now();
    let state = app.state::<HotkeyState>();
    let hits = state.hits.fetch_add(1, Ordering::SeqCst) + 1;
    let combo = state.current();
    let _ = app.emit("hotkey", HotkeyHit { hits, combo });

    // Thread worker : WebView2 deadlock si l'overlay est créé depuis un handler Win32.
    let handle = app.clone();
    std::thread::spawn(move || {
        if crate::session::begin(&handle, pressed).is_err() {
            eprintln!("session begin failed");
        }
    });
}

fn emit_failed<R: Runtime>(app: &AppHandle<R>, combo: &str, reason: &str) {
    let _ = app.emit(
        "hotkey-failed",
        HotkeyFailed {
            combo: combo.to_string(),
            reason: reason.to_string(),
        },
    );
}

// Async on purpose: a sync command runs on the event-loop thread, and the plugin holds its
// `shortcuts` mutex across its own `run_on_main_thread` (2026-09-14 release freeze).
#[tauri::command]
pub async fn hotkey_snapshot<R: Runtime>(app: AppHandle<R>) -> HotkeySnapshot {
    ensure_bound(&app);
    snapshot_on(&app.state::<HotkeyState>(), &PluginRegistrar(&app))
}

#[tauri::command]
pub async fn set_hotkey<R: Runtime>(app: AppHandle<R>, combo: String) -> HotkeySnapshot {
    let state = app.state::<HotkeyState>();
    let _turn = state.turn();
    let registrar = PluginRegistrar(&app);
    let reply = set_hotkey_on(&state, &registrar, &combo);
    if let (Some(code), false) = (reply.refusal, reply.registered) {
        emit_failed(&app, &reply.combo, code);
    }
    reply
}

/// Réglages › Modifier… starts listening: the current combo leaves the OS, under a lease.
#[tauri::command]
pub async fn suspend_hotkey<R: Runtime>(app: AppHandle<R>) {
    let state = app.state::<HotkeyState>();
    let _turn = state.turn();
    let generation = suspend_on(&state, &PluginRegistrar(&app));
    let handle = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(SUSPEND_LEASE);
        let state = handle.state::<HotkeyState>();
        let _turn = state.turn();
        lease_expired_on(&state, &PluginRegistrar(&handle), generation);
    });
}

/// Réglages stops listening (Échap, refusal): the current combo comes back.
#[tauri::command]
pub async fn resume_hotkey<R: Runtime>(app: AppHandle<R>) -> HotkeySnapshot {
    let state = app.state::<HotkeyState>();
    let _turn = state.turn();
    let registrar = PluginRegistrar(&app);
    give_back(&state, &registrar);
    snapshot_on(&state, &registrar)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkey_status_is_failed_when_not_registered() {
        assert_ne!(
            hotkey_status(false),
            HotkeyStatus::Active,
            "unregistered shortcut must not be presented as active"
        );
        assert_eq!(hotkey_status(false), HotkeyStatus::Failed);
    }

    #[test]
    fn hotkey_status_is_active_when_registered() {
        assert_eq!(hotkey_status(true), HotkeyStatus::Active);
    }

    #[test]
    fn host_manifest_pins_global_shortcut_2_3_2() {
        let toml = include_str!("../Cargo.toml");
        assert!(
            toml.lines().any(|line| {
                line.contains("tauri-plugin-global-shortcut") && line.contains("2.3.2")
            }),
            "src-tauri/Cargo.toml must depend on tauri-plugin-global-shortcut 2.3.2"
        );
    }

    fn production_src() -> &'static str {
        let src = include_str!("hotkey.rs");
        match src.find("#[cfg(test)]") {
            Some(i) => &src[..i],
            None => src,
        }
    }

    #[test]
    fn hotkey_module_does_not_capture() {
        let src = production_src();
        assert!(
            !src.contains("capture_region"),
            "lot 0.5 must not capture"
        );
        assert!(!src.contains("on_hotkey("), "lot 0.5 must not orchestrate");
        assert!(
            !src.contains("write_image_and_path"),
            "lot 0.5 must not write the clipboard"
        );
    }

    #[test]
    fn app_tsx_does_not_register_shortcut() {
        let app = include_str!("../../src/App.tsx");
        assert!(!app.contains("globalShortcut"));
        assert!(!app.contains("plugin-global-shortcut"));
        assert!(!app.contains("register("));
    }

    /// Lot 3.3: Copier / undo / Enregistrer are local to the editor window.
    /// The only global shortcut remains Alt+S.
    #[test]
    fn editor_shortcuts_are_not_global() {
        let src = production_src();
        for combo in [
            "Control+C",
            "Ctrl+C",
            "Control+Z",
            "Ctrl+Z",
            "Control+S",
            "Ctrl+S",
            "Control+Shift+Z",
        ] {
            assert!(
                !src.contains(combo),
                "hotkey.rs must not register {combo}: editor shortcuts are local"
            );
        }
        assert!(
            src.contains("Alt+S"),
            "the only global shortcut remains Alt+S"
        );
        assert_eq!(DEFAULT_COMBO, "Alt+S");
    }

    /// Lot 4.1: `Modifier…` re-registers through `set_hotkey` in Rust. A conflict
    /// is `hotkey_status(false) == Failed`, never presented as active. JS never
    /// calls `register(`.
    #[test]
    fn set_hotkey_registers_through_bind_and_failed_is_not_active() {
        let src = production_src();
        assert!(
            src.contains("fn set_hotkey"),
            "Modifier… must call the existing set_hotkey command"
        );
        let start = src.find("fn set_hotkey").expect("set_hotkey");
        let rest = &src[start..];
        let open = rest.find('{').expect("set_hotkey body");
        let mut depth = 0i32;
        let mut end = open;
        for (i, ch) in rest[open..].char_indices() {
            match ch {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = open + i;
                        break;
                    }
                }
                _ => {}
            }
        }
        let body = &rest[..=end];
        assert!(
            body.contains("bind("),
            "set_hotkey must re-register through bind, not a JS register(:\n{body}"
        );
        assert_eq!(hotkey_status(false), HotkeyStatus::Failed);
        assert_ne!(hotkey_status(false), HotkeyStatus::Active);
        assert!(
            src.contains("hotkey_status(registered)"),
            "bind must map is_registered through hotkey_status so a conflict is Failed"
        );
    }

    /// Deadlock du bundle release (2026-09-14) : `install` lie depuis un thread qui attend
    /// le thread principal (`run_on_main_thread` + `recv` du plugin) en TENANT `ready` ;
    /// pendant ce temps le thread principal, encore dans `setup` → `overlay::prewarm`, pompe
    /// la création WebView2 et dispatche l'IPC `hotkey_snapshot` de `main` → `ensure_bound`
    /// → `ready.lock()` → gel définitif (tray et `Alt+S` morts). Un verrou ne doit jamais
    /// être tenu pendant l'aller-retour vers le thread principal : `ready` est un atomique
    /// réclamé par `swap`, jamais un `Mutex` gardé pendant `bind`.
    #[test]
    fn ensure_bound_never_holds_a_lock_across_the_main_thread_round_trip() {
        let src = production_src();
        assert!(
            !src.contains("ready: Mutex<bool>"),
            "HotkeyState::ready must not be a Mutex: a guard held across bind() blocks the \
             event-loop thread that bind() itself waits on"
        );
        assert!(
            !src.contains("ready.lock()"),
            "ensure_bound / set_hotkey must never lock `ready`:\n{src}"
        );
        assert!(
            src.contains("ready: AtomicBool"),
            "ready must be an AtomicBool claimed with swap (first caller binds, others return)"
        );
    }

    /// Rejoue les deux threads du dump : le binder a réclamé `ready` et reste occupé (il
    /// attend le thread principal) ; l'appel concurrent — celui du thread principal via
    /// `hotkey_snapshot` — doit repartir aussitôt avec `false`, jamais attendre le binder.
    #[test]
    fn second_claim_returns_at_once_while_the_first_binder_is_busy() {
        use std::sync::mpsc;
        use std::sync::Arc;
        use std::time::Duration;

        let state = Arc::new(HotkeyState::new());
        let (claimed_tx, claimed_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let binder = std::thread::spawn({
            let state = Arc::clone(&state);
            move || {
                assert!(state.claim_bind(), "the first caller binds");
                claimed_tx.send(()).expect("claimed");
                // Occupé pendant bind() : le vrai binder attend ici le thread principal.
                let _ = release_rx.recv();
            }
        });
        claimed_rx.recv().expect("binder claimed");

        let (done_tx, done_rx) = mpsc::channel();
        let main_thread = std::thread::spawn({
            let state = Arc::clone(&state);
            move || {
                let claimed = state.claim_bind();
                done_tx.send(claimed).expect("done");
            }
        });
        let second = done_rx.recv_timeout(Duration::from_millis(500));
        release_tx.send(()).expect("release binder");
        binder.join().expect("binder");
        // Un claim qui bloque ne revient jamais : on ne l'attend pas, on le constate.
        if second.is_ok() {
            main_thread.join().expect("main thread");
        }
        assert_eq!(
            second,
            Ok(false),
            "a concurrent claim must return false at once while the binder is busy, \
             never block on it (event-loop deadlock, 2026-09-14)"
        );
        assert!(
            !state.claim_bind(),
            "once bound, ensure_bound stays a no-op"
        );
    }

    /// Second visage du même gel (banc release après le premier fix, 2026-09-14) : le plugin
    /// global-shortcut 2.3.2 tient SON mutex `shortcuts` pendant son `run_main_thread!`
    /// (`unregister_all`, `register_multiple`). Une commande sync Tauri s'exécute sur le
    /// thread de la boucle : `hotkey_snapshot` → `is_registered` → `shortcuts.lock()` y
    /// attend le binder, qui attend la boucle. Toute commande qui touche le plugin doit être
    /// `async` — elle tourne alors sur le pool, jamais sur le thread de la boucle.
    #[test]
    fn commands_touching_the_global_shortcut_plugin_are_async() {
        let src = production_src();
        for command in [
            "hotkey_snapshot",
            "set_hotkey",
            "suspend_hotkey",
            "resume_hotkey",
        ] {
            assert!(
                src.contains(&format!("pub async fn {command}")),
                "{command} must be an async command: a sync command runs on the event-loop                  thread and blocks on the plugin's shortcuts mutex held across its own                  run_on_main_thread"
            );
            assert!(
                !src.contains(&format!("pub fn {command}")),
                "{command} must not keep a sync (event-loop thread) variant"
            );
        }
    }

    // ---- Lot raccourci (2026-11-11) : rebind, validation, suspension ----------------------

    use std::cell::RefCell;

    /// The OS side, mocked: what we hold, what another application already holds, and every
    /// call in order.
    struct MockRegistrar {
        held: RefCell<Vec<String>>,
        taken_elsewhere: Vec<&'static str>,
        calls: RefCell<Vec<String>>,
    }

    impl MockRegistrar {
        fn new(held: &[&str], taken_elsewhere: &[&'static str]) -> Self {
            Self {
                held: RefCell::new(held.iter().map(|c| (*c).to_string()).collect()),
                taken_elsewhere: taken_elsewhere.to_vec(),
                calls: RefCell::new(Vec::new()),
            }
        }

        fn held(&self) -> Vec<String> {
            self.held.borrow().clone()
        }

        fn calls(&self) -> Vec<String> {
            self.calls.borrow().clone()
        }
    }

    impl ComboRegistrar for MockRegistrar {
        fn register(&self, combo: &str) -> Result<(), String> {
            self.calls.borrow_mut().push(format!("register {combo}"));
            if self.taken_elsewhere.contains(&combo) {
                return Err(format!("Unable to register hotkey: {combo}"));
            }
            self.held.borrow_mut().push(combo.to_string());
            Ok(())
        }

        fn unregister(&self, combo: &str) {
            self.calls.borrow_mut().push(format!("unregister {combo}"));
            self.held.borrow_mut().retain(|held| held != combo);
        }

        fn is_registered(&self, combo: &str) -> bool {
            self.held.borrow().iter().any(|held| held == combo)
        }
    }

    /// Spec point 1: the OS refuses the new combo, the previous one is registered again.
    #[test]
    fn os_refusal_keeps_the_previous_combo_registered() {
        let os = MockRegistrar::new(&["Alt+S"], &["Control+Shift+X"]);
        let _ = rebind(&os, "Alt+S", "Control+Shift+X");
        assert_eq!(
            os.held(),
            vec!["Alt+S".to_string()],
            "an OS refusal must leave Alt+S active (rollback), never no shortcut at all"
        );
    }

    /// Spec point 2: the combo in force (stored, answered, persisted) stays the previous one.
    #[test]
    fn os_refusal_keeps_the_previous_combo_in_force() {
        let os = MockRegistrar::new(&["Alt+S"], &["Control+Shift+X"]);
        let outcome = rebind(&os, "Alt+S", "Control+Shift+X");
        assert_eq!(
            outcome,
            Rebind {
                combo: "Alt+S".into(),
                refusal: Some(ComboRefusal::Taken),
            },
            "a refused combo must never become the stored combo (dead combo in prefs)"
        );
    }

    /// Spec points 2-3: what `set_hotkey` answers carries the kept combo and the refusal code.
    #[test]
    fn rebind_reply_carries_the_kept_combo_and_the_refusal() {
        let outcome = Rebind {
            combo: "Alt+S".into(),
            refusal: Some(ComboRefusal::Taken),
        };
        let snapshot = HotkeySnapshot {
            combo: "Alt+S".into(),
            hits: 3,
            registered: true,
            refusal: None,
        };
        let reply = rebind_reply(&outcome, snapshot);
        assert_eq!(reply.combo, "Alt+S");
        assert!(reply.registered, "the previous combo stays active");
        assert_eq!(
            reply.refusal,
            Some("taken"),
            "Réglages must learn that the combo is already taken"
        );
    }

    /// Spec point 4: a rebind withdraws the previous combo alone — never `unregister_all`.
    #[test]
    fn rebind_withdraws_the_previous_combo_alone() {
        let os = MockRegistrar::new(&["Alt+S"], &[]);
        let outcome = rebind(&os, "Alt+S", "Control+Shift+X");
        assert_eq!(outcome.refusal, None);
        assert_eq!(
            os.calls(),
            vec![
                "unregister Alt+S".to_string(),
                "register Control+Shift+X".to_string()
            ],
            "the rebind must withdraw only its own previous combo"
        );
        assert_eq!(os.held(), vec!["Control+Shift+X".to_string()]);
    }

    /// Quitter (tray) : le combo en vigueur — pas l'ancien, pas tous — est retiré seul.
    #[test]
    fn exit_withdraws_the_combo_in_force_alone() {
        let state = HotkeyState::new();
        state.store("Control+Shift+X");
        let os = MockRegistrar::new(&["Control+Shift+X"], &[]);
        withdraw_on(&state, &os);
        assert_eq!(
            os.calls(),
            vec!["unregister Control+Shift+X".to_string()],
            "Quitter withdraws the combo in force, nothing else"
        );
        assert!(os.held().is_empty(), "nothing stays held after Quitter");
    }

    /// Spec point 5: swept table, in the judging order. A refusal touches neither the OS nor
    /// the combo in force.
    #[test]
    fn invalid_combos_are_refused_before_the_os() {
        let table: [(&str, ComboRefusal); 7] = [
            ("", ComboRefusal::Empty),
            ("Alt+", ComboRefusal::Empty),
            ("Alt+Space", ComboRefusal::ContainsSpace),
            ("Control+Alt+Space", ComboRefusal::ContainsSpace),
            ("Control+Alt+S", ComboRefusal::CtrlAlt),
            ("S", ComboRefusal::NoModifier),
            ("Shift+S", ComboRefusal::NoModifier),
        ];
        for (combo, refusal) in table {
            assert_eq!(judge_combo(combo), Err(refusal), "judge_combo({combo:?})");
            let os = MockRegistrar::new(&["Alt+S"], &[]);
            let outcome = rebind(&os, "Alt+S", combo);
            assert_eq!(
                outcome,
                Rebind {
                    combo: "Alt+S".into(),
                    refusal: Some(refusal),
                },
                "{combo:?} must be refused with {}",
                refusal.code()
            );
            assert!(os.calls().is_empty(), "{combo:?}: the OS must not be touched");
            assert_eq!(os.held(), vec!["Alt+S".to_string()]);
        }
    }

    /// Spec point 5: accepted shapes (Shift alongside Ctrl, Alt or Win is fine).
    #[test]
    fn valid_combos_pass_the_judge() {
        for combo in [
            "Alt+S",
            "Alt+Shift+S",
            "Control+Shift+X",
            "Ctrl+F5",
            "Alt+1",
            "Super+Alt+1",
        ] {
            assert_eq!(judge_combo(combo), Ok(()), "judge_combo({combo:?})");
        }
    }

    /// Spec point 8: listening withdraws the current combo, so its keystroke reaches the page.
    #[test]
    fn suspend_withdraws_the_current_combo() {
        let os = MockRegistrar::new(&["Alt+S"], &[]);
        suspend(&os, "Alt+S");
        assert!(
            os.held().is_empty(),
            "while Réglages listens, Alt+S must not trigger a capture"
        );
    }

    /// Spec point 8: the end of listening gives the combo back.
    #[test]
    fn resume_registers_the_suspended_combo_back() {
        let os = MockRegistrar::new(&[], &[]);
        assert!(resume(&os, "Alt+S"), "resume must report the combo registered");
        assert_eq!(os.held(), vec!["Alt+S".to_string()]);
    }

    /// Spec points 1 + 8: a refused rebind while suspended gives the previous combo back.
    #[test]
    fn os_refusal_while_suspended_gives_the_previous_back() {
        let os = MockRegistrar::new(&[], &["Control+Shift+X"]);
        let outcome = rebind(&os, "Alt+S", "Control+Shift+X");
        assert_eq!(outcome.combo, "Alt+S");
        assert_eq!(
            os.held(),
            vec!["Alt+S".to_string()],
            "the rollback ends the suspension: Alt+S is active again"
        );
    }

    /// Spec points 8 + 11: rebinds, suspension and resumption take turns (no interleaving of
    /// a resume inside a rebind), and the lease gives the combo back if Réglages closes while
    /// listening. The turn is only ever taken off the event-loop thread (async commands,
    /// `install` thread).
    #[test]
    fn rebind_suspend_and_resume_take_turns() {
        let src = production_src();
        for name in [
            "apply_combo",
            "set_hotkey",
            "suspend_hotkey",
            "resume_hotkey",
            "ensure_bound",
        ] {
            let start = src
                .find(&format!("fn {name}<"))
                .unwrap_or_else(|| panic!("fn {name} missing"));
            let rest = &src[start..];
            let end = rest.find("\n}").expect("fn end");
            let body = &rest[..end];
            assert!(
                body.contains(".turn()"),
                "{name} must take HotkeyState::turn() before touching the plugin"
            );
            // Durci après mutation (M13 survivante : le `.turn()` du fil du bail suffisait) —
            // le tour est pris AVANT le premier appel qui touche le plugin.
            let turn_at = body.find(".turn()").expect("turn");
            let plugin_at = ["bind(", "set_hotkey_on(", "suspend_on(", "give_back("]
                .iter()
                .filter_map(|call| {
                    body.match_indices(call)
                        .map(|(at, _)| at)
                        .find(|&at| {
                            !body[..at]
                                .chars()
                                .next_back()
                                .is_some_and(|c| c.is_alphanumeric() || c == '_')
                        })
                })
                .min();
            if let Some(plugin_at) = plugin_at {
                assert!(
                    turn_at < plugin_at,
                    "{name} must take its turn before its first plugin call"
                );
            }
        }
        let suspend_start = src.find("fn suspend_hotkey<").expect("suspend_hotkey");
        let suspend_body = &src[suspend_start..];
        let suspend_body = &suspend_body[..suspend_body.find("\n}").expect("end")];
        assert!(
            suspend_body.contains("SUSPEND_LEASE"),
            "suspend_hotkey must arm the lease that gives the combo back"
        );
    }

    // ---- Contre-passe de revue : le câblage des commandes, pas seulement leurs fonctions ----

    /// `HotkeyState` holding `combo`, as the commands find it.
    fn state_with(combo: &str) -> HotkeyState {
        let state = HotkeyState::new();
        state.seed_combo(combo.to_string());
        state
    }

    /// Body of the production `fn name` (generic or not), up to its closing brace at column 0.
    fn body_of(name: &str) -> &'static str {
        let src = production_src();
        let start = [format!("fn {name}<"), format!("fn {name}(")]
            .iter()
            .filter_map(|head| src.find(head.as_str()))
            .min()
            .unwrap_or_else(|| panic!("fn {name} missing"));
        let rest = &src[start..];
        &rest[..rest.find("\n}").expect("fn end")]
    }

    /// Spec point 2: what `bind` stores is the combo the rebind kept — the refused one never
    /// becomes the state's combo, the accepted one does.
    #[test]
    fn bind_stores_the_kept_combo_never_the_refused_one() {
        let state = state_with("Alt+S");
        let os = MockRegistrar::new(&["Alt+S"], &["Control+Shift+X"]);
        let refused = bind(&state, &os, "Control+Shift+X");
        assert_eq!(refused.refusal, Some(ComboRefusal::Taken));
        assert_eq!(
            state.current(),
            "Alt+S",
            "a refused combo must never become the stored combo"
        );
        let accepted = bind(&state, &os, "Control+Shift+Y");
        assert_eq!(accepted.refusal, None);
        assert_eq!(state.current(), "Control+Shift+Y", "an accepted combo is stored");
    }

    /// Spec points 2-3: the body of `set_hotkey` answers the kept combo, still registered,
    /// with the code `taken`.
    #[test]
    fn set_hotkey_answers_taken_with_the_previous_combo_active() {
        let state = state_with("Alt+S");
        let os = MockRegistrar::new(&["Alt+S"], &["Control+Shift+X"]);
        let reply = set_hotkey_on(&state, &os, "Control+Shift+X");
        assert_eq!(
            reply,
            HotkeySnapshot {
                combo: "Alt+S".into(),
                hits: 0,
                registered: true,
                refusal: Some("taken"),
            },
            "set_hotkey must tell Réglages that the combo is taken and Alt+S stays active"
        );
        let accepted = set_hotkey_on(&state, &os, "Control+Shift+Y");
        assert_eq!(accepted.refusal, None);
        assert_eq!(accepted.combo, "Control+Shift+Y");
        assert!(accepted.registered);
    }

    /// Spec point 8: the lease of a suspension gives the combo back once it expires.
    #[test]
    fn an_expired_lease_gives_the_combo_back() {
        assert_eq!(SUSPEND_LEASE, Duration::from_secs(60), "the lease is 60 s");
        let state = state_with("Alt+S");
        let os = MockRegistrar::new(&["Alt+S"], &[]);
        let generation = suspend_on(&state, &os);
        assert!(os.held().is_empty(), "suspended: Alt+S leaves the OS");
        lease_expired_on(&state, &os, generation);
        assert_eq!(
            os.held(),
            vec!["Alt+S".to_string()],
            "Réglages closed while listening: the lease must give Alt+S back"
        );
    }

    /// Spec point 8: a lease voided by a resume, a newer suspension or a rebind does nothing.
    #[test]
    fn a_voided_lease_does_nothing() {
        let state = state_with("Alt+S");
        let os = MockRegistrar::new(&["Alt+S"], &[]);
        let first = suspend_on(&state, &os);
        give_back(&state, &os);
        let second = suspend_on(&state, &os);
        lease_expired_on(&state, &os, first);
        assert!(
            os.held().is_empty(),
            "the lease of an earlier suspension must not end the current one"
        );
        lease_expired_on(&state, &os, second);
        assert_eq!(os.held(), vec!["Alt+S".to_string()]);

        // Durci après mutation (C10 survivante : le combo rendu par le rebind masquait le bail
        // resté armé) — un rebind qui laisse le raccourci hors de l'OS (l'ancien saisi entre-temps
        // par une autre application) ne doit pas être rejoué par le bail d'avant.
        let state = state_with("Alt+S");
        let os = MockRegistrar::new(&["Alt+S"], &["Alt+S", "Control+Shift+X"]);
        let third = suspend_on(&state, &os);
        let _ = bind(&state, &os, "Control+Shift+X");
        let calls = os.calls().len();
        lease_expired_on(&state, &os, third);
        assert_eq!(os.calls().len(), calls, "a rebind voids the pending lease");
    }

    /// Spec points 3, 8: each command answers what its tested core answers, and the lease
    /// thread waits SUSPEND_LEASE, takes its turn, then asks `lease_expired_on`.
    #[test]
    fn commands_answer_through_their_tested_core() {
        let set_hotkey = body_of("set_hotkey");
        assert!(
            set_hotkey.contains("let reply = set_hotkey_on("),
            "set_hotkey must answer through set_hotkey_on:\n{set_hotkey}"
        );
        assert_eq!(
            set_hotkey.lines().last().map(str::trim),
            Some("reply"),
            "set_hotkey must return the reply of set_hotkey_on, refusal included:\n{set_hotkey}"
        );
        let resume_hotkey = body_of("resume_hotkey");
        assert!(resume_hotkey.contains("give_back(&state, &registrar);"));
        assert_eq!(
            resume_hotkey.lines().last().map(str::trim),
            Some("snapshot_on(&state, &registrar)"),
            "resume_hotkey must answer the state after give_back:\n{resume_hotkey}"
        );
        let suspend_hotkey = body_of("suspend_hotkey");
        let order = [
            "let generation = suspend_on(",
            "std::thread::spawn(",
            "sleep(SUSPEND_LEASE)",
            ".turn()",
            "lease_expired_on(&state, &PluginRegistrar(&handle), generation)",
        ];
        let mut from = 0;
        for step in order {
            let at = suspend_hotkey[from..]
                .find(step)
                .unwrap_or_else(|| panic!("suspend_hotkey: {step} missing or out of order"));
            from += at + step.len();
        }
        let install = body_of("install");
        let spawn = install.find("std::thread::spawn(").expect("install spawns");
        let bound = install.find("ensure_bound(").expect("install binds");
        assert!(spawn < bound, "install binds from its own thread, never the event loop");
    }

    fn is_ident(c: char) -> bool {
        c.is_alphanumeric() || c == '_'
    }

    /// Name of the `fn` whose body holds byte `at` (a closure belongs to its `fn`).
    fn enclosing_fn(text: &str, at: usize) -> String {
        let mut end = at;
        while let Some(i) = text[..end].rfind("fn ") {
            if !text[..i].chars().next_back().is_some_and(is_ident) {
                return text[i + 3..].chars().take_while(|c| is_ident(*c)).collect();
            }
            end = i;
        }
        String::new()
    }

    /// Spec point 11 (critère dur). The turn and the plugin are reached only along declared
    /// paths, all starting off the event-loop thread: the async commands (tokio pool), the
    /// `install` thread, the lease thread, the tray's Quitter worker thread. The mutex itself is reached only through
    /// `HotkeyState::turn`, and `turn(` counts every spelling of the call (`state.turn()`,
    /// `HotkeyState::turn(&state)`). Swept over every production `.rs` of `src/`
    /// (`#[cfg(test)]` items skipped by structure); each callee's callers, as `file::fn`, must
    /// EQUAL the declared set, written by hand on purpose (2026-11-11) — a call from `on_hit`
    /// (the plugin's handler, on the event-loop thread) or from any new place turns it red.
    #[test]
    fn the_turn_and_the_plugin_are_reached_only_from_declared_callers() {
        const PATHS: [(&str, &[&str]); 15] = [
            // Durci en contre-passe (`turn_lock.lock()` et `HotkeyState::turn(&state)` posés
            // dans `on_hit` survivaient au motif `turn()`).
            ("turn_lock", &["hotkey.rs::turn"]),
            (
                "turn(",
                &[
                    "hotkey.rs::apply_combo",
                    "hotkey.rs::ensure_bound",
                    "hotkey.rs::release_for_exit",
                    "hotkey.rs::resume_hotkey",
                    "hotkey.rs::set_hotkey",
                    "hotkey.rs::suspend_hotkey",
                ],
            ),
            // Quitter (tray) : son fil de travail, jamais la boucle — `tray.rs` le prouve.
            ("release_for_exit(", &["tray.rs::quit_app"]),
            (
                "ensure_bound(",
                &["hotkey.rs::hotkey_snapshot", "hotkey.rs::install"],
            ),
            ("apply_combo(", &["prefs.rs::invoke_save_prefs"]),
            (
                "bind(",
                &[
                    "hotkey.rs::apply_combo",
                    "hotkey.rs::ensure_bound",
                    "hotkey.rs::set_hotkey_on",
                ],
            ),
            ("set_hotkey_on(", &["hotkey.rs::set_hotkey"]),
            ("suspend_on(", &["hotkey.rs::suspend_hotkey"]),
            (
                "give_back(",
                &["hotkey.rs::lease_expired_on", "hotkey.rs::resume_hotkey"],
            ),
            ("lease_expired_on(", &["hotkey.rs::suspend_hotkey"]),
            ("rebind(", &["hotkey.rs::bind"]),
            ("suspend(", &["hotkey.rs::suspend_on"]),
            ("resume(", &["hotkey.rs::give_back"]),
            (
                "PluginRegistrar(",
                &[
                    "hotkey.rs::apply_combo",
                    "hotkey.rs::ensure_bound",
                    "hotkey.rs::hotkey_snapshot",
                    "hotkey.rs::release_for_exit",
                    "hotkey.rs::resume_hotkey",
                    "hotkey.rs::set_hotkey",
                    "hotkey.rs::suspend_hotkey",
                ],
            ),
            (
                "global_shortcut(",
                &[
                    "hotkey.rs::is_registered",
                    "hotkey.rs::register",
                    "hotkey.rs::unregister",
                ],
            ),
        ];
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        for entry in std::fs::read_dir(&dir).expect("src dir") {
            let path = entry.expect("entry").path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("rs") {
                continue;
            }
            let name = path.file_name().expect("name").to_string_lossy().into_owned();
            let text = std::fs::read_to_string(&path).expect("read");
            files.push((name, crate::platform::tests::production(&text)));
        }
        assert!(files.len() >= 15, "the sweep read only {} .rs files", files.len());
        let mut sites = 0;
        for (callee, declared) in PATHS {
            let mut found = std::collections::BTreeSet::new();
            for (file, text) in &files {
                for (at, _) in text.match_indices(callee) {
                    let before = &text[..at];
                    let after = &text[at + callee.len()..];
                    // Seules la déclaration du champ et son initialisation ne prennent pas le
                    // verrou ; toute autre écriture compte (déstructuration comprise).
                    let field = after.starts_with(": Mutex<()>") || after.starts_with(": Mutex::new(())");
                    if before.chars().next_back().is_some_and(is_ident)
                        || before.ends_with("fn ")
                        || field
                    {
                        continue;
                    }
                    sites += 1;
                    found.insert(format!("{file}::{}", enclosing_fn(text, at)));
                }
            }
            let declared: std::collections::BTreeSet<String> =
                declared.iter().map(|caller| (*caller).to_string()).collect();
            assert_eq!(
                found, declared,
                "{callee} is reached from an undeclared place (or a declared caller vanished): \
                 the turn and the plugin are taken off the event-loop thread only"
            );
        }
        assert!(sites >= 25, "the sweep found only {sites} call sites");
    }
}
