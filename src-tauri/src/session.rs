//! Frozen capture session: freeze every monitor / cancel / commit a crop to the clipboard.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use novashot_core::{
    check_encoded_len, commit_frame, freeze_all_then_show, generated_file_name, hit_testable,
    recopy_image, screen_ranks, stitch, stitch_plan, stitch_size, whole_shot_at, widget_shot_for,
    Clipboard, CommitError, CopyFailure, DecodeBounds, Files, Frame, FrozenShot, GeneratedKind,
    MonitorId, OrchestrateError, Placement, VirtualRect, WindowOwner, WindowRect,
};
use serde::Serialize;
use tauri::ipc::{InvokeBody, Request, Response};
use tauri::{AppHandle, Emitter, Manager, Runtime, Webview, Window};
use tauri_plugin_dialog::DialogExt;

use novashot_core::i18n::Lang;

use crate::editor::{self, EditorStamp};
use crate::overlay::{self, OverlayBounds};
use crate::platform::OsServices;
use crate::{drag, widget};

/// Every monitor frozen for one Alt+S: overlay `k` reads `shots[k]`.
///
/// `windows` is the hit-testable window set **of that instant**, front to back. It is the only
/// thing a window commit may name: a bbox that matches none of these is refused, so no caller
/// can crop a region of its own choosing.
pub struct FrozenSet {
    pub shots: Vec<FrozenShot>,
    pub windows: Vec<WindowRect>,
}

/// Cropped capture kept after overlay close. Closing the widget must not delete `path`.
pub struct CommittedShot {
    pub path: PathBuf,
    pub frame: Frame,
    /// Output density of the stitch (`@Nx` in the editor). The view zoom never writes this.
    pub scale: f32,
    /// Thumbnail the widget shows (`data:` URL, long side ≤ 480 px), made once at the commit.
    pub thumb: Option<String>,
}

/// What opening the editor needs from the committed shot. Never writes the clipboard:
/// the original capture is already there. Pure so a mock clipboard can prove the silence.
pub struct EditorPlan {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub title: String,
    pub scale: f32,
    /// Stamp of the title, kept so a language switch can retitle the open window.
    pub date: String,
    pub time: String,
}

/// One editor window's snapshot of the committed PNG. The front asks by window label
/// and never names a path.
struct OpenEditor {
    path: PathBuf,
    width: u32,
    height: u32,
    scale: f32,
    /// Stack entry this editor was opened on, paired at the opening. `None` when the capture
    /// is not in the view: « Terminé » then replaces nothing.
    stack_id: Option<u64>,
    /// Stamp of the window title, to retitle it in another language.
    date: String,
    time: String,
}

/// Opening the editor never writes the clipboard. The original capture is already there.
pub fn plan_open_editor(
    shot: &CommittedShot,
    date: &str,
    time: &str,
    lang: Lang,
    _clipboard: &impl Clipboard,
) -> EditorPlan {
    EditorPlan {
        path: shot.path.clone(),
        width: shot.frame.width,
        height: shot.frame.height,
        title: editor::editor_title(lang, date, time, shot.frame.width, shot.frame.height),
        scale: shot.scale,
        date: date.to_string(),
        time: time.to_string(),
    }
}

/// Closing the editor never writes the clipboard either. Esc is not a recopy.
pub fn close_editor_on(_clipboard: &impl Clipboard) {}

/// Where a commit takes its pixels: the virtual rect to compose, and the bounds of the monitor
/// the widget lands on.
///
/// Lot 2.4 : le rectangle remplace le couple (index d'écran, crop local) du lot 2.3, parce
/// qu'une zone à cheval n'appartient plus à un écran — elle est **composée** par
/// [`novashot_core::stitch`], qui est le seul endroit où la découpe est décidée.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommitTarget {
    pub rect: VirtualRect,
    pub bounds: OverlayBounds,
}

/// Smallest image a commit delivers, in physical pixels on each side (spec § 2.4:
/// « relâchement ≥ 2×2 px physiques »). Enforced here, not only in the front.
pub const MIN_COMMIT_PX: u32 = 2;

/// True when a composed image is big enough to commit.
fn is_commit_size(frame: &Frame) -> bool {
    frame.width >= MIN_COMMIT_PX && frame.height >= MIN_COMMIT_PX
}

/// Physical bounds of a monitor, as the overlay window needs them.
fn bounds_of(placement: &Placement) -> OverlayBounds {
    OverlayBounds {
        x: placement.x,
        y: placement.y,
        width: placement.width,
        height: placement.height,
    }
}

/// Bounds of the monitor the widget lands on for a capture of `rect`: the one carrying the
/// largest share of it, ties broken by the monitor under the cursor at the release
/// ([`novashot_core::widget_shot_for`], spec § 2.4). `None` when the rect touches no screen.
fn widget_bounds_for(
    set: &FrozenSet,
    rect: VirtualRect,
    cursor: Option<MonitorId>,
) -> Option<OverlayBounds> {
    let index = widget_shot_for(&set.shots, rect, cursor)?;
    Some(bounds_of(&set.shots[index].placement))
}

/// Where a traced zone commits. **Lot 2.4 lève la limite du lot 2.1** : la zone n'est plus
/// rognée sur le moniteur d'origine du tracé, elle est composée sur tous ceux qu'elle touche.
/// `None` when the zone touches no frozen screen.
fn zone_target(
    set: &FrozenSet,
    rect: VirtualRect,
    cursor: Option<MonitorId>,
) -> Option<CommitTarget> {
    Some(CommitTarget {
        rect,
        bounds: widget_bounds_for(set, rect, cursor)?,
    })
}

/// Where `⏎` commits: the frozen shot of the monitor carrying the cursor, taken **whole**.
/// The focused overlay plays no part — see [`novashot_core::whole_shot_at`], which measures the
/// frozen `Frame` rather than the placement. `None` when the cursor sits on no frozen monitor.
fn fullscreen_target(set: &FrozenSet, cursor: MonitorId) -> Option<CommitTarget> {
    let (index, local) = whole_shot_at(&set.shots, cursor)?;
    let placement = &set.shots[index].placement;
    Some(CommitTarget {
        rect: VirtualRect {
            x: placement.x + local.x as i32,
            y: placement.y + local.y as i32,
            width: local.width,
            height: local.height,
        },
        bounds: bounds_of(placement),
    })
}

/// Which NovaShot surface a webview label is. Every label of **our** app maps to one of our
/// own owners: the fallback is [`WindowOwner::NovaShotOther`], never `Foreign`, so a surface
/// added later cannot become a capture target by omission.
fn owner_of_label(label: &str) -> WindowOwner {
    if overlay::is_overlay_label(label) {
        return WindowOwner::NovaShotOverlay;
    }
    if label == widget::WIDGET_LABEL {
        return WindowOwner::NovaShotWidget;
    }
    if label == "main" {
        return WindowOwner::NovaShotMain;
    }
    if label == crate::settings::SETTINGS_LABEL {
        return WindowOwner::NovaShotOther;
    }
    if label == crate::stack::STACK_LABEL {
        return WindowOwner::NovaShotOther;
    }
    if editor::is_editor_label(label) {
        return WindowOwner::NovaShotOther;
    }
    WindowOwner::NovaShotOther
}

/// Handles of every NovaShot webview, with the surface each one is. Handed to the platform
/// enumeration so our own windows are classified as ours and never hit-tested.
#[cfg(windows)]
fn owned_surfaces<R: Runtime>(app: &AppHandle<R>) -> Vec<(isize, WindowOwner)> {
    app.webview_windows()
        .iter()
        .filter_map(|(label, window)| {
            window
                .hwnd()
                .ok()
                .map(|hwnd| (hwnd.0 as isize, owner_of_label(label)))
        })
        .collect()
}

/// The hit-testable windows at the instant of the freeze, front to back. A platform failure
/// yields an empty set: the window mode then lights nothing and every click is a no-op.
#[cfg(windows)]
fn frozen_windows<R: Runtime>(app: &AppHandle<R>) -> Vec<WindowRect> {
    let owned = owned_surfaces(app);
    match novashot_windows::list_windows(&owned) {
        Ok(candidates) => hit_testable(&candidates),
        Err(_) => Vec::new(),
    }
}

#[cfg(not(windows))]
fn frozen_windows<R: Runtime>(_app: &AppHandle<R>) -> Vec<WindowRect> {
    Vec::new()
}

/// One window as the overlay receives it: **four numbers**, and not one string. A window title
/// would travel as text, and there is no text here — whichever webview asks (the capability
/// `windows` list does not filter local application commands, spec amendment 2026-08-23).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct WindowRectPayload {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

/// The frozen window set as anonymous rectangles, in the order the hit-test decided:
/// front to back. The front takes the first one carrying the pointer and re-decides no z.
fn window_payloads(windows: &[WindowRect]) -> Vec<WindowRectPayload> {
    windows
        .iter()
        .map(|hit| WindowRectPayload {
            x: hit.bbox.x,
            y: hit.bbox.y,
            width: hit.bbox.width,
            height: hit.bbox.height,
        })
        .collect()
}

/// Where a window click commits: the window `index` names in the **frozen** list.
///
/// The caller hands an index and nothing else, so an arbitrary rectangle is not rejected — it
/// is **inexpressible**, the same argument that protected `commit_fullscreen` by giving it no
/// parameter at all (plan correction of 2026-08-24). The access is **bounded**: an index past
/// the end resolves to `None`, and nothing is cropped.
fn window_target(
    set: &FrozenSet,
    index: usize,
    cursor: Option<MonitorId>,
) -> Option<CommitTarget> {
    let hit = set.windows.get(index)?;
    Some(CommitTarget {
        rect: hit.bbox,
        bounds: widget_bounds_for(set, hit.bbox, cursor)?,
    })
}

/// The three capture modes of the indication bar, exactly as the front names them.
/// Closed list: spec 2.2 forbids a fourth segment.
const MODES: [&str; 3] = ["zone", "window", "fullscreen"];

/// `raw` as one of the three known modes, or `None`. Nothing else reaches the broadcast.
fn normalized_mode(raw: &str) -> Option<&'static str> {
    MODES.iter().copied().find(|mode| *mode == raw)
}

/// How a selection session ends. Closed list: every exit that closes the overlays is here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SessionExit {
    /// Esc on an overlay.
    Cancelled,
    /// The freeze or the overlays failed before any selection.
    BeginFailed,
    /// A zone, window or full-screen validation, written or not.
    Committed,
}

/// Whether `exit` gives the foreground back to the window that held it at the press.
///
/// Échap, un gel manqué et toute validation rendent la main à l'application d'origine — y
/// compris quand Réglages ouvre l'éditeur après la capture : l'éditeur prend ensuite le premier
/// plan par son propre focus. Aujourd'hui toutes les sorties rendent ; le `match` sans joker
/// oblige une sortie ajoutée demain à être décidée, pas rendue par défaut.
fn gives_foreground_back(exit: SessionExit) -> bool {
    match exit {
        SessionExit::Cancelled => true,
        SessionExit::BeginFailed => true,
        SessionExit::Committed => true,
    }
}

/// The window to give the foreground back to at the end of the session, once `current` was read
/// at the press. `overlays` are the handles of our own overlays.
///
/// Un appui qui tombe pendant qu'un overlay tient le clavier garde la fenêtre déjà relevée :
/// rendre la main à un overlay caché ne rendrait rien. Toute autre fenêtre — Réglages, la pile,
/// un éditeur compris — est celle où l'utilisateur était.
fn remembered_foreground(
    stored: Option<isize>,
    current: Option<isize>,
    overlays: &[isize],
) -> Option<isize> {
    match current {
        Some(window) if overlays.contains(&window) => stored,
        other => other,
    }
}

/// Raw handle of the window in the foreground right now.
#[cfg(windows)]
fn current_foreground() -> Option<isize> {
    novashot_windows::foreground_window()
}

#[cfg(not(windows))]
fn current_foreground() -> Option<isize> {
    None
}

/// Handles of our overlay windows, the only windows a press never remembers.
#[cfg(windows)]
fn overlay_handles<R: Runtime>(app: &AppHandle<R>) -> Vec<isize> {
    owned_surfaces(app)
        .into_iter()
        .filter(|(_, owner)| *owner == WindowOwner::NovaShotOverlay)
        .map(|(handle, _)| handle)
        .collect()
}

#[cfg(not(windows))]
fn overlay_handles<R: Runtime>(_app: &AppHandle<R>) -> Vec<isize> {
    Vec::new()
}

/// Read the foreground at the press and remember it for the end of the session. The handles are
/// read before the lock is taken: no lock is held while a webview answers.
fn remember_foreground<R: Runtime>(app: &AppHandle<R>) {
    let current = current_foreground();
    let overlays = overlay_handles(app);
    let state = app.state::<SessionState>();
    let mut stored = state.foreground.lock().expect("session foreground");
    *stored = remembered_foreground(*stored, current, &overlays);
}

/// Ask the OS to give the foreground back to `window`. A refusal is ignored.
#[cfg(windows)]
fn give_foreground_back(window: isize) {
    let _ = novashot_windows::restore_foreground(window);
}

#[cfg(not(windows))]
fn give_foreground_back(_window: isize) {}

/// The single way out of a selection: consume the window remembered at the press, give it the
/// foreground back if `exit` says so, THEN hide the overlays.
///
/// Rendu avant de cacher : l'overlay tient encore le clavier, et le processus a droit au
/// premier plan. Cacher d'abord laisserait Windows activer une autre fenêtre — un autre
/// overlay, puis une fenêtre quelconque. Aucun verrou n'est tenu pendant l'appel natif, qui
/// n'attend aucun autre fil.
fn leave_session<R: Runtime>(app: &AppHandle<R>, exit: SessionExit) {
    let state = app.state::<SessionState>();
    let previous = state.foreground.lock().expect("session foreground").take();
    if gives_foreground_back(exit) {
        if let Some(window) = previous {
            give_foreground_back(window);
        }
    }
    hide_overlays(app);
}

/// Drop widget session state. The temp file stays on disk.
pub fn dismiss_committed(shot: &mut Option<CommittedShot>) {
    *shot = None;
}

/// Teardown after the invoking webview has returned from IPC (WebView2 deadlock otherwise).
enum AfterIpc {
    Commit {
        bounds: OverlayBounds,
        actions: crate::prefs::AfterCapture,
    },
    AbortOverlay,
    CloseWidget,
    CloseEditor { label: String },
}

/// Hide every overlay window. `main` and `widget` are never selected.
fn hide_overlays<R: Runtime>(app: &AppHandle<R>) {
    for (label, window) in app.webview_windows() {
        if overlay::is_overlay_label(&label) {
            let _ = window.hide();
        }
    }
}

fn hide_widget<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(widget::WIDGET_LABEL) {
        let _ = window.hide();
    }
}

/// Bounds of the widget this teardown must raise. Only a committed capture raises one:
/// Esc closes the overlays and leaves **no** widget behind.
fn widget_after(job: &AfterIpc) -> Option<OverlayBounds> {
    match job {
        AfterIpc::Commit { bounds, actions } if actions.widget => Some(*bounds),
        AfterIpc::Commit { .. }
        | AfterIpc::AbortOverlay
        | AfterIpc::CloseWidget
        | AfterIpc::CloseEditor { .. } => None,
    }
}

fn schedule_after_ipc<R: Runtime>(app: AppHandle<R>, job: AfterIpc) {
    std::thread::spawn(move || {
        // `Closed` part à la fin de la fermeture, et aussi si elle panique : un `Alt+S` ne reste
        // jamais refusé pour toujours derrière une fermeture morte.
        let closer = app.clone();
        let ends = ends_session(&job);
        let _closed = OnDrop::new(move || {
            if ends {
                step(&closer, SessionEvent::Closed);
            }
        });
        std::thread::sleep(Duration::from_millis(50));
        // Le widget naît avant la fermeture des overlays (course de teardown WebView2).
        if let Some(bounds) = widget_after(&job) {
            let corner = crate::prefs::current(&app).corner.into();
            let _ = widget::open(&app, bounds, corner);
        }
        match &job {
            AfterIpc::Commit { actions, .. } => {
                overlay::hide_all(&app);
                if actions.open_editor {
                    let _ = raise_editor(&app, editor::EditorOpening::Automatic);
                }
            }
            AfterIpc::AbortOverlay => overlay::hide_all(&app),
            AfterIpc::CloseWidget => widget::close(&app),
            AfterIpc::CloseEditor { label } => editor::close(&app, label),
        }
        if ends {
            release_overlays(&app);
        }
    });
}

/// Where and how one overlay paints its own frozen monitor. The pixels travel apart, raw,
/// through `overlay_frame`: no file crosses this boundary.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OverlayFrozen {
    index: usize,
    bounds: OverlayBounds,
    scale: f32,
    /// Session rank of this screen: 1 for the primary, then 2, 3… The front renders it as
    /// `ÉCRAN PRINCIPAL` / `ÉCRAN <n>`. A **number**, deliberately — a screen label would be
    /// a string, and no string crosses this boundary.
    rank: u32,
}

fn frozen_payload(index: usize, shot: &FrozenShot, rank: u32) -> OverlayFrozen {
    OverlayFrozen {
        index,
        bounds: bounds_of(&shot.placement),
        scale: shot.placement.scale,
        rank,
    }
}

/// One payload per frozen screen: overlay `k` gets the frame, the bounds, the scale **and the
/// rank** of monitor `k`. Pure, and the whole point of the extraction — the pairing shot ↔ rank
/// is asserted by value here, where the shape of a loop cannot hide a constant.
/// The rank list is sized from `shots`, so the zip can never truncate an overlay out.
fn frozen_payloads(shots: &[FrozenShot], primary: Option<usize>) -> Vec<OverlayFrozen> {
    let ranks = screen_ranks(shots.len(), primary);
    shots
        .iter()
        .zip(ranks)
        .enumerate()
        .map(|(index, (shot, rank))| frozen_payload(index, shot, rank))
        .collect()
}

/// Preview the window labelled `label` must receive: its own frozen monitor, never another.
/// `None` for a non-overlay window, or for an overlay with no frozen frame.
fn snapshot_for(previews: &[OverlayFrozen], label: &str) -> Option<OverlayFrozen> {
    previews.get(overlay::label_index(label)?).cloned()
}

#[derive(Clone, Serialize)]
struct SessionCommitted {
    path: String,
}

#[derive(Clone, Serialize)]
struct SessionError {
    message: String,
}

/// Phase of the capture session. Closed list: a session is in exactly one of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionPhase {
    /// No session: the next press opens one.
    Idle,
    /// A press claimed the session; the screens are being frozen.
    Freezing,
    /// The overlays are shown over the frozen screens.
    Selecting,
    /// A validation is composing, writing and copying.
    Committing,
    /// Overlays, widget and after-capture editor are being torn down off the IPC stack.
    Closing,
}

/// What may move a session from one phase to another. Closed list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionEvent {
    /// The capture shortcut.
    Press,
    /// Every screen frozen, the overlays shown.
    Shown,
    /// The screens or the freeze failed before any selection.
    BeginFailed,
    /// A zone, window or full-screen validation starts.
    Commit,
    /// The validation wrote and copied; its teardown is scheduled.
    Committed,
    /// Esc on an overlay.
    Cancel,
    /// The deferred teardown is done.
    Closed,
}

/// Every phase, in declaration order.
pub const SESSION_PHASES: [SessionPhase; 5] = [
    SessionPhase::Idle,
    SessionPhase::Freezing,
    SessionPhase::Selecting,
    SessionPhase::Committing,
    SessionPhase::Closing,
];

/// Every event, in declaration order.
pub const SESSION_EVENTS: [SessionEvent; 7] = [
    SessionEvent::Press,
    SessionEvent::Shown,
    SessionEvent::BeginFailed,
    SessionEvent::Commit,
    SessionEvent::Committed,
    SessionEvent::Cancel,
    SessionEvent::Closed,
];

/// The phase `event` leads to from `from`, or `None` when that transition is not declared.
///
/// Chaque couple est écrit : pas de bras joker. Une phase ou un événement ajouté demain ne
/// compile pas tant que tous ses couples ne sont pas décidés ici.
fn next_phase(from: SessionPhase, event: SessionEvent) -> Option<SessionPhase> {
    use SessionEvent as E;
    use SessionPhase as P;
    match (from, event) {
        (P::Idle, E::Press) => Some(P::Freezing),
        (P::Idle, E::Shown | E::BeginFailed | E::Commit | E::Committed | E::Cancel | E::Closed) => {
            None
        }
        (P::Freezing, E::Shown) => Some(P::Selecting),
        (P::Freezing, E::BeginFailed) => Some(P::Closing),
        // Échap ou validation pendant le gel : les overlays ne sont visibles qu'un instant avant
        // `Shown`, sur le même fil ; le geste se rejoue.
        (P::Freezing, E::Press | E::Commit | E::Committed | E::Cancel | E::Closed) => None,
        (P::Selecting, E::Commit) => Some(P::Committing),
        (P::Selecting, E::Cancel) => Some(P::Closing),
        // Un second appui pendant la sélection ne fait rien : la sélection en cours continue.
        (P::Selecting, E::Press | E::Shown | E::BeginFailed | E::Committed | E::Closed) => None,
        (P::Committing, E::Committed) => Some(P::Closing),
        // La validation finit seule : ni appui, ni Échap, ni seconde validation ne l'interrompt.
        (P::Committing, E::Press | E::Shown | E::BeginFailed | E::Commit | E::Cancel | E::Closed) => {
            None
        }
        (P::Closing, E::Closed) => Some(P::Idle),
        // Un appui pendant la fermeture différée ferait monter des overlays que cette fermeture
        // cacherait aussitôt : la session fantôme.
        (P::Closing, E::Press | E::Shown | E::BeginFailed | E::Commit | E::Committed | E::Cancel) => {
            None
        }
    }
}

/// One transition as traced: where it started, what fired it, where it went (`None`: refused).
/// Phase and event names only — never a pixel, a path or a window title.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct PhaseStep {
    from: SessionPhase,
    event: SessionEvent,
    to: Option<SessionPhase>,
}

/// Entries the in-memory phase journal keeps (the newest ones).
pub const PHASE_JOURNAL_LEN: usize = 32;

/// The event every webview receives for each transition, accepted or refused.
pub const SESSION_PHASE_EVENT: &str = "session-phase";

/// What a refused validation or cancel answers.
const NO_SELECTION: &str = "no selection";

/// The phase of the session and the trace of its last transitions.
#[derive(Debug)]
pub struct SessionMachine {
    phase: SessionPhase,
    journal: std::collections::VecDeque<PhaseStep>,
}

impl SessionMachine {
    pub fn new() -> Self {
        Self {
            phase: SessionPhase::Idle,
            journal: std::collections::VecDeque::new(),
        }
    }

    pub fn phase(&self) -> SessionPhase {
        self.phase
    }

    /// The traced transitions, oldest first.
    pub fn journal(&self) -> Vec<PhaseStep> {
        self.journal.iter().copied().collect()
    }

    /// Fire `event`: move to the declared phase, or stay where it is. Either way, traced.
    pub fn fire(&mut self, event: SessionEvent) -> PhaseStep {
        let traced = PhaseStep {
            from: self.phase,
            event,
            to: next_phase(self.phase, event),
        };
        if let Some(to) = traced.to {
            self.phase = to;
        }
        if self.journal.len() == PHASE_JOURNAL_LEN {
            self.journal.pop_front();
        }
        self.journal.push_back(traced);
        traced
    }
}

/// Fire `event` on the shared machine. The lock lives for the table lookup only: no webview,
/// no emit, no wait under it.
fn fire_on(machine: &Mutex<SessionMachine>, event: SessionEvent) -> PhaseStep {
    machine
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .fire(event)
}

/// Fire `event` on the session of `app`, trace it to every webview, and say whether it was
/// accepted. A refused transition changes nothing: the caller does nothing else either.
fn step<R: Runtime>(app: &AppHandle<R>, event: SessionEvent) -> bool {
    let traced = fire_on(&app.state::<SessionState>().machine, event);
    let _ = app.emit(SESSION_PHASE_EVENT, traced);
    traced.to.is_some()
}

/// Runs its action when dropped — at the end of the normal path and on a panic's unwinding.
struct OnDrop<F: FnOnce()>(Option<F>);

impl<F: FnOnce()> OnDrop<F> {
    fn new(action: F) -> Self {
        Self(Some(action))
    }
}

impl<F: FnOnce()> Drop for OnDrop<F> {
    fn drop(&mut self) {
        if let Some(action) = self.0.take() {
            action();
        }
    }
}

/// Whether the deferred `job` ends a session (and so fires [`SessionEvent::Closed`]).
fn ends_session(job: &AfterIpc) -> bool {
    match job {
        AfterIpc::Commit { .. } | AfterIpc::AbortOverlay => true,
        AfterIpc::CloseWidget | AfterIpc::CloseEditor { .. } => false,
    }
}

/// Shared freeze state. `None` when no overlay session is active.
/// `previews` is deliberately separate from `frozen`: an overlay asking for its own frame
/// must never queue behind the freeze, which is held while webviews are being created.
pub struct SessionState {
    pub frozen: Mutex<Option<FrozenSet>>,
    previews: Mutex<Vec<OverlayFrozen>>,
    committed: Mutex<Option<CommittedShot>>,
    bounds: Mutex<Option<OverlayBounds>>,
    /// How the last commit's copy failed, if it did. `WriteFailed` = no usable file.
    failure: Mutex<Option<CopyFailure>>,
    /// Zone being traced, in virtual physical pixels. **La seule** géométrie qu'un commit de
    /// zone puisse prendre : elle est aussi celle que tous les overlays peignent, si bien que
    /// « peint » et « commité » sont un seul objet et non deux faits à réconcilier.
    trace: Mutex<Option<VirtualRect>>,
    /// Raw handle of the window in the foreground at the press, given back when the session
    /// ends. Never one of our overlays.
    foreground: Mutex<Option<isize>>,
    /// Per-window snapshot of the PNG each editor was opened on. Two editors never share
    /// a slot: a later capture must not repaint an already open window.
    editors: Mutex<HashMap<String, OpenEditor>>,
    next_editor: Mutex<usize>,
    /// Phase of the session and its journal: the single gate of every press, validation,
    /// cancel and teardown.
    machine: Mutex<SessionMachine>,
    /// Latency journal of the presses: one line of numbers and closed codes per press.
    pub latency: crate::latency::LatencyProbe,
}

impl SessionState {
    pub fn new() -> Self {
        Self {
            frozen: Mutex::new(None),
            previews: Mutex::new(Vec::new()),
            committed: Mutex::new(None),
            bounds: Mutex::new(None),
            failure: Mutex::new(None),
            trace: Mutex::new(None),
            foreground: Mutex::new(None),
            editors: Mutex::new(HashMap::new()),
            next_editor: Mutex::new(0),
            machine: Mutex::new(SessionMachine::new()),
            latency: crate::latency::LatencyProbe::new(crate::latency::default_folder()),
        }
    }
}

/// The traced rect as an overlay receives it: four numbers on the virtual desktop.
/// `novashot-core` has no dependency at all, serde included — the wire shape lives here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct TraceRect {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

/// What every overlay needs to paint the zone being traced: the rect on the virtual desktop,
/// and the size the composed image **will** have — the very size `stitch` is about to build.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct TracePainted {
    rect: TraceRect,
    width: u32,
    height: u32,
}

/// The payload `zone_trace` broadcasts: the virtual rect every overlay intersects, and the
/// size `stitch` will deliver. `None` when the rect touches no frozen screen.
///
/// This is the **only** constructor of [`TracePainted`]: the HUD size is [`stitch_size`],
/// never the virtual rect's own width and height.
fn trace_payload(shots: &[FrozenShot], rect: VirtualRect) -> Option<TracePainted> {
    let (composed_width, composed_height) = stitch_size(shots, rect)?;
    Some(TracePainted {
        rect: TraceRect {
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: rect.height,
        },
        width: composed_width,
        height: composed_height,
    })
}

/// Drop the stored trace and tell every overlay to stop painting it. Called on every exit of
/// the trace gesture — mode switch, Esc, end of commit.
fn clear_trace<R: Runtime>(app: &AppHandle<R>) {
    let state = app.state::<SessionState>();
    *state.trace.lock().expect("session trace") = None;
    let _ = app.emit("overlay-trace", Option::<TracePainted>::None);
}

/// Drop the whole freeze. Clipboard is in scope so tests can prove it is never written.
pub fn cancel_session(frozen: &mut Option<FrozenSet>, _clipboard: &impl Clipboard) {
    *frozen = None;
}

/// Freeze every monitor, then raise one overlay per monitor. The N captures all land before the
/// first overlay is shown, and nothing is encoded on the way: each overlay pulls its frame raw
/// (`overlay_frame`). The one PNG of a session is written by its validation.
///
/// `pressed` is the instant the shortcut handler received the press: every milestone of the
/// latency journal counts from it.
pub fn begin<R: Runtime>(app: &AppHandle<R>, pressed: Instant) -> Result<(), String> {
    if !step(app, SessionEvent::Press) {
        // Une session est déjà en cours (gel, sélection, validation ou fermeture) : l'appui est
        // refusé et tracé, rien n'est purgé, relevé, gelé ni montré.
        app.state::<SessionState>().latency.refused(pressed);
        return Ok(());
    }
    app.state::<SessionState>().latency.opened(pressed);
    crate::purge::tick(app);
    let os = app.state::<OsServices>();
    let state = app.state::<SessionState>();
    // Relevé à l'appui, avant que les overlays ne prennent le clavier.
    remember_foreground(app);

    let (placements, focus, primary) = match monitor_placements() {
        Ok(listed) => listed,
        Err(error) => {
            fail_begin(app);
            return Err(error);
        }
    };
    let bounds: Vec<OverlayBounds> = placements.iter().map(bounds_of).collect();
    // Chaque Alt+S rouvre sur un tracé vierge : les overlays sont cachés, jamais détruits.
    clear_trace(app);
    widget::close(app);
    // Les fenêtres sont énumérées AVANT que les overlays ne soient levés : à cet instant, les
    // nôtres sont cachées, et l'état gelé du bureau est celui que l'utilisateur voit.
    let windows = frozen_windows(app);

    let shown = freeze_all_then_show(&os.capture, &placements, |shots| {
        state.latency.frozen(shots.len());
        let payloads: Vec<OverlayFrozen> = frozen_payloads(&shots, primary);
        // Le gel et les aperçus sont posés AVANT l'ouverture : un overlay qui tire son image dès
        // le signal (ou dès sa création) la trouve toujours. Aucun verrou n'est gardé au-delà de
        // l'instruction : l'ouverture des webviews ne doit attendre personne.
        *state.frozen.lock().expect("session frozen") = Some(FrozenSet { shots, windows });
        *state.previews.lock().expect("session previews") = payloads.clone();
        overlay::open_all(app, &bounds, focus).map_err(OrchestrateError)?;
        state.latency.shown();
        // `overlay-frozen` est un SIGNAL, pas une livraison : chaque overlay tire ensuite son
        // propre aperçu par `overlay_snapshot`, et ses pixels par `overlay_frame`, résolus par
        // l'étiquette de sa fenêtre. Banc CDP du 2026-08-24 : avec l'aperçu en charge utile, la
        // page `overlay-0` peignait le rang d'`overlay-2` alors que `overlay_snapshot` lui
        // rendait le bon. La livraison ciblée de Tauri n'a pas été diagnostiquée ; elle est
        // rendue sans effet.
        for payload in &payloads {
            let _ = app.emit_to(overlay::overlay_label(payload.index), "overlay-frozen", ());
        }
        Ok(())
    });

    match shown {
        Ok(()) => {
            *state.bounds.lock().expect("session bounds") = bounds.get(focus).copied();
            // Le gel est posé AVANT `Shown` : en `Selecting`, une validation le trouve toujours.
            if !step(app, SessionEvent::Shown) {
                // Seul `begin` sort de `Freezing` : ce refus ne s'attend pas. Le gel n'appartient
                // alors à aucune session, il n'est pas gardé.
                release_freeze(&state);
            }
            Ok(())
        }
        Err(error) => {
            // Une capture en échec ne pose rien ; une ouverture en échec a déjà posé le gel.
            release_freeze(&state);
            fail_begin(app);
            Err(error.0)
        }
    }
}

/// The way out of a `begin` that failed before any selection: give the foreground back, hide
/// the overlays, and close the session once the deferred teardown is done.
fn fail_begin<R: Runtime>(app: &AppHandle<R>) {
    let state = app.state::<SessionState>();
    state.latency.closed(crate::latency::Outcome::BeginFailed);
    leave_session(app, SessionExit::BeginFailed);
    step(app, SessionEvent::BeginFailed);
    schedule_after_ipc(app.clone(), AfterIpc::AbortOverlay);
}

/// Hide every overlay, drop the frozen set, never write the clipboard.
pub fn cancel<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    abort(app)
}

fn abort<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    if !step(app, SessionEvent::Cancel) {
        return Err(NO_SELECTION.into());
    }
    let os = app.state::<OsServices>();
    let state = app.state::<SessionState>();
    state.latency.closed(crate::latency::Outcome::Cancelled);
    {
        let mut frozen = state.frozen.lock().expect("session frozen");
        cancel_session(&mut frozen, &os.clipboard);
    }
    release_freeze(&state);
    clear_trace(app);
    leave_session(app, SessionExit::Cancelled);
    schedule_after_ipc(app.clone(), AfterIpc::AbortOverlay);
    Ok(())
}

/// IPC: overlay Esc.
#[tauri::command(rename = "cancel_session")]
pub fn invoke_cancel_session<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    cancel(&app)
}

/// Compose the stored trace from the frozen frames, write temp + clipboard, hide the overlays.
/// Never recaptures: the freeze is the only source of pixels, and the stored trace is the only
/// source of geometry — it is the rect every overlay was told to paint.
pub fn commit_zone<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    if !step(app, SessionEvent::Commit) {
        return Err(NO_SELECTION.into());
    }
    let state = app.state::<SessionState>();
    let traced = *state.trace.lock().expect("session trace");
    let Some(rect) = traced else {
        return finish_error(app);
    };
    let cursor = cursor_monitor().ok();
    commit_resolved(app, novashot_core::CaptureKind::Zone, |set| {
        zone_target(set, rect, cursor)
    })
}

/// Monitor carrying the cursor **right now**, read on the Rust side at the instant of `⏎`.
/// The keyboard only reaches the overlay that holds it, which is not necessarily the screen
/// the user is pointing at — so the target is never taken from the caller.
#[cfg(windows)]
fn cursor_monitor() -> Result<MonitorId, String> {
    novashot_windows::WindowsCapture::monitor_at_cursor()
        .map(|hit| hit.id)
        .map_err(|_| "cursor monitor unavailable".to_string())
}

#[cfg(not(windows))]
fn cursor_monitor() -> Result<MonitorId, String> {
    Err("multi-monitor overlay is Windows-first".into())
}

/// `⏎`: deliver the whole frozen frame of the monitor under the cursor. Never recaptures —
/// the freeze of lot 2.1 is the only source of pixels.
pub fn commit_fullscreen<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    if !step(app, SessionEvent::Commit) {
        return Err(NO_SELECTION.into());
    }
    let Ok(cursor) = cursor_monitor() else {
        return finish_error(app);
    };
    commit_resolved(app, novashot_core::CaptureKind::Fullscreen, |set| {
        fullscreen_target(set, cursor)
    })
}

/// Window click: deliver the crop of the frozen frame on the bbox of window `index`. Never
/// recaptures — the freeze of lot 2.1 is the only source of pixels, and the window enumeration
/// of lot 2.3 is the only source of bboxes.
pub fn commit_window<R: Runtime>(app: &AppHandle<R>, index: usize) -> Result<(), String> {
    if !step(app, SessionEvent::Commit) {
        return Err(NO_SELECTION.into());
    }
    let cursor = cursor_monitor().ok();
    commit_resolved(app, novashot_core::CaptureKind::Window, |set| {
        window_target(set, index, cursor)
    })
}

/// Shared tail of every commit: take the freeze, compose one image, write the PNG and the
/// clipboard, hide the overlays, raise the widget on the monitor of the capture.
///
/// `resolve` decides **which** rectangle; [`novashot_core::stitch`] decides which pixels, and
/// it is the only place that does. Nothing here ever calls `Capture`.
fn commit_resolved<R: Runtime>(
    app: &AppHandle<R>,
    kind: novashot_core::CaptureKind,
    resolve: impl FnOnce(&FrozenSet) -> Option<CommitTarget>,
) -> Result<(), String> {
    let os = app.state::<OsServices>();
    let state = app.state::<SessionState>();
    let (frame, bounds, scale) = {
        let mut frozen = state.frozen.lock().expect("session frozen");
        let Some(set) = frozen.take() else {
            drop(frozen);
            return finish_error(app);
        };
        let Some(target) = resolve(&set) else {
            drop(frozen);
            return finish_error(app);
        };
        let Some(plan) = stitch_plan(&set.shots, target.rect) else {
            drop(frozen);
            return finish_error(app);
        };
        let Some(frame) = stitch(&set.shots, target.rect) else {
            drop(frozen);
            return finish_error(app);
        };
        if !is_commit_size(&frame) {
            drop(frozen);
            return finish_error(app);
        }
        (frame, target.bounds, plan.scale)
    };
    *state.bounds.lock().expect("session bounds") = Some(bounds);
    let result = commit_frame(&frame, &os.files, &os.clipboard);
    let (kept, failure) = commit_outcome(&result);
    *state.failure.lock().expect("session failure") = failure;
    match &kept {
        Some(path) => {
            let _ = app.asset_protocol_scope().allow_file(path);
            let bytes = std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
            // Une vignette par capture, faite ici depuis l'image en mémoire et partagée par la
            // pile et le widget : ni l'un ni l'autre ne décode le fichier plein.
            let thumb = crate::thumb::thumb_url(&frame);
            crate::stack::push(
                app,
                novashot_core::StackEntry {
                    path: path.clone(),
                    width: frame.width,
                    height: frame.height,
                    bytes,
                    kind,
                    captured_at: crate::stack::unix_now(),
                    scale,
                },
                thumb.clone(),
            );
            *state.committed.lock().expect("session committed") = Some(CommittedShot {
                path: path.clone(),
                frame,
                scale: scale,
                thumb,
            });
        }
        None => {}
    }
    finish(app, commit_reply(&result))
}

/// What a commit command answers: the path, or the code of its copy failure
/// ([`CopyFailure::code`]) — a refused clipboard is not a failed write, as for every copy gesture.
fn commit_reply(result: &Result<PathBuf, CommitError>) -> Result<PathBuf, String> {
    match result {
        Ok(path) => Ok(path.clone()),
        Err(err) => Err(err.failure.code().to_string()),
    }
}

/// The file a commit leaves for the widget and the pile, and how its copy failed.
fn commit_outcome(
    result: &Result<PathBuf, CommitError>,
) -> (Option<PathBuf>, Option<CopyFailure>) {
    match result {
        Ok(path) => (Some(path.clone()), None),
        Err(err) => (err.written.clone(), Some(err.failure)),
    }
}

/// IPC: the overlay reports the zone it is tracing, in virtual-desktop physical pixels.
///
/// Two things happen here, and they are one gesture: the rect is **stored**, and it is
/// **broadcast** to every overlay with the size the composition will have. Each overlay then
/// paints its own part of that one rect, and reads its HUD from that one size — so the marquee,
/// the HUD and the committed image cannot say three different things.
#[tauri::command(rename = "zone_trace")]
pub fn invoke_zone_trace<R: Runtime>(
    app: AppHandle<R>,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
) -> Result<(), String> {
    let rect = VirtualRect {
        x,
        y,
        width,
        height,
    };
    let state = app.state::<SessionState>();
    let payload = {
        let frozen = state.frozen.lock().expect("session frozen");
        frozen
            .as_ref()
            .and_then(|set| trace_payload(&set.shots, rect))
    };
    let Some(payload) = payload else {
        // Une zone qui ne touche aucun écran gelé n'est pas un tracé : rien à peindre.
        clear_trace(&app);
        return Ok(());
    };
    *state.trace.lock().expect("session trace") = Some(rect);
    let _ = app.emit("overlay-trace", Some(payload));
    Ok(())
}

/// IPC: overlay pointerup. Takes **no** parameter: the zone committed is the trace the backend
/// stored and broadcast, which is the one every overlay painted. A front cannot paint one
/// rectangle and commit another — the same argument that protects `commit_window(index)`.
#[tauri::command(rename = "commit_zone")]
pub fn invoke_commit_zone<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    commit_zone(&app)
}

/// IPC: overlay `⏎`. Takes **no** parameter, not even the calling window: the screen to
/// capture is the cursor's, resolved here, so no caller can name a monitor.
#[tauri::command(rename = "commit_fullscreen")]
pub fn invoke_commit_fullscreen<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    commit_fullscreen(&app)
}

/// IPC: an overlay asks for the hit-testable windows of the current freeze, as anonymous
/// rectangles in front-to-back order. Returns an empty list when no freeze is up.
///
/// Any of our local webviews may call this — the capability `windows` list does not filter
/// application commands (spec amendment 2026-08-23). That is why the protection is **in** the
/// command: it hands out geometry, and there is nothing else here to hand out.
#[tauri::command(rename = "window_rects")]
pub fn invoke_window_rects<R: Runtime>(app: AppHandle<R>) -> Result<Vec<WindowRectPayload>, String> {
    let state = app.state::<SessionState>();
    let frozen = state.frozen.lock().expect("session frozen");
    Ok(match frozen.as_ref() {
        Some(set) => window_payloads(&set.windows),
        None => Vec::new(),
    })
}

/// IPC: overlay click in window mode. `index` names a window of the list `window_rects` served,
/// and that is **all** a caller can say: there is no rectangle here to forge, and no point to
/// aim. An index past the end of the frozen list crops nothing.
#[tauri::command(rename = "commit_window")]
pub fn invoke_commit_window<R: Runtime>(app: AppHandle<R>, index: usize) -> Result<(), String> {
    commit_window(&app, index)
}

/// The mode every overlay must switch to, broadcast after a segment click.
#[derive(Clone, Serialize)]
struct ModeChanged {
    mode: &'static str,
}

/// IPC: a segment click on one overlay. Every overlay switches together — the fullscreen
/// preview unveils one screen and keeps the veil on the others, which is a property of the
/// whole set, not of the webview that was clicked.
#[tauri::command(rename = "set_mode")]
pub fn invoke_set_mode<R: Runtime>(app: AppHandle<R>, mode: String) -> Result<(), String> {
    let mode = normalized_mode(&mode).ok_or_else(|| "unknown mode".to_string())?;
    // Le tracé libre s'efface à la bascule : la spec § 2.3 le demande, et un tracé mémorisé
    // qui survivrait à un changement de mode serait commité par le geste suivant.
    clear_trace(&app);
    let _ = app.emit("overlay-mode", ModeChanged { mode });
    Ok(())
}

fn finish<R: Runtime>(
    app: &AppHandle<R>,
    result: Result<PathBuf, String>,
) -> Result<(), String> {
    // Toute validation, servie ou refusée avant la prise du gel, libère la session entière.
    let state = app.state::<SessionState>();
    state.latency.closed(crate::latency::validation_outcome(&result));
    release_freeze(&state);
    clear_trace(app);
    leave_session(app, SessionExit::Committed);
    let bounds = state
        .bounds
        .lock()
        .expect("session bounds")
        .unwrap_or(OverlayBounds {
            x: 0,
            y: 0,
            width: 256,
            height: 160,
        });
    let actions = crate::prefs::after_capture(&crate::prefs::current(app));
    step(app, SessionEvent::Committed);
    schedule_after_ipc(app.clone(), AfterIpc::Commit { bounds, actions });
    match result {
        Ok(path) => {
            let _ = app.emit(
                "session-committed",
                SessionCommitted {
                    path: path.to_string_lossy().into_owned(),
                },
            );
            Ok(())
        }
        Err(reason) => {
            // Presse-papiers refusé : la capture est écrite et posée, rien n'a échoué à l'écriture.
            if reason != CopyFailure::ClipboardRefused.code() {
                eprintln!("write failed");
            }
            let _ = app.emit(
                "session-error",
                SessionError {
                    message: reason.clone(),
                },
            );
            Err(reason)
        }
    }
}

fn finish_error<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    finish(app, Err("write failed".into()))
}

/// Bytes before the RGBA in an `overlay_frame` reply: width then height, `u32` little-endian.
pub const FRAME_HEADER: usize = 8;

/// Reply of `overlay_frame` for one frozen frame: [`FRAME_HEADER`] bytes (width, height), then
/// the RGBA as captured. Nothing is encoded: the overlay paints these bytes as they are.
fn frame_bytes(frame: &Frame) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(FRAME_HEADER + frame.rgba.len());
    bytes.extend_from_slice(&frame.width.to_le_bytes());
    bytes.extend_from_slice(&frame.height.to_le_bytes());
    bytes.extend_from_slice(&frame.rgba);
    bytes
}

/// Raw frame the window labelled `label` must receive: its own frozen monitor, never another.
/// `None` outside a session, for a non-overlay window, or for an overlay with no frozen screen.
fn frame_for(set: Option<&FrozenSet>, label: &str) -> Option<Vec<u8>> {
    let shot = set?.shots.get(overlay::label_index(label)?)?;
    Some(frame_bytes(&shot.frame))
}

/// Tag posted with a shared frame: the request number the overlay sent, as JSON. The overlay
/// paints a shared frame only under the number of its latest request.
fn frame_tag(seq: u32) -> String {
    format!("{{\"seq\":{seq}}}")
}

/// Drop every buffer of the freeze — the N frames and the overlay previews. Called by every
/// end of a session that froze (Esc, any validation, a failed show). The committed capture is
/// a separate value, kept for the widget and the pile.
fn release_freeze(state: &SessionState) {
    state.frozen.lock().expect("session frozen").take();
    state.previews.lock().expect("session previews").clear();
}

/// Signal telling an overlay its session is over: drop the frame it painted.
const OVERLAY_RELEASED: &str = "overlay-released";

/// Tell every overlay, hidden by now, to drop its frame and free its canvas: nothing of a
/// session outlives it in the webviews, and no reused overlay shows the previous capture.
fn release_overlays<R: Runtime>(app: &AppHandle<R>) {
    for (label, _) in app.webview_windows() {
        if overlay::is_overlay_label(&label) {
            let _ = app.emit_to(label, OVERLAY_RELEASED, ());
        }
    }
}

/// IPC: an overlay asks for the raw pixels of its own frozen monitor (see [`frame_bytes`]),
/// resolved by the label of the calling webview, under its request number `seq`.
///
/// The pixels go through WebView2 shared memory, tagged with `seq`, and the reply is then
/// empty; if they cannot ([`crate::sharedframe::post`] gives them back), the reply carries them
/// raw. Either way nothing is encoded.
///
/// Async on purpose: copying a whole screen never runs on the event loop, and the wait for the
/// event loop to post the buffer runs on a blocking thread. The freeze lock is safe to take
/// here: `begin` poses the freeze before opening any overlay and holds no lock while the
/// webviews are created.
#[tauri::command(rename = "overlay_frame")]
pub async fn invoke_overlay_frame<R: Runtime>(
    app: AppHandle<R>,
    webview: Webview<R>,
    seq: u32,
) -> Result<Response, String> {
    let bytes = {
        let state = app.state::<SessionState>();
        let frozen = state.frozen.lock().expect("session frozen");
        frame_for(frozen.as_ref(), webview.label())
    }
    .ok_or_else(|| "no frozen frame".to_string())?;
    if let Some(index) = overlay::label_index(webview.label()) {
        app.state::<SessionState>().latency.requested(index, seq);
    }
    let sent = tauri::async_runtime::spawn_blocking(move || crate::sharedframe::post(&webview, bytes, frame_tag(seq)))
        .await
        .map_err(|err| err.to_string())?;
    Ok(Response::new(match sent {
        Ok(()) => Vec::new(),
        Err(bytes) => bytes,
    }))
}

/// IPC: an overlay says the frozen frame it asked for under `seq` is on screen, one animation
/// frame after it was put. Only a number is noted, in the latency journal of the press; a
/// window that is not an overlay notes nothing.
///
/// Async: never on the event loop.
#[tauri::command(rename = "overlay_painted")]
pub async fn invoke_overlay_painted<R: Runtime>(
    app: AppHandle<R>,
    webview: Webview<R>,
    seq: u32,
) -> Result<(), String> {
    if let Some(index) = overlay::label_index(webview.label()) {
        app.state::<SessionState>().latency.painted(index, seq);
    }
    Ok(())
}

/// IPC: an overlay asks for its own frozen frame, bounds and scale.
#[tauri::command(rename = "overlay_snapshot")]
pub fn overlay_snapshot<R: Runtime>(
    app: AppHandle<R>,
    window: Window<R>,
) -> Result<OverlayFrozen, String> {
    let state = app.state::<SessionState>();
    let previews = state.previews.lock().expect("session previews");
    snapshot_for(&previews, window.label()).ok_or_else(|| "no frozen frame".to_string())
}

/// IPC: pointerenter on an overlay gives it the keyboard, so Esc answers on any screen.
#[tauri::command(rename = "focus_overlay")]
pub fn invoke_focus_overlay<R: Runtime>(window: Window<R>) -> Result<(), String> {
    if !overlay::is_overlay_label(window.label()) {
        return Ok(());
    }
    window.set_focus().map_err(|err| err.to_string())
}

#[derive(Clone, Serialize)]
pub struct WidgetSnapshot {
    path: Option<String>,
    /// No usable file: the capture could not be written.
    error: bool,
    /// Thumbnail of the capture (`data:` URL, long side ≤ 480 px) — what the widget shows.
    thumb: Option<String>,
    /// Code of the copy failure of this capture (`CopyFailure::code`), `None` when copied.
    failure: Option<&'static str>,
}

/// IPC: widget loads path + error flag + thumbnail + copy failure code.
#[tauri::command]
pub fn widget_snapshot<R: Runtime>(app: AppHandle<R>) -> WidgetSnapshot {
    let state = app.state::<SessionState>();
    let failure = *state.failure.lock().expect("session failure");
    let (path, thumb) = state
        .committed
        .lock()
        .expect("session committed")
        .as_ref()
        .map(|shot| {
            (
                Some(shot.path.to_string_lossy().into_owned()),
                shot.thumb.clone(),
            )
        })
        .unwrap_or((None, None));
    snapshot_of(path, thumb, failure)
}

/// What the widget is told of the last commit: its file, its thumbnail, how its copy failed.
fn snapshot_of(
    path: Option<String>,
    thumb: Option<String>,
    failure: Option<CopyFailure>,
) -> WidgetSnapshot {
    WidgetSnapshot {
        path,
        error: failure == Some(CopyFailure::WriteFailed),
        thumb,
        failure: failure.map(CopyFailure::code),
    }
}

/// IPC: X / Esc. File and clipboard stay.
#[tauri::command(rename = "close_widget")]
pub fn invoke_close_widget<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    let state = app.state::<SessionState>();
    {
        let mut committed = state.committed.lock().expect("session committed");
        dismiss_committed(&mut committed);
    }
    hide_widget(&app);
    schedule_after_ipc(app, AfterIpc::CloseWidget);
    Ok(())
}

/// IPC: Copier recalls write_image_and_path.
#[tauri::command(rename = "recopy")]
pub fn invoke_recopy<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    let os = app.state::<OsServices>();
    let state = app.state::<SessionState>();
    let committed = state.committed.lock().expect("session committed");
    recopy_committed(committed.as_ref(), &os.clipboard)
}

/// Copier of the widget: replay the clipboard write of the committed shot.
fn recopy_committed(shot: Option<&CommittedShot>, clipboard: &impl Clipboard) -> Result<(), String> {
    let shot = shot.ok_or_else(|| CopyFailure::WriteFailed.code().to_string())?;
    recopy_image(&shot.frame, &shot.path, clipboard)
        .map_err(|_| CopyFailure::ClipboardRefused.code().to_string())
}

/// IPC: widget Enregistrer — native dialog, Réglages format / quality / scale (`save::`).
#[tauri::command(rename = "save_committed")]
pub fn invoke_save_committed<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    let state = app.state::<SessionState>();
    let (src, scale) = state
        .committed
        .lock()
        .expect("session committed")
        .as_ref()
        .map(|shot| (shot.path.clone(), shot.scale))
        .ok_or_else(|| "write failed".to_string())?;
    let prefs = crate::prefs::current(&app);
    let plan = crate::save::dialog_plan(&prefs);
    app.dialog()
        .file()
        .add_filter(plan.filter, plan.extensions)
        .set_file_name(&plan.file_name)
        .save_file(move |file| {
            if let Some(path) = file {
                if let Ok(dst) = path.into_path() {
                    if let Ok(png) = std::fs::read(&src) {
                        let _ = crate::save::save_chosen(&prefs, &png, scale, &dst);
                    }
                }
            }
        });
    Ok(())
}

/// IPC: body mousedown drags the committed file; cancel must not delete it.
#[tauri::command(rename = "drag_committed")]
pub fn invoke_drag_committed<R: Runtime>(
    app: AppHandle<R>,
    window: Window<R>,
) -> Result<(), String> {
    let state = app.state::<SessionState>();
    let path = state
        .committed
        .lock()
        .expect("session committed")
        .as_ref()
        .map(|shot| shot.path.clone())
        .ok_or_else(|| "write failed".to_string())?;
    drag::start_drag_file(app, window, path, false)
}

/// Open a Windows editor on the current committed capture, as `opening` says. Does not hide
/// the widget: Annoter does that itself, after-capture follows the widget switch independently.
fn raise_editor<R: Runtime>(
    app: &AppHandle<R>,
    opening: editor::EditorOpening,
) -> Result<(), String> {
    let os = app.state::<OsServices>();
    let state = app.state::<SessionState>();
    let plan = {
        let committed = state.committed.lock().expect("session committed");
        let shot = committed
            .as_ref()
            .ok_or_else(|| "write failed".to_string())?;
        let (date, time) = editor::local_stamp();
        plan_open_editor(shot, &date, &time, crate::prefs::current(app).language, &os.clipboard)
    };
    raise_editor_from(app, plan, opening)
}

/// Open a Windows editor on an already-known capture (widget shot **or** a stack item), as
/// `opening` says. The entry that calls it picks the opening; this helper passes it on.
pub fn raise_editor_from<R: Runtime>(
    app: &AppHandle<R>,
    plan: EditorPlan,
    opening: editor::EditorOpening,
) -> Result<(), String> {
    let state = app.state::<SessionState>();
    let label = {
        let mut next = state.next_editor.lock().expect("session next editor");
        editor::editor_label(editor::take_editor_index(&mut next))
    };
    let stack_id = crate::stack::id_of_path(app, &plan.path);
    {
        let mut editors = state.editors.lock().expect("session editors");
        editors.insert(
            label.clone(),
            OpenEditor {
                path: plan.path.clone(),
                width: plan.width,
                height: plan.height,
                scale: plan.scale,
                stack_id,
                date: plan.date.clone(),
                time: plan.time.clone(),
            },
        );
    }
    let _ = app.asset_protocol_scope().allow_file(&plan.path);
    editor::open(app, &label, &plan.title, opening)
}

/// Title stamp of the open editor `label`; `None` when no editor carries it.
pub fn editor_stamp<R: Runtime>(app: &AppHandle<R>, label: &str) -> Option<EditorStamp> {
    let state = app.state::<SessionState>();
    let editors = state.editors.lock().expect("session editors");
    editors.get(label).map(|shot| EditorStamp {
        date: shot.date.clone(),
        time: shot.time.clone(),
        width: shot.width,
        height: shot.height,
    })
}

/// Open a Windows editor on the current committed capture. Hides the widget (never
/// destroys it from this IPC). Does not write the clipboard.
pub fn open_editor<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    hide_widget(app);
    schedule_after_ipc(app.clone(), AfterIpc::CloseWidget);
    raise_editor(app, editor::EditorOpening::Explicit)
}

/// IPC: Annoter / ⏎ from the widget.
#[tauri::command(rename = "open_editor")]
pub async fn invoke_open_editor<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    open_editor(&app)
}

/// Close **this** editor window. Never writes the clipboard. Destroy is scheduled
/// off the IPC stack (PR #12).
pub fn close_editor<R: Runtime>(app: &AppHandle<R>, label: &str) -> Result<(), String> {
    let os = app.state::<OsServices>();
    close_editor_on(&os.clipboard);
    if !editor::is_editor_label(label) {
        return Ok(());
    }
    {
        let state = app.state::<SessionState>();
        let mut editors = state.editors.lock().expect("session editors");
        editors.remove(label);
    }
    editor::hide(app, label);
    schedule_after_ipc(
        app.clone(),
        AfterIpc::CloseEditor {
            label: label.to_string(),
        },
    );
    Ok(())
}

/// IPC: Échap from the editor. The calling window is the one that closes.
#[tauri::command(rename = "close_editor")]
pub fn invoke_close_editor<R: Runtime>(
    app: AppHandle<R>,
    window: Window<R>,
) -> Result<(), String> {
    close_editor(&app, window.label())
}

#[derive(Clone, Serialize)]
pub struct EditorSnapshot {
    path: String,
    width: u32,
    height: u32,
    scale: f32,
}

/// IPC: the editor asks for **its** PNG. No path argument — the snapshot is the one
/// stored under this window's label when it opened.
#[tauri::command]
pub fn editor_snapshot<R: Runtime>(
    app: AppHandle<R>,
    window: Window<R>,
) -> Result<EditorSnapshot, String> {
    let state = app.state::<SessionState>();
    let editors = state.editors.lock().expect("session editors");
    let shot = editors
        .get(window.label())
        .ok_or_else(|| "no editor snapshot".to_string())?;
    Ok(EditorSnapshot {
        path: shot.path.to_string_lossy().into_owned(),
        width: shot.width,
        height: shot.height,
        scale: shot.scale,
    })
}

/// Write the annotated frame to temp + clipboard (PNG → DIBV5 → UNICODETEXT, 0 HDROP).
/// The pixels come from `annotated`, never from the original committed capture.
/// Product Copier uses [`copy_annotated_png`]; this Frame path stays for the lot 3.3 tests.
#[allow(dead_code)]
pub fn copy_annotated(
    annotated: &Frame,
    files: &impl Files,
    clipboard: &impl Clipboard,
) -> Result<PathBuf, OrchestrateError> {
    Ok(commit_frame(annotated, files, clipboard)?)
}

/// Write the annotated frame to a temp file so Glisser can drag **that** path.
/// Never the original committed capture. Cancel deletes this temp (it is not the
/// session artifact).
/// Product Glisser uses [`drag_annotated_png`]; this Frame path stays for the lot 3.4 tests.
#[allow(dead_code)]
pub fn drag_annotated(
    annotated: &Frame,
    files: &impl Files,
) -> Result<PathBuf, OrchestrateError> {
    Ok(files.write_temp(annotated)?)
}

/// User profile folder: initial destination of the save dialog (amendment 2026-08-24).
pub fn user_home() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
}

/// Write PNG bytes to the path the user chose. Never a temp, never the clipboard.
pub fn save_annotated_png(png: &[u8], dest: &Path) -> Result<(), String> {
    std::fs::write(dest, png).map_err(|err| err.to_string())
}

static ANNOTATED_SEQ: AtomicU64 = AtomicU64::new(0);

fn annotated_png_path(root: &Path) -> PathBuf {
    let seq = ANNOTATED_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    root.join(generated_file_name(GeneratedKind::Annotated, nanos, seq))
}

/// Clipboard write of an already-encoded annotated PNG.
/// Disk is the payload (0 re-encode). DIBV5 comes from a single decode, done first: a body
/// the bounded decoder refuses leaves no file. Rejects `write_failed` when the file could not
/// be written, `clipboard_refused` when the clipboard refused it.
pub fn copy_annotated_png(
    png: &[u8],
    root: &Path,
    clipboard: &impl Clipboard,
) -> Result<PathBuf, String> {
    let frame = decode_png(png)?;
    let write_failed = || CopyFailure::WriteFailed.code().to_string();
    std::fs::create_dir_all(root).map_err(|_| write_failed())?;
    let path = annotated_png_path(root);
    save_annotated_png(png, &path).map_err(|_| write_failed())?;
    clipboard
        .write_image_and_path(&frame, &path)
        .map_err(|_| CopyFailure::ClipboardRefused.code().to_string())?;
    Ok(path)
}

/// Write already-encoded annotated PNG bytes for Glisser. 0 re-encode, 0 decode.
pub fn drag_annotated_png(png: &[u8], root: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(root).map_err(|err| err.to_string())?;
    let path = annotated_png_path(root);
    save_annotated_png(png, &path)?;
    Ok(path)
}

/// Thumbnail of the annotated PNG, as the stack shows it. `None` when it cannot be made.
fn annotated_thumb(png: &[u8]) -> Option<String> {
    let frame = decode_png(png).ok()?;
    crate::thumb::thumb_url(&frame)
}

/// The annotated image a widget follows when « Terminé » replaced its capture.
struct FollowedImage {
    path: PathBuf,
    frame: Frame,
    thumb: Option<String>,
}

/// The widget holding the capture whose line held `previous` now holds `image`: its file, its
/// pixels and its thumbnail; its scale stays. Returns whether it followed — `false` when the
/// widget holds another capture, or none.
fn follow_replaced(
    shot: &mut Option<CommittedShot>,
    previous: &Path,
    image: FollowedImage,
) -> bool {
    let Some(shot) = shot.as_mut().filter(|shot| shot.path == previous) else {
        return false;
    };
    shot.path = image.path;
    shot.frame = image.frame;
    shot.thumb = image.thumb;
    true
}

/// « Terminé » replaced the line that held `previous` by the annotated file `path`: a widget
/// showing that capture follows it and is told to read it again. Nothing else moves.
fn refresh_widget_on_replace<R: Runtime>(
    app: &AppHandle<R>,
    previous: &Path,
    path: &Path,
    png: &[u8],
) {
    let state = app.state::<SessionState>();
    // Le décodage ne se paie que si l'encart montre cette capture ; `follow_replaced` refait
    // la comparaison sous le verrou, si bien qu'une capture neuve entre-temps n'est pas écrasée.
    let shows_it = state
        .committed
        .lock()
        .expect("session committed")
        .as_ref()
        .is_some_and(|shot| shot.path == previous);
    if !shows_it {
        return;
    }
    let Ok(frame) = decode_png(png) else {
        return;
    };
    let thumb = crate::thumb::thumb_url(&frame);
    let image = FollowedImage {
        path: path.to_path_buf(),
        frame,
        thumb,
    };
    let followed = follow_replaced(
        &mut state.committed.lock().expect("session committed"),
        previous,
        image,
    );
    if followed {
        // « Terminé » vient de copier l'annotée : l'échec de copie de l'originale ne la décrit plus.
        *state.failure.lock().expect("session failure") = None;
        widget::refresh(app);
    }
}

/// Width and height a PNG declares in its `IHDR` header. Nothing is decoded. `None` when the
/// bytes are not a PNG.
pub fn png_size(png: &[u8]) -> Option<(u32, u32)> {
    const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    if png.len() < 24 || png[..8] != SIGNATURE || &png[12..16] != b"IHDR" {
        return None;
    }
    let be = |at: usize| u32::from_be_bytes([png[at], png[at + 1], png[at + 2], png[at + 3]]);
    Some((be(16), be(20)))
}

fn decode_png(bytes: &[u8]) -> Result<Frame, String> {
    #[cfg(windows)]
    {
        novashot_windows::frame_from_png(bytes).map_err(|err| err.0)
    }
    #[cfg(not(windows))]
    {
        let _ = bytes;
        Err("editor export is Windows-first".into())
    }
}

/// Extract the raw Uint8Array body. JSON number[] is refused.
fn raw_png(request: &Request<'_>) -> Result<Vec<u8>, String> {
    match request.body() {
        InvokeBody::Raw(bytes) => {
            if check_encoded_len(bytes.len(), DecodeBounds::PRODUCT).is_err() {
                Err(format!(
                    "image_too_large: more than {} bytes",
                    DecodeBounds::PRODUCT.max_bytes
                ))
            } else if bytes.is_empty() {
                Err("empty PNG body".into())
            } else {
                Ok(bytes.clone())
            }
        }
        InvokeBody::Json(_) => Err("annotated PNG must arrive as a raw body, not JSON".into()),
    }
}

fn annotated_root(os: &OsServices) -> Result<&Path, String> {
    #[cfg(windows)]
    {
        Ok(os.files.root())
    }
    #[cfg(not(windows))]
    {
        let _ = os;
        Err("editor export is Windows-first".into())
    }
}

/// IPC: Ctrl+C / Copier — annotated PNG to the clipboard (raw body, 0 re-encode).
#[tauri::command(rename = "copy_annotated")]
pub fn invoke_copy_annotated<R: Runtime>(
    app: AppHandle<R>,
    request: Request<'_>,
) -> Result<(), String> {
    let png = raw_png(&request)?;
    let os = app.state::<OsServices>();
    copy_annotated_png(&png, annotated_root(&os)?, &os.clipboard).map(|_| ())
}

/// Stack entry the editor `label` was opened on, if it is still paired.
fn editor_stack_id<R: Runtime>(app: &AppHandle<R>, label: &str) -> Option<u64> {
    let state = app.state::<SessionState>();
    let editors = state.editors.lock().expect("session editors");
    editors.get(label).and_then(|shot| shot.stack_id)
}

/// IPC: Terminé — same clipboard write as Copier, then the stack entry this editor was opened
/// on carries the annotated file (same place, no entry added), then close this editor.
/// The widget does not come back.
#[tauri::command(rename = "finish_editor")]
pub fn invoke_finish_editor<R: Runtime>(
    app: AppHandle<R>,
    window: Window<R>,
    request: Request<'_>,
) -> Result<(), String> {
    let png = raw_png(&request)?;
    let os = app.state::<OsServices>();
    let path = copy_annotated_png(&png, annotated_root(&os)?, &os.clipboard)?;
    if let (Some(id), Some((width, height))) =
        (editor_stack_id(&app, window.label()), png_size(&png))
    {
        if let Some(previous) = crate::stack::replace(
            &app,
            id,
            crate::stack::ReplacedImage {
                path: path.clone(),
                width,
                height,
                bytes: png.len() as u64,
                thumb: annotated_thumb(&png),
            },
        ) {
            // L'encart qui montre la capture de cette ligne la suit (chemin, pixels, vignette).
            refresh_widget_on_replace(&app, &previous, &path, &png);
        }
    }
    close_editor(&app, window.label())
}

/// IPC: Enregistrer sous… / Ctrl+S — Windows dialog.
/// Destination initiale = dossier utilisateur. The foot Enregistrer is silent.
#[tauri::command(rename = "save_annotated")]
pub fn invoke_save_annotated<R: Runtime>(
    app: AppHandle<R>,
    window: Window<R>,
    request: Request<'_>,
) -> Result<(), String> {
    let png = raw_png(&request)?;
    let scale = editor_scale(&app, window.label())?;
    let prefs = crate::prefs::current(&app);
    let plan = crate::save::dialog_plan(&prefs);
    let home = user_home();
    app.dialog()
        .file()
        .add_filter(plan.filter, plan.extensions)
        .set_file_name(&plan.file_name)
        .set_directory(&home)
        .save_file(move |file| {
            if let Some(path) = file {
                if let Ok(dst) = path.into_path() {
                    let _ = crate::save::save_chosen(&prefs, &png, scale, &dst);
                }
            }
        });
    Ok(())
}

/// Origin screen scale of the capture **this** editor window was opened on.
fn editor_scale<R: Runtime>(app: &AppHandle<R>, label: &str) -> Result<f32, String> {
    let state = app.state::<SessionState>();
    let editors = state.editors.lock().expect("session editors");
    editors
        .get(label)
        .map(|shot| shot.scale)
        .ok_or_else(|| "no editor snapshot".to_string())
}

/// IPC: Enregistrer (foot) — `save::save_silent` into prefs.save_dir / pattern, no dialog.
#[tauri::command(rename = "save_annotated_silent")]
pub fn invoke_save_annotated_silent<R: Runtime>(
    app: AppHandle<R>,
    window: Window<R>,
    request: Request<'_>,
) -> Result<(), String> {
    let png = raw_png(&request)?;
    let scale = editor_scale(&app, window.label())?;
    let prefs = crate::prefs::current(&app);
    let (date, time) = editor::local_stamp();
    crate::save::save_silent(&prefs, &png, scale, &date, &time).map(|_| ())
}

/// IPC: Glisser — native file drag of the annotated PNG. Same plugin as the widget,
/// other file. Cancel deletes this temp; the committed capture stays.
#[tauri::command(rename = "drag_annotated")]
pub fn invoke_drag_annotated<R: Runtime>(
    app: AppHandle<R>,
    window: Window<R>,
    request: Request<'_>,
) -> Result<(), String> {
    let png = raw_png(&request)?;
    let os = app.state::<OsServices>();
    let path = drag_annotated_png(&png, annotated_root(&os)?)?;
    drag::start_drag_file(app, window, path, true)
}

/// Map every entry of `listed` to a placement, in the same order and without exception.
/// Pure: asserted by value — the whole vector at N = 12, then length conservation swept over
/// several sizes up to 33. A cap above the largest swept size would still pass; the guards say
/// what they exercise, not that the space of N is closed.
#[cfg(windows)]
fn placements_of(listed: &[novashot_windows::MonitorPlacement]) -> Vec<Placement> {
    listed
        .iter()
        .map(|hit| Placement {
            monitor: hit.id,
            x: hit.x,
            y: hit.y,
            width: hit.width,
            height: hit.height,
            scale: hit.scale,
        })
        .collect()
}

/// Index of the platform's primary display in the listed order, or `None` when none is
/// reported. Pure, and kept out of `monitor_placements` so that function still holds no
/// iteration of its own (lot 2.1 guard).
#[cfg(windows)]
fn primary_index(listed: &[novashot_windows::MonitorPlacement]) -> Option<usize> {
    listed.iter().position(|hit| hit.primary)
}

/// Index of the placement carrying `cursor`, falling back to the first overlay.
#[cfg(windows)]
fn focus_index(placements: &[Placement], cursor: MonitorId) -> usize {
    placements
        .iter()
        .position(|placement| placement.monitor == cursor)
        .unwrap_or(0)
}

/// Every monitor as a virtual-desktop placement, the index carrying the cursor, and the index
/// of the platform primary. Holds no logic of its own: two OS calls, then `placements_of`,
/// `focus_index` and `primary_index`.
fn monitor_placements() -> Result<(Vec<Placement>, usize, Option<usize>), String> {
    #[cfg(windows)]
    {
        let listed = novashot_windows::WindowsCapture::placements()
            .map_err(|_| "monitor list unavailable".to_string())?;
        if listed.is_empty() {
            return Err("no monitor".into());
        }
        novashot_windows::WindowsCapture::arm(&listed).map_err(|err| err.0)?;
        let cursor = novashot_windows::WindowsCapture::monitor_at_cursor()
            .map_err(|_| "cursor monitor unavailable".to_string())?;
        let placements = placements_of(&listed);
        let focus = focus_index(&placements, cursor.id);
        let primary = primary_index(&listed);
        Ok((placements, focus, primary))
    }
    #[cfg(not(windows))]
    {
        Err("multi-monitor overlay is Windows-first".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::sync::{Arc, Mutex};

    use novashot_core::{ClipboardError, Frame, MonitorId};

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

    fn sample_frame() -> Frame {
        Frame {
            width: 2,
            height: 2,
            rgba: vec![
                255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
            ],
        }
    }

    fn shot(id: u32, x: i32, y: i32, width: u32, height: u32) -> FrozenShot {
        FrozenShot {
            placement: Placement {
                monitor: MonitorId(id),
                x,
                y,
                width,
                height,
                scale: 1.0,
            },
            frame: Frame {
                width,
                height,
                rgba: vec![id as u8; (width as usize) * (height as usize) * 4],
            },
        }
    }

    /// A (primaire), B à droite, C à gauche — la topologie réelle du poste de banc.
    fn three_shots() -> FrozenSet {
        FrozenSet {
            shots: vec![
                shot(11, 0, 0, 1920, 1080),
                shot(12, 1920, 0, 2560, 1440),
                shot(13, -1920, 0, 1920, 1080),
            ],
            windows: Vec::new(),
        }
    }

    #[test]
    fn cancel_session_drops_every_shot_and_never_writes_the_clipboard() {
        let log = CallLog::new();
        let clipboard = MockClipboard {
            log: Arc::clone(&log),
        };
        let mut frozen = Some(three_shots());

        cancel_session(&mut frozen, &clipboard);

        assert!(
            frozen.is_none(),
            "cancel must drop the whole FrozenSet, not just one monitor"
        );
        assert!(
            !log.names().contains(&"write_image_and_path"),
            "Esc/cancel must not write the clipboard"
        );
        assert!(!log.names().contains(&"write_file"));
    }

    /// Trois écrans aux placements, échelles, chemins PNG **tous distincts** : une confusion
    /// d'index ne peut pas passer inaperçue.
    fn three_distinct_shots() -> Vec<FrozenShot> {
        vec![
            FrozenShot {
                placement: Placement {
                    monitor: MonitorId(11),
                    x: 0,
                    y: 0,
                    width: 1920,
                    height: 1080,
                    scale: 1.0,
                },
                frame: Frame {
                    width: 1,
                    height: 1,
                    rgba: vec![11, 0, 0, 255],
                },
            },
            FrozenShot {
                placement: Placement {
                    monitor: MonitorId(12),
                    x: 1920,
                    y: -581,
                    width: 5120,
                    height: 1440,
                    scale: 1.5,
                },
                frame: Frame {
                    width: 1,
                    height: 1,
                    rgba: vec![12, 0, 0, 255],
                },
            },
            FrozenShot {
                placement: Placement {
                    monitor: MonitorId(13),
                    x: -1920,
                    y: 0,
                    width: 1920,
                    height: 1080,
                    scale: 2.0,
                },
                frame: Frame {
                    width: 1,
                    height: 1,
                    rgba: vec![13, 0, 0, 255],
                },
            },
        ]
    }

    #[test]
    fn frozen_payload_carries_the_bounds_and_scale_of_its_own_monitor() {
        let shots = three_distinct_shots();

        let first = frozen_payload(0, &shots[0], 1);
        let second = frozen_payload(1, &shots[1], 2);
        let third = frozen_payload(2, &shots[2], 3);

        assert_eq!(second.index, 1);
        assert_eq!(
            second.bounds,
            OverlayBounds {
                x: 1920,
                y: -581,
                width: 5120,
                height: 1440
            },
            "overlay 1 paints the frame of monitor 1, at monitor 1 bounds"
        );
        assert_eq!(second.scale, 1.5);

        assert_eq!(first.index, 0);
        assert_eq!(
            first.bounds,
            OverlayBounds {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080
            }
        );
        assert_eq!(first.scale, 1.0);

        assert_eq!(third.index, 2);
        assert_eq!(third.bounds.x, -1920);
        assert_eq!(third.scale, 2.0);

        // Une confusion d'index se verrait : rien n'est partagé entre deux payloads.
        assert_ne!(first.index, second.index);
        assert_ne!(first.bounds, second.bounds);
        assert_ne!(first.scale, second.scale);
    }

    #[test]
    fn overlay_snapshot_resolves_its_label_to_its_own_preview() {
        let shots = three_distinct_shots();
        let previews: Vec<OverlayFrozen> = shots
            .iter()
            .enumerate()
            .map(|(index, shot)| frozen_payload(index, shot, index as u32 + 1))
            .collect();

        let second = snapshot_for(&previews, "overlay-1").expect("overlay-1 has a preview");
        assert_eq!(second.index, 1);
        assert_eq!(
            second.bounds,
            OverlayBounds {
                x: 1920,
                y: -581,
                width: 5120,
                height: 1440
            }
        );
        assert_eq!(second.scale, 1.5);

        let third = snapshot_for(&previews, "overlay-2").expect("overlay-2 has a preview");
        assert_eq!(third.index, 2);
        assert_eq!(third.bounds.x, -1920);

        let first = snapshot_for(&previews, "overlay-0").expect("overlay-0 has a preview");
        assert_eq!(first.index, 0);
        assert_ne!(
            first.bounds, second.bounds,
            "overlay-1 must not be served the preview of overlay-0"
        );

        assert!(snapshot_for(&previews, "overlay-3").is_none(), "no 4th monitor");
        for foreign in ["main", "widget", "overlay"] {
            assert!(
                snapshot_for(&previews, foreign).is_none(),
                "{foreign} is not an overlay and gets no frozen frame"
            );
        }
        assert!(snapshot_for(&[], "overlay-0").is_none(), "no session, no preview");
    }

    #[test]
    fn only_the_commit_teardown_raises_a_widget() {
        let bounds = OverlayBounds {
            x: 1920,
            y: 0,
            width: 2560,
            height: 1440,
        };

        assert_eq!(
            widget_after(&AfterIpc::Commit {
                bounds,
                actions: crate::prefs::AfterCapture {
                    widget: true,
                    open_editor: false,
                },
            }),
            Some(bounds),
            "a committed capture raises the widget on its own monitor when the switch is ON"
        );
        assert_eq!(
            widget_after(&AfterIpc::Commit {
                bounds,
                actions: crate::prefs::AfterCapture {
                    widget: false,
                    open_editor: true,
                },
            }),
            None,
            "widget OFF raises no widget, even when the editor opens"
        );
        assert_eq!(
            widget_after(&AfterIpc::AbortOverlay),
            None,
            "Esc closes the overlays and raises NO widget"
        );
        assert_eq!(
            widget_after(&AfterIpc::CloseWidget),
            None,
            "closing the widget never re-raises one"
        );
        assert_eq!(
            widget_after(&AfterIpc::CloseEditor {
                label: "editor-0".into()
            }),
            None,
            "closing an editor never raises a widget"
        );
    }

    /// Opening settings never writes the clipboard and is never a side-effect of
    /// a capture commit. Proven against a mock clipboard **and** by scanning the
    /// commit path so a later `settings::open` inside `finish` cannot hide.
    #[test]
    fn open_settings_never_writes_the_clipboard() {
        let log = CallLog::new();
        let clipboard = MockClipboard {
            log: Arc::clone(&log),
        };
        crate::settings::plan_open_settings(&clipboard);
        assert!(
            !log.names().contains(&"write_image_and_path"),
            "open_settings must not write the clipboard"
        );
        assert!(!log.names().contains(&"write_file"));
    }

    #[test]
    fn no_commit_opens_settings() {
        let prod = prod_source();
        for name in [
            "commit_zone",
            "commit_window",
            "commit_fullscreen",
            "commit_resolved",
            "finish",
            "schedule_after_ipc",
        ] {
            let body = fn_block(prod, name);
            assert!(
                !body.contains("open_settings") && !body.contains("settings::open"),
                "{name} must not open the settings window:\n{body}"
            );
        }
    }

    /// Wiring ②: the two post-capture switches are [`crate::prefs::after_capture`],
    /// not a hardcoded widget raise. Swept in prefs.rs over the four bool pairs.
    #[test]
    fn the_commit_teardown_applies_after_capture() {
        let finish = fn_block(prod_source(), "finish");
        assert!(
            finish.contains("after_capture"),
            "finish must read after_capture(prefs) so the two switches decide the teardown:\n{finish}"
        );
        let schedule = fn_block(prod_source(), "schedule_after_ipc");
        assert!(
            schedule.contains("raise_editor(&app, editor::EditorOpening::Automatic)"),
            "schedule_after_ipc must call raise_editor(&app, …Automatic) (same helper as Annoter), not just mention open_editor:\n{schedule}"
        );
    }

    /// Wiring ②: after-capture editor uses the same `raise_editor` helper as
    /// Annoter. Scanning the field `actions.open_editor` is the P-EDITOR hole.
    #[test]
    fn schedule_after_ipc_raises_the_editor_through_raise_editor() {
        let schedule = fn_block(prod_source(), "schedule_after_ipc");
        let call = "raise_editor(&app, editor::EditorOpening::Automatic)";
        assert!(
            schedule.contains(call),
            "schedule_after_ipc must call {call} (same helper as Annoter), not just mention open_editor:\n{schedule}"
        );
        let gate = schedule
            .find("actions.open_editor")
            .expect("the raise must be gated by actions.open_editor");
        let raise = schedule.find(call).expect("raise_editor(&app, …)");
        assert!(
            gate < raise,
            "raise_editor(&app) must sit under if actions.open_editor, not a sibling arm"
        );
    }

    #[test]
    fn schedule_after_ipc_raises_the_widget_only_through_widget_after() {
        let body = fn_block(prod_source(), "schedule_after_ipc");
        assert_eq!(
            body.matches("widget::open").count(),
            1,
            "exactly one place raises the widget: adding it to the Esc branch would leave a \
             widget behind an abort"
        );
        let gate = body
            .find("widget_after")
            .expect("the raise must be gated by widget_after");
        let open = body.find("widget::open").expect("widget::open");
        assert!(
            gate < open,
            "widget::open must sit under the widget_after decision, not in a match arm"
        );
    }

    #[test]
    fn esc_schedules_the_abort_teardown_and_raises_no_widget() {
        let abort = fn_block(prod_source(), "abort");
        assert!(
            abort.contains("AfterIpc::AbortOverlay"),
            "Esc schedules the abort teardown"
        );
        assert!(
            !abort.contains("AfterIpc::Commit"),
            "Esc must never schedule the commit teardown"
        );
        assert!(
            !abort.contains("widget::open"),
            "Esc must not open a widget"
        );
    }

    /// N = 12 moniteurs, tous distincts : bounds, echelles et ids. Une troncature, un
    /// reordonnancement ou un champ melange font tomber l'egalite de vecteurs, quelle que
    /// soit l'ecriture qui les produit.
    #[cfg(windows)]
    #[test]
    fn placements_of_keeps_every_monitor_in_order_at_twelve() {
        let listed: Vec<novashot_windows::MonitorPlacement> = (0..12u32)
            .map(|k| novashot_windows::MonitorPlacement {
                id: MonitorId(100 + k),
                x: (k as i32) * 1920 - 3840,
                y: if k % 2 == 0 { 0 } else { -581 },
                width: 1920 + k * 10,
                height: 1080 + k,
                scale: 1.0 + (k as f32) * 0.25,
                // Le primaire n'est pas le premier listé : `placements_of` n'a pas à s'en
                // soucier, mais la fixture reste celle du cas discriminant du rang.
                primary: k == 3,
            })
            .collect();
        let expected: Vec<Placement> = (0..12u32)
            .map(|k| Placement {
                monitor: MonitorId(100 + k),
                x: (k as i32) * 1920 - 3840,
                y: if k % 2 == 0 { 0 } else { -581 },
                width: 1920 + k * 10,
                height: 1080 + k,
                scale: 1.0 + (k as f32) * 0.25,
            })
            .collect();

        let placements = placements_of(&listed);

        assert_eq!(
            placements.len(),
            12,
            "12 monitors listed by the OS must give 12 placements: any truncation loses a screen \
             before the freeze, so it gets neither capture nor overlay"
        );
        assert_eq!(
            placements, expected,
            "same order, same ids, same bounds, same scales"
        );
    }

    /// L'egalite de vecteurs ci-dessus n'exerce qu'UN seul N : tout plafond superieur a ce N
    /// la traverse (sonde du 5e tour, plafond a 16 dans cette fonction meme, 15 gates verts).
    /// Le balayage exerce plusieurs N. Il ne ferme pas l'espace des N pour autant : un plafond
    /// au-dessus du plus grand N balaye passerait encore (mesure M67).
    #[cfg(windows)]
    #[test]
    fn placements_of_conserves_the_monitor_count_at_every_swept_size() {
        for n in [1usize, 2, 8, 12, 13, 17, 33] {
            let listed: Vec<novashot_windows::MonitorPlacement> = (0..n as u32)
                .map(|k| novashot_windows::MonitorPlacement {
                    id: MonitorId(100 + k),
                    x: (k as i32) * 1920,
                    y: 0,
                    width: 1920,
                    height: 1080,
                    scale: 1.0,
                    primary: k == 0,
                })
                .collect();

            assert_eq!(
                placements_of(&listed).len(),
                n,
                "{n} monitors listed must give {n} placements: a cap anywhere above the single                  size asserted by the vector equality would otherwise go unseen"
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn focus_index_points_at_the_cursor_monitor() {
        let placements = placements_of(
            &(0..3u32)
                .map(|k| novashot_windows::MonitorPlacement {
                    id: MonitorId(100 + k),
                    x: (k as i32) * 1920,
                    y: 0,
                    width: 1920,
                    height: 1080,
                    scale: 1.0,
                    primary: k == 0,
                })
                .collect::<Vec<_>>(),
        );

        assert_eq!(focus_index(&placements, MonitorId(101)), 1);
        assert_eq!(focus_index(&placements, MonitorId(102)), 2);
        assert_eq!(
            focus_index(&placements, MonitorId(999)),
            0,
            "an unlisted cursor monitor falls back to the first overlay"
        );
    }

    #[test]
    fn every_monitor_is_frozen_no_matter_how_many_there_are() {
        let body = fn_block(prod_source(), "monitor_placements");
        // Assertion POSITIVE sur la forme d'appel : la liste entiere est passee, telle quelle.
        // Elle epingle le passage de `listed` sans le retailler — une tranche, un `split_at`,
        // un `chunks` ou un `drain` changent tous ce texte. Elle n'epingle PAS un remplacement
        // de `listed` lui-meme, d'ou la clause d'unicite de liaison qui suit.
        assert!(
            body.contains("placements_of(&listed)"),
            "monitor_placements must hand the whole list to placements_of, unsliced"
        );
        assert_eq!(
            body.matches("let listed").count(),
            1,
            "`listed` is bound once, by the OS call: rebinding it is how a truncation hides \
             while the call form stays intact"
        );
        // Liste noire residuelle. Elle ne ferme aucune classe : elle attrape les ecritures deja
        // rencontrees en campagne (M51 `.take(`, M55 `filter`), rien de plus. Ce qui porte le
        // critere, c'est l'assertion de valeur a N = 12 sur `placements_of`.
        for forbidden in [
            ".iter(",
            ".into_iter(",
            ".filter(",
            ".take(",
            ".skip(",
            ".truncate(",
            ".map(",
            ".chunks(",
            "[..",
            "for ",
            "while ",
            "bounded_count",
            "MAX_OVERLAYS",
        ] {
            assert!(
                !body.contains(forbidden),
                "monitor_placements must not reshape the monitor list: found {forbidden}"
            );
        }
    }

    #[test]
    fn a_zone_on_one_monitor_composes_that_monitor_and_lands_its_widget_there() {
        let set = three_shots();
        let rect = VirtualRect {
            x: 2000,
            y: 100,
            width: 50,
            height: 40,
        };

        let target = zone_target(&set, rect, None).expect("zone on B must resolve");

        assert_eq!(target.rect, rect, "the committed rect is the traced rect");
        assert_eq!(
            target.bounds,
            OverlayBounds {
                x: 1920,
                y: 0,
                width: 2560,
                height: 1440
            },
            "the widget lands on the monitor of the capture, not on the primary"
        );
        let frame = stitch(&set.shots, target.rect).expect("composition");
        assert_eq!((frame.width, frame.height), (50, 40));
        assert_eq!(frame.rgba[0], 12, "the pixels come from the Frame of B");
    }

    #[test]
    fn a_zone_on_the_left_monitor_uses_its_negative_virtual_origin() {
        let set = three_shots();
        let rect = VirtualRect {
            x: -100,
            y: 10,
            width: 50,
            height: 60,
        };

        let target = zone_target(&set, rect, None).expect("zone on C must resolve");

        assert_eq!(target.bounds.x, -1920);
        let frame = stitch(&set.shots, target.rect).expect("composition");
        assert_eq!((frame.width, frame.height), (50, 60));
        assert_eq!(frame.rgba[0], 13, "the pixels come from the Frame of C");
    }

    /// **La limite du lot 2.1 est levée** : une zone qui franchit une arête n'est plus rognée
    /// sur le moniteur d'origine du tracé, elle est **composée**. Le test qui vivait ici
    /// assertait la troncature à 20 px ; il asserte maintenant les 60 px de l'ensemble, et le
    /// widget se pose sur l'écran majoritaire — 40 px de large sur B contre 20 sur A.
    #[test]
    fn a_straddling_zone_is_composed_whole_and_no_longer_clipped() {
        let set = three_shots();
        let rect = VirtualRect {
            x: 1900,
            y: 100,
            width: 60,
            height: 40,
        };

        let target = zone_target(&set, rect, None).expect("straddling zone must resolve");
        let frame = stitch(&set.shots, target.rect).expect("composition");

        assert_eq!(
            (frame.width, frame.height),
            (60, 40),
            "the delivered image is the whole zone, not the 20 px lot 2.1 kept"
        );
        assert_eq!(frame.rgba[0], 11, "the left column comes from A");
        let last = frame.rgba.len() - 4;
        assert_eq!(frame.rgba[last], 12, "the right column comes from B");
        assert_eq!(
            target.bounds.width, 2560,
            "the widget lands on B, which carries 40 of the 60 columns"
        );
    }

    /// À égalité **exacte** de pixels, c'est le moniteur du curseur au relâchement qui porte
    /// le widget. Les deux branches sont exercées : une constante ne peut pas passer.
    #[test]
    fn an_exact_tie_lands_the_widget_on_the_cursor_monitor() {
        let set = three_shots();
        // 30 px sur A, 30 px sur B, même hauteur.
        let tie = VirtualRect {
            x: 1890,
            y: 0,
            width: 60,
            height: 40,
        };
        assert_eq!(
            zone_target(&set, tie, Some(MonitorId(11)))
                .expect("tie resolves")
                .bounds
                .width,
            1920,
            "cursor on A at the release"
        );
        assert_eq!(
            zone_target(&set, tie, Some(MonitorId(12)))
                .expect("tie resolves")
                .bounds
                .width,
            2560,
            "cursor on B at the release"
        );
    }

    /// Une zone qui ne touche aucun écran gelé ne commite rien, et un gel vide non plus.
    #[test]
    fn a_zone_touching_no_frozen_screen_resolves_to_nothing() {
        let set = three_shots();
        for rect in [
            VirtualRect { x: 10_000, y: 0, width: 40, height: 40 },
            VirtualRect { x: 0, y: 9_000, width: 40, height: 40 },
        ] {
            assert!(zone_target(&set, rect, None).is_none(), "{rect:?}");
        }
        assert!(zone_target(
            &empty_freeze(),
            VirtualRect { x: 10, y: 10, width: 40, height: 40 },
            None
        )
        .is_none());
    }

    /// Le commit refuse une image plus petite que 2 × 2 px physiques — la borne du
    /// relâchement de la spec, tenue **côté Rust** et pas seulement côté front.
    /// Balayage des quatre dégénérescences autour de la borne.
    #[test]
    fn an_image_smaller_than_two_by_two_is_refused() {
        assert_eq!(MIN_COMMIT_PX, 2);
        let set = three_shots();
        for (width, height, ok) in [
            (1u32, 1u32, false),
            (1, 40, false),
            (40, 1, false),
            (2, 2, true),
        ] {
            let rect = VirtualRect {
                x: 100,
                y: 100,
                width,
                height,
            };
            let frame = stitch(&set.shots, rect).expect("the rect is on A");
            assert_eq!(
                is_commit_size(&frame),
                ok,
                "a {width}×{height} composition must {} commit",
                if ok { "" } else { "not" }
            );
        }
    }

    /// La borne de relâchement est **appliquée**, pas seulement définie : le chemin de commit
    /// refuse l'image composée quand elle est plus petite que `MIN_COMMIT_PX` sur un côté.
    ///
    /// `an_image_smaller_than_two_by_two_is_refused` prouve la **fonction** ; cette garde-ci
    /// prouve le **câblage**, et elle est au niveau ② de l'escalier — aucun test unitaire
    /// n'exécute `commit_resolved`, qui ouvre des webviews. Mesurée : sans elle, la mutation
    /// M30 du lot 2.4 (borne débranchée) survivait.
    #[test]
    fn the_commit_path_applies_the_release_bound() {
        let body = fn_block(prod_source(), "commit_resolved");
        assert!(
            body.contains("if !is_commit_size(&frame)"),
            "the composed image must be measured before anything is written:\n{body}"
        );
    }

    /// **La zone commitée est celle qui a été peinte.** La commande IPC ne porte aucune
    /// géométrie : elle commite le tracé que le backend a mémorisé et rediffusé à tous les
    /// overlays. Un front qui peindrait un rectangle et en commiterait un autre est donc
    /// inexprimable, comme au lot 2.3 pour la fenêtre.
    ///
    /// Liste **blanche** de paramètres — un second paramètre, quel que soit son nom, fait
    /// tomber la garde. La liste noire qui suit ne ferme aucun espace ; elle nomme les formes
    /// déjà rencontrées, pour que l'échec dise *pourquoi*.
    #[test]
    fn commit_zone_cannot_express_a_rectangle_at_all() {
        let body = fn_block(prod_source(), "invoke_commit_zone");
        let open = body.find('(').expect("the command must take parameters");
        let close = body.find(')').expect("the parameter list must close");
        let params: Vec<&str> = body[open + 1..close]
            .split(',')
            .map(|part| part.trim().split(':').next().unwrap_or("").trim())
            .filter(|name| !name.is_empty())
            .collect();
        assert_eq!(
            params,
            ["app"],
            "commit_zone takes the app handle and nothing else. A second parameter is how the \
             front would commit a rectangle other than the one it painted:\n{body}"
        );
        for geometry in ["VirtualRect", "width", "height", "monitor"] {
            assert!(
                !body.contains(geometry),
                "no geometry crosses this boundary ({geometry}): the committed zone is the \
                 stored trace, and the stored trace is what every overlay painted"
            );
        }
    }

    /// Le tracé mémorisé est la **seule** source du commit de zone : `commit_zone` le lit dans
    /// l'état de session, et n'a pas d'autre entrée géométrique.
    #[test]
    fn the_committed_zone_is_read_from_the_stored_trace() {
        let body = fn_block(prod_source(), "commit_zone");
        assert!(
            body.contains("state.trace"),
            "commit_zone must read the trace the backend stored:\n{body}"
        );
        assert!(
            body.contains("zone_target"),
            "commit_zone must resolve through zone_target:\n{body}"
        );
    }

    /// Ce que `zone_trace` diffuse est ce que `stitch` composera : les cotes du HUD sortent de
    /// `stitch_size`, qui parcourt la **même** géométrie que `stitch`. Une seule source.
    #[test]
    fn the_broadcast_hud_size_is_the_size_the_commit_will_deliver() {
        let set = three_shots();
        let probes = [
            VirtualRect { x: 1900, y: 100, width: 60, height: 40 },
            VirtualRect { x: 100, y: 100, width: 400, height: 300 },
            VirtualRect { x: -100, y: 0, width: 2000, height: 200 },
            VirtualRect { x: 4400, y: 0, width: 200, height: 200 },
        ];
        for probe in probes {
            let announced = stitch_size(&set.shots, probe);
            let delivered = stitch(&set.shots, probe).map(|frame| (frame.width, frame.height));
            assert_eq!(announced, delivered, "HUD and image disagree on {probe:?}");
        }
    }

    /// Two neighbouring 4×4 screens, A at 1× and B at 2×. A straddling 8×4 virtual
    /// rectangle composes to 12×8 — the numbers the HUD must show.
    fn mixed_scale_pair() -> Vec<FrozenShot> {
        vec![
            FrozenShot {
                placement: Placement {
                    monitor: MonitorId(1),
                    x: 0,
                    y: 0,
                    width: 4,
                    height: 4,
                    scale: 1.0,
                },
                frame: Frame {
                    width: 4,
                    height: 4,
                    rgba: vec![10; 64],
                },
            },
            FrozenShot {
                placement: Placement {
                    monitor: MonitorId(2),
                    x: 4,
                    y: 0,
                    width: 4,
                    height: 4,
                    scale: 2.0,
                },
                frame: Frame {
                    width: 4,
                    height: 4,
                    rgba: vec![20; 64],
                },
            },
        ]
    }

    /// The HUD payload carries the composed size, never the virtual rect. Spec § 2.4
    /// scenario 1: « largeur × hauteur de l'ensemble en px physiques de cette échelle
    /// de sortie ».
    ///
    /// Gel A@1× / B@2×, rectangle à cheval 8×4 virtuel → canvas 12×8. A case where
    /// `stitch_size == (rect.width, rect.height)` would not distinguish the defect the
    /// judge executed (`TracePainted { width, height }` shorthand of the virtual rect).
    #[test]
    fn the_trace_payload_carries_the_composed_size_not_the_virtual_rect() {
        let shots = mixed_scale_pair();
        let rect = VirtualRect {
            x: 0,
            y: 0,
            width: 8,
            height: 4,
        };
        let payload = trace_payload(&shots, rect).expect("the rect straddles A and B");
        let composed = stitch_size(&shots, rect).expect("same plan");
        assert_eq!(
            (payload.width, payload.height),
            composed,
            "the payload size is stitch_size, the size the commit will deliver"
        );
        assert_ne!(
            (payload.width, payload.height),
            (rect.width, rect.height),
            "mixed scales: the composed size must differ from the virtual rect, or the \
             defect is invisible"
        );
        assert_eq!(
            (payload.width, payload.height),
            (12, 8),
            "A@1× 4×4 upsampled ×2 plus B@2× 4×4 = 12×8, not the 8×4 virtual rect"
        );
        assert_eq!(
            payload.rect,
            TraceRect {
                x: 0,
                y: 0,
                width: 8,
                height: 4
            },
            "the painted rect stays the virtual one every overlay intersects"
        );
    }

    /// `invoke_zone_trace` never builds a `TracePainted` itself: the only constructor is
    /// `trace_payload`. The defect the judge executed — `TracePainted { width, height }`
    /// shorthand of the virtual rect — is then inexpressible in this function.
    #[test]
    fn invoke_zone_trace_broadcasts_what_trace_payload_built() {
        let body = fn_block(prod_source(), "invoke_zone_trace");
        assert!(
            body.contains("trace_payload"),
            "invoke_zone_trace must broadcast what trace_payload built:\n{body}"
        );
        assert!(
            !body.contains("TracePainted"),
            "invoke_zone_trace must not construct TracePainted: that is how the HUD \
             would receive the virtual rect instead of stitch_size:\n{body}"
        );
    }

    /// `zone_trace` diffuse à **tous** les overlays, jamais à une fenêtre nommée : ce que
    /// chaque écran peint de la zone est une propriété de l'ensemble. La livraison ciblée est
    /// ce qui avait fait peindre le mauvais écran au lot 2.1 (banc CDP du 2026-08-24).
    #[test]
    fn the_trace_is_broadcast_to_every_overlay_never_to_one_window() {
        // rustfmt coupe l'appel sur plusieurs lignes : la garde compare une forme normalisée,
        // sans quoi elle mesurerait la mise en page plutôt que la livraison.
        let body = fn_block(prod_source(), "invoke_zone_trace");
        let flat: String = body.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            flat.contains("app.emit( \"overlay-trace\"") || flat.contains("app.emit(\"overlay-trace\""),
            "the trace goes out by a plain broadcast:\n{body}"
        );
        assert!(
            !body.contains("emit_to"),
            "no targeted delivery here — every overlay paints its own part of the same rect"
        );
    }

    /// Le tracé mémorisé ne survit à **aucune** sortie de geste : bascule de mode, Échap, et
    /// fin de commit. Un tracé survivant ferait commiter, au geste suivant, une zone que plus
    /// personne ne peint. Balayage des **trois** chemins de sortie nommés — c'est le compte
    /// des sorties du geste de tracé dans ce fichier, pas une classe fermée d'avance.
    #[test]
    fn no_gesture_exit_leaves_a_stored_trace_behind() {
        let prod = prod_source();
        for exit in ["abort", "invoke_set_mode", "finish"] {
            let body = fn_block(prod, exit);
            assert!(
                body.contains("clear_trace"),
                "{exit} must drop the stored trace: a survivor would commit a zone nobody \
                 paints any more:\n{body}"
            );
        }
    }

    /// `clear_trace` vide l'état **et** dit aux overlays d'effacer leur marquee : sans la
    /// seconde moitié, le rectangle resterait peint sur un tracé que le backend a oublié.
    #[test]
    fn clearing_the_trace_also_wipes_what_the_overlays_paint() {
        let body = fn_block(prod_source(), "clear_trace");
        assert!(
            body.contains("state.trace"),
            "clear_trace must drop the stored rect:\n{body}"
        );
        assert!(
            body.contains("overlay-trace"),
            "clear_trace must tell every overlay to stop painting it:\n{body}"
        );
    }

    #[test]
    fn begin_freezes_every_monitor_before_showing_any_overlay() {
        let begin = fn_block(prod_source(), "begin");
        assert!(
            begin.contains("freeze_all_then_show"),
            "the N freezes must all land before the first overlay is shown"
        );
        assert!(
            !begin.contains("freeze_screen("),
            "the single-monitor freeze of phase 1 is gone"
        );
        assert!(
            begin.contains("emit_to"),
            "each overlay receives its own frozen frame, not a broadcast"
        );
        assert!(
            begin.contains("overlay::open_all"),
            "begin must reconcile the N overlays in one call"
        );
    }

    /// CA-3-b / CA-3-c — `placements()` is the enumerator; arm consumes that list.
    /// Unchanged topology is a no-op inside `arm` (sessions already live from setup).
    #[test]
    fn begin_arms_wgc_sessions_from_the_listed_placements() {
        let body = fn_block(prod_source(), "monitor_placements");
        assert!(
            body.contains("WindowsCapture::arm(&listed)"),
            "begin must arm from the same list it freezes, not re-enumerate in capture_screen:\n{body}"
        );
    }

    /// CA-3-b — setup arms WGC next to overlay prewarm, so the first Alt+S does not create
    /// sessions inside `freeze_all_then_show`.
    #[test]
    fn setup_arms_wgc_beside_overlay_prewarm() {
        let lib = include_str!("lib.rs");
        let setup_at = lib
            .find(".setup(|app|")
            .expect("lib.rs must declare the Tauri setup hook");
        let setup = &lib[setup_at..];
        let end = setup.find(".invoke_handler").unwrap_or(setup.len());
        let setup = &setup[..end];
        assert!(
            setup.contains("overlay::prewarm"),
            "setup must prewarm overlays:\n{setup}"
        );
        assert!(
            setup.contains("arm_attached") || setup.contains("WindowsCapture::arm"),
            "setup must arm WGC sessions beside overlay::prewarm:\n{setup}"
        );
    }

    /// Banc CDP 3 moniteurs du 2026-08-23 : `begin` gardait le verrou `frozen` pendant la
    /// création des webviews overlay ; l'`overlay_snapshot` du nouvel overlay bloquait le
    /// thread principal sur ce même verrou, et la création de fenêtre ne rendait jamais la
    /// main (app `Responding = False`, 1 seul overlay au lieu de 3).
    #[test]
    fn begin_holds_no_lock_while_the_overlay_webviews_are_created() {
        let begin = fn_block(prod_source(), "begin");
        let show = begin
            .find("freeze_all_then_show")
            .expect("begin must freeze then show");
        let claim = begin
            .find("SessionEvent::Press")
            .expect("begin must claim the session before the freeze");
        assert!(claim < show, "the claim comes before the freeze");
        // Le refus d'un appui ne passe plus par le verrou `frozen` mais par la machine de phase,
        // dont le verrou ne vit que dans `fire_on`. Dans `begin`, aucun garde lié par `let` :
        // chaque verrou y est un temporaire, relâché à la fin de son instruction.
        for line in begin.lines() {
            let trimmed = line.trim();
            assert!(
                !(trimmed.starts_with("let ") && trimmed.contains(".lock()")),
                "the guard `{trimmed}` would be held across the show: an overlay's own \
                 invoke blocks the main thread and deadlocks WebView2 window creation"
            );
        }
    }

    #[test]
    fn overlay_snapshot_never_waits_on_the_freeze_lock() {
        let body = fn_block(prod_source(), "overlay_snapshot");
        assert!(
            !body.contains("frozen.lock"),
            "an overlay asking for its own frame must not queue behind the freeze lock"
        );
        assert!(
            body.contains("previews"),
            "the overlay reads the small preview list, not the frozen buffers"
        );
    }

    #[test]
    fn every_end_of_session_releases_the_freeze() {
        let prod = prod_source();
        assert!(
            !prod.contains("drop_freeze_pngs") && !prod.contains("png_paths"),
            "the freeze writes no PNG: there is no session PNG left to purge"
        );
        // Les trois sorties d'une session qui a gelé : Échap, toute validation (servie ou
        // refusée), et le gel posé dont l'affichage échoue.
        for name in ["abort", "finish", "begin"] {
            assert!(
                fn_block(prod, name).contains("release_freeze(&state)"),
                "{name} must release every buffer of the freeze"
            );
        }
        // `begin` libère dans ses deux branches, chacune la sienne : un affichage en échec (avant
        // `fail_begin`) et un `Shown` refusé. Un seul appel quelque part ne suffit pas.
        let begin = fn_block(prod, "begin");
        let failed = begin
            .split("match shown")
            .nth(1)
            .and_then(|outcome| outcome.split("Err(error) =>").nth(1))
            .expect("begin matches the outcome of the show");
        let release = failed
            .find("release_freeze(&state)")
            .expect("a failed show must release the freeze");
        let leave = failed
            .find("fail_begin(app)")
            .expect("a failed show leaves through fail_begin");
        assert!(release < leave, "a failed show releases the freeze before fail_begin");
        let refused = begin
            .split("if !step(app, SessionEvent::Shown)")
            .nth(1)
            .and_then(|rest| rest.split("Ok(())").next())
            .expect("begin steps Shown once the overlays are up");
        assert!(
            refused.contains("release_freeze(&state)"),
            "a refused Shown must release the freeze it posed"
        );
    }

    /// Point 1 — the reply of `overlay_frame`: width, height (`u32` LE), then the RGBA as is.
    #[test]
    fn overlay_frame_bytes_are_a_header_then_the_raw_rgba() {
        let frame = sample_frame();
        let bytes = frame_bytes(&frame);
        assert_eq!(bytes.len(), 24, "8 header bytes + 2×2×4 pixels");
        assert_eq!(&bytes[..FRAME_HEADER], &[2, 0, 0, 0, 2, 0, 0, 0]);
        assert_eq!(&bytes[FRAME_HEADER..], frame.rgba.as_slice());

        let wide = Frame {
            width: 3,
            height: 1,
            rgba: (1..=12).collect(),
        };
        let bytes = frame_bytes(&wide);
        assert_eq!(&bytes[..FRAME_HEADER], &[3, 0, 0, 0, 1, 0, 0, 0]);
        assert_eq!(&bytes[FRAME_HEADER..], wide.rgba.as_slice());

        // Longueur exacte, balayée : l'en-tête ne dit que la taille, rien ne suit les pixels.
        for (width, height) in [(1u32, 1u32), (2, 2), (3, 1), (1920, 1)] {
            let frame = Frame {
                width,
                height,
                rgba: vec![7; (width * height * 4) as usize],
            };
            let bytes = frame_bytes(&frame);
            assert_eq!(
                bytes.len(),
                FRAME_HEADER + (width * height * 4) as usize,
                "{width}×{height}"
            );
            assert_eq!(u32::from_le_bytes(bytes[0..4].try_into().unwrap()), width);
            assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), height);
        }
    }

    /// Point 2 — each overlay gets the pixels of ITS screen, resolved by its own label.
    #[test]
    fn overlay_frame_resolves_its_label_to_its_own_screen() {
        let set = FrozenSet {
            shots: three_distinct_shots(),
            windows: Vec::new(),
        };
        for (index, red) in [(0usize, 11u8), (1, 12), (2, 13)] {
            let label = format!("overlay-{index}");
            let bytes = frame_for(Some(&set), &label)
                .unwrap_or_else(|| panic!("{label} has a frozen frame"));
            assert_eq!(&bytes[..FRAME_HEADER], &[1, 0, 0, 0, 1, 0, 0, 0], "{label}");
            assert_eq!(&bytes[FRAME_HEADER..], &[red, 0, 0, 255], "{label} reads shot {index}");
        }
        for label in ["overlay-3", "main", "widget", "overlay-x", "editor-0"] {
            assert!(frame_for(Some(&set), label).is_none(), "{label} gets no frame");
        }
        assert!(
            frame_for(None, "overlay-0").is_none(),
            "no frame is served outside a session"
        );
    }

    /// Point 3 — the end of a session drops the N frames and the previews.
    #[test]
    fn release_freeze_drops_every_buffer_of_the_session() {
        let state = SessionState::new();
        *state.frozen.lock().expect("frozen") = Some(FrozenSet {
            shots: three_distinct_shots(),
            windows: Vec::new(),
        });
        *state.previews.lock().expect("previews") = frozen_payloads(&three_distinct_shots(), Some(0));

        release_freeze(&state);
        assert!(state.frozen.lock().expect("frozen").is_none(), "the frames are dropped");
        assert!(state.previews.lock().expect("previews").is_empty(), "the previews are dropped");

        release_freeze(&state);
        assert!(state.frozen.lock().expect("frozen").is_none(), "a second release is a no-op");
    }

    /// Point 5 — nothing is encoded to show the overlays: the PNG belongs to the validation.
    #[test]
    fn begin_encodes_no_png_before_the_overlays() {
        let prod = prod_source();
        let begin = fn_block(prod, "begin");
        for forbidden in ["write_temp", "commit_frame", "asset_protocol_scope", ".png"] {
            assert!(
                !begin.contains(forbidden),
                "begin must not {forbidden}: the overlays get raw frames"
            );
        }
        let payload = &prod[prod.find("pub struct OverlayFrozen").expect("OverlayFrozen")..];
        let payload = &payload[..payload.find('}').expect("end of OverlayFrozen")];
        assert!(
            !payload.contains("path"),
            "no path crosses to the overlays any more:\n{payload}"
        );
        assert!(
            fn_block(prod, "commit_resolved").contains("commit_frame(&frame"),
            "the validation writes the one PNG of the session"
        );
    }

    /// Point 7 — the freeze is posed before any overlay opens, so the frame an overlay pulls
    /// on the signal is always there.
    #[test]
    fn begin_poses_the_freeze_before_raising_any_overlay() {
        let begin = fn_block(prod_source(), "begin");
        let posed = begin
            .find("FrozenSet { shots, windows }")
            .expect("begin poses the freeze");
        let opened = begin.find("overlay::open_all").expect("begin opens the overlays");
        let signalled = begin.find("emit_to").expect("begin signals each overlay");
        assert!(
            posed < opened && opened < signalled,
            "freeze posed → overlays opened → signal: an overlay must never pull a frame that is \
             not there yet"
        );
    }

    /// Point 8 — the whole-screen copy runs on the async pool, never on the event loop.
    #[test]
    fn overlay_frame_is_served_off_the_event_loop() {
        let prod = prod_source();
        let at = prod
            .find("pub async fn invoke_overlay_frame")
            .expect("overlay_frame is an async command");
        let head = &prod[prod[..at].rfind("#[tauri::command").expect("command attr")..at];
        assert!(
            head.contains("rename = \"overlay_frame\""),
            "the command is invoked as overlay_frame:\n{head}"
        );
        let body = fn_block(prod, "invoke_overlay_frame");
        assert!(
            body.contains("Result<Response, String>"),
            "the frame is a binary reply:\n{body}"
        );
        assert!(body.contains("frame_for("), "it serves frame_for:\n{body}");
        // Sans gel, ou pour une fenêtre qui n'est pas un overlay gelé : une erreur, aucun octet.
        // L'erreur sort AVANT tout envoi (tampon partagé ou réponse brute).
        let flat = body.split_whitespace().collect::<Vec<_>>().join(" ");
        let refused = flat
            .find(".ok_or_else(|| \"no frozen frame\".to_string())?;")
            .expect("no frozen frame for this window must be an error, never an empty reply");
        let sent = flat.find("sharedframe::post(").expect("the frame is posted");
        assert!(refused < sent, "the refusal comes before any byte is sent:\n{body}");
        let lib = include_str!("lib.rs");
        assert!(
            lib.contains("session::invoke_overlay_frame,"),
            "lib.rs must register overlay_frame"
        );
    }

    /// Point 16 — the tag posted with a shared frame is the request number, as JSON.
    #[test]
    fn a_shared_frame_carries_the_request_number() {
        for seq in [0u32, 1, 7, 4_294_967_295] {
            let tag = frame_tag(seq);
            let value: serde_json::Value = serde_json::from_str(&tag).expect("the tag is JSON");
            assert_eq!(value, serde_json::json!({ "seq": seq }), "tag of {seq}: {tag}");
        }
    }

    /// Point 17 — the frame crosses through WebView2 shared memory, read-only, the app side
    /// closed at once; any failure replies with the raw bytes instead (no frame is lost).
    #[test]
    fn overlay_frame_goes_through_shared_memory_with_a_raw_fallback() {
        let body = fn_block(prod_source(), "invoke_overlay_frame");
        for needed in [
            "webview: Webview<R>",
            "seq: u32",
            "frame_for(frozen.as_ref(), webview.label())",
            "spawn_blocking(move || crate::sharedframe::post(&webview, bytes, frame_tag(seq)))",
            "Err(bytes) => bytes",
        ] {
            assert!(body.contains(needed), "invoke_overlay_frame must hold `{needed}`:\n{body}");
        }
        let shared = include_str!("sharedframe.rs");
        let shared = shared.split("#[cfg(test)]").next().expect("prod");
        for needed in [
            "CreateSharedBuffer(",
            "PostSharedBufferToScript(",
            "COREWEBVIEW2_SHARED_BUFFER_ACCESS_READ_ONLY",
            "buffer.Close()",
            "recv_timeout(POST_WAIT)",
            "with_webview(",
        ] {
            assert!(shared.contains(needed), "sharedframe.rs must hold `{needed}`");
        }
        assert!(
            !shared.contains("READ_WRITE"),
            "the overlay only reads the frame: the buffer is never writable from script"
        );
    }

    /// Point 10 — the teardown that ends a session tells every overlay to drop its frame,
    /// once it is hidden: clearing a visible canvas would flash the desktop.
    #[test]
    fn ending_teardowns_release_the_overlays_after_hiding_them() {
        let prod = prod_source();
        assert!(
            prod.contains("const OVERLAY_RELEASED: &str = \"overlay-released\";"),
            "the release signal has one declared topic"
        );
        // Blancs normalisés : l'aiguille tient sur deux lignes, quelles que soient les fins de
        // ligne de l'extraction (LF dans le dépôt, CRLF sur un poste Windows).
        let after = fn_block(prod, "schedule_after_ipc")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let hidden = after.rfind("overlay::hide_all(&app)").expect("teardown hides");
        let released = after
            .find("if ends { release_overlays(&app);")
            .expect("an ending teardown releases the overlays");
        assert!(hidden < released, "released after hidden:\n{after}");
        let release = fn_block(prod, "release_overlays");
        assert!(
            release.contains("overlay::is_overlay_label(&label)")
                && release.contains("emit_to(label, OVERLAY_RELEASED, ())"),
            "every overlay, and only overlays, get the signal:\n{release}"
        );
    }

    #[test]
    fn esc_hides_every_overlay_and_never_destroys_one() {
        let prod = prod_source();
        assert!(
            !prod.contains(".destroy()"),
            "overlays and widget are hidden, never destroyed from an IPC call (PR #12)"
        );
        // Les sorties cachent par `leave_session`, qui rend le premier plan puis cache : la
        // garde suit le câblage, transitivement, à force égale.
        for name in ["abort", "finish"] {
            assert!(
                fn_block(prod, name).contains("leave_session(app,"),
                "{name} must leave the session, which hides the N overlays"
            );
        }
        assert!(
            fn_block(prod, "leave_session").contains("hide_overlays(app)"),
            "leaving the session hides the N overlays, not only the focused one"
        );
        assert!(
            fn_block(prod, "hide_overlays").contains("overlay::is_overlay_label"),
            "hiding must select overlay-* windows by label, never main or widget"
        );
    }

    #[test]
    fn commit_zone_crops_frozen_and_emits_without_logging_paths() {
        let src = include_str!("session.rs");
        let prod = src.split("#[cfg(test)]").next().expect("prod source");
        // Lot 2.4 : le commit compose (`stitch`) puis écrit (`commit_frame`) — il ne crope
        // plus lui-même. Les deux fonctions partent du gel ; aucune ne recapture.
        assert!(
            prod.contains("stitch(&set.shots"),
            "commit must compose the frozen shots, not recapture"
        );
        assert!(
            prod.contains("commit_frame("),
            "the composed image is written through the single write path"
        );
        assert!(prod.contains("session-committed"));
        assert!(prod.contains("session-error"));
        assert!(prod.contains("write failed"));
        for line in prod.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("eprintln!") {
                assert!(
                    trimmed.contains("write failed"),
                    "stderr must stay generic, got {trimmed}"
                );
                assert!(
                    !trimmed.contains("path") && !trimmed.contains("{"),
                    "stderr must not interpolate a path or error: {trimmed}"
                );
            }
        }
    }

    #[test]
    fn dismiss_committed_keeps_temp_file() {
        let dir = std::env::temp_dir().join(format!(
            "novashot-widget-keep-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("keep.png");
        std::fs::write(&path, b"png").unwrap();
        let mut shot = Some(CommittedShot {
            path: path.clone(),
            frame: sample_frame(),
            scale: 1.0,
            thumb: None,
        });

        dismiss_committed(&mut shot);

        assert!(shot.is_none(), "dismiss drops widget session state");
        assert!(
            path.exists(),
            "closing the widget must not delete the temp file"
        );
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir(&dir);
    }

    fn prod_source() -> &'static str {
        include_str!("session.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("prod source")
    }

    /// Body of `fn {name}` — the identifier, not a prefix. `fn close_editor` must
    /// not return `close_editor_on`; a prefix find is how P-ESC / P-DESTROY-IPC
    /// would scan the empty helper and miss the command (review 3.1 grief ①).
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

    /// Une vignette par capture, faite **une fois** au commit depuis l'image en mémoire (jamais
    /// un décodage du fichier écrit), et partagée : la pile la reçoit, le widget la lit sur le
    /// `CommittedShot`.
    #[test]
    fn the_commit_makes_one_thumbnail_for_widget_and_stack() {
        let body = fn_block(prod_source(), "commit_resolved");
        assert_eq!(
            body.matches("thumb_url(").count(),
            1,
            "one thumbnail per commit:\n{body}"
        );
        let made = body
            .find("let thumb = crate::thumb::thumb_url(&frame);")
            .expect("the thumbnail is made from the committed frame");
        let pushed = body.find("crate::stack::push(").expect("stack::push");
        let shot = body.find("CommittedShot {").expect("CommittedShot");
        assert!(made < pushed && made < shot, "made before it is shared:\n{body}");
        assert!(
            body[pushed..shot].contains("thumb.clone(),"),
            "the stack receives the thumbnail of the commit:\n{body}"
        );
        let shot_fields = &body[shot..shot + body[shot..].find('}').expect("CommittedShot }")];
        assert!(
            shot_fields.contains("thumb,"),
            "the widget reads the thumbnail on the committed shot:\n{shot_fields}"
        );
        assert!(
            !body.contains("frame_from_png") && !body.contains("std::fs::read("),
            "the thumbnail never decodes the written file:\n{body}"
        );
    }

    /// Le widget montre la vignette (≤ 480 px), pas le fichier plein : `widget_snapshot` la rend.
    #[test]
    fn the_widget_snapshot_serves_the_thumbnail() {
        let prod = prod_source();
        let shot = prod
            .split("pub struct CommittedShot {")
            .nth(1)
            .and_then(|rest| rest.split("\n}").next())
            .expect("struct CommittedShot");
        assert!(shot.contains("pub thumb: Option<String>"), "the committed shot keeps its thumbnail");
        let snapshot = prod
            .split("pub struct WidgetSnapshot {")
            .nth(1)
            .and_then(|rest| rest.split('}').next())
            .expect("struct WidgetSnapshot");
        assert!(snapshot.contains("thumb: Option<String>"), "the widget snapshot carries it");
        let body = fn_block(prod, "widget_snapshot");
        assert!(
            body.contains("shot.thumb.clone()"),
            "widget_snapshot serves the thumbnail of the committed shot:\n{body}"
        );
    }

    #[test]
    fn finish_defers_overlay_destroy_off_ipc_stack() {
        let finish = fn_block(prod_source(), "finish");
        assert!(
            !finish.contains("overlay::hide_all") && !finish.contains(".destroy()"),
            "destroying the overlay inside commit_zone IPC deadlocks WebView2 (Responding=False after first crop)"
        );
        assert!(
            finish.contains("schedule_after_ipc") || finish.contains("thread::spawn"),
            "finish must schedule overlay/widget teardown off the IPC stack"
        );
    }

    #[test]
    fn abort_defers_overlay_destroy_off_ipc_stack() {
        let abort = fn_block(prod_source(), "abort");
        assert!(
            !abort.contains("overlay::hide_all") && !abort.contains(".destroy()"),
            "destroying the overlay inside cancel_session IPC deadlocks WebView2"
        );
        assert!(
            abort.contains("schedule_after_ipc") || abort.contains("thread::spawn"),
            "abort must schedule overlay teardown off the IPC stack"
        );
    }

    #[test]
    fn commit_opens_widget_before_destroying_overlay() {
        let body = fn_block(prod_source(), "schedule_after_ipc");
        let open = body
            .find("widget::open")
            .expect("schedule_after_ipc must open the widget");
        let close = body
            .find("overlay::hide_all")
            .expect("schedule_after_ipc still closes the overlay");
        assert!(
            open < close,
            "create the widget before destroying the overlay (WebView2 teardown races)"
        );
    }

    // ───────────────────────── Lot 2.2 — plein écran ─────────────────────────

    /// Écran gelé dont le `Frame` est volontairement PLUS PETIT que ses bounds : le rectangle
    /// du plein écran doit suivre le Frame (c'est lui que `Frame::crop` découpe), et le widget
    /// doit suivre les bounds. Les trois écrans diffèrent sur les deux, donc une confusion
    /// d'index ne peut pas rendre le bon couple par accident.
    fn screen(id: u32, x: i32, y: i32, width: u32, height: u32, fw: u32, fh: u32) -> FrozenShot {
        FrozenShot {
            placement: Placement {
                monitor: MonitorId(id),
                x,
                y,
                width,
                height,
                scale: 1.0,
            },
            frame: Frame {
                width: fw,
                height: fh,
                rgba: vec![id as u8; (fw as usize) * (fh as usize) * 4],
            },
        }
    }

    fn three_screens() -> FrozenSet {
        FrozenSet {
            shots: vec![
                screen(11, 0, 0, 1920, 1080, 8, 6),
                screen(12, 1920, -581, 2560, 1440, 10, 4),
                screen(13, -1920, 0, 3840, 2160, 12, 2),
            ],
            windows: Vec::new(),
        }
    }

    /// Un gel vide : ni écran, ni fenêtre. Aucun commit ne peut s'y résoudre.
    fn empty_freeze() -> FrozenSet {
        FrozenSet {
            shots: Vec::new(),
            windows: Vec::new(),
        }
    }

    /// Balayage COMPLET : pour un ensemble gelé, le domaine des moniteurs de curseur est cet
    /// ensemble plus « hors ensemble ». Les trois y sont, et l'absent aussi.
    #[test]
    fn enter_takes_the_whole_frozen_screen_of_the_cursor_monitor() {
        let set = three_screens();

        let expected = [
            (
                11u32,
                VirtualRect {
                    x: 0,
                    y: 0,
                    width: 8,
                    height: 6,
                },
                OverlayBounds {
                    x: 0,
                    y: 0,
                    width: 1920,
                    height: 1080,
                },
            ),
            (
                12,
                VirtualRect {
                    x: 1920,
                    y: -581,
                    width: 10,
                    height: 4,
                },
                OverlayBounds {
                    x: 1920,
                    y: -581,
                    width: 2560,
                    height: 1440,
                },
            ),
            (
                13,
                VirtualRect {
                    x: -1920,
                    y: 0,
                    width: 12,
                    height: 2,
                },
                OverlayBounds {
                    x: -1920,
                    y: 0,
                    width: 3840,
                    height: 2160,
                },
            ),
        ];

        for (cursor, rect, bounds) in expected {
            let target = fullscreen_target(&set, MonitorId(cursor))
                .unwrap_or_else(|| panic!("monitor {cursor} is frozen and must resolve"));
            assert_eq!(
                target,
                CommitTarget { rect, bounds },
                "⏎ with the cursor on monitor {cursor} takes the whole frozen frame of that \
                 screen, and drops the widget on that monitor"
            );
            let frame = stitch(&set.shots, target.rect)
                .unwrap_or_else(|| panic!("monitor {cursor} must compose"));
            assert_eq!(
                (frame.width, frame.height),
                (rect.width, rect.height),
                "⏎ delivers the whole frozen Frame of monitor {cursor}, and no other screen \
                 leaks into it"
            );
            assert_eq!(
                frame.rgba[0], cursor as u8,
                "the pixels are those of monitor {cursor}"
            );
        }

        assert_eq!(
            fullscreen_target(&set, MonitorId(999)),
            None,
            "an unlisted cursor monitor captures nothing: no screen is taken by default"
        );
        assert_eq!(
            fullscreen_target(&empty_freeze(), MonitorId(11)),
            None,
            "no freeze, no fullscreen capture"
        );
    }

    /// « ⏎ prend l'écran du curseur, **pas** celui de la webview focalisée. » Le clavier
    /// n'atteint que l'overlay focalisé : c'est donc Rust qui tranche. La commande n'a
    /// **aucun** paramètre — pas même la fenêtre appelante —, donc l'étiquette de l'overlay
    /// focalisé lui est structurellement inaccessible : il n'y a rien à ignorer.
    #[test]
    fn enter_resolves_the_monitor_in_rust_with_no_caller_hint() {
        let prod = prod_source();
        let command = fn_block(prod, "invoke_commit_fullscreen");
        let signature = command.split('{').next().expect("signature");
        assert!(
            !signature.contains("Window"),
            "invoke_commit_fullscreen must not take the calling window: the focused overlay is \
             not the screen under the cursor, got {signature}"
        );
        assert!(
            !signature.contains("monitor"),
            "no caller may name the monitor to capture, got {signature}"
        );
        assert!(
            !command.contains("label"),
            "the target must not come from a window label"
        );

        let body = fn_block(prod, "commit_fullscreen");
        assert!(
            body.contains("cursor_monitor()"),
            "commit_fullscreen must read the cursor monitor at the instant of ⏎"
        );
        assert!(
            body.contains("fullscreen_target"),
            "commit_fullscreen must resolve its target through the pure fullscreen_target"
        );
        assert!(
            !body.contains("label") && !body.contains("focus"),
            "the focused webview plays no part in the fullscreen target"
        );
    }

    /// Le gel est la seule source de pixels. Le trait `Capture` compte exactement trois
    /// méthodes : la liste balayée ici est donc l'énumération entière, pas un échantillon.
    #[test]
    fn no_session_path_calls_a_capture_method() {
        let capture_trait = include_str!("../crates/novashot-core/src/capture.rs");
        assert_eq!(
            capture_trait.matches("fn capture_").count(),
            3,
            "the Capture trait must still hold exactly three methods, otherwise the sweep below \
             stops being the whole enumeration"
        );

        let prod = prod_source();
        for method in ["capture_screen", "capture_window", "capture_region"] {
            assert!(
                !prod.contains(method),
                "session.rs must never call {method}: the freeze of lot 2.1 is the only source \
                 of pixels, at commit as at ⏎"
            );
        }
    }

    /// « HUD px + échelle + **rang** ; jamais le modèle ni un libellé OS ou utilisateur »
    /// (amendement du 2026-08-24). Assertion de valeur sur le JSON **réellement sérialisé**,
    /// pas sur la déclaration de la struct. Cette garde-ci tient les **clés** et leurs valeurs
    /// numériques ; la digue contre les libellés vit dans la garde jumelle ci-dessous.
    #[test]
    fn the_overlay_payload_carries_exactly_four_facts() {
        let shots = three_distinct_shots();
        let payload = frozen_payload(1, &shots[1], 3);

        let value = serde_json::to_value(&payload).expect("the payload must serialize");
        let object = value.as_object().expect("the payload is a JSON object");
        let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
        keys.sort_unstable();

        assert_eq!(
            keys,
            ["bounds", "index", "rank", "scale"],
            "the overlay learns its index, its bounds, its scale and its rank — its pixels come \
             raw through overlay_frame; a fifth key is how a monitor name would reach the HUD"
        );
        assert_eq!(object["rank"], 3, "the rank the front renders as ÉCRAN 3");
        assert_eq!(object["scale"], 1.5, "the scale is what the HUD renders as @1.5x");
    }

    /// Chemins de **toute** valeur de type chaîne, à tous les niveaux : `clé`, `parent.clé`,
    /// `parent[i]`. La récursion est le cœur de la garde jumelle — une digue posée au premier
    /// niveau se contourne par un objet ou un tableau imbriqué.
    fn string_paths(value: &serde_json::Value, prefix: &str, found: &mut Vec<String>) {
        match value {
            serde_json::Value::String(_) => found.push(prefix.to_string()),
            serde_json::Value::Object(map) => {
                for (key, child) in map {
                    let path = if prefix.is_empty() {
                        key.clone()
                    } else {
                        format!("{prefix}.{key}")
                    };
                    string_paths(child, &path, found);
                }
            }
            serde_json::Value::Array(items) => {
                for (index, child) in items.iter().enumerate() {
                    string_paths(child, &format!("{prefix}[{index}]"), found);
                }
            }
            _ => {}
        }
    }

    /// La digue : **aucune** chaîne ne franchit l'IPC, à **tous** les niveaux du JSON (le
    /// chemin d'un PNG de gel, seule chaîne d'avant, a disparu avec le PNG). Un libellé de moniteur passerait par une chaîne, et par rien d'autre —
    /// mais rien ne l'oblige à se poser au premier niveau. Réserve du juge du 2026-08-24 : la
    /// première rédaction ne filtrait que la racine, et un objet imbriqué l'esquivait
    /// (mesuré : M69 laisse cette garde VERTE avec un libellé posé dans `rank.label`).
    #[test]
    fn the_overlay_payload_carries_no_string_at_all() {
        let shots = three_distinct_shots();
        let payload = frozen_payload(1, &shots[1], 3);

        let value = serde_json::to_value(&payload).expect("the payload must serialize");
        let mut strings: Vec<String> = Vec::new();
        string_paths(&value, "", &mut strings);
        strings.sort();

        assert!(
            strings.is_empty(),
            "no string crosses the IPC, at any depth: the rank is a number, so no OS or user \
             label can ride along as text — nested or not: {strings:?}"
        );
    }

    /// Le rang vient du **primaire rapporté par la plateforme**, à sa position réelle dans la
    /// liste — pas du premier écran énuméré.
    #[cfg(windows)]
    #[test]
    fn primary_index_points_at_the_platform_primary_wherever_it_sits() {
        let listed: Vec<novashot_windows::MonitorPlacement> = (0..4u32)
            .map(|k| novashot_windows::MonitorPlacement {
                id: MonitorId(100 + k),
                x: (k as i32) * 1920,
                y: 0,
                width: 1920,
                height: 1080,
                scale: 1.0,
                primary: k == 2,
            })
            .collect();

        assert_eq!(
            primary_index(&listed),
            Some(2),
            "the primary is the third monitor listed, and that is the one that ranks 1"
        );

        let none_primary: Vec<novashot_windows::MonitorPlacement> = listed
            .iter()
            .map(|hit| novashot_windows::MonitorPlacement {
                primary: false,
                ..*hit
            })
            .collect();
        assert_eq!(
            primary_index(&none_primary),
            None,
            "no primary reported means None, never a silent 0"
        );
        assert_eq!(primary_index(&[]), None, "no monitor, no primary");
    }

    /// Chaque overlay reçoit le gel ET le rang de SON écran.
    ///
    /// Assertion de **valeur** sur le vecteur entier, balayée sur le domaine fermé des
    /// positions du primaire (0, 1, 2) plus le repli `None`. La première rédaction de cette
    /// garde était un motif (`begin` contient `zip`, `screen_ranks(shots.len()`…) : la
    /// mutation M46 — servir le rang 1 à tout le monde — la traversait sans la faire mordre.
    /// C'est l'extraction de `frozen_payloads` qui rend le critère assertable.
    #[test]
    fn each_overlay_is_handed_the_frame_and_the_rank_of_its_own_screen() {
        let shots = three_distinct_shots();

        let expected_ranks = [
            (Some(0), [1u32, 2, 3]),
            (Some(1), [2, 1, 3]),
            (Some(2), [2, 3, 1]),
            (None, [1, 2, 3]),
        ];
        for (primary, ranks) in expected_ranks {
            let payloads = frozen_payloads(&shots, primary);
            assert_eq!(payloads.len(), 3, "one payload per frozen screen");
            assert_eq!(
                payloads.iter().map(|p| p.rank).collect::<Vec<u32>>(),
                ranks.to_vec(),
                "primary at {primary:?} must give the ranks {ranks:?}"
            );
        }

        // Le gel, les bounds et l'échelle restent ceux de l'écran de l'overlay : le vecteur
        // entier, valeur par valeur, avec le primaire au MILIEU de la liste.
        assert_eq!(
            frozen_payloads(&shots, Some(1)),
            vec![
                OverlayFrozen {
                    index: 0,
                    bounds: OverlayBounds {
                        x: 0,
                        y: 0,
                        width: 1920,
                        height: 1080
                    },
                    scale: 1.0,
                    rank: 2,
                },
                OverlayFrozen {
                    index: 1,
                    bounds: OverlayBounds {
                        x: 1920,
                        y: -581,
                        width: 5120,
                        height: 1440
                    },
                    scale: 1.5,
                    rank: 1,
                },
                OverlayFrozen {
                    index: 2,
                    bounds: OverlayBounds {
                        x: -1920,
                        y: 0,
                        width: 1920,
                        height: 1080
                    },
                    scale: 2.0,
                    rank: 3,
                },
            ],
            "overlay k paints the frame of monitor k and names monitor k"
        );

        assert!(
            frozen_payloads(&[], Some(0)).is_empty(),
            "no freeze, no payload"
        );
    }

    /// `begin` ne recompose pas la paire à la main : il délègue à la fonction pure ci-dessus.
    #[test]
    fn begin_builds_its_payloads_through_the_pure_pairing() {
        let begin = fn_block(prod_source(), "begin");
        assert!(
            begin.contains("frozen_payloads(&shots, primary)"),
            "begin must hand the whole frozen set and the platform primary to frozen_payloads"
        );
        assert!(
            !begin.contains("screen_ranks"),
            "the rank list is built inside frozen_payloads, where it is asserted by value"
        );
    }

    /// « jamais le modèle ni un libellé OS ou utilisateur », y compris dans les **logs**.
    /// Espace petit et énuméré : `MonitorInfo` est la SEULE struct de `novashot-windows` qui
    /// porte un nom d'écran, et `list_monitors` la seule fonction qui en rende. `session.rs`
    /// ne connaît ni l'une ni l'autre. Ce que la garde ne dit pas : qu'aucune autre source de
    /// libellé n'existera jamais — elle épingle celles d'aujourd'hui, énumérées ici.
    #[test]
    fn no_os_screen_label_can_reach_the_session() {
        let windows_src = include_str!("../crates/novashot-windows/src/capture.rs");
        assert_eq!(
            windows_src.matches("pub name:").count(),
            1,
            "exactly one struct of novashot-windows carries a screen name (MonitorInfo); if a \
             second appears, this guard stops being an enumeration"
        );

        let prod = prod_source();
        for label_source in ["MonitorInfo", "list_monitors", ".name(", "monitor_name"] {
            assert!(
                !prod.contains(label_source),
                "session.rs must not touch {label_source}: the screen is named by its rank, \
                 never by a label the OS or the user chose"
            );
        }
    }

    /// Le domaine des modes est fermé à trois (spec 2.2 : pas de 4ᵉ case). Rien d'autre ne
    /// franchit l'IPC vers l'event que les overlays écoutent.
    #[test]
    fn set_mode_accepts_exactly_the_three_bar_modes() {
        assert_eq!(MODES.len(), 3, "three segments, never four");
        for mode in ["zone", "window", "fullscreen"] {
            assert_eq!(
                normalized_mode(mode),
                Some(mode),
                "{mode} is one of the three bar segments"
            );
        }
        for junk in [
            "",
            "Zone",
            "scrolling",
            "fullscreen ",
            "zone;window",
            "défilant",
            "../../etc",
        ] {
            assert_eq!(
                normalized_mode(junk),
                None,
                "{junk} must never reach the overlay-mode event"
            );
        }
    }

    #[test]
    fn close_widget_defers_destroy_off_ipc_stack() {
        let close = fn_block(prod_source(), "invoke_close_widget");
        assert!(
            !close.contains("widget::close") && !close.contains(".destroy()"),
            "destroying the widget inside close_widget IPC deadlocks WebView2"
        );
        assert!(
            close.contains("schedule_after_ipc") || close.contains("thread::spawn"),
            "close_widget must schedule destroy off the IPC stack"
        );
    }

    // ─────────────────────────── Lot 2.3 — mode fenêtre ───────────────────────────

    fn window(id: u64, z: u32, x: i32, y: i32, width: u32, height: u32) -> WindowRect {
        WindowRect {
            id: novashot_core::WindowId(id),
            bbox: VirtualRect {
                x,
                y,
                width,
                height,
            },
            z,
        }
    }

    /// Le gel du banc : trois écrans (A, B à droite, C à gauche) et trois fenêtres, toutes
    /// entièrement sur A, dont deux qui se recouvrent.
    fn frozen_with_windows() -> FrozenSet {
        let mut set = three_shots();
        set.windows = vec![
            window(101, 0, 100, 100, 400, 300),
            window(102, 1, 0, 0, 1200, 800),
            window(103, 2, 1300, 200, 500, 400),
        ];
        set
    }

    /// **La réserve du lot, tenue autrement depuis la correction du plan du 2026-08-24.**
    ///
    /// `commit_window` ne reçoit plus une bbox mais un **index** dans la liste gelée. Le
    /// rectangle arbitraire n'est donc plus *rejeté* : il est **inexprimable**, exactement
    /// comme `commit_fullscreen` a rendu le choix de l'écran inaccessible en ne prenant aucun
    /// paramètre. Ce qui reste dû par valeur, et que ce test prouve : un index **hors bornes**
    /// est refusé, et rien n'est croppé.
    ///
    /// Balayage : le premier index invalide, un index très au-delà, la borne haute d'`usize`,
    /// et un gel dont la liste de fenêtres est vide. Ces quatre cas exercent la borne ; ils ne
    /// ferment pas l'espace des entiers, et n'ont pas à le faire — la règle est un accès
    /// borné (`Vec::get`), pas une liste de valeurs interdites.
    #[test]
    fn an_index_outside_the_frozen_window_list_is_rejected() {
        let set = frozen_with_windows();
        assert_eq!(set.windows.len(), 3, "the bench freeze carries three windows");
        assert!(
            window_target(&set, 0, None).is_some(),
            "the reference case — index 0 of the frozen list — commits"
        );

        for index in [3usize, 4, 99, usize::MAX] {
            assert!(
                window_target(&set, index, None).is_none(),
                "index {index} names no window of the freeze and must be refused: nothing is \
                 cropped, and no clipboard is written"
            );
        }

        let mut empty = three_shots();
        empty.windows = Vec::new();
        for index in [0usize, 1, usize::MAX] {
            assert!(
                window_target(&empty, index, None).is_none(),
                "with no window in the freeze, index {index} resolves to nothing"
            );
        }
    }

    /// Chaque index de la liste servie adresse **sa** fenêtre, et le crop tombe sur l'écran qui
    /// la porte. Assertion de **valeur** sur les trois index du gel — le domaine est fermé,
    /// donc ce balayage est complet.
    ///
    /// Les deux premières fenêtres se recouvrent : c'est bien l'index, et non la géométrie,
    /// qui désigne celle qui est prise.
    #[test]
    fn every_index_of_the_served_list_crops_its_own_window() {
        let set = frozen_with_windows();
        let want = [
            (0usize, VirtualRect { x: 100, y: 100, width: 400, height: 300 }),
            (1, VirtualRect { x: 0, y: 0, width: 1200, height: 800 }),
            (2, VirtualRect { x: 1300, y: 200, width: 500, height: 400 }),
        ];
        for (index, bbox) in want {
            let target = window_target(&set, index, None).expect("every index resolves");
            assert_eq!(
                target.rect, bbox,
                "index {index} commits its own bbox, and no other"
            );
            assert_eq!(
                target.bounds.width, 1920,
                "index {index} lands its widget on A, which carries the whole window"
            );
            let frame = stitch(&set.shots, target.rect).expect("composition");
            assert_eq!(
                (frame.width, frame.height),
                (bbox.width, bbox.height),
                "index {index} delivers the whole bbox"
            );
        }
    }

    /// **Fenêtre à cheval : le même chemin de composition que la zone.** La bbox traverse
    /// l'arête A|B ; l'image livrée porte les cotes de l'ensemble, et le widget se pose sur
    /// l'écran qui en porte le plus de pixels. Aucun appel `Capture` n'entre ici — le gel du
    /// lot 2.1 reste la seule source de pixels, ce que
    /// `no_session_path_calls_a_capture_method` prouve pour tout le fichier.
    #[test]
    fn a_window_bbox_across_an_edge_takes_the_same_composition_as_a_zone() {
        let mut set = three_shots();
        // 100 px sur A (1820 → 1920), 300 px sur B.
        set.windows = vec![window(201, 0, 1820, 200, 400, 300)];

        let target = window_target(&set, 0, None).expect("a straddling window commits");
        assert_eq!(
            target.rect,
            VirtualRect { x: 1820, y: 200, width: 400, height: 300 },
            "the committed rect is the frozen bbox, edge or no edge"
        );
        assert_eq!(
            target.bounds.width, 2560,
            "the widget lands on B, which carries 300 of the 400 columns"
        );

        let frame = stitch(&set.shots, target.rect).expect("composition");
        assert_eq!((frame.width, frame.height), (400, 300));
        assert_eq!(frame.rgba[0], 11, "the left columns come from A");
        let last = frame.rgba.len() - 4;
        assert_eq!(frame.rgba[last], 12, "the right columns come from B");
    }

    /// **Fenêtre à cheval sur deux écrans décalés en hauteur** (spec de feature du 2026-11-11, § Lot 1,
    /// « `commit_window` passe par la même composition »). A (0, 0) 2560 × 1440 et B
    /// (2560, 352) 2560 × 1440, échelle 1 ; la bbox (2000, 100) 1200 × 800 porte 560 colonnes sur
    /// A et 640 sur B, B ne commençant qu'à y = 352. Le chemin est celui de `commit_resolved` :
    /// `window_target` → `stitch_plan` (échelle) → `stitch` (pixels).
    ///
    /// L'image a les cotes de la bbox — l'union des parts —, la part de B est à sa place
    /// virtuelle (560, 252), et ce qu'aucun écran ne couvre au-dessus de B est noir opaque.
    #[test]
    fn a_window_across_offset_screens_is_composed_at_its_virtual_place() {
        let mut set = FrozenSet {
            shots: vec![shot(11, 0, 0, 2560, 1440), shot(12, 2560, 352, 2560, 1440)],
            windows: Vec::new(),
        };
        set.windows = vec![window(301, 0, 2000, 100, 1200, 800)];

        let target = window_target(&set, 0, None).expect("a straddling window commits");
        assert_eq!(
            target.rect,
            VirtualRect { x: 2000, y: 100, width: 1200, height: 800 },
            "the committed rect is the frozen bbox"
        );
        let plan = stitch_plan(&set.shots, target.rect).expect("plan");
        assert_eq!(
            (plan.width, plan.height),
            (1200, 800),
            "the plan commit_resolved reads is the bbox, not the sum of the tracks"
        );

        let frame = stitch(&set.shots, target.rect).expect("composition");
        assert_eq!((frame.width, frame.height), (1200, 800));
        let at = |x: u32, y: u32| {
            let start = ((y * frame.width + x) * 4) as usize;
            [
                frame.rgba[start],
                frame.rgba[start + 1],
                frame.rgba[start + 2],
                frame.rgba[start + 3],
            ]
        };
        assert_eq!(at(0, 0), [11; 4], "A at (0, 0)");
        assert_eq!(at(559, 799), [11; 4], "last pixel of A");
        assert_eq!(at(560, 252), [12; 4], "B at its virtual place (560, 352 − 100)");
        assert_eq!(at(560, 251), [0, 0, 0, 255], "nothing above B: opaque black");
        assert_eq!(at(1199, 799), [12; 4], "last pixel of B");
    }

    /// **Le câblage** que le test précédent ne voit pas : il appelle les fonctions à la main,
    /// et une assertion prouve une fonction, jamais un câblage (jurisprudence de preuve,
    /// `.claude/plans/feat_phase_2_modes_multi_ecrans.md` § 3 bis). Garde structurelle :
    /// `commit_window` et `commit_zone` résolvent chacun par leur `*_target` et
    /// livrent par `commit_resolved`, qui compose `target.rect` par `stitch_plan` puis `stitch`
    /// — les deux fonctions que les tests de composition jugent. Couper l'un de ces appels
    /// ferait livrer une fenêtre ou une zone par un autre chemin que celui qui est testé.
    #[test]
    fn commit_window_and_commit_zone_compose_through_commit_resolved() {
        let window = fn_block(prod_source(), "commit_window");
        assert!(
            window.contains("commit_resolved(") && window.contains("window_target(set, index"),
            "commit_window resolves the frozen window and commits through commit_resolved:\n{window}"
        );
        let zone = fn_block(prod_source(), "commit_zone");
        assert!(
            zone.contains("commit_resolved(") && zone.contains("zone_target(set, rect"),
            "commit_zone resolves the trace and commits through commit_resolved:\n{zone}"
        );
        let resolved = fn_block(prod_source(), "commit_resolved");
        assert!(
            resolved.contains("stitch_plan(&set.shots, target.rect)"),
            "commit_resolved plans the composition of the resolved rect:\n{resolved}"
        );
        assert!(
            resolved.contains("stitch(&set.shots, target.rect)"),
            "commit_resolved composes the resolved rect, the pixels the tests judge:\n{resolved}"
        );
    }

    /// **La preuve structurelle de la réserve** : la commande IPC ne peut pas *exprimer* un
    /// rectangle. Liste **blanche** de paramètres — `app` et `index`, rien d'autre —, doublée
    /// d'une liste noire des formes par lesquelles une géométrie entrerait.
    ///
    /// La liste blanche est ce qui porte le critère : un paramètre de plus, quel que soit son
    /// nom, fait tomber la garde. La liste noire ne ferme aucun espace ; elle nomme les formes
    /// déjà rencontrées, et elle est là pour que l'échec dise *pourquoi*.
    #[test]
    fn commit_window_cannot_express_a_rectangle_at_all() {
        let body = fn_block(prod_source(), "invoke_commit_window");
        let open = body.find('(').expect("the command must take parameters");
        let close = body.find(')').expect("the parameter list must close");
        let params: Vec<&str> = body[open + 1..close]
            .split(',')
            .map(|part| part.trim().split(':').next().unwrap_or("").trim())
            .filter(|name| !name.is_empty())
            .collect();
        assert_eq!(
            params,
            ["app", "index"],
            "commit_window takes the app handle and an index into the frozen list. A third \
             parameter is how an arbitrary rectangle would become expressible again:\n{body}"
        );
        for geometry in ["VirtualRect", "VirtualPoint", "width", "height", "bbox"] {
            assert!(
                !body.contains(geometry),
                "no geometry crosses this boundary ({geometry}): the caller names a window of \
                 the freeze, and the pixels are cut from the bbox the backend holds"
            );
        }
    }

    /// Le crop part de la bbox que le **backend** détient. Garde structurelle : `window_target`
    /// lit `set.windows`, et il n'a aucune autre source de géométrie — son seul paramètre
    /// d'appel est un entier.
    #[test]
    fn window_target_takes_its_geometry_from_the_freeze_alone() {
        let body = fn_block(prod_source(), "window_target");
        assert!(
            body.contains("set.windows.get(index)"),
            "the window is looked up in the frozen list, by a BOUNDED access:\n{body}"
        );
        assert!(
            body.contains("hit.bbox"),
            "the crop is resolved from the frozen window's own bbox:\n{body}"
        );
        for geometry in ["VirtualRect", "VirtualPoint"] {
            assert!(
                !body.contains(geometry),
                "window_target receives no geometry at all ({geometry}):\n{body}"
            );
        }
    }

    /// L'index qu'un commit porte adresse **la même** fenêtre que celle que la liste servie a
    /// montrée au front, à la même position. C'est ce qui rend « peint » et « croppé » un seul
    /// et même objet — et non deux faits qu'il faudrait réconcilier (jurisprudence règle 3).
    ///
    /// Assertion de valeur sur **tous** les index du gel : la charge utile servie et la
    /// résolution du commit sont opposées l'une à l'autre, pas assertées chacune de son côté.
    #[test]
    fn the_served_list_and_the_committed_index_address_the_same_windows() {
        let set = frozen_with_windows();
        let served = window_payloads(&set.windows);
        assert_eq!(
            served.len(),
            set.windows.len(),
            "one served rectangle per frozen window: a shorter list would shift every index"
        );

        for index in 0..served.len() {
            let target =
                window_target(&set, index, None).expect("every served index must resolve");
            let expected = VirtualRect {
                x: served[index].x,
                y: served[index].y,
                width: served[index].width,
                height: served[index].height,
            };
            assert_eq!(
                target.rect, expected,
                "index {index}: what the front was shown and what the backend composes are the \
                 same window, not two facts that happen to agree"
            );
        }
    }

    /// Le gel emporte les fenêtres, et il les énumère **avant** de lever le moindre overlay :
    /// nos propres fenêtres sont alors cachées, et l'état vu est celui de l'utilisateur.
    ///
    /// Garde **structurelle** : `begin` ouvre des webviews et lit la plateforme, donc aucun
    /// test unitaire ne peut l'exécuter. Ce qu'elle dit : l'appel existe, il précède le gel, et
    /// son résultat entre dans le `FrozenSet`. Ce qu'elle ne dit pas : ce que l'énumération
    /// rend à cet instant — c'est le banc CDP qui l'oppose.
    #[test]
    fn begin_freezes_the_window_set_before_raising_any_overlay() {
        let begin = fn_block(prod_source(), "begin");
        let listed = begin
            .find("frozen_windows(app)")
            .expect("begin must enumerate the windows of the freeze");
        let show = begin
            .find("freeze_all_then_show")
            .expect("begin must freeze then show");
        assert!(
            listed < show,
            "the window set is taken before the overlays go up: ours would otherwise sit in \
             front of every one of them"
        );
        assert!(
            begin.contains("FrozenSet { shots, windows }"),
            "the window set must enter the freeze — a commit resolves against it and nothing else"
        );
    }

    /// La liste servie passe par le filtre du cœur, jamais les candidats bruts de la
    /// plateforme, et elle déclare nos propres fenêtres comme nôtres.
    #[cfg(windows)]
    #[test]
    fn frozen_windows_serves_only_what_the_core_filter_kept() {
        let body = fn_block(prod_source(), "frozen_windows");
        assert!(
            body.contains("hit_testable(&candidates)"),
            "the six exclusions live in novashot-core: session.rs must not re-implement them"
        );
        assert!(
            body.contains("owned_surfaces(app)"),
            "our own webviews must be declared as ours before the platform is asked"
        );
    }

    /// L'étiquette d'une de NOS fenêtres ne rend **jamais** `Foreign` : le repli est sûr par
    /// construction. Balayage des étiquettes que l'app porte, plus des inconnues.
    #[test]
    fn no_novashot_label_is_ever_taken_for_a_foreign_window() {
        let cases = [
            ("overlay-0", WindowOwner::NovaShotOverlay),
            ("overlay-7", WindowOwner::NovaShotOverlay),
            ("overlay-12", WindowOwner::NovaShotOverlay),
            ("widget", WindowOwner::NovaShotWidget),
            ("main", WindowOwner::NovaShotMain),
            ("editor", WindowOwner::NovaShotOther),
            ("editor-0", WindowOwner::NovaShotOther),
            ("editor-1", WindowOwner::NovaShotOther),
            ("overlay-", WindowOwner::NovaShotOther),
            ("", WindowOwner::NovaShotOther),
        ];
        for (label, want) in cases {
            assert_eq!(
                owner_of_label(label),
                want,
                "{label:?} is one of our own surfaces, and is classified as such"
            );
            assert_ne!(
                owner_of_label(label),
                WindowOwner::Foreign,
                "a window we enumerate from our own app is never foreign: {label:?}"
            );
        }
    }

    /// La liste servie au front est **anonyme** : quatre nombres par fenêtre, et pas une seule
    /// chaîne, à **aucune** profondeur du JSON. C'est la digue du lot 2.2, resserrée : ici
    /// l'ensemble attendu est **vide**, alors que la charge utile du gel tolérait le chemin PNG.
    #[test]
    fn the_window_list_carries_no_string_at_any_depth() {
        let set = frozen_with_windows();
        let payload = window_payloads(&set.windows);

        let value = serde_json::to_value(&payload).expect("the payload must serialize");
        let mut strings: Vec<String> = Vec::new();
        string_paths(&value, "", &mut strings);
        strings.sort();

        assert_eq!(
            strings,
            Vec::<String>::new(),
            "not one string crosses the IPC with the window list, nested or not: a window title \
             would travel as text, and there is no text here"
        );
    }

    /// Et les clés sont exactement les quatre nombres de la géométrie — ni identifiant de
    /// fenêtre, ni rang z, ni rien qui puisse porter un libellé.
    #[test]
    fn a_served_window_is_exactly_four_numbers() {
        let set = frozen_with_windows();
        let payload = window_payloads(&set.windows);
        assert_eq!(payload.len(), 3, "one entry per hit-testable frozen window");

        let value = serde_json::to_value(&payload).expect("the payload must serialize");
        let first = value[0].as_object().expect("each entry is a JSON object");
        let mut keys: Vec<&str> = first.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            ["height", "width", "x", "y"],
            "a served window is a rectangle and nothing else — a fifth key is how a title \
             would reach the front"
        );
        assert_eq!(first["x"], 100);
        assert_eq!(first["width"], 400);
    }

    /// « 0 titre dans les logs » : le chemin fenêtre n'écrit rien dans la sortie standard, et
    /// n'appelle aucune des lectures de titre connues de la plateforme.
    ///
    /// Liste NOIRE d'accesseurs, assumée : l'espace est petit et énumérable (jurisprudence 1),
    /// mais il n'est pas fermé — une lecture de titre écrite autrement passerait. Ce qui la
    /// double, c'est que le type qui traverse la frontière ne PORTE pas de champ texte
    /// (`neither_window_type_declares_a_field_a_title_could_ride_in`, novashot-core).
    #[test]
    fn the_window_path_reads_no_title_and_logs_nothing() {
        let prod = prod_source();
        for reader in [
            "GetWindowText",
            "InternalGetWindowText",
            ".title()",
            "window_title",
            "GetWindowTextLength",
        ] {
            assert!(
                !prod.contains(reader),
                "session.rs must never read a window title ({reader}): spec 2.3 forbids it in \
                 the HUD, the events and the logs"
            );
        }
        // `log::` seul serait un faux positif : `tauri_plugin_dialog::DialogExt` le contient.
        // Les cinq niveaux de la crate `log` sont donc énumérés, comme ceux de `tracing`.
        for logger in [
            "dbg!",
            "tracing::",
            "log::error!",
            "log::warn!",
            "log::info!",
            "log::debug!",
            "log::trace!",
            "print!",
            "write!(std::io",
        ] {
            assert!(
                !prod.contains(logger),
                "session.rs must not log through {logger}: the one eprintln! it holds is a bare \
                 literal, and nothing else writes to the console"
            );
        }
        // `println!` est un sous-mot d'`eprintln!` : la seule lecture honnête est de compter.
        assert_eq!(
            prod.matches("println!").count(),
            prod.matches("eprintln!").count(),
            "every println! of session.rs is the tail of an eprintln!: no bare stdout write"
        );
        let printed: Vec<&str> = prod
            .match_indices("eprintln!")
            .map(|(at, _)| {
                let rest = &prod[at..];
                let end = rest.find(';').expect("a log statement ends");
                &rest[..end]
            })
            .collect();
        assert_eq!(
            printed,
            [r#"eprintln!("write failed")"#],
            "the only console write of session.rs is a constant: no value, and therefore no \
             title, can be interpolated into it"
        );
    }

    // ─────────────────────────── Lot 3.1 — ouvrir l'éditeur ───────────────────────────

    /// Opening the editor never writes the clipboard: the original capture is already
    /// there, from the phase 1/2 commit. Proven **by value** against a mock clipboard.
    #[test]
    fn open_editor_never_writes_the_clipboard() {
        let log = CallLog::new();
        let clipboard = MockClipboard {
            log: Arc::clone(&log),
        };
        let shot = CommittedShot {
            path: PathBuf::from("D:\\Shots\\capture.png"),
            frame: sample_frame(),
            scale: 1.0,
            thumb: None,
        };

        let plan = plan_open_editor(
            &shot,
            "2026-08-19",
            "14.02",
            novashot_core::i18n::Lang::Fr,
            &clipboard,
        );

        assert_eq!(plan.width, 2);
        assert_eq!(plan.height, 2);
        assert_eq!(plan.path, shot.path);
        assert_eq!(plan.title, "Capture 2026-08-19 à 14.02 — 2 × 2");
        assert_eq!(
            (plan.date.as_str(), plan.time.as_str()),
            ("2026-08-19", "14.02"),
            "the plan keeps its stamp so a language switch can retitle the window"
        );
        let english = plan_open_editor(
            &shot,
            "2026-08-19",
            "14.02",
            novashot_core::i18n::Lang::En,
            &clipboard,
        );
        assert_eq!(english.title, "Screenshot 2026-08-19 at 14.02 — 2 × 2");
        assert!(
            !plan.title.contains('\\') && !plan.title.contains(".png"),
            "the window title must not leak the file path: {}",
            plan.title
        );
        assert!(
            !log.names().contains(&"write_image_and_path"),
            "open_editor must not write the clipboard"
        );
        assert!(!log.names().contains(&"write_file"));
    }

    /// Fixed editor frame: the capture size reaches the plan (title, snapshot of the editor)
    /// and stops there. Swept over the declared captures 400 × 300, 1920 × 1080 and
    /// 3840 × 2160: each plan carries its own size, and `raise_editor_from` hands
    /// `editor::open` the label, the title and the opening — never `plan.width` /
    /// `plan.height`. The frame itself is valued in editor.rs.
    #[test]
    fn the_capture_size_stops_at_the_plan_and_never_reaches_editor_open() {
        for (width, height) in [(400u32, 300u32), (1920, 1080), (3840, 2160)] {
            let log = CallLog::new();
            let clipboard = MockClipboard {
                log: Arc::clone(&log),
            };
            let shot = CommittedShot {
                path: PathBuf::from("D:\\Shots\\capture.png"),
                frame: Frame {
                    width,
                    height,
                    rgba: Vec::new(),
                },
                scale: 1.0,
                thumb: None,
            };
            let plan = plan_open_editor(
                &shot,
                "2026-12-04",
                "10.00",
                novashot_core::i18n::Lang::Fr,
                &clipboard,
            );
            assert_eq!((plan.width, plan.height), (width, height));
            assert!(
                plan.title.ends_with(&format!("{width} × {height}")),
                "the title keeps the capture size: {}",
                plan.title
            );
        }
        let from = fn_block(prod_source(), "raise_editor_from");
        let at = from
            .find("editor::open(")
            .unwrap_or_else(|| panic!("raise_editor_from must open the editor:\n{from}"));
        let call = &from[at..at + from[at..].find(')').expect("the call closes")];
        for size in ["width", "height"] {
            assert!(
                !call.contains(size),
                "editor::open must not receive the capture {size}: {call}"
            );
        }
    }

    /// The editor opening is chosen at the production entries, on its two values:
    /// Annoter / ⏎ of the widget (`invoke_open_editor` → `open_editor`) is `Explicit`, the
    /// opening after a capture (`schedule_after_ipc`, `Commit` with `actions.open_editor`) is
    /// `Automatic`. The choice travels unchanged through `raise_editor` and
    /// `raise_editor_from` down to `editor::open`, which alone acts on it. The stack entry
    /// (`stack_annotate`) is pinned in stack.rs.
    #[test]
    fn editor_openings_are_explicit_from_annoter_and_automatic_after_capture() {
        let prod = prod_source();
        let invoke = fn_block(prod, "invoke_open_editor");
        assert!(
            invoke.contains("open_editor(&app)"),
            "the widget command delegates to open_editor:\n{invoke}"
        );
        let entries = [
            (
                "open_editor",
                "raise_editor(app, editor::EditorOpening::Explicit)",
                "EditorOpening::Automatic",
            ),
            (
                "schedule_after_ipc",
                "raise_editor(&app, editor::EditorOpening::Automatic)",
                "EditorOpening::Explicit",
            ),
        ];
        for (entry, call, never) in entries {
            let body = fn_block(prod, entry);
            assert!(body.contains(call), "{entry} must call {call}:\n{body}");
            assert!(!body.contains(never), "{entry} must never name {never}:\n{body}");
        }
        let raise = fn_block(prod, "raise_editor");
        assert!(
            raise.contains("raise_editor_from(app, plan, opening)"),
            "raise_editor passes the opening on untouched:\n{raise}"
        );
        let from = fn_block(prod, "raise_editor_from");
        assert!(
            from.contains("editor::open(app, &label, &plan.title, opening)"),
            "raise_editor_from passes the opening on untouched:\n{from}"
        );
        for helper in [raise, from] {
            assert!(
                !helper.contains("EditorOpening::"),
                "a helper must not pick the opening, only its entry does:\n{helper}"
            );
        }
    }

    /// Esc on the editor must not recopy. Same mock, same silence.
    #[test]
    fn close_editor_never_writes_the_clipboard() {
        let log = CallLog::new();
        let clipboard = MockClipboard {
            log: Arc::clone(&log),
        };

        close_editor_on(&clipboard);

        assert!(
            !log.names().contains(&"write_image_and_path"),
            "Esc / close_editor must not write the clipboard"
        );
        assert!(!log.names().contains(&"write_file"));
    }

    /// PR #12: never destroy a webview from the IPC of that same webview. Annoter runs
    /// from the widget, Esc from the editor — both commands hide, and teardown is
    /// scheduled off the stack.
    #[test]
    fn open_editor_and_close_editor_never_destroy_from_their_ipc() {
        let prod = prod_source();
        for name in ["open_editor", "invoke_open_editor", "invoke_close_editor"] {
            let body = fn_block(prod, name);
            assert!(
                !body.contains(".destroy()"),
                "{name} must not destroy a webview from this IPC (PR #12):\n{body}"
            );
        }
        let open = fn_block(prod, "open_editor");
        assert!(
            !open.contains("widget::close"),
            "open_editor must hide the widget, not destroy it from this IPC:\n{open}"
        );
    }

    /// Source unique: the front asks `editor_snapshot` and sends no path. A second
    /// parameter, whatever its name, is how the front would paint a different file.
    #[test]
    fn editor_snapshot_cannot_express_a_path() {
        let body = fn_block(prod_source(), "editor_snapshot");
        let open = body.find('(').expect("the command must take parameters");
        let close = body.find(')').expect("the parameter list must close");
        let params: Vec<&str> = body[open + 1..close]
            .split(',')
            .map(|part| part.trim().split(':').next().unwrap_or("").trim())
            .filter(|name| !name.is_empty())
            .collect();
        assert_eq!(
            params,
            ["app", "window"],
            "editor_snapshot takes the app and the calling window, never a path:\n{body}"
        );
        for forbidden in ["path", "PathBuf", "String"] {
            assert!(
                !body[open + 1..close].contains(forbidden),
                "no path crosses this boundary ({forbidden}): the PNG is the committed one, \
                 resolved by the window label"
            );
        }
    }

    /// A commit must not raise the editor on its own: Annoter is a second gesture.
    #[test]
    fn a_commit_never_opens_the_editor() {
        for name in ["finish", "commit_resolved", "begin"] {
            let body = fn_block(prod_source(), name);
            assert!(
                !body.contains("editor::open") && !body.contains("open_editor("),
                "{name} must not open the editor: it is not a step of the capture path:\n{body}"
            );
        }
    }

    /// CA1: Annoter hides the widget and schedules destroy off this IPC.
    /// `open_editor_and_close_editor_never_destroy_from_their_ipc` is a blacklist
    /// of `.destroy()` — it stays, and does not prove the hide (review 3.1 grief ①).
    #[test]
    fn open_editor_hides_the_widget_off_the_ipc_stack() {
        let open = fn_block(prod_source(), "open_editor");
        assert!(
            open.contains("hide_widget"),
            "open_editor must hide_widget (CA1 widget se retire):\n{open}"
        );
        assert!(
            open.contains("AfterIpc::CloseWidget"),
            "open_editor must schedule AfterIpc::CloseWidget off this IPC:\n{open}"
        );
        assert!(
            !open.contains("widget::close") && !open.contains(".destroy()"),
            "open_editor must not destroy the widget from this IPC:\n{open}"
        );
    }

    /// CA2: Esc hides **this** editor and schedules destroy off this IPC.
    /// Scans `close_editor` the function, not `invoke_close_editor` (a one-line
    /// delegate) and not `close_editor_on` (the clipboard helper).
    #[test]
    fn close_editor_hides_then_destroys_off_the_ipc_stack() {
        let close = fn_block(prod_source(), "close_editor");
        assert!(
            !close.contains("editor::close("),
            "close_editor must not call editor::close on this IPC (PR #12):\n{close}"
        );
        assert!(
            !close.contains(".destroy()"),
            "close_editor must not destroy a webview from this IPC (PR #12):\n{close}"
        );
        assert!(
            close.contains("editor::hide"),
            "close_editor must call editor::hide (CA2 fenêtre se ferme):\n{close}"
        );
        assert!(
            close.contains("AfterIpc::CloseEditor"),
            "close_editor must schedule AfterIpc::CloseEditor off this IPC:\n{close}"
        );
    }

    /// CA2: Esc leaves the original temp PNG on disk. Same shape as
    /// `dismiss_committed_keeps_temp_file`: a real file, drop the pairing, then
    /// `path.exists()`. Bound to the command by a scan of `close_editor` — that
    /// function (and `close_editor_on`) must not contain `remove_file`.
    #[test]
    fn close_editor_keeps_temp_file() {
        let dir = std::env::temp_dir().join(format!(
            "novashot-editor-keep-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("keep.png");
        std::fs::write(&path, b"png").unwrap();

        let mut editors: HashMap<String, OpenEditor> = HashMap::new();
        editors.insert(
            "editor-0".into(),
            OpenEditor {
                path: path.clone(),
                width: 2,
                height: 2,
                scale: 1.0,
                stack_id: None,
                date: "2026-12-04".into(),
                time: "10.00".into(),
            },
        );
        let log = CallLog::new();
        let clipboard = MockClipboard {
            log: Arc::clone(&log),
        };

        close_editor_on(&clipboard);
        let dropped = editors.remove("editor-0");
        assert!(
            dropped.as_ref().is_some_and(|shot| shot.path == path),
            "close_editor drops the pairing, not a different path"
        );
        assert!(
            path.exists(),
            "Esc / close_editor must not delete the original temp PNG"
        );

        let prod = prod_source();
        let close = fn_block(prod, "close_editor");
        assert!(
            !close.contains("remove_file"),
            "close_editor must not delete the temp PNG (CA2 temporaire intact):\n{close}"
        );
        let on = fn_block(prod, "close_editor_on");
        assert!(
            !on.contains("remove_file"),
            "close_editor_on must not delete the temp PNG (CA2 temporaire intact):\n{on}"
        );

        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir(&dir);
    }

    // ─────────────────────────── Lot 3.3 — sorties et Terminé ───────────────────────────

    struct FormatLog {
        names: Mutex<Vec<&'static str>>,
        first_pixel: Mutex<Option<u8>>,
    }

    impl FormatLog {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                names: Mutex::new(Vec::new()),
                first_pixel: Mutex::new(None),
            })
        }

        fn names(&self) -> Vec<&'static str> {
            self.names.lock().expect("format log").clone()
        }

        fn first_pixel(&self) -> Option<u8> {
            *self.first_pixel.lock().expect("format pixel")
        }
    }

    struct FormatClipboard {
        log: Arc<FormatLog>,
    }

    impl Clipboard for FormatClipboard {
        fn write_image_and_path(
            &self,
            image: &Frame,
            _path: &Path,
        ) -> Result<(), ClipboardError> {
            let mut names = self.log.names.lock().expect("format log");
            names.push("PNG");
            names.push("DIBV5");
            names.push("UNICODETEXT");
            *self.log.first_pixel.lock().expect("format pixel") = image.rgba.first().copied();
            Ok(())
        }

        fn write_file(&self, _path: &Path) -> Result<(), ClipboardError> {
            self.log.names.lock().expect("format log").push("HDROP");
            Ok(())
        }
    }

    struct RecordingFiles {
        log: Arc<FormatLog>,
        path: PathBuf,
    }

    impl novashot_core::Files for RecordingFiles {
        fn write_temp(&self, image: &Frame) -> Result<PathBuf, novashot_core::FilesError> {
            self.log.names.lock().expect("format log").push("write_temp");
            *self.log.first_pixel.lock().expect("format pixel") = image.rgba.first().copied();
            Ok(self.path.clone())
        }

        fn purge(&self) -> Result<u32, novashot_core::FilesError> {
            Ok(0)
        }
    }

    /// Copier writes the **annotated** frame: PNG then DIBV5 then UNICODETEXT, 0 HDROP.
    /// Proven by value against a mock that journals the three formats and the first pixel.
    #[test]
    fn copy_annotated_writes_the_annotated_frame_png_dibv5_text_no_hdrop() {
        let original = sample_frame();
        let mut annotated = sample_frame();
        annotated.rgba[0] = 7;
        assert_ne!(
            annotated.rgba[0], original.rgba[0],
            "the fixture must differ from the original capture, or the test cannot see a swap"
        );

        let log = FormatLog::new();
        let files = RecordingFiles {
            log: Arc::clone(&log),
            path: PathBuf::from("D:\\Shots\\annotated.png"),
        };
        let clipboard = FormatClipboard {
            log: Arc::clone(&log),
        };

        let path = copy_annotated(&annotated, &files, &clipboard).expect("copy annotated");

        assert_eq!(path, files.path);
        assert_eq!(
            log.names(),
            ["write_temp", "PNG", "DIBV5", "UNICODETEXT"],
            "Copier must journal PNG then DIBV5 then text, after the temp file that UNICODETEXT names"
        );
        assert_eq!(
            log.first_pixel(),
            Some(7),
            "the clipboard image is the annotated frame, not the original capture"
        );
        assert!(
            !log.names().contains(&"HDROP"),
            "Copier must not set CF_HDROP"
        );
    }

    /// Terminé is the same clipboard write as Copier. The close lives on the command;
    /// this function only proves the write, by value, on a second annotated pixel.
    #[test]
    fn finish_annotated_is_the_same_clipboard_write_as_copy() {
        let mut annotated = sample_frame();
        annotated.rgba[0] = 11;
        let log = FormatLog::new();
        let files = RecordingFiles {
            log: Arc::clone(&log),
            path: PathBuf::from("D:\\Shots\\done.png"),
        };
        let clipboard = FormatClipboard {
            log: Arc::clone(&log),
        };

        let path = copy_annotated(&annotated, &files, &clipboard).expect("terminé write");

        assert_eq!(path, files.path);
        assert_eq!(log.names(), ["write_temp", "PNG", "DIBV5", "UNICODETEXT"]);
        assert_eq!(log.first_pixel(), Some(11));
        assert!(!log.names().contains(&"HDROP"));
    }

    /// Esc still writes nothing. Copier / Terminé are the only editor writes.
    #[test]
    fn close_editor_still_does_not_write_after_copy_path_exists() {
        let log = CallLog::new();
        let clipboard = MockClipboard {
            log: Arc::clone(&log),
        };
        close_editor_on(&clipboard);
        assert!(
            !log.names().contains(&"write_image_and_path"),
            "Esc must not recopy, even once Copier exists"
        );
        assert!(!log.names().contains(&"write_file"));
    }

    /// The command that copies must write the payload, never `recopy_image` of the
    /// original committed capture. Wiring, level ② — the value test above proves
    /// the function; this one proves the command calls it.
    #[test]
    fn invoke_copy_annotated_writes_the_payload_not_the_committed_shot() {
        let body = fn_block(prod_source(), "invoke_copy_annotated");
        assert!(
            body.contains("copy_annotated"),
            "invoke_copy_annotated must write through copy_annotated:\n{body}"
        );
        assert!(
            !body.contains("recopy_image"),
            "recopy_image recopies the original capture: Copier must not call it:\n{body}"
        );
        assert!(
            !body.contains("write_file"),
            "0 CF_HDROP on Copier:\n{body}"
        );
    }

    /// Terminé = same write, then close_editor. The widget does not come back.
    #[test]
    fn invoke_finish_editor_copies_then_closes_and_does_not_open_the_widget() {
        let body = fn_block(prod_source(), "invoke_finish_editor");
        assert!(
            body.contains("copy_annotated"),
            "Terminé must write the annotated frame through copy_annotated:\n{body}"
        );
        assert!(
            body.contains("close_editor"),
            "Terminé must close the editor after the write:\n{body}"
        );
        assert!(
            !body.contains("widget::open"),
            "Terminé must not reopen the widget:\n{body}"
        );
        assert!(
            !body.contains("AfterIpc::Commit"),
            "Terminé must not schedule the commit teardown that raises a widget:\n{body}"
        );
    }

    /// Point 7: the annotated dimensions come from the `IHDR` header of the bytes received.
    #[test]
    fn png_size_reads_the_ihdr_dimensions() {
        let mut header = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        header.extend_from_slice(&13u32.to_be_bytes());
        header.extend_from_slice(b"IHDR");
        header.extend_from_slice(&1284u32.to_be_bytes());
        header.extend_from_slice(&812u32.to_be_bytes());
        header.extend_from_slice(&[8, 6, 0, 0, 0]);
        assert_eq!(png_size(&header), Some((1284, 812)));
        assert_eq!(png_size(&header[..24]), Some((1284, 812)), "24 bytes are enough");
        assert_eq!(png_size(&header[..23]), None, "a truncated header is not a PNG");
        let mut not_ihdr = header.clone();
        not_ihdr[12..16].copy_from_slice(b"IDAT");
        assert_eq!(png_size(&not_ihdr), None, "the first chunk must be IHDR");
        let mut not_png = header.clone();
        not_png[1] = b'J';
        assert_eq!(png_size(&not_png), None, "the signature is checked");
        assert_eq!(png_size(b""), None);
        #[cfg(windows)]
        {
            let frame = Frame {
                width: 3,
                height: 2,
                rgba: vec![0; 3 * 2 * 4],
            };
            let png = novashot_windows::encode_png(&frame).expect("encode");
            assert_eq!(png_size(&png), Some((3, 2)), "a real encoded PNG");
        }
    }

    /// Point 7: the replaced line shows the thumbnail of the annotated image — the same
    /// thumbnail the commit makes (`thumb::thumb_url`) — and no thumbnail when the body is not
    /// a PNG.
    #[cfg(windows)]
    #[test]
    fn annotated_thumb_is_the_stack_thumbnail_of_the_annotated_image() {
        let frame = Frame {
            width: 1920,
            height: 1080,
            rgba: [30u8, 60, 90, 255].repeat(1920 * 1080),
        };
        let png = novashot_windows::encode_png(&frame).expect("encode");
        let thumb = annotated_thumb(&png).expect("a PNG body has a thumbnail");
        assert_eq!(
            Some(thumb),
            crate::thumb::thumb_url(&frame),
            "the same thumbnail as a commit of that image"
        );
        assert_eq!(annotated_thumb(b"not a png"), None);
        let finish = fn_block(prod_source(), "invoke_finish_editor");
        assert!(
            finish.contains("thumb: annotated_thumb(&png)"),
            "Terminé hands the annotated thumbnail to the stack:\n{finish}"
        );
    }

    /// Point 6: every editor opening (widget or stack) pairs the window with the stack entry
    /// that holds its file.
    #[test]
    fn raise_editor_from_pairs_the_editor_with_its_stack_entry() {
        let body = fn_block(prod_source(), "raise_editor_from");
        assert!(
            body.contains("crate::stack::id_of_path(app, &plan.path)"),
            "the pairing is read from the stack at the opening, by this file:\n{body}"
        );
        assert!(
            !body.contains("stack_id: None"),
            "the pairing must be stored, not dropped:\n{body}"
        );
        let widget = fn_block(prod_source(), "raise_editor");
        assert!(
            widget.contains("raise_editor_from("),
            "Annoter from the widget goes through the same pairing:\n{widget}"
        );
    }

    /// Points 7, 8 and 10: Terminé replaces the paired entry with the annotated file it just
    /// wrote, reads the pairing before close_editor drops it, never pushes; Copier never
    /// touches the stack.
    #[test]
    fn finish_editor_replaces_its_stack_entry_and_never_pushes() {
        let prod = prod_source();
        let body = fn_block(prod, "invoke_finish_editor");
        for needed in [
            "editor_stack_id(&app, window.label())",
            "png_size(&png)",
            "crate::stack::replace(",
            "ReplacedImage",
        ] {
            assert!(body.contains(needed), "Terminé must use {needed}:\n{body}");
        }
        let pairing = body.find("editor_stack_id(").expect("pairing");
        let replace = body.find("crate::stack::replace(").expect("replace");
        let close = body.find("close_editor(").expect("close");
        assert!(
            pairing < close && replace < close,
            "the pairing is read and the entry replaced before close_editor drops it:\n{body}"
        );
        assert!(
            body.contains("bytes: png.len() as u64"),
            "the weight is the annotated file's:\n{body}"
        );
        assert!(!body.contains("stack::push"), "Terminé never adds an entry:\n{body}");
        let lookup = fn_block(prod, "editor_stack_id");
        assert!(
            lookup.contains(".get(label)") && lookup.contains("stack_id"),
            "the pairing is this window's:\n{lookup}"
        );
        let copy = fn_block(prod, "invoke_copy_annotated");
        assert!(
            !copy.contains("stack::replace") && !copy.contains("stack::push"),
            "Copier leaves the stack alone:\n{copy}"
        );
    }

    fn widget_shot(path: &str) -> CommittedShot {
        CommittedShot {
            path: PathBuf::from(path),
            frame: Frame {
                width: 4,
                height: 2,
                rgba: vec![1; 4 * 2 * 4],
            },
            scale: 1.5,
            thumb: Some("data:original".into()),
        }
    }

    fn followed_image(path: &str) -> FollowedImage {
        FollowedImage {
            path: PathBuf::from(path),
            frame: Frame {
                width: 6,
                height: 3,
                rgba: vec![9; 6 * 3 * 4],
            },
            thumb: Some(format!("data:{path}")),
        }
    }

    /// Points 1 and 11: the widget holding the capture whose line « Terminé » replaced takes
    /// the annotated file (Copier / Glisser / Annoter / Enregistrer), its pixels (Copier writes
    /// them) and its thumbnail; its scale stays. A second « Terminé » on that line — whose file
    /// is now the first annotated one — wins, as it does on the line.
    #[test]
    fn widget_follows_the_capture_its_line_replaced() {
        let mut shot = Some(widget_shot("capture-1.png"));
        assert!(
            follow_replaced(&mut shot, Path::new("capture-1.png"), followed_image("annotated-1.png")),
            "the widget shows the capture whose line was replaced: it follows"
        );
        let held = shot.as_ref().expect("the widget still holds a capture");
        assert_eq!(held.path, PathBuf::from("annotated-1.png"), "the annotated file");
        assert_eq!((held.frame.width, held.frame.height), (6, 3), "the annotated pixels");
        assert_eq!(held.frame.rgba, vec![9; 6 * 3 * 4], "the annotated pixels");
        assert_eq!(held.thumb.as_deref(), Some("data:annotated-1.png"), "the annotated thumbnail");
        assert_eq!(held.scale, 1.5, "the scale of the capture stays");

        assert!(
            follow_replaced(&mut shot, Path::new("annotated-1.png"), followed_image("annotated-2.png")),
            "the second Terminé on the same line is followed too"
        );
        assert_eq!(
            shot.as_ref().expect("still held").path,
            PathBuf::from("annotated-2.png"),
            "the last Terminé wins"
        );
    }

    /// Points 2 and 3: a widget on another capture does not move; a closed widget (state
    /// emptied by Fermer / Échap) is not brought back.
    #[test]
    fn widget_on_another_capture_does_not_follow() {
        let mut shot = Some(widget_shot("capture-2.png"));
        assert!(
            !follow_replaced(&mut shot, Path::new("capture-1.png"), followed_image("annotated-1.png")),
            "another capture is not followed"
        );
        let held = shot.as_ref().expect("the widget keeps its capture");
        assert_eq!(held.path, PathBuf::from("capture-2.png"));
        assert_eq!((held.frame.width, held.frame.height), (4, 2));
        assert_eq!(held.frame.rgba, vec![1; 4 * 2 * 4]);
        assert_eq!(held.thumb.as_deref(), Some("data:original"));

        let mut closed: Option<CommittedShot> = None;
        assert!(!follow_replaced(
            &mut closed,
            Path::new("capture-1.png"),
            followed_image("annotated-1.png")
        ));
        assert!(closed.is_none(), "a closed widget stays closed");
    }

    /// Points 4, 7 and 9: Terminé hands the file its line held before to the widget follow,
    /// only when a line was replaced and before the editor closes; the follow decodes the
    /// annotated pixels and makes the stack thumbnail of them; the widget is signalled, and its
    /// copy failure cleared, only when it followed.
    #[test]
    fn finish_editor_refreshes_the_widget_only_when_it_follows() {
        let prod = prod_source();
        let finish = fn_block(prod, "invoke_finish_editor");
        assert!(
            finish.contains("if let Some(previous) = crate::stack::replace("),
            "the follow hangs on the line being replaced:\n{finish}"
        );
        let follow = finish
            .find("refresh_widget_on_replace(&app, &previous, &path, &png)")
            .unwrap_or_else(|| panic!("Terminé must hand the previous file to the widget:\n{finish}"));
        let close = finish.find("close_editor(").expect("close");
        assert!(follow < close, "the widget follows before the editor closes:\n{finish}");
        assert_eq!(
            finish.matches("refresh_widget_on_replace(").count(),
            1,
            "one follow, under the replacement:\n{finish}"
        );

        let refresh = fn_block(prod, "refresh_widget_on_replace");
        for needed in [
            "decode_png(png)",
            "crate::thumb::thumb_url(&frame)",
            "follow_replaced(",
        ] {
            assert!(refresh.contains(needed), "the follow must use {needed}:\n{refresh}");
        }
        let gate = refresh
            .find("if followed")
            .unwrap_or_else(|| panic!("the signal must hang on the follow:\n{refresh}"));
        let (before, after) = refresh.split_at(gate);
        assert!(
            after.contains("widget::refresh(app)"),
            "a widget that followed is told to read its capture again:\n{refresh}"
        );
        assert!(
            !before.contains("widget::refresh("),
            "no signal before knowing the widget followed:\n{refresh}"
        );
        assert!(
            after.contains("state.failure.lock().expect(\"session failure\") = None"),
            "the copy failure of the followed capture is cleared:\n{refresh}"
        );
        assert!(
            !before.contains("failure"),
            "the failure of another capture is never touched:\n{refresh}"
        );
        for banned in ["widget::open", ".show()", "AfterIpc::Commit"] {
            assert!(
                !refresh.contains(banned),
                "the follow never raises the widget ({banned}):\n{refresh}"
            );
        }
    }

    /// Point 8: everything the widget offers reads one object, the committed shot — so the
    /// follow of point 1 reaches its thumbnail, Copier, Glisser, Annoter and Enregistrer.
    #[test]
    fn widget_actions_read_the_committed_shot() {
        let prod = prod_source();
        for name in [
            "widget_snapshot",
            "invoke_recopy",
            "invoke_drag_committed",
            "invoke_save_committed",
            "raise_editor",
        ] {
            let body = fn_block(prod, name);
            assert!(
                body.contains(".committed"),
                "{name} must read the committed shot:\n{body}"
            );
        }
    }

    /// Enregistrer sous… / Ctrl+S share this command. The foot Enregistrer is silent (4.2).
    #[test]
    fn invoke_save_annotated_opens_the_dialog_and_never_writes_temp() {
        let body = fn_block(prod_source(), "invoke_save_annotated");
        assert!(
            body.contains("save_file"),
            "Enregistrer sous… / Ctrl+S must open the Windows dialog:\n{body}"
        );
        assert!(
            body.contains("set_directory"),
            "destination initiale = dossier utilisateur (set_directory):\n{body}"
        );
        assert!(
            !body.contains("write_temp"),
            "invoke_save_annotated must not call write_temp:\n{body}"
        );
        assert!(
            !body.contains("write_image_and_path"),
            "Enregistrer writes a file, it does not recopy the clipboard:\n{body}"
        );
    }

    /// Foot Enregistrer writes into prefs.save_dir / motif, without a dialog.
    #[test]
    fn invoke_save_annotated_silent_writes_to_save_dir_without_a_dialog() {
        let body = fn_block(prod_source(), "invoke_save_annotated_silent");
        assert!(
            body.contains("save::save_silent"),
            "silent Enregistrer writes through save::save_silent:\n{body}"
        );
        for banned in ["save_annotated_png", "fs::write", "fs::copy"] {
            assert!(
                !body.contains(banned),
                "silent Enregistrer writes only through save::save_silent ({banned}):\n{body}"
            );
        }
        let save_prod = include_str!("save.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("save.rs prod");
        let silent = fn_block(save_prod, "save_silent");
        for needed in ["silent_save_path", "prefs.save_dir", "prefs.filename_pattern", "write_new"] {
            assert!(
                silent.contains(needed),
                "save_silent names the file from prefs.save_dir / pattern ({needed}):\n{silent}"
            );
        }
        assert!(
            !body.contains("save_file"),
            "silent Enregistrer must not open the Windows dialog:\n{body}"
        );
        assert!(
            !body.contains("write_temp"),
            "silent Enregistrer must not call write_temp:\n{body}"
        );
        assert!(
            !body.contains("write_image_and_path"),
            "Enregistrer writes a file, it does not recopy the clipboard:\n{body}"
        );
    }

    /// Enregistrer, point 13 — single source: the two dialogs go through
    /// save::save_chosen with the Réglages dialog plan, the editor ones with the scale of
    /// THIS editor window, the widget with the scale of the committed shot.
    #[test]
    fn enregistrer_commands_share_save_with_the_scale_of_their_capture() {
        let prod = prod_source();
        let widget = fn_block(prod, "invoke_save_committed");
        for needed in ["save::dialog_plan", "save::save_chosen", "shot.scale", "save_file"] {
            assert!(widget.contains(needed), "widget Enregistrer ({needed}):\n{widget}");
        }
        let dialog = fn_block(prod, "invoke_save_annotated");
        for needed in [
            "save::dialog_plan",
            "save::save_chosen",
            "editor_scale(&app, window.label())",
        ] {
            assert!(dialog.contains(needed), "editor Enregistrer sous… ({needed}):\n{dialog}");
        }
        let silent = fn_block(prod, "invoke_save_annotated_silent");
        assert!(
            silent.contains("editor_scale(&app, window.label())"),
            "editor Enregistrer uses the scale of THIS window's capture:\n{silent}"
        );
        // L'échelle résolue est celle transmise — pas un littéral posé à côté.
        for (name, body, call) in [
            ("invoke_save_committed", widget, "save::save_chosen(&prefs, &png, scale, &dst)"),
            ("invoke_save_annotated", dialog, "save::save_chosen(&prefs, &png, scale, &dst)"),
            (
                "invoke_save_annotated_silent",
                silent,
                "save::save_silent(&prefs, &png, scale, &date, &time)",
            ),
        ] {
            assert!(body.contains(call), "{name} must call {call}:\n{body}");
            assert_eq!(
                body.matches("scale").count(),
                body.matches("let (src, scale)").count()
                    + 2 * body.matches("let scale = editor_scale").count()
                    + body.matches("shot.scale").count()
                    + 1,
                "{name}: `scale` is bound once from its capture and passed once:\n{body}"
            );
        }
        let scale = fn_block(prod, "editor_scale");
        assert!(
            scale.contains("editors") && scale.contains(".get(label)"),
            "editor_scale resolves by this window's label:\n{scale}"
        );
        for (name, body) in [("invoke_save_committed", widget), ("invoke_save_annotated", dialog)] {
            for banned in ["fs::copy", "save_annotated_png", "add_filter(\"PNG\""] {
                assert!(!body.contains(banned), "{name} must not {banned}:\n{body}");
            }
        }
    }

    /// Enregistrer, point 14 — Copier, Terminé and Glisser stay the original PNG:
    /// none of the 8 commands / helpers below reaches save::.
    #[test]
    fn copy_and_drag_paths_never_reach_save() {
        let stack_prod = include_str!("stack.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("stack prod");
        let bodies = [
            ("invoke_recopy", fn_block(prod_source(), "invoke_recopy")),
            ("invoke_copy_annotated", fn_block(prod_source(), "invoke_copy_annotated")),
            ("invoke_finish_editor", fn_block(prod_source(), "invoke_finish_editor")),
            ("invoke_drag_annotated", fn_block(prod_source(), "invoke_drag_annotated")),
            ("invoke_drag_committed", fn_block(prod_source(), "invoke_drag_committed")),
            ("copy_annotated_png", fn_block(prod_source(), "copy_annotated_png")),
            ("drag_annotated_png", fn_block(prod_source(), "drag_annotated_png")),
            ("invoke_stack_copy", fn_block(stack_prod, "invoke_stack_copy")),
        ];
        for (name, body) in bodies {
            for banned in ["save::", "saved_bytes", "save_chosen", "save_silent"] {
                assert!(
                    !body.contains(banned),
                    "{name} is Copier / Glisser, it stays PNG ({banned}):\n{body}"
                );
            }
        }
    }

    /// widget::open receives the prefs corner, not PRODUCT_CORNER.
    #[test]
    fn schedule_after_ipc_places_the_widget_at_the_prefs_corner() {
        let body = fn_block(prod_source(), "schedule_after_ipc");
        assert!(
            body.contains(".corner"),
            "widget::open must receive prefs.corner, not PRODUCT_CORNER:\n{body}"
        );
        assert!(
            !body.contains("PRODUCT_CORNER"),
            "the product path no longer hardcodes PRODUCT_CORNER:\n{body}"
        );
        assert!(
            body.contains("widget::open"),
            "schedule_after_ipc still raises the widget:\n{body}"
        );
    }

    /// Destination initiale = dossier utilisateur, asserted by value on this machine.
    #[cfg(windows)]
    #[test]
    fn user_home_is_the_user_profile() {
        let want = PathBuf::from(std::env::var_os("USERPROFILE").expect("USERPROFILE"));
        assert_eq!(
            user_home(),
            want,
            "the save dialog starts in the user profile folder"
        );
    }

    /// Writing the chosen PNG is a byte copy, never a temp file, never the clipboard.
    #[test]
    fn save_annotated_png_writes_the_bytes_to_dest() {
        let dir = std::env::temp_dir().join(format!(
            "novashot-editor-save-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dest = dir.join("out.png");
        let png = b"\x89PNG\r\n\x1a\nfake";

        save_annotated_png(png, &dest).expect("write dest");

        assert_eq!(std::fs::read(&dest).unwrap(), png);
        let body = fn_block(prod_source(), "save_annotated_png");
        assert!(
            !body.contains("write_temp"),
            "save_annotated_png must not call write_temp:\n{body}"
        );

        let _ = std::fs::remove_file(&dest);
        let _ = std::fs::remove_dir(&dir);
    }

    // ─────────────────────────── Lot 3.4 — zoom / Glisser ───────────────────────────

    /// `@Nx` is the stitch output density, copied onto the editor plan. The view
    /// zoom never writes this field. Swept: 1.0 and 2.0 (the two densities the
    /// HUD already names `@1x` / `@2x`).
    #[test]
    fn plan_open_editor_carries_the_origin_scale() {
        for scale in [1.0_f32, 2.0] {
            let shot = CommittedShot {
                path: PathBuf::from("D:\\Shots\\capture.png"),
                frame: sample_frame(),
                scale,
                thumb: None,
            };
            let log = CallLog::new();
            let clipboard = MockClipboard {
                log: Arc::clone(&log),
            };
            let plan = plan_open_editor(
                &shot,
                "2026-08-19",
                "14.02",
                novashot_core::i18n::Lang::Fr,
                &clipboard,
            );
            assert_eq!(
                plan.scale, scale,
                "editor plan.scale is the origin screen scale {scale}, not a view zoom"
            );
        }
    }

    /// Glisser writes the **annotated** frame to a temp, never the original capture.
    /// Proven by value: the first pixel of write_temp is the annotated one.
    #[test]
    fn drag_annotated_writes_the_annotated_frame_not_the_original() {
        let original = sample_frame();
        let mut annotated = sample_frame();
        annotated.rgba[0] = 9;
        assert_ne!(
            annotated.rgba[0], original.rgba[0],
            "the fixture must differ from the original capture, or the test cannot see a swap"
        );

        let log = FormatLog::new();
        let files = RecordingFiles {
            log: Arc::clone(&log),
            path: PathBuf::from("D:\\Shots\\annotated-drag.png"),
        };

        let path = drag_annotated(&annotated, &files).expect("drag annotated");

        assert_eq!(path, files.path);
        assert_eq!(
            log.names(),
            ["write_temp"],
            "Glisser writes a temp of the annotated frame, then the native drag takes that path"
        );
        assert_eq!(
            log.first_pixel(),
            Some(9),
            "the dragged file is the annotated frame, not the original capture"
        );
    }

    /// The command drags the payload through start_drag_file (same plugin as the
    /// widget). Cancel deletes **that** temp: it is not the committed capture.
    #[test]
    fn invoke_drag_annotated_drags_the_payload_via_start_drag_file() {
        let body = fn_block(prod_source(), "invoke_drag_annotated");
        assert!(
            body.contains("drag_annotated"),
            "invoke_drag_annotated must write through drag_annotated:\n{body}"
        );
        assert!(
            body.contains("start_drag_file"),
            "Glisser uses the same drag plugin as the widget:\n{body}"
        );
        assert!(
            body.contains("true"),
            "cancel deletes the annotated temp (it is not the committed capture):\n{body}"
        );
        assert!(
            !body.contains("drag_committed"),
            "drag_committed drags the original capture:\n{body}"
        );
        assert!(
            !body.contains("write_image_and_path"),
            "Glisser is a file drag, not a clipboard write:\n{body}"
        );
        assert!(
            !body.contains("write_file"),
            "0 CF_HDROP on Glisser:\n{body}"
        );
        assert!(
            !body.contains("recopy_image"),
            "recopy_image recopies the original capture:\n{body}"
        );
    }

    /// commit_resolved stores the stitch density on the committed shot so the
    /// editor can print `@Nx` without asking the front for a scale.
    #[test]
    fn commit_resolved_stores_the_stitch_scale_on_the_committed_shot() {
        let body = fn_block(prod_source(), "commit_resolved");
        assert!(
            body.contains("stitch_plan"),
            "the origin scale is stitch_plan.scale, the same density the HUD already used:\n{body}"
        );
        assert!(
            body.contains("scale:"),
            "CommittedShot must keep the origin scale:\n{body}"
        );
    }

    // ─────────────────────────── Lot 4 — IPC éditeur binaire ───────────────────────────

    /// CA-4-a: commands take a raw Request body, not `png: Vec<u8>` (JSON number[]).
    #[test]
    fn annotated_ipc_reads_raw_png_body_not_vec_u8() {
        let prod = prod_source();
        assert!(
            !prod.contains("png: Vec<u8>"),
            "annotated IPC must not take png: Vec<u8> (JSON number[])"
        );
        let raw = fn_block(prod, "raw_png");
        assert!(
            raw.contains("InvokeBody::Raw"),
            "raw_png must extract InvokeBody::Raw:\n{raw}"
        );
        for name in [
            "invoke_copy_annotated",
            "invoke_finish_editor",
            "invoke_save_annotated",
            "invoke_save_annotated_silent",
            "invoke_drag_annotated",
        ] {
            let body = fn_block(prod, name);
            assert!(
                body.contains("raw_png"),
                "{name} must read the PNG via raw_png:\n{body}"
            );
            assert!(
                !body.contains("write_temp"),
                "{name} must not write_temp (re-encode):\n{body}"
            );
        }
    }

    /// CA-4-c: Copier / Terminé write the payload bytes as-is; DIBV5 decodes once.
    #[test]
    fn copy_annotated_png_source_writes_bytes_without_reencode() {
        let body = fn_block(prod_source(), "copy_annotated_png");
        assert!(
            !body.contains("write_temp"),
            "copy_annotated_png must not write_temp:\n{body}"
        );
        assert!(
            body.contains("save_annotated_png") || body.contains("fs::write"),
            "copy_annotated_png must write the payload bytes as-is:\n{body}"
        );
        assert!(
            body.contains("decode_png") || body.contains("frame_from_png"),
            "copy_annotated_png must decode once for DIBV5:\n{body}"
        );
        assert!(
            body.contains("write_image_and_path"),
            "clipboard PNG is the file bytes via write_image_and_path:\n{body}"
        );
        let invoke = fn_block(prod_source(), "invoke_copy_annotated");
        assert!(
            invoke.contains("copy_annotated_png"),
            "invoke_copy_annotated must write through copy_annotated_png:\n{invoke}"
        );
        let finish = fn_block(prod_source(), "invoke_finish_editor");
        assert!(
            finish.contains("copy_annotated_png"),
            "invoke_finish_editor must write through copy_annotated_png:\n{finish}"
        );
    }

    /// CA-4-c: Glisser writes the payload bytes as-is, never re-encodes.
    #[test]
    fn drag_annotated_png_source_writes_bytes_without_reencode() {
        let body = fn_block(prod_source(), "drag_annotated_png");
        assert!(
            !body.contains("write_temp"),
            "drag_annotated_png must not write_temp:\n{body}"
        );
        assert!(
            !body.contains("decode_png"),
            "Glisser is a file drag, not DIBV5:\n{body}"
        );
        let invoke = fn_block(prod_source(), "invoke_drag_annotated");
        assert!(
            invoke.contains("drag_annotated_png"),
            "invoke_drag_annotated must write through drag_annotated_png:\n{invoke}"
        );
    }

    /// CA-4-c by value: disk bytes == payload; DIBV5 is a unique decode; 0 HDROP.
    #[cfg(windows)]
    #[test]
    fn copy_annotated_png_writes_payload_bytes_and_decodes_once_for_dib() {
        let root = std::env::temp_dir().join(format!(
            "novashot-copy-png-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let files = novashot_windows::WindowsFiles::with_root(root.clone());
        let mut annotated = sample_frame();
        annotated.rgba[0] = 7;
        let encoded = files.write_temp(&annotated).expect("encode fixture");
        let png = std::fs::read(&encoded).expect("read fixture");

        let dest = root.join("out");
        std::fs::create_dir_all(&dest).unwrap();
        let log = FormatLog::new();
        let clipboard = FormatClipboard {
            log: Arc::clone(&log),
        };

        let path = copy_annotated_png(&png, &dest, &clipboard).expect("copy png");

        assert_eq!(
            std::fs::read(&path).unwrap(),
            png,
            "disk is the payload byte-for-byte, 0 re-encode"
        );
        assert_eq!(
            log.names(),
            ["PNG", "DIBV5", "UNICODETEXT"],
            "Copier journals PNG then DIBV5 then text, 0 write_temp"
        );
        assert_eq!(
            log.first_pixel(),
            Some(7),
            "DIBV5 is the unique decode of the annotated PNG, not the original capture"
        );
        assert!(!log.names().contains(&"HDROP"));
        assert!(!log.names().contains(&"write_temp"));

        let _ = std::fs::remove_dir_all(&root);
    }

    /// CA-4-c by value: Glisser writes the payload bytes as-is.
    #[test]
    fn drag_annotated_png_writes_payload_bytes_as_is() {
        let dir = std::env::temp_dir().join(format!(
            "novashot-drag-png-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let png = b"\x89PNG\r\n\x1a\nfake-annotated";

        let path = drag_annotated_png(png, &dir).expect("drag png");

        assert_eq!(
            std::fs::read(&path).unwrap(),
            png,
            "Glisser disk is the payload, 0 re-encode"
        );
        assert!(
            path.starts_with(&dir),
            "Glisser temp lives under the annotated root"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Point 2 — la fenêtre relevée à l'appui n'est jamais l'un de nos overlays. Balayé :
    /// stocké absent / présent × courant absent / étranger / overlay, un overlay parmi trois,
    /// et la liste d'overlays vide.
    #[test]
    fn remembered_foreground_never_keeps_one_of_our_overlays() {
        let overlays = [0x10isize, 0x20, 0x30];
        for (stored, current, want, why) in [
            (None, None, None, "no foreground at the press: nothing to give back"),
            (Some(0x99), None, None, "a press with no foreground forgets the older one"),
            (None, Some(0x55), Some(0x55), "a foreign window is remembered"),
            (Some(0x99), Some(0x55), Some(0x55), "a new press replaces the older window"),
            (None, Some(0x20), None, "an overlay is never remembered"),
            (
                Some(0x99),
                Some(0x10),
                Some(0x99),
                "a press while an overlay holds the keyboard keeps the window",
            ),
            (Some(0x99), Some(0x30), Some(0x99), "the last of three overlays is an overlay too"),
        ] {
            assert_eq!(
                remembered_foreground(stored, current, &overlays),
                want,
                "stored {stored:?}, current {current:?}: {why}"
            );
        }
        assert_eq!(
            remembered_foreground(None, Some(0x20), &[]),
            Some(0x20),
            "without overlays, 0x20 is a foreign window like any other"
        );
    }

    /// Every way a session ends, written by hand: the decision below is swept over all of them.
    const SESSION_EXITS: [SessionExit; 3] = [
        SessionExit::Cancelled,
        SessionExit::BeginFailed,
        SessionExit::Committed,
    ];

    /// Point 3 — Échap, échec du gel et toute validation rendent le premier plan, y compris
    /// celle après laquelle Réglages ouvre l'éditeur : l'éditeur prend ensuite le premier plan
    /// par son propre focus. Domaine fermé, `match` sans joker.
    #[test]
    fn every_session_exit_decides_whether_the_foreground_comes_back() {
        let decided: Vec<(SessionExit, bool)> = SESSION_EXITS
            .iter()
            .map(|exit| (*exit, gives_foreground_back(*exit)))
            .collect();
        assert_eq!(
            decided,
            vec![
                (SessionExit::Cancelled, true),
                (SessionExit::BeginFailed, true),
                (SessionExit::Committed, true),
            ],
            "Esc, a failed freeze and every validation give the foreground back — the editor \
             opened after the capture takes it afterwards, by its own focus"
        );
        let body = fn_block(prod_source(), "gives_foreground_back");
        assert!(
            !body.contains("_ =>"),
            "no catch-all: a fifth exit must be decided, not defaulted, got:\n{body}"
        );
    }

    /// Point 1 — le premier plan est relevé à l'appui, après le test « session déjà en cours »
    /// et avant que les overlays ne prennent le clavier.
    #[test]
    fn begin_remembers_the_foreground_before_showing_the_overlays() {
        let prod = prod_source();
        let begin = fn_block(prod, "begin");
        let running = begin
            .find("if !step(app, SessionEvent::Press)")
            .expect("begin claims the session (a running one refuses the press)");
        let remember = begin
            .find("remember_foreground(app);")
            .expect("begin remembers the foreground");
        let shown = begin
            .find("overlay::open_all")
            .expect("begin shows the overlays");
        assert!(
            running < remember && remember < shown,
            "the foreground is read after the running-session test, before the overlays show"
        );
        let remember = fn_block(prod, "remember_foreground");
        let read = remember
            .find("current_foreground()")
            .expect("remember_foreground reads the foreground");
        let decided = remember
            .find("remembered_foreground(*stored, current, &overlays)")
            .expect("remember_foreground decides through remembered_foreground");
        assert!(read < decided);
        assert!(
            remember.contains("overlay_handles(app)"),
            "the handles of our overlays are what remembered_foreground filters out"
        );
        assert!(
            fn_block(prod, "overlay_handles").contains("WindowOwner::NovaShotOverlay"),
            "overlay_handles keeps the overlays, and only them"
        );
        assert!(
            fn_block(prod, "current_foreground")
                .contains("novashot_windows::foreground_window()"),
            "current_foreground reads the OS"
        );
    }

    /// Point 3 — chaque sortie nomme SA sortie ; aucune ne cache les overlays sans passer par
    /// `leave_session`.
    #[test]
    fn each_exit_names_its_own_session_exit() {
        let prod = prod_source();
        assert!(fn_block(prod, "abort").contains("leave_session(app, SessionExit::Cancelled)"));
        assert!(fn_block(prod, "finish").contains("leave_session(app, SessionExit::Committed);"));
        assert!(fn_block(prod, "fail_begin").contains("leave_session(app, SessionExit::BeginFailed)"));
        assert_eq!(
            prod.matches("hide_overlays(").count(),
            1,
            "hide_overlays has one caller, leave_session (its definition reads hide_overlays<R)"
        );
    }

    /// Point 4 — la fenêtre relevée est consommée, rendue PUIS les overlays cachés, sans verrou
    /// tenu pendant l'appel natif.
    #[test]
    fn leave_session_gives_the_foreground_back_before_hiding() {
        let prod = prod_source();
        let leave = fn_block(prod, "leave_session");
        let taken = leave
            .find("let previous = state.foreground.lock().expect(\"session foreground\").take();")
            .expect("the remembered window is consumed in one statement, lock released");
        let decided = leave
            .find("gives_foreground_back(exit)")
            .expect("leave_session decides by the exit");
        let given = leave
            .find("give_foreground_back(window)")
            .expect("leave_session gives the window back");
        let hidden = leave
            .find("hide_overlays(app)")
            .expect("leave_session hides");
        assert!(
            taken < decided && decided < given && given < hidden,
            "consume, decide, give back, then hide, got:\n{leave}"
        );
        assert!(
            fn_block(prod, "give_foreground_back")
                .contains("novashot_windows::restore_foreground(window)"),
            "giving back asks the OS"
        );
    }

    // ───────────── Copie : presse-papiers refusé ≠ écriture échouée ─────────────

    struct RefusingClipboard {
        log: Arc<CallLog>,
    }

    impl Clipboard for RefusingClipboard {
        fn write_image_and_path(
            &self,
            _image: &Frame,
            _path: &Path,
        ) -> Result<(), ClipboardError> {
            self.log.push("write_image_and_path");
            Err(ClipboardError("OpenClipboard failed".into()))
        }

        fn write_file(&self, _path: &Path) -> Result<(), ClipboardError> {
            self.log.push("write_file");
            Err(ClipboardError("OpenClipboard failed".into()))
        }
    }

    /// Point 3: a refused clipboard keeps the written file for the widget and the pile.
    #[test]
    fn commit_outcome_keeps_the_file_when_only_the_clipboard_refused() {
        let path = PathBuf::from("capture-1-2.png");
        assert_eq!(commit_outcome(&Ok(path.clone())), (Some(path.clone()), None));
        let refused = Err(CommitError {
            failure: CopyFailure::ClipboardRefused,
            written: Some(path.clone()),
            detail: "OpenClipboard failed".into(),
        });
        assert_eq!(
            commit_outcome(&refused),
            (Some(path), Some(CopyFailure::ClipboardRefused)),
            "the file exists: the capture is kept, its copy failure told"
        );
        let unwritten = Err(CommitError {
            failure: CopyFailure::WriteFailed,
            written: None,
            detail: "disk full".into(),
        });
        assert_eq!(
            commit_outcome(&unwritten),
            (None, Some(CopyFailure::WriteFailed))
        );
    }

    /// A commit answers with the copy failure code: `clipboard_refused` when the file is written,
    /// `write_failed` when it is not — never « write failed » for a posed capture.
    #[test]
    fn commit_reply_tells_a_refused_clipboard_from_a_failed_write() {
        let path = PathBuf::from("capture-1-2.png");
        assert_eq!(commit_reply(&Ok(path.clone())), Ok(path.clone()));
        let refused = Err(CommitError {
            failure: CopyFailure::ClipboardRefused,
            written: Some(path),
            detail: "OpenClipboard failed".into(),
        });
        assert_eq!(commit_reply(&refused), Err("clipboard_refused".to_string()));
        let unwritten = Err(CommitError {
            failure: CopyFailure::WriteFailed,
            written: None,
            detail: "disk full".into(),
        });
        assert_eq!(commit_reply(&unwritten), Err("write_failed".to_string()));
    }

    /// Point 3, wiring: the commit tail stores the shot and the failure from `commit_outcome`.
    #[test]
    fn commit_resolved_keeps_the_shot_through_commit_outcome() {
        let body = fn_block(prod_source(), "commit_resolved");
        let outcome = body
            .find("commit_outcome(&result)")
            .unwrap_or_else(|| panic!("commit_resolved must read commit_outcome:\n{body}"));
        let push = body.find("crate::stack::push").expect("stack push");
        let committed = body.find("Some(CommittedShot").expect("committed shot");
        assert!(outcome < push && outcome < committed, "{body}");
        assert!(
            body.contains("state.failure.lock()"),
            "commit_resolved must store the copy failure:\n{body}"
        );
        let snapshot = fn_block(prod_source(), "widget_snapshot");
        assert!(snapshot.contains("snapshot_of("), "{snapshot}");
    }

    /// Release bench 2026-11-11: `commit_fullscreen` rejected « write failed » when only the
    /// clipboard refused, the capture being posed. The commit tail answers with the copy failure
    /// code of `commit_reply`, never by folding a `CommitError` into a write failure.
    #[test]
    fn commit_resolved_answers_with_the_copy_failure_code() {
        let body = fn_block(prod_source(), "commit_resolved");
        assert!(
            body.contains("finish(app, commit_reply(&result))"),
            "commit_resolved must answer through commit_reply:\n{body}"
        );
        assert!(
            !body.contains("OrchestrateError::from"),
            "a CommitError must not be folded into « write failed »:\n{body}"
        );
        let finish = fn_block(prod_source(), "finish");
        assert!(
            finish.contains("CopyFailure::ClipboardRefused.code()"),
            "finish must not log « write failed » for a capture that was written:\n{finish}"
        );
        // Durci après revue : la polarité de la ligne de console, et le code porté par
        // `session-error` et par la réponse — pas seulement la présence d'un nom.
        let compact: String = finish.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            compact.contains(
                r#"if reason != CopyFailure::ClipboardRefused.code() { eprintln!("write failed"); }"#
            ),
            "the console line is written only when the file was not:\n{finish}"
        );
        assert!(
            compact.contains("SessionError { message: reason.clone(), }"),
            "session-error must carry the same code as the reply:\n{finish}"
        );
        // `Err(reason)` est aussi le motif du bras : seule la fin du corps dit la réponse.
        assert!(
            compact.ends_with("Err(reason) } } }"),
            "finish must answer with the code it was given:\n{finish}"
        );
    }

    /// Point 3: the widget is told which failure, and only a failed write cuts the file off.
    #[test]
    fn widget_snapshot_carries_the_failure_code() {
        let path = Some("capture-1-2.png".to_string());
        let copied = snapshot_of(path.clone(), None, None);
        assert_eq!((copied.error, copied.failure), (false, None));
        let refused = snapshot_of(path, None, Some(CopyFailure::ClipboardRefused));
        assert_eq!(
            (refused.error, refused.failure),
            (false, Some("clipboard_refused")),
            "a refused clipboard leaves a usable file"
        );
        let unwritten = snapshot_of(None, None, Some(CopyFailure::WriteFailed));
        assert_eq!((unwritten.error, unwritten.failure), (true, Some("write_failed")));
    }

    /// Point 4: widget Copier names its failure.
    #[test]
    fn recopy_committed_names_its_failure() {
        let log = CallLog::new();
        let ok = MockClipboard {
            log: Arc::clone(&log),
        };
        assert_eq!(recopy_committed(None, &ok), Err("write_failed".to_string()));
        let shot = CommittedShot {
            path: PathBuf::from("capture-1-2.png"),
            frame: sample_frame(),
            scale: 1.0,
            thumb: None,
        };
        assert_eq!(recopy_committed(Some(&shot), &ok), Ok(()));
        let refusing = RefusingClipboard {
            log: Arc::clone(&log),
        };
        assert_eq!(
            recopy_committed(Some(&shot), &refusing),
            Err("clipboard_refused".to_string())
        );
    }

    /// Point 4: editor Copier / Terminé — written then refused, or never written; a body the
    /// decoder refuses leaves no file.
    #[test]
    fn copy_annotated_png_tells_a_refused_clipboard_from_a_failed_write() {
        let root = std::env::temp_dir().join(format!(
            "novashot-copy-fail-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let png = novashot_windows::encode_png(&sample_frame()).expect("encode");

        let log = CallLog::new();
        let refusing = RefusingClipboard {
            log: Arc::clone(&log),
        };
        let dest = root.join("refused");
        assert_eq!(
            copy_annotated_png(&png, &dest, &refusing),
            Err("clipboard_refused".to_string())
        );
        let written: Vec<_> = std::fs::read_dir(&dest).unwrap().collect();
        assert_eq!(written.len(), 1, "the file is written before the clipboard refuses");

        let blocker = root.join("not-a-dir");
        std::fs::write(&blocker, b"file").unwrap();
        let log = CallLog::new();
        let ok = MockClipboard {
            log: Arc::clone(&log),
        };
        assert_eq!(
            copy_annotated_png(&png, &blocker.join("sub"), &ok),
            Err("write_failed".to_string())
        );
        assert!(log.names().is_empty(), "a failed write never reaches the clipboard");

        let dest = root.join("refused-body");
        let err = copy_annotated_png(b"not a png", &dest, &ok).expect_err("not a png");
        assert!(err != "write_failed" && err != "clipboard_refused", "{err}");
        assert!(
            !dest.exists() || std::fs::read_dir(&dest).unwrap().next().is_none(),
            "a refused body leaves no file"
        );
        assert!(log.names().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Point 6: the raw body of an editor gesture is held to the byte bound.
    #[test]
    fn raw_png_checks_the_byte_bound() {
        let body = fn_block(prod_source(), "raw_png");
        assert!(
            body.contains("check_encoded_len("),
            "raw_png must check the byte bound before anything else:\n{body}"
        );
        assert!(body.contains("DecodeBounds::PRODUCT"), "{body}");
    }

    // ---- Machine à états de la session ----

    impl SessionMachine {
        /// A machine already in `phase`, its journal empty.
        fn at(phase: SessionPhase) -> Self {
            Self {
                phase,
                journal: std::collections::VecDeque::new(),
            }
        }
    }

    /// Rank of `phase` in [`SESSION_PHASES`]. No wildcard: a sixth phase fails to compile here
    /// until it is placed in the constant the guards sweep.
    fn phase_rank(phase: SessionPhase) -> usize {
        match phase {
            SessionPhase::Idle => 0,
            SessionPhase::Freezing => 1,
            SessionPhase::Selecting => 2,
            SessionPhase::Committing => 3,
            SessionPhase::Closing => 4,
        }
    }

    /// Rank of `event` in [`SESSION_EVENTS`]. No wildcard, for the same reason.
    fn event_rank(event: SessionEvent) -> usize {
        match event {
            SessionEvent::Press => 0,
            SessionEvent::Shown => 1,
            SessionEvent::BeginFailed => 2,
            SessionEvent::Commit => 3,
            SessionEvent::Committed => 4,
            SessionEvent::Cancel => 5,
            SessionEvent::Closed => 6,
        }
    }

    /// The seven declared transitions, written by hand — never derived from `next_phase`.
    const DECLARED: [(SessionPhase, SessionEvent, SessionPhase); 7] = [
        (SessionPhase::Idle, SessionEvent::Press, SessionPhase::Freezing),
        (SessionPhase::Freezing, SessionEvent::Shown, SessionPhase::Selecting),
        (SessionPhase::Freezing, SessionEvent::BeginFailed, SessionPhase::Closing),
        (SessionPhase::Selecting, SessionEvent::Commit, SessionPhase::Committing),
        (SessionPhase::Selecting, SessionEvent::Cancel, SessionPhase::Closing),
        (SessionPhase::Committing, SessionEvent::Committed, SessionPhase::Closing),
        (SessionPhase::Closing, SessionEvent::Closed, SessionPhase::Idle),
    ];

    /// Point 1 — the table swept over the closed lists: 7 couples accepted, the 28 others
    /// refused with the phase left where it was.
    #[test]
    fn the_session_table_accepts_exactly_the_seven_declared_transitions() {
        assert_eq!(SESSION_PHASES.len(), 5, "phase floor");
        assert_eq!(SESSION_EVENTS.len(), 7, "event floor");
        for (index, phase) in SESSION_PHASES.iter().enumerate() {
            assert_eq!(phase_rank(*phase), index, "{phase:?} out of place in SESSION_PHASES");
        }
        for (index, event) in SESSION_EVENTS.iter().enumerate() {
            assert_eq!(event_rank(*event), index, "{event:?} out of place in SESSION_EVENTS");
        }
        let mut swept = 0;
        let mut accepted = 0;
        for from in SESSION_PHASES {
            for event in SESSION_EVENTS {
                swept += 1;
                let declared = DECLARED
                    .iter()
                    .find(|(f, e, _)| *f == from && *e == event)
                    .map(|(_, _, to)| *to);
                assert_eq!(
                    next_phase(from, event),
                    declared,
                    "{event:?} from {from:?}: the table must say {declared:?}"
                );
                let mut machine = SessionMachine::at(from);
                let traced = machine.fire(event);
                assert_eq!(
                    traced,
                    PhaseStep {
                        from,
                        event,
                        to: declared
                    },
                    "{event:?} from {from:?} traced wrong"
                );
                match declared {
                    Some(to) => {
                        accepted += 1;
                        assert_eq!(machine.phase(), to, "{event:?} from {from:?} must land on {to:?}");
                    }
                    None => assert_eq!(
                        machine.phase(),
                        from,
                        "refused {event:?} must leave {from:?} untouched"
                    ),
                }
            }
        }
        assert_eq!(swept, 35, "5 phases × 7 events");
        assert_eq!(accepted, 7, "exactly the declared transitions are accepted");
    }

    /// Point 2 — double press: while freezing and while selecting, a press opens nothing.
    #[test]
    fn a_second_press_never_opens_a_second_session() {
        for phase in [SessionPhase::Freezing, SessionPhase::Selecting] {
            let mut machine = SessionMachine::at(phase);
            let traced = machine.fire(SessionEvent::Press);
            assert_eq!(traced.to, None, "a press during {phase:?} must be refused");
            assert_eq!(machine.phase(), phase, "a refused press leaves {phase:?} as it was");
            assert_eq!(
                machine.journal(),
                vec![traced],
                "the refused press during {phase:?} is traced"
            );
        }
    }

    /// Point 3 — a press during the validation and during its teardown is refused; once the
    /// teardown is done, the next press opens a session.
    #[test]
    fn a_press_during_the_validation_waits_for_its_end() {
        let mut machine = SessionMachine::at(SessionPhase::Selecting);
        assert_eq!(machine.fire(SessionEvent::Commit).to, Some(SessionPhase::Committing));
        assert_eq!(
            machine.fire(SessionEvent::Press).to,
            None,
            "a press while writing and copying is refused"
        );
        assert_eq!(machine.fire(SessionEvent::Committed).to, Some(SessionPhase::Closing));
        assert_eq!(
            machine.fire(SessionEvent::Press).to,
            None,
            "a press while the overlays, the widget and the editor are torn down is refused"
        );
        assert_eq!(machine.fire(SessionEvent::Closed).to, Some(SessionPhase::Idle));
        assert_eq!(
            machine.fire(SessionEvent::Press).to,
            Some(SessionPhase::Freezing),
            "the teardown done, the next press opens a session"
        );
    }

    /// Point 4 — only the first exit of a selection is served.
    #[test]
    fn only_the_first_exit_of_a_selection_is_served() {
        let pairs = [
            (SessionEvent::Commit, SessionEvent::Commit),
            (SessionEvent::Commit, SessionEvent::Cancel),
            (SessionEvent::Cancel, SessionEvent::Commit),
            (SessionEvent::Cancel, SessionEvent::Cancel),
        ];
        for (first, second) in pairs {
            let mut machine = SessionMachine::at(SessionPhase::Selecting);
            assert!(machine.fire(first).to.is_some(), "{first:?} ends the selection");
            let after_first = machine.phase();
            assert_eq!(
                machine.fire(second).to,
                None,
                "{second:?} after {first:?} must be refused"
            );
            assert_eq!(machine.phase(), after_first, "{second:?} after {first:?} changed nothing");
        }
    }

    /// Point 5 — eight presses at once on the production lock: one session, seven refusals.
    #[test]
    fn simultaneous_presses_open_exactly_one_session() {
        let machine = Arc::new(Mutex::new(SessionMachine::new()));
        let barrier = Arc::new(std::sync::Barrier::new(8));
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let machine = Arc::clone(&machine);
                let barrier = Arc::clone(&barrier);
                std::thread::spawn(move || {
                    barrier.wait();
                    fire_on(&machine, SessionEvent::Press)
                })
            })
            .collect();
        let steps: Vec<PhaseStep> = handles
            .into_iter()
            .map(|handle| handle.join().expect("press thread"))
            .collect();
        let opened = steps.iter().filter(|traced| traced.to.is_some()).count();
        assert_eq!(opened, 1, "exactly one press opens the session: {steps:?}");
        let machine = machine.lock().expect("machine");
        assert_eq!(machine.phase(), SessionPhase::Freezing);
        assert_eq!(machine.journal().len(), 8, "every press is traced");
    }

    /// Point 6 — the journal keeps the newest 32 steps, swept around the bound; a step carries
    /// phases and the event, nothing else.
    #[test]
    fn the_phase_journal_keeps_the_last_thirty_two_steps() {
        assert_eq!(PHASE_JOURNAL_LEN, 32);
        // Sept pas tous distincts, acceptés et refusés mêlés : l'ordre se lit dans le journal.
        let cycle = [
            SessionEvent::Press,
            SessionEvent::Press,
            SessionEvent::Shown,
            SessionEvent::Cancel,
            SessionEvent::Commit,
            SessionEvent::Closed,
            SessionEvent::Committed,
        ];
        for fired in [0usize, 1, 31, 32, 33, 100] {
            let mut machine = SessionMachine::new();
            let mut all = Vec::new();
            for index in 0..fired {
                all.push(machine.fire(cycle[index % cycle.len()]));
            }
            let kept = fired.min(32);
            assert_eq!(machine.journal().len(), kept, "{fired} steps fired");
            assert_eq!(
                machine.journal(),
                all[fired - kept..].to_vec(),
                "{fired} steps fired: the newest {kept} are kept, oldest first"
            );
        }
        let traced = SessionMachine::new().fire(SessionEvent::Press);
        let value = serde_json::to_value(traced).expect("serialize");
        let mut keys: Vec<&str> = value
            .as_object()
            .expect("object")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(keys, vec!["event", "from", "to"], "a traced step names phases only");
        assert_eq!(
            value,
            serde_json::json!({"from": "idle", "event": "press", "to": "freezing"})
        );
    }

    /// Point 7 — the end of a session is fired even when the teardown panics.
    #[test]
    fn the_end_of_session_runs_even_when_the_teardown_panics() {
        use std::sync::atomic::AtomicBool;
        let ran = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&ran);
        let outcome = std::panic::catch_unwind(move || {
            let _end = OnDrop::new(move || flag.store(true, Ordering::SeqCst));
            panic!("teardown failed");
        });
        assert!(outcome.is_err(), "the teardown did panic");
        assert!(ran.load(Ordering::SeqCst), "the end of session ran on the unwinding");

        let ran = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&ran);
        {
            let _end = OnDrop::new(move || flag.store(true, Ordering::SeqCst));
        }
        assert!(ran.load(Ordering::SeqCst), "the end of session ran on the normal path");
    }

    /// Point 8 — only the two teardowns that end a session fire `Closed`.
    #[test]
    fn only_session_teardowns_fire_closed() {
        let bounds = OverlayBounds {
            x: 0,
            y: 0,
            width: 256,
            height: 160,
        };
        let jobs = [
            (
                AfterIpc::Commit {
                    bounds,
                    actions: crate::prefs::AfterCapture {
                        widget: true,
                        open_editor: true,
                    },
                },
                true,
            ),
            (AfterIpc::AbortOverlay, true),
            (AfterIpc::CloseWidget, false),
            (
                AfterIpc::CloseEditor {
                    label: "editor-0".into(),
                },
                false,
            ),
        ];
        for (job, ends) in &jobs {
            let name = match job {
                AfterIpc::Commit { .. } => "Commit",
                AfterIpc::AbortOverlay => "AbortOverlay",
                AfterIpc::CloseWidget => "CloseWidget",
                AfterIpc::CloseEditor { .. } => "CloseEditor",
            };
            assert_eq!(ends_session(job), *ends, "{name} ends a session: {ends}");
        }
    }

    /// Producers of `event` in production: (function, number of `step` calls firing it).
    /// Written by hand, no wildcard: a new event must be given its producers here.
    fn producers(event: SessionEvent) -> &'static [(&'static str, usize)] {
        match event {
            SessionEvent::Press => &[("begin", 1)],
            SessionEvent::Shown => &[("begin", 1)],
            SessionEvent::BeginFailed => &[("fail_begin", 1)],
            SessionEvent::Commit => &[
                ("commit_zone", 1),
                ("commit_fullscreen", 1),
                ("commit_window", 1),
            ],
            SessionEvent::Committed => &[("finish", 1)],
            SessionEvent::Cancel => &[("abort", 1)],
            SessionEvent::Closed => &[("schedule_after_ipc", 1)],
        }
    }

    /// Point 9 — every event has its declared producers, and no other site fires it.
    #[test]
    fn every_session_event_has_its_declared_producers() {
        let prod = prod_source();
        let mut sites = 0;
        for event in SESSION_EVENTS {
            let call = format!("SessionEvent::{event:?})");
            let mut expected = 0;
            for (name, count) in producers(event) {
                assert_eq!(
                    fn_block(prod, name).matches(call.as_str()).count(),
                    *count,
                    "{name} must fire {event:?} {count} time(s)"
                );
                expected += count;
            }
            assert_eq!(
                prod.matches(call.as_str()).count(),
                expected,
                "{event:?} is fired only by its declared producers"
            );
            sites += expected;
        }
        assert_eq!(sites, 9, "nine production sites fire the seven events");
    }

    /// The body of `fn name`, from just after its opening brace, trimmed.
    fn body_head<'a>(src: &'a str, name: &str) -> &'a str {
        let block = fn_block(src, name);
        let brace = block.find('{').expect("opening brace");
        block[brace + 1..].trim_start()
    }

    /// Point 10 — every gesture claims its transition before it acts, and a refusal returns.
    #[test]
    fn each_gesture_claims_its_transition_before_acting() {
        let prod = prod_source();
        let begin = body_head(prod, "begin");
        assert!(
            begin.starts_with("if !step(app, SessionEvent::Press) {"),
            "begin must claim the press before anything else:\n{begin}"
        );
        let refused = &begin[..begin.find('}').expect("refusal block")];
        assert!(
            refused.contains("return Ok(());"),
            "a refused press returns at once:\n{refused}"
        );
        let claim = begin.find("SessionEvent::Press").expect("press claim");
        for later in [
            "purge::tick",
            "remember_foreground",
            "monitor_placements",
            "freeze_all_then_show",
        ] {
            let at = begin
                .find(later)
                .unwrap_or_else(|| panic!("begin must call {later}"));
            assert!(claim < at, "the press is claimed before {later}");
        }
        assert_eq!(
            begin.matches("fail_begin(app)").count(),
            2,
            "both failures of begin (screens, freeze) leave through fail_begin:\n{begin}"
        );
        assert!(
            !begin.contains("leave_session(") && !begin.contains("AfterIpc::AbortOverlay"),
            "begin never ends a session behind fail_begin's back:\n{begin}"
        );
        let fail = fn_block(prod, "fail_begin");
        let failed = fail.find("SessionEvent::BeginFailed").expect("BeginFailed");
        let teardown = fail.find("schedule_after_ipc").expect("teardown");
        assert!(failed < teardown, "BeginFailed precedes the teardown that fires Closed");
        for (name, event) in [
            ("commit_zone", "Commit"),
            ("commit_fullscreen", "Commit"),
            ("commit_window", "Commit"),
            ("abort", "Cancel"),
        ] {
            let head = body_head(prod, name);
            let claim = format!("if !step(app, SessionEvent::{event}) {{");
            assert!(
                head.starts_with(&claim),
                "{name} must claim {event} before anything else:\n{head}"
            );
            let refused = &head[..head.find('}').expect("refusal block")];
            assert!(
                refused.contains("return Err(NO_SELECTION.into());"),
                "a refused {name} answers no selection and does nothing else:\n{refused}"
            );
        }
        let finish = fn_block(prod, "finish");
        let committed = finish.find("SessionEvent::Committed").expect("Committed");
        let teardown = finish.find("schedule_after_ipc").expect("teardown");
        assert!(
            committed < teardown,
            "Committed precedes the teardown that fires Closed:\n{finish}"
        );
        let schedule = fn_block(prod, "schedule_after_ipc");
        let guard = schedule.find("OnDrop::new(").expect("end-of-session guard");
        let sleep = schedule.find("thread::sleep").expect("teardown delay");
        assert!(
            guard < sleep,
            "the end-of-session guard is armed before anything that may fail:\n{schedule}"
        );
        assert!(schedule.contains("ends_session(&job)"), "{schedule}");
    }

    /// Point 11 — the phase lock is held for the table only; `step` emits after it.
    #[test]
    fn the_phase_lock_is_never_held_across_an_emit() {
        let prod = prod_source();
        let fire = fn_block(prod, "fire_on");
        assert!(!fire.contains("emit"), "fire_on emits nothing under the lock:\n{fire}");
        assert!(!fire.contains("app"), "fire_on touches no webview:\n{fire}");
        let body = fn_block(prod, "step");
        assert!(!body.contains(".lock()"), "step takes no lock of its own:\n{body}");
        let fired = body.find("fire_on(").expect("step fires on the machine");
        let emitted = body.find("emit(SESSION_PHASE_EVENT").expect("step traces");
        assert!(fired < emitted, "the trace is emitted once the lock is released");
        assert!(
            body.contains("traced.to.is_some()"),
            "step answers whether the transition was accepted:\n{body}"
        );
        let fire_method = fn_block(prod, "fire");
        assert!(
            fire_method.contains("self.journal.push_back("),
            "every step is journaled:\n{fire_method}"
        );
    }
}
