//! Persistent capture sessions of the screens: the POLICY, portable, behind a seam.
//!
//! La session WGC persistante (perf-gel-chaud, lot 3) se décide ici : réconciliation contre la
//! topologie ([`session_diff`]), attente bornée d'une première image, image rendue à l'appui —
//! sans toucher une API d'OS. La plateforme ne fournit, par la couture [`FeedSource`] /
//! [`Feed`], que l'ouverture de la session d'un écran et ce qu'une session ouverte donne. Le
//! natif (`wgc.rs`) les sert par Windows Graphics Capture ; les tests, par un double, sans
//! bureau, sous une horloge injectée ([`Clock`]).
//!
//! **Une session ne sert que si sa vie est établie.** Une session
//! persistante peut mourir sans que l'app le voie : le système ferme l'élément capturé (écran
//! débranché, topologie refaite), le périphérique D3D est perdu (pilote, TDR, adaptateur), ou
//! la session se tait. Une session est **prouvée vivante** quand elle n'est pas fermée, qu'elle
//! dessine dans le périphérique courant, et que son dernier signe de vie (image arrivée, ou
//! ouverture) date de [`SILENCE_LIMIT`] au plus. L'image servie à un appui est alors :
//!
//! - session prouvée vivante (chemin chaud) : l'image arrivée en dernier et pas encore servie ;
//!   sinon la dernière servie ; sinon, pour une session qui n'a encore rien livré, au plus
//!   `hot_wait` d'attente — jamais d'attente fixe quand une image existe ;
//! - sinon la session est **rouverte** sous une échéance de [`ARM_WAIT`] : l'image servie est
//!   celle de la session neuve, jamais la dernière d'une session morte ; sans image neuve dans
//!   l'échéance, l'appui échoue (`capture_failed`).
//!
//! La réouverture n'a jamais lieu dans le gestionnaire de l'événement qui signale la mort. Elle
//! a lieu d'abord **en arrière-plan** ([`LiveSessions::refresh`], une passe toutes les
//! [`REFRESH_TICK`] sur un fil à elle) : une session fermée, sur un périphérique perdu, ou
//! muette depuis [`REFRESH_AFTER`] — en deçà du filet de [`SILENCE_LIMIT`] — est rouverte avant
//! qu'un appui ait à le payer. Au plus une tentative par écran toutes les [`REFRESH_AFTER`],
//! réussie ou non ; un écran qui change n'est jamais rouvert. La session neuve ne remplace la
//! jugée que si elle a livré une image et que la jugée est toujours en place ; la passe n'ouvre
//! rien pendant un appui et ne tient aucun verrou pendant qu'elle ouvre. À défaut (passe ratée
//! ou en retard), l'appui rouvre lui-même, comme avant. Le gel capture les N écrans en
//! parallèle : chaque fil rouvre son écran, et un périphérique perdu n'est renouvelé qu'une
//! fois (`renew_device` compare la génération).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use novashot_core::{CaptureError, Frame, MonitorId};

/// Longest wait for a first non-black image when a session is opened.
pub(crate) const ARM_WAIT: Duration = Duration::from_millis(800);

/// Longest silence after which a session is reopened before it is served.
///
/// Tranché à 5 s : WGC n'émet une image que sur un changement, et le curseur n'est pas capturé
/// — le silence ne distingue donc pas un écran immobile d'une session morte. Un faux « vivant »
/// est une capture fausse (refusée), un faux « mort » une réouverture (acceptée : un appui plus
/// lent). Les morts signalées (fermeture, périphérique perdu) n'attendent pas ce délai.
pub(crate) const SILENCE_LIMIT: Duration = Duration::from_secs(5);

/// Period of the background pass over the sessions ([`LiveSessions::refresh`]).
pub(crate) const REFRESH_TICK: Duration = Duration::from_millis(250);

/// Silence after which the background pass reopens a session, and the shortest gap between two
/// of its attempts on one screen.
///
/// Tranché à 4 s : une seconde avant le filet de [`SILENCE_LIMIT`], la passe (toutes les
/// [`REFRESH_TICK`]) lance la réouverture au plus tard à 4,25 s — la session neuve est prête
/// avant que l'appui n'ait à rouvrir. Coût borné : une réouverture par écran immobile toutes
/// les 4 s au plus.
pub(crate) const REFRESH_AFTER: Duration = Duration::from_secs(4);

/// The time the policy reads. Production: the monotonic clock; tests: a hand-driven one.
pub(crate) trait Clock: Send + Sync {
    fn now(&self) -> Instant;
}

/// The monotonic clock of the process.
pub(crate) struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
}

/// Id + physical size: a resize is a new session, a same triple is a keep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TopologyKey {
    pub id: u32,
    pub width: u32,
    pub height: u32,
}

/// What `arm` must open, close and reuse for one reconcile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SessionDiff {
    pub create: Vec<TopologyKey>,
    pub close: Vec<TopologyKey>,
    pub keep: Vec<TopologyKey>,
}

/// Diff the armed set against the listed placements (id / size / count).
pub(crate) fn session_diff(armed: &[TopologyKey], wanted: &[TopologyKey]) -> SessionDiff {
    let mut create = Vec::new();
    let mut close = Vec::new();
    let mut keep = Vec::new();
    for key in wanted {
        if armed.contains(key) {
            keep.push(*key);
        } else {
            create.push(*key);
        }
    }
    for have in armed {
        if !wanted.contains(have) {
            close.push(*have);
        }
    }
    SessionDiff {
        create,
        close,
        keep,
    }
}

/// What the platform's frame handler hands over, and the facts that tell whether the session
/// still lives. Generic over the platform frame `P`: dropping a `P` gives it back to its pool.
pub(crate) struct Mailbox<P> {
    clock: Arc<dyn Clock>,
    state: Mutex<MailState<P>>,
    arrived: Condvar,
    closed: AtomicBool,
}

struct MailState<P> {
    pending: Option<P>,
    /// When the last arrival was kept, or when the mailbox was opened.
    last_sign: Instant,
}

impl<P> Mailbox<P> {
    /// An empty mailbox: its opening is its first sign of life.
    pub(crate) fn new(clock: Arc<dyn Clock>) -> Mailbox<P> {
        let opened = clock.now();
        Mailbox {
            clock,
            state: Mutex::new(MailState {
                pending: None,
                last_sign: opened,
            }),
            arrived: Condvar::new(),
            closed: AtomicBool::new(false),
        }
    }

    fn state(&self) -> MutexGuard<'_, MailState<P>> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Handler side: one more arrival, kept whether or not someone waits. The arrival it
    /// replaces goes back to its pool (dropped, out of the lock).
    pub(crate) fn arrive(&self, item: P) {
        let replaced = {
            let mut state = self.state();
            state.last_sign = self.clock.now();
            state.pending.replace(item)
        };
        self.arrived.notify_all();
        drop(replaced);
    }

    /// Takes the pending arrival, waiting for one until `deadline` (read on the injected clock;
    /// the wait itself runs on the monotonic clock). `None` once the deadline has passed.
    pub(crate) fn take(&self, deadline: Instant) -> Option<P> {
        let budget = deadline.saturating_duration_since(self.clock.now());
        let until = Instant::now() + budget;
        let mut state = self.state();
        loop {
            if let Some(item) = state.pending.take() {
                return Some(item);
            }
            let now = Instant::now();
            if now >= until {
                return None;
            }
            state = self
                .arrived
                .wait_timeout(state, until - now)
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .0;
        }
    }

    /// Drops the pending arrival, if any (the session is closing).
    pub(crate) fn discard(&self) {
        let dropped = self.state().pending.take();
        drop(dropped);
    }

    /// Handler side: the platform closed what this session captures.
    pub(crate) fn mark_closed(&self) {
        self.closed.store(true, Ordering::Release);
    }

    /// Whether the platform closed what this session captures.
    pub(crate) fn closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    /// The newest sign of life: the last arrival kept, else the opening.
    pub(crate) fn last_sign(&self) -> Instant {
        self.state().last_sign
    }
}

/// One open capture session of one screen, as the policy sees it.
pub(crate) trait Feed: Send + Sync {
    /// The newest arrival not taken yet, converted — waiting for one until `deadline`.
    fn take(&self, deadline: Instant) -> Option<Result<Frame, CaptureError>>;

    /// Whether the platform closed what this session captures (WGC : `GraphicsCaptureItem.Closed`).
    fn closed(&self) -> bool;

    /// When the last image arrived, or when the session was opened if none did.
    fn last_sign(&self) -> Instant;
}

/// What opens the sessions (WGC in production, a stand-in in tests).
pub(crate) trait FeedSource: Send + Sync {
    type Feed: Feed;

    /// Opens and starts the session of the screen `key` on the current device — no wait.
    fn open_feed(&self, key: TopologyKey) -> Result<Self::Feed, CaptureError>;

    /// The generation of the device the sessions draw into; every renewal starts a new one.
    fn generation(&self) -> u64;

    /// Whether the current device was lost (WGC : `GetDeviceRemovedReason` en échec).
    fn device_lost(&self) -> bool;

    /// Drops the device of `generation` if it is still the current one: the next opening
    /// creates a new device. A stale `generation` is a no-op, so concurrent callers renew once.
    fn renew_device(&self, generation: u64);
}

/// One open session and the last image it gave.
struct Entry<F> {
    key: TopologyKey,
    generation: u64,
    feed: F,
    last: Mutex<Option<Frame>>,
}

impl<F: Feed> Entry<F> {
    fn new(key: TopologyKey, generation: u64, feed: F) -> Entry<F> {
        Entry {
            key,
            generation,
            feed,
            last: Mutex::new(None),
        }
    }

    fn last(&self) -> MutexGuard<'_, Option<Frame>> {
        self.last
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Takes the images of the session until a non-black one, or `deadline`. A black last
    /// image is kept: a black screen exists.
    fn warm(&self, deadline: Instant, clock: &dyn Clock) -> Result<(), CaptureError> {
        while let Some(converted) = self.feed.take(deadline) {
            let image = converted?;
            let lit = image.luminance_mean() > 0.0;
            *self.last() = Some(image);
            if lit || clock.now() >= deadline {
                break;
            }
        }
        if self.last().is_some() {
            Ok(())
        } else {
            Err(capture_failed(format!(
                "monitor {} gave no image within {ARM_WAIT:?}",
                self.key.id
            )))
        }
    }

    /// The image of a session proven alive: the newest arrival, else the last served, else at
    /// most `hot_wait` for a first one. No wait while an image exists.
    fn serve(&self, hot_wait: Duration, clock: &dyn Clock) -> Result<Frame, CaptureError> {
        if let Some(converted) = self.feed.take(clock.now()) {
            let image = converted?;
            *self.last() = Some(image.clone());
            return Ok(image);
        }
        if let Some(image) = self.last().clone() {
            return Ok(image);
        }
        let image = self.feed.take(clock.now() + hot_wait).ok_or_else(|| {
            capture_failed(format!(
                "monitor {} gave no image within {hot_wait:?}",
                self.key.id
            ))
        })??;
        *self.last() = Some(image.clone());
        Ok(image)
    }
}

/// The explicit failure of a press: no image of the moment, and never one of a dead session.
fn capture_failed(detail: String) -> CaptureError {
    CaptureError(format!("capture_failed: {detail}"))
}

/// The persistent sessions of the screens, opened by `S`, judged on `clock`.
pub(crate) struct LiveSessions<S: FeedSource> {
    source: S,
    clock: Arc<dyn Clock>,
    sessions: Mutex<HashMap<u32, Arc<Entry<S::Feed>>>>,
    /// Presses in flight: the background pass opens nothing while one runs.
    pressing: AtomicUsize,
    /// When the background pass last tried to reopen each screen.
    attempts: Mutex<HashMap<u32, Instant>>,
}

/// One press in flight, counted for as long as it lives.
struct Press<'a>(&'a AtomicUsize);

impl<'a> Press<'a> {
    fn enter(pressing: &'a AtomicUsize) -> Press<'a> {
        pressing.fetch_add(1, Ordering::AcqRel);
        Press(pressing)
    }
}

impl Drop for Press<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

impl<S: FeedSource> LiveSessions<S> {
    /// No session open yet.
    pub(crate) fn new(source: S, clock: Arc<dyn Clock>) -> LiveSessions<S> {
        LiveSessions {
            source,
            clock,
            sessions: Mutex::new(HashMap::new()),
            pressing: AtomicUsize::new(0),
            attempts: Mutex::new(HashMap::new()),
        }
    }

    fn attempts(&self) -> MutexGuard<'_, HashMap<u32, Instant>> {
        self.attempts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn pressing(&self) -> bool {
        self.pressing.load(Ordering::Acquire) > 0
    }

    fn sessions(&self) -> MutexGuard<'_, HashMap<u32, Arc<Entry<S::Feed>>>> {
        self.sessions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The keys of the open sessions, sorted by id.
    #[cfg(test)]
    pub(crate) fn armed(&self) -> Vec<TopologyKey> {
        let mut keys: Vec<TopologyKey> = self.sessions().values().map(|entry| entry.key).collect();
        keys.sort_by_key(|key| key.id);
        keys
    }

    /// Renews the device if it was lost: every session drawn into it is then no longer proven
    /// alive, and reopens on the new one.
    fn renew_if_lost(&self) {
        let seen = self.source.generation();
        if self.source.device_lost() {
            self.source.renew_device(seen);
        }
    }

    /// Whether `entry` may be served without being reopened (see the module doc).
    fn proven(&self, entry: &Entry<S::Feed>) -> bool {
        entry.generation == self.source.generation()
            && !entry.feed.closed()
            && self
                .clock
                .now()
                .saturating_duration_since(entry.feed.last_sign())
                <= SILENCE_LIMIT
    }

    /// Reconciles the sessions against `wanted`: closes what left, keeps what stayed, opens
    /// what is new and waits for its first image.
    pub(crate) fn arm(&self, wanted: &[TopologyKey]) -> Result<(), CaptureError> {
        // Un périphérique perdu au changement de topologie ferait échouer l'ouverture des
        // sessions neuves : il est renouvelé ici aussi, pas seulement à l'appui.
        self.renew_if_lost();
        let create = {
            let mut sessions = self.sessions();
            let armed: Vec<TopologyKey> = sessions.values().map(|entry| entry.key).collect();
            let diff = session_diff(&armed, wanted);
            for key in &diff.close {
                sessions.remove(&key.id);
            }
            diff.create
        };
        // Écran par écran, chacun sous sa propre échéance ; le premier échec rend l'erreur et
        // n'arme aucune des sessions neuves (inchangé : l'armement suivant les rouvre).
        let generation = self.source.generation();
        let mut opened = Vec::with_capacity(create.len());
        for key in create {
            let entry = Arc::new(Entry::new(key, generation, self.source.open_feed(key)?));
            entry.warm(self.clock.now() + ARM_WAIT, &*self.clock)?;
            opened.push(entry);
        }
        let mut sessions = self.sessions();
        for entry in opened {
            sessions.insert(entry.key.id, entry);
        }
        Ok(())
    }

    /// The image of `monitor` at this press: from its session when that session is proven
    /// alive, else from a session reopened for it — never the last image of a dead one.
    /// `hot_wait` bounds the wait of a living session that never delivered.
    pub(crate) fn grab(&self, monitor: MonitorId, hot_wait: Duration) -> Result<Frame, CaptureError> {
        let _press = Press::enter(&self.pressing);
        self.renew_if_lost();
        let entry = self
            .sessions()
            .get(&monitor.0)
            .cloned()
            .ok_or_else(|| CaptureError(format!("monitor {} not armed", monitor.0)))?;
        if self.proven(&entry) {
            return entry.serve(hot_wait, &*self.clock);
        }
        self.revive(entry, hot_wait)
    }

    /// Closes `stale`, opens its screen again on the current device under one deadline of
    /// [`ARM_WAIT`], then serves the new session. The new session is kept even without an
    /// image: the next press judges it like any other.
    fn revive(&self, stale: Arc<Entry<S::Feed>>, hot_wait: Duration) -> Result<Frame, CaptureError> {
        let key = stale.key;
        {
            let mut sessions = self.sessions();
            if sessions
                .get(&key.id)
                .is_some_and(|current| Arc::ptr_eq(current, &stale))
            {
                sessions.remove(&key.id);
            }
        }
        // La session écartée se ferme (son `Drop`) hors du verrou, avant que la neuve s'ouvre.
        drop(stale);
        let generation = self.source.generation();
        let feed = self
            .source
            .open_feed(key)
            .map_err(|err| capture_failed(format!("monitor {} reopening: {}", key.id, err.0)))?;
        let entry = Arc::new(Entry::new(key, generation, feed));
        let warmed = entry.warm(self.clock.now() + ARM_WAIT, &*self.clock);
        self.sessions().insert(key.id, Arc::clone(&entry));
        warmed?;
        entry.serve(hot_wait, &*self.clock)
    }

    /// One background pass, run every [`REFRESH_TICK`] off the press: renews a lost device, then
    /// reopens each session that is due (see [`Self::due`]). Returns how many sessions it
    /// replaced. Opens nothing while a press is in flight.
    pub(crate) fn refresh(&self) -> usize {
        self.renew_if_lost();
        // Le verrou des sessions n'est tenu que le temps de les copier : juger une session lit
        // le périphérique, qu'une ouverture peut tenir le temps d'en créer un.
        let open: Vec<Arc<Entry<S::Feed>>> = self.sessions().values().cloned().collect();
        self.attempts()
            .retain(|id, _| open.iter().any(|entry| entry.key.id == *id));
        let due: Vec<Arc<Entry<S::Feed>>> =
            open.into_iter().filter(|entry| self.due(entry)).collect();
        let mut reopened = 0;
        for stale in due {
            // L'appui passe avant, y compris un appui commencé pendant la passe : la conversion
            // partage le contexte D3D avec le gel.
            if self.pressing() {
                break;
            }
            if self.reopen_in_background(stale) {
                reopened += 1;
            }
        }
        reopened
    }

    /// Whether the background pass reopens `entry` now: it will not stay proven alive (closed,
    /// drawn into a renewed device, or silent for [`REFRESH_AFTER`]), and its screen was not
    /// tried in the last [`REFRESH_AFTER`].
    fn due(&self, entry: &Entry<S::Feed>) -> bool {
        let now = self.clock.now();
        let fading = entry.generation != self.source.generation()
            || entry.feed.closed()
            || now.saturating_duration_since(entry.feed.last_sign()) >= REFRESH_AFTER;
        fading
            && self
                .attempts()
                .get(&entry.key.id)
                .map_or(true, |tried| now.saturating_duration_since(*tried) >= REFRESH_AFTER)
    }

    /// Opens `stale`'s screen again and puts the new session in its place — only if the new one
    /// gave an image, and only if `stale` is still the session in place (a press or an arming
    /// may have replaced it meanwhile). No lock is held while the session opens.
    fn reopen_in_background(&self, stale: Arc<Entry<S::Feed>>) -> bool {
        let key = stale.key;
        self.attempts().insert(key.id, self.clock.now());
        let generation = self.source.generation();
        let Ok(feed) = self.source.open_feed(key) else {
            return false;
        };
        let fresh = Arc::new(Entry::new(key, generation, feed));
        // Sans image, la session neuve ne remplace rien : la jugée, encore dans ses 5 s, sert
        // une image vraie ; au-delà, l'appui la rouvre lui-même.
        if fresh.warm(self.clock.now() + ARM_WAIT, &*self.clock).is_err() {
            return false;
        }
        let mut sessions = self.sessions();
        let in_place = sessions
            .get(&key.id)
            .is_some_and(|current| Arc::ptr_eq(current, &stale));
        if !in_place {
            drop(sessions);
            drop(fresh);
            return false;
        }
        let replaced = sessions.insert(key.id, fresh);
        drop(sessions);
        // L'ancienne session se ferme (son `Drop`) hors du verrou.
        drop(replaced);
        drop(stale);
        true
    }

    /// Reads the open feed of `monitor`, if it is armed (diagnostics and bench of the native
    /// half).
    pub(crate) fn feed_of<T>(&self, monitor: MonitorId, read: impl FnOnce(&S::Feed) -> T) -> Option<T> {
        let entry = self.sessions().get(&monitor.0).cloned()?;
        Some(read(&entry.feed))
    }
}

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;
