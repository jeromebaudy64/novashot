//! Tests of the session policy, on a simulated station: the platform (source, feeds, clock)
//! is a stand-in, the policy is the real one.

use super::*;

#[test]
fn session_diff_creates_only_the_new_monitor() {
    let armed = [
        TopologyKey {
            id: 11,
            width: 1920,
            height: 1080,
        },
        TopologyKey {
            id: 12,
            width: 5120,
            height: 1440,
        },
    ];
    let wanted = [
        armed[0],
        armed[1],
        TopologyKey {
            id: 13,
            width: 1920,
            height: 1080,
        },
    ];
    let diff = session_diff(&armed, &wanted);
    assert_eq!(
        diff.create,
        vec![TopologyKey {
            id: 13,
            width: 1920,
            height: 1080
        }]
    );
    assert_eq!(diff.keep, vec![armed[0], armed[1]]);
    assert!(diff.close.is_empty(), "nothing unplugged: {diff:?}");
}

#[test]
fn session_diff_recreates_a_resized_monitor_and_keeps_the_rest() {
    let armed = [
        TopologyKey {
            id: 11,
            width: 1920,
            height: 1080,
        },
        TopologyKey {
            id: 12,
            width: 5120,
            height: 1440,
        },
    ];
    let wanted = [
        armed[0],
        TopologyKey {
            id: 12,
            width: 3840,
            height: 1080,
        },
    ];
    let diff = session_diff(&armed, &wanted);
    assert_eq!(diff.close, vec![armed[1]]);
    assert_eq!(
        diff.create,
        vec![TopologyKey {
            id: 12,
            width: 3840,
            height: 1080
        }]
    );
    assert_eq!(diff.keep, vec![armed[0]]);
}

// ---- Station simulée -------------------------------------------------------------------------
//
// La frontière OS est simulée — l'horloge, l'ouverture d'une session, le périphérique — ; la
// politique et la boîte d'arrivée sont les vraies. Une image est un pixel dont la valeur dit
// d'où elle vient : `10` l'écran à l'armement, `20` l'écran du moment.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, AtomicUsize};

/// The bound the press gives the hot path in production (`wgc::grab_screen`).
const HOT: Duration = Duration::from_millis(50);

fn image(value: u8) -> Frame {
    Frame {
        width: 1,
        height: 1,
        rgba: vec![value, value, value, 255],
    }
}

fn value_of(frame: &Frame) -> u8 {
    frame.rgba[0]
}

fn key(id: u32) -> TopologyKey {
    TopologyKey {
        id,
        width: 1,
        height: 1,
    }
}

/// A clock that moves only when told to.
struct HandClock(Mutex<Instant>);

impl HandClock {
    fn new() -> Arc<HandClock> {
        Arc::new(HandClock(Mutex::new(Instant::now())))
    }

    fn advance(&self, by: Duration) {
        *self.0.lock().unwrap() += by;
    }
}

impl Clock for HandClock {
    fn now(&self) -> Instant {
        *self.0.lock().unwrap()
    }
}

/// One session the station opened, and every wait the policy asked of it.
struct Opened {
    id: u32,
    generation: u64,
    /// When the opening happened, on the hand clock.
    at: Instant,
    mailbox: Arc<Mailbox<Frame>>,
    waits: Arc<Mutex<Vec<Duration>>>,
}

/// A feed of the station: a real [`Mailbox`]; a wait that nothing ends runs to its deadline on
/// the hand clock, so no test sleeps.
struct StationFeed {
    clock: Arc<HandClock>,
    mailbox: Arc<Mailbox<Frame>>,
    waits: Arc<Mutex<Vec<Duration>>>,
    take_gate: Arc<Mutex<Option<Gate>>>,
}

/// Holds the next caller in place until the test releases it: `entered` says it arrived,
/// `release` lets it go.
struct Gate {
    entered: std::sync::mpsc::Sender<()>,
    release: std::sync::mpsc::Receiver<()>,
}

/// The test's ends of a [`Gate`]: wait for the caller, then release it.
struct GateHandle {
    entered: std::sync::mpsc::Receiver<()>,
    release: std::sync::mpsc::Sender<()>,
}

fn gate() -> (Gate, GateHandle) {
    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    (
        Gate {
            entered: entered_tx,
            release: release_rx,
        },
        GateHandle {
            entered: entered_rx,
            release: release_tx,
        },
    )
}

/// Stops at `slot`'s gate, if one is set (taken out of the slot first: the slot's lock is never
/// held while waiting).
fn pass_gate(slot: &Mutex<Option<Gate>>) {
    let held = slot.lock().unwrap().take();
    if let Some(held) = held {
        let _ = held.entered.send(());
        let _ = held.release.recv();
    }
}

impl Feed for StationFeed {
    fn take(&self, deadline: Instant) -> Option<Result<Frame, CaptureError>> {
        pass_gate(&self.take_gate);
        let now = self.clock.now();
        let wait = deadline.saturating_duration_since(now);
        self.waits.lock().unwrap().push(wait);
        if let Some(frame) = self.mailbox.take(now) {
            return Some(Ok(frame));
        }
        self.clock.advance(wait);
        None
    }

    fn closed(&self) -> bool {
        self.mailbox.closed()
    }

    fn last_sign(&self) -> Instant {
        self.mailbox.last_sign()
    }
}

/// The images that arrive right after `StartCapture`, per screen and per opening.
type Script<'a> = &'a [(u32, &'a [&'a [u8]])];

/// The simulated platform: what each opening of a screen delivers, the device, the log.
struct Station {
    clock: Arc<HandClock>,
    script: Mutex<HashMap<u32, VecDeque<Vec<u8>>>>,
    opened: Mutex<Vec<Opened>>,
    generation: AtomicU64,
    lost: AtomicBool,
    renewals: AtomicUsize,
    /// When set, the next `device_lost` check is followed at once by another screen's
    /// renewal — the interleaving of the parallel freeze, made deterministic.
    rival_renews_after_check: AtomicBool,
    /// When set, the next opening stops at this gate before it opens anything.
    open_gate: Mutex<Option<Gate>>,
    /// When set, the next take of any feed stops at this gate.
    take_gate: Arc<Mutex<Option<Gate>>>,
}

impl Station {
    fn new(clock: &Arc<HandClock>, script: Script<'_>) -> Station {
        Station {
            clock: Arc::clone(clock),
            script: Mutex::new(
                script
                    .iter()
                    .map(|(id, openings)| {
                        (*id, openings.iter().map(|images| images.to_vec()).collect())
                    })
                    .collect(),
            ),
            opened: Mutex::new(Vec::new()),
            generation: AtomicU64::new(0),
            lost: AtomicBool::new(false),
            renewals: AtomicUsize::new(0),
            rival_renews_after_check: AtomicBool::new(false),
            open_gate: Mutex::new(None),
            take_gate: Arc::new(Mutex::new(None)),
        }
    }

    fn lose_device(&self) {
        self.lost.store(true, Ordering::SeqCst);
    }

    /// How many times screen `id` was opened.
    fn opens(&self, id: u32) -> usize {
        self.opened
            .lock()
            .unwrap()
            .iter()
            .filter(|open| open.id == id)
            .count()
    }

    /// The mailbox of the newest opening of screen `id` — where its frame handler delivers.
    fn newest_mailbox(&self, id: u32) -> Arc<Mailbox<Frame>> {
        let opened = self.opened.lock().unwrap();
        let open = opened
            .iter()
            .rev()
            .find(|open| open.id == id)
            .expect("screen opened");
        Arc::clone(&open.mailbox)
    }

    /// Every wait asked of the newest opening of screen `id`.
    fn waits(&self, id: u32) -> Vec<Duration> {
        let opened = self.opened.lock().unwrap();
        let open = opened
            .iter()
            .rev()
            .find(|open| open.id == id)
            .expect("screen opened");
        let waits = open.waits.lock().unwrap().clone();
        waits
    }
}

impl FeedSource for Arc<Station> {
    type Feed = StationFeed;

    fn open_feed(&self, key: TopologyKey) -> Result<StationFeed, CaptureError> {
        pass_gate(&self.open_gate);
        if self.lost.load(Ordering::SeqCst) {
            return Err(CaptureError("device removed".into()));
        }
        let clock: Arc<dyn Clock> = self.clock.clone();
        let mailbox = Arc::new(Mailbox::new(clock));
        let images = self
            .script
            .lock()
            .unwrap()
            .get_mut(&key.id)
            .and_then(VecDeque::pop_front)
            .unwrap_or_default();
        for value in images {
            mailbox.arrive(image(value));
        }
        let waits = Arc::new(Mutex::new(Vec::new()));
        self.opened.lock().unwrap().push(Opened {
            id: key.id,
            generation: self.generation.load(Ordering::SeqCst),
            at: self.clock.now(),
            mailbox: Arc::clone(&mailbox),
            waits: Arc::clone(&waits),
        });
        Ok(StationFeed {
            clock: Arc::clone(&self.clock),
            mailbox,
            waits,
            take_gate: Arc::clone(&self.take_gate),
        })
    }

    fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    fn device_lost(&self) -> bool {
        let lost = self.lost.load(Ordering::SeqCst);
        if self.rival_renews_after_check.swap(false, Ordering::SeqCst) {
            // Un autre écran du gel a vu la même perte et renouvelle juste après ce contrôle.
            self.renew_device(self.generation.load(Ordering::SeqCst));
        }
        lost
    }

    fn renew_device(&self, generation: u64) {
        if self
            .generation
            .compare_exchange(
                generation,
                generation + 1,
                Ordering::SeqCst,
                Ordering::SeqCst,
            )
            .is_ok()
        {
            self.lost.store(false, Ordering::SeqCst);
            self.renewals.fetch_add(1, Ordering::SeqCst);
        }
    }
}

type Rig = (Arc<HandClock>, Arc<Station>, LiveSessions<Arc<Station>>);

fn station(script: Script<'_>) -> Rig {
    let clock = HandClock::new();
    let station = Arc::new(Station::new(&clock, script));
    let policy_clock: Arc<dyn Clock> = clock.clone();
    let live = LiveSessions::new(Arc::clone(&station), policy_clock);
    (clock, station, live)
}

// ---- Point 1 : la dernière image arrivée -------------------------------------------------------

/// Sur `main`, une image arrivée sans que personne n'attende était jetée dès que l'armement en
/// avait rendu une : un écran devenu immobile gelait l'image de l'armement, session vivante.
#[test]
fn a_living_session_serves_the_newest_arrival_not_the_arm_image() {
    let (clock, station, live) = station(&[(1, &[&[10]])]);
    live.arm(&[key(1)]).expect("arm");

    clock.advance(Duration::from_secs(1));
    station.newest_mailbox(1).arrive(image(20));
    clock.advance(Duration::from_secs(1));

    let served = live.grab(MonitorId(1), HOT).expect("living session");
    assert_eq!(
        value_of(&served),
        20,
        "the screen changed after the arming (20) and then stood still: the press must freeze \
         that newest arrival, never the arming image (10)"
    );
    assert_eq!(station.opens(1), 1, "a living session is served, not reopened");
}

/// Point 1b — la boîte garde l'arrivée la plus récente et rend la précédente à son pool, que
/// quelqu'un attende ou non.
#[test]
fn the_mailbox_keeps_the_newest_arrival_and_releases_the_previous() {
    struct Tracked(u8, Arc<Mutex<Vec<u8>>>);
    impl Drop for Tracked {
        fn drop(&mut self) {
            // Jamais de panique dans un `drop` : une assertion en échec empoisonne le verrou, et
            // une seconde panique pendant le déroulement avorterait tout le binaire de tests.
            self.1
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(self.0);
        }
    }
    let clock = HandClock::new();
    let released = Arc::new(Mutex::new(Vec::new()));
    let dyn_clock: Arc<dyn Clock> = clock.clone();
    let mailbox = Mailbox::new(dyn_clock);

    mailbox.arrive(Tracked(1, Arc::clone(&released)));
    let first = mailbox.take(clock.now()).expect("first arrival");
    assert_eq!(first.0, 1);
    drop(first);

    mailbox.arrive(Tracked(2, Arc::clone(&released)));
    mailbox.arrive(Tracked(3, Arc::clone(&released)));
    assert_eq!(
        *released.lock().unwrap(),
        vec![1, 2],
        "the arrival 3 replaces 2, which goes back to its pool; 3 stays pending"
    );
    let newest = mailbox.take(clock.now()).map(|tracked| tracked.0);
    assert_eq!(
        newest,
        Some(3),
        "an arrival nobody waited for is kept: the next press converts the newest one"
    );
}

// ---- Points 2–5 : une session morte n'est jamais servie ----------------------------------------

/// Point 2 — l'élément capturé fermé par le système (écran débranché, topologie refaite).
#[test]
fn a_closed_session_is_reopened_before_it_is_served() {
    let (_clock, station, live) = station(&[(1, &[&[10], &[20]])]);
    live.arm(&[key(1)]).expect("arm");

    station.newest_mailbox(1).mark_closed();

    let served = live.grab(MonitorId(1), HOT).expect("reopened session");
    assert_eq!(
        value_of(&served),
        20,
        "a closed session never delivers again: the press reopens it and freezes the screen of \
         the moment (20), not the last image of the dead session (10)"
    );
    assert_eq!(station.opens(1), 2, "one reopening");
}

/// Point 3 — le filet : une session muette au-delà de 5 s n'est plus servie sans preuve de
/// vie. Borne balayée de part et d'autre, valeurs absolues écrites à la main (pas dérivées de
/// la constante) : déplacer la borne fait rougir une ligne.
#[test]
fn silence_is_judged_against_a_five_second_limit() {
    let cases: [(Duration, bool); 6] = [
        (Duration::ZERO, false),
        (Duration::from_secs(4), false),
        (Duration::from_secs(5), false),
        (Duration::from_secs(5) + Duration::from_millis(1), true),
        (Duration::from_secs(6), true),
        (Duration::from_secs(18 * 3600), true),
    ];
    for (silence, reopened) in cases {
        let (clock, station, live) = station(&[(1, &[&[10], &[20]])]);
        live.arm(&[key(1)]).expect("arm");
        clock.advance(silence);

        let served = live.grab(MonitorId(1), HOT).expect("served");
        let observed = (value_of(&served), station.opens(1));
        if reopened {
            assert_eq!(
                observed,
                (20, 2),
                "silent for {silence:?}: beyond 5 s the session is not proven alive, it is \
                 reopened and the screen of the moment is frozen"
            );
        } else {
            assert_eq!(
                observed,
                (10, 1),
                "silent for {silence:?}: within 5 s the session is served hot (a still screen \
                 sends nothing)"
            );
        }
    }
}

/// Point 4 — rouverte, la session ne donne rien dans l'échéance : la capture échoue, elle ne
/// retombe jamais sur l'image de la session morte.
#[test]
fn a_reopened_session_without_an_image_fails_instead_of_serving_the_old_one() {
    let (_clock, station, live) = station(&[(1, &[&[10], &[]])]);
    live.arm(&[key(1)]).expect("arm");
    station.newest_mailbox(1).mark_closed();

    match live.grab(MonitorId(1), HOT) {
        Ok(frame) => panic!(
            "a reopened session that gave no image must fail, never serve {} (the dead \
             session's image)",
            value_of(&frame)
        ),
        Err(err) => assert!(
            err.0.starts_with("capture_failed"),
            "the failure is explicit and closed-coded: {err}"
        ),
    }
}

/// Point 5 — toute attente est bornée : réouverture sous une échéance de 800 ms, première image
/// du chemin chaud sous `hot_wait`.
#[test]
fn every_wait_is_bounded() {
    assert_eq!(
        ARM_WAIT,
        Duration::from_millis(800),
        "reopening waits at most 800 ms"
    );

    let (_clock, station, live) = station(&[(1, &[&[10], &[]])]);
    live.arm(&[key(1)]).expect("arm");
    station.newest_mailbox(1).mark_closed();

    assert!(live.grab(MonitorId(1), HOT).is_err(), "reopened without an image");
    assert_eq!(station.opens(1), 2, "the press reopened the closed session");
    let reopening = station.waits(1);
    assert_eq!(
        reopening.iter().max(),
        Some(&ARM_WAIT),
        "the reopening waits for its first image under one deadline of 800 ms: {reopening:?}"
    );

    // La session neuve vit (ouverte à l'instant, non fermée) sans avoir rien livré : l'appui
    // suivant l'attend au plus `hot_wait`, sans la rouvrir.
    let from = station.waits(1).len();
    assert!(live.grab(MonitorId(1), HOT).is_err(), "still no image");
    assert_eq!(station.opens(1), 2, "a session proven alive is not reopened");
    let hot = station.waits(1)[from..].to_vec();
    assert_eq!(
        hot.iter().max(),
        Some(&HOT),
        "a living session that never delivered waits at most hot_wait: {hot:?}"
    );
}

/// One frame period of a screen that keeps delivering.
const FRAME: Duration = Duration::from_millis(16);

/// Takes after which the dark feed gives up: far past any deadline, so a warm-up that ignores
/// its deadline is seen red, never left hanging.
const GIVE_UP: usize = 10_000;

/// A screen that delivers a black image every frame, forever (a black screen that changes).
struct DarkFeed {
    clock: Arc<HandClock>,
    takes: Arc<AtomicUsize>,
    closed: Arc<AtomicBool>,
}

impl Feed for DarkFeed {
    fn take(&self, _deadline: Instant) -> Option<Result<Frame, CaptureError>> {
        if self.takes.fetch_add(1, Ordering::SeqCst) >= GIVE_UP {
            return None;
        }
        self.clock.advance(FRAME);
        Some(Ok(image(0)))
    }

    fn closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    fn last_sign(&self) -> Instant {
        self.clock.now()
    }
}

/// Opens [`DarkFeed`]s; each opening starts not closed.
struct DarkScreen {
    clock: Arc<HandClock>,
    takes: Arc<AtomicUsize>,
    closed: Arc<AtomicBool>,
}

impl FeedSource for DarkScreen {
    type Feed = DarkFeed;

    fn open_feed(&self, _key: TopologyKey) -> Result<DarkFeed, CaptureError> {
        self.closed.store(false, Ordering::SeqCst);
        Ok(DarkFeed {
            clock: Arc::clone(&self.clock),
            takes: Arc::clone(&self.takes),
            closed: Arc::clone(&self.closed),
        })
    }

    fn generation(&self) -> u64 {
        0
    }

    fn device_lost(&self) -> bool {
        false
    }

    fn renew_device(&self, _generation: u64) {}
}

/// Point 5 — l'échéance de la chauffe tient même quand les images ne cessent pas : un écran
/// noir qui change livre une image noire à chaque trame, et la chauffe (armement comme
/// réouverture) s'arrête à son échéance de 800 ms au lieu d'attendre une image allumée. Une
/// image noire est servie : un écran noir existe.
#[test]
fn a_black_screen_ends_the_warm_up_at_its_deadline() {
    let clock = HandClock::new();
    let takes = Arc::new(AtomicUsize::new(0));
    let closed = Arc::new(AtomicBool::new(false));
    let source = DarkScreen {
        clock: Arc::clone(&clock),
        takes: Arc::clone(&takes),
        closed: Arc::clone(&closed),
    };
    let policy_clock: Arc<dyn Clock> = clock.clone();
    let live = LiveSessions::new(source, policy_clock);

    let start = clock.now();
    live.arm(&[key(1)]).expect("a black screen exists: the arming keeps its image");
    // 800 ms / 16 ms = 50 trames, écrit à la main : la 50e atteint l'échéance.
    assert_eq!(
        takes.swap(0, Ordering::SeqCst),
        50,
        "the arming takes black images until its 800 ms deadline, then stops"
    );
    assert_eq!(clock.now() - start, ARM_WAIT, "the arming ends at its deadline");

    closed.store(true, Ordering::SeqCst);
    let served = live
        .grab(MonitorId(1), HOT)
        .expect("the reopened black screen is served");
    assert_eq!(value_of(&served), 0, "a black screen is served black");
    // 50 trames de chauffe à la réouverture, puis 1 prise par le service.
    assert_eq!(
        takes.load(Ordering::SeqCst),
        51,
        "the reopening warm-up stops at its 800 ms deadline too"
    );
}

// ---- Point 6 : périphérique perdu --------------------------------------------------------------

/// Pilote mis à jour, TDR, adaptateur retiré : le pool ne reçoit plus rien et aucun événement
/// ne le dit. Le gel de NovaShot capture les N écrans en parallèle (`freeze_all_then_show`) :
/// le périphérique est renouvelé UNE fois, chaque écran rouvert sur le neuf.
#[test]
fn a_lost_device_is_renewed_once_and_every_screen_reopens_on_it() {
    let (_clock, station, live) = station(&[(1, &[&[10], &[20]]), (2, &[&[11], &[21]])]);
    live.arm(&[key(1), key(2)]).expect("arm");
    station.lose_device();

    let served: Vec<Result<Frame, CaptureError>> = std::thread::scope(|scope| {
        let joins: Vec<_> = [1, 2]
            .into_iter()
            .map(|id| {
                let live = &live;
                scope.spawn(move || live.grab(MonitorId(id), HOT))
            })
            .collect();
        joins
            .into_iter()
            .map(|join| join.join().expect("grab thread"))
            .collect()
    });
    let values: Vec<Option<u8>> = served
        .iter()
        .map(|got| got.as_ref().ok().map(value_of))
        .collect();
    assert_eq!(
        values,
        vec![Some(20), Some(21)],
        "each screen is frozen from a session reopened on the new device: {served:?}"
    );
    assert_eq!(
        station.renewals.load(Ordering::SeqCst),
        1,
        "the device is renewed once"
    );
    let opened = station.opened.lock().unwrap();
    for id in [1, 2] {
        let generations: Vec<u64> = opened
            .iter()
            .filter(|open| open.id == id)
            .map(|open| open.generation)
            .collect();
        assert_eq!(
            generations,
            vec![0, 1],
            "screen {id}: armed on the first device, reopened once on the renewed one"
        );
    }
}

/// Point 6 — l'armement aussi : sinon un périphérique perdu au moment d'un changement de
/// topologie ferait échouer chaque appui (l'armement précède le gel), sans jamais renouveler.
#[test]
fn a_lost_device_is_renewed_at_the_arming_too() {
    let (_clock, station, live) = station(&[(1, &[&[10]]), (2, &[&[11]])]);
    live.arm(&[key(1)]).expect("arm");
    station.lose_device();

    live.arm(&[key(1), key(2)])
        .expect("the new screen opens on a renewed device");
    assert_eq!(
        station.renewals.load(Ordering::SeqCst),
        1,
        "renewed at the arming"
    );
    assert_eq!(live.armed(), vec![key(1), key(2)]);
}

/// Point 6 — l'entrelacement du gel parallèle, rendu déterministe : un autre écran voit la
/// même perte et renouvelle entre le contrôle de cet écran et son renouvellement. La
/// génération lue **avant** le contrôle rend ce second renouvellement caduc ; relue après,
/// elle abandonnerait le périphérique tout neuf de l'autre écran.
#[test]
fn a_renewal_by_another_screen_is_not_repeated() {
    let (_clock, station, live) = station(&[(1, &[&[10], &[20]])]);
    live.arm(&[key(1)]).expect("arm");
    station.lose_device();
    station
        .rival_renews_after_check
        .store(true, Ordering::SeqCst);

    let served = live
        .grab(MonitorId(1), HOT)
        .expect("reopened on the device the other screen renewed");
    assert_eq!(value_of(&served), 20, "served by the reopened session");
    assert_eq!(
        station.renewals.load(Ordering::SeqCst),
        1,
        "the other screen renewed generation 0: this screen must not renew again"
    );
    assert_eq!(
        station.generation.load(Ordering::SeqCst),
        1,
        "one renewal, one new device: generation 1"
    );
}

// ---- Point 7 : chemin chaud sans attente fixe --------------------------------------------------

/// Une session vivante qui a déjà livré une image la sert sans attendre la suivante : l'image
/// en attente, sinon la dernière servie. Sur `main`, chaque appui attendait 50 ms une arrivée.
#[test]
fn the_hot_path_serves_without_a_fixed_wait() {
    let (clock, station, live) = station(&[(1, &[&[10]])]);
    live.arm(&[key(1)]).expect("arm");
    clock.advance(Duration::from_secs(1));

    let from = station.waits(1).len();
    let served = live.grab(MonitorId(1), HOT).expect("hot");
    assert_eq!(value_of(&served), 10);
    let waits = station.waits(1)[from..].to_vec();
    assert!(
        waits.iter().all(Duration::is_zero),
        "nothing pending, an image already served: no wait at all, got {waits:?}"
    );

    station.newest_mailbox(1).arrive(image(20));
    let from = station.waits(1).len();
    let served = live.grab(MonitorId(1), HOT).expect("hot");
    assert_eq!(value_of(&served), 20, "the pending arrival is converted");
    let waits = station.waits(1)[from..].to_vec();
    assert!(
        waits.iter().all(Duration::is_zero),
        "an arrival pending: converted at once, got {waits:?}"
    );
}

// ---- Réarmement en arrière-plan ----------------------------------------------------------------
//
// Le fil d'arrière-plan de production appelle `refresh` toutes les 250 ms (`REFRESH_TICK`) ; ici
// la passe est appelée à la main, l'horloge avancée d'autant entre deux passes.

/// Runs the background pass every [`REFRESH_TICK`] for `total` of hand-clock time, calling
/// `between` before each pass (what the screen does meanwhile). Returns the sessions reopened.
fn run_passes(
    clock: &HandClock,
    live: &LiveSessions<Arc<Station>>,
    total: Duration,
    mut between: impl FnMut(),
) -> usize {
    let start = clock.now();
    let mut reopened = 0;
    while clock.now() - start < total {
        clock.advance(REFRESH_TICK);
        between();
        reopened += live.refresh();
    }
    reopened
}

/// `count` openings of one screen, each delivering one lit image `first`, `first + 1`, …
fn openings(first: u8, count: u8) -> Vec<Vec<u8>> {
    (0..count).map(|n| vec![first + n]).collect()
}

fn as_script(openings: &[Vec<u8>]) -> Vec<&[u8]> {
    openings.iter().map(Vec::as_slice).collect()
}

/// Point 1 — le scénario : un écran immobile depuis plus de 5 s. La session a été
/// rouverte en arrière-plan ; l'appui n'ouvre rien, n'attend rien, et gèle l'image de la session
/// rouverte — l'écran du moment, jamais une image d'une session non prouvée vivante.
#[test]
fn a_still_screen_is_reopened_in_the_background_before_the_press() {
    let (clock, station, live) = station(&[(1, &[&[10], &[20], &[30]])]);
    live.arm(&[key(1)]).expect("arm");

    run_passes(&clock, &live, Duration::from_secs(6), || {});
    assert_eq!(
        station.opens(1),
        2,
        "6 s of a still screen: the background reopened its session once (at 4 s), before any \
         press"
    );

    let from = station.waits(1).len();
    let served = live.grab(MonitorId(1), HOT).expect("served hot");
    assert_eq!(
        station.opens(1),
        2,
        "the press opens nothing: the reopening was paid before it"
    );
    assert_eq!(
        value_of(&served),
        20,
        "the press freezes the image of the session reopened in the background"
    );
    let waits = station.waits(1)[from..].to_vec();
    assert!(
        waits.iter().all(Duration::is_zero),
        "the press waits for nothing, got {waits:?}"
    );
}

/// Point 2 — le seuil d'arrière-plan : 4 s de silence, en deçà du filet de 5 s de l'appui.
/// Borne balayée de part et d'autre, valeurs absolues écrites à la main.
#[test]
fn the_background_reopens_after_four_seconds_of_silence() {
    let cases: [(Duration, bool); 7] = [
        (Duration::ZERO, false),
        (Duration::from_secs(3), false),
        (Duration::from_secs(4) - Duration::from_millis(1), false),
        (Duration::from_secs(4), true),
        (Duration::from_secs(4) + Duration::from_millis(1), true),
        (Duration::from_secs(5) + Duration::from_millis(1), true),
        (Duration::from_secs(18 * 3600), true),
    ];
    for (silence, reopened) in cases {
        let (clock, station, live) = station(&[(1, &[&[10], &[20]])]);
        live.arm(&[key(1)]).expect("arm");
        clock.advance(silence);

        let count = live.refresh();
        let served = live.grab(MonitorId(1), HOT).expect("served");
        let observed = (count, station.opens(1), value_of(&served));
        if reopened {
            assert_eq!(
                observed,
                (1, 2, 20),
                "silent for {silence:?}: from 4 s the background reopens the session, and the \
                 press freezes the reopened one without opening anything"
            );
        } else {
            assert_eq!(
                observed,
                (0, 1, 10),
                "silent for {silence:?}: under 4 s the background leaves the session alone"
            );
        }
    }
}

/// Point 3 — la borne de fréquence : au plus une réouverture d'arrière-plan par écran toutes
/// les 4 s, réussie ou non ; un écran qui change n'est jamais rouvert.
#[test]
fn the_background_reopens_a_screen_at_most_once_every_four_seconds() {
    let minute = Duration::from_secs(60);

    // Écran immobile : chaque ouverture livre une image, puis plus rien.
    let still = openings(10, 20);
    let (clock, station, live) = station(&[(1, &as_script(&still))]);
    live.arm(&[key(1)]).expect("arm");
    let reopened = run_passes(&clock, &live, minute, || {});
    assert_eq!(
        (reopened, station.opens(1)),
        (15, 16),
        "a still screen for 60 s: one reopening every 4 s (4, 8, … 60 s), 15 in all"
    );

    // Écran qui ne livre plus rien après l'armement : chaque tentative échoue.
    let (clock, station, live) = self::station(&[(1, &[&[10]])]);
    live.arm(&[key(1)]).expect("arm");
    run_passes(&clock, &live, minute, || {});
    let attempts: Vec<Instant> = station
        .opened
        .lock()
        .unwrap()
        .iter()
        .skip(1)
        .map(|open| open.at)
        .collect();
    assert!(
        !attempts.is_empty() && attempts.len() <= 15,
        "a mute screen is retried, at most 15 times in 60 s: {} attempts",
        attempts.len()
    );
    for pair in attempts.windows(2) {
        assert!(
            pair[1] - pair[0] >= Duration::from_secs(4),
            "two background attempts on one screen are 4 s apart at least, got {:?}",
            pair[1] - pair[0]
        );
    }

    // Écran qui change à chaque passe : ses arrivées sont des signes de vie.
    let (clock, station, live) = self::station(&[(1, &[&[10]])]);
    live.arm(&[key(1)]).expect("arm");
    let mailbox = station.newest_mailbox(1);
    let reopened = run_passes(&clock, &live, minute, || mailbox.arrive(image(20)));
    assert_eq!(
        (reopened, station.opens(1)),
        (0, 1),
        "a screen that keeps changing is never reopened in the background"
    );
}

/// Point 4 — la garantie « jamais d'image périmée » : une réouverture d'arrière-plan qui ne livre rien ne
/// remplace pas la session muette, et ne la prolonge pas : au-delà de 5 s, l'appui la rouvre
/// lui-même et échoue plutôt que de geler son image.
#[test]
fn a_failed_background_reopening_never_serves_the_old_image() {
    let (clock, station, live) = station(&[(1, &[&[10], &[], &[]])]);
    live.arm(&[key(1)]).expect("arm");
    clock.advance(Duration::from_secs(4));

    assert_eq!(
        live.refresh(),
        0,
        "the background reopening gave no image: nothing replaced"
    );
    assert_eq!(station.opens(1), 2, "the background did try");
    // L'échéance de la chauffe a porté l'horloge à 4,8 s : la session muette est encore dans
    // ses 5 s, elle reste servie — par elle-même, pas par une session vide.
    let served = live
        .grab(MonitorId(1), HOT)
        .expect("the silent session, still within 5 s, is served");
    assert_eq!(value_of(&served), 10);
    assert_eq!(
        station.opens(1),
        2,
        "a session within 5 s is not reopened by the press"
    );

    clock.advance(Duration::from_millis(300));
    match live.grab(MonitorId(1), HOT) {
        Ok(frame) => panic!(
            "beyond 5 s of silence the press must reopen and fail, never serve {} (the silent \
             session's image)",
            value_of(&frame)
        ),
        Err(err) => assert!(
            err.0.starts_with("capture_failed"),
            "the failure is explicit: {err}"
        ),
    }
    assert_eq!(station.opens(1), 3, "the press reopened it itself");
}

/// Point 5 — une session fermée n'attend pas l'appui : l'arrière-plan la rouvre.
#[test]
fn a_closed_session_is_reopened_in_the_background() {
    let (_clock, station, live) = station(&[(1, &[&[10], &[20]])]);
    live.arm(&[key(1)]).expect("arm");
    station.newest_mailbox(1).mark_closed();

    assert_eq!(
        live.refresh(),
        1,
        "the closed session is reopened by the background pass"
    );
    let served = live.grab(MonitorId(1), HOT).expect("served");
    assert_eq!(value_of(&served), 20, "served by the reopened session");
    assert_eq!(station.opens(1), 2, "the press opens nothing");
}

/// Point 6 — un périphérique perdu est renouvelé une fois par l'arrière-plan, et chaque écran
/// rouvert sur le neuf avant l'appui.
#[test]
fn a_lost_device_is_renewed_in_the_background() {
    let (_clock, station, live) = station(&[(1, &[&[10], &[20]]), (2, &[&[11], &[21]])]);
    live.arm(&[key(1), key(2)]).expect("arm");
    station.lose_device();

    assert_eq!(live.refresh(), 2, "both screens reopened in the background");
    assert_eq!(
        station.renewals.load(Ordering::SeqCst),
        1,
        "the device is renewed once"
    );
    {
        let opened = station.opened.lock().unwrap();
        for id in [1, 2] {
            let generations: Vec<u64> = opened
                .iter()
                .filter(|open| open.id == id)
                .map(|open| open.generation)
                .collect();
            assert_eq!(
                generations,
                vec![0, 1],
                "screen {id}: reopened on the new device"
            );
        }
    }
    let values: Vec<u8> = [1, 2]
        .into_iter()
        .map(|id| value_of(&live.grab(MonitorId(id), HOT).expect("served")))
        .collect();
    assert_eq!(values, vec![20, 21]);
    assert_eq!(
        (station.opens(1), station.opens(2)),
        (2, 2),
        "the press opens nothing"
    );
}

/// How long a test waits for a thread before calling it stuck.
const STUCK: Duration = Duration::from_secs(5);

/// Point 7 — la réouverture d'arrière-plan ne retient jamais l'appui : pendant qu'elle ouvre
/// une session (tenue ouverte par la porte de la station), l'appui sur une session prouvée
/// vivante est servi.
#[test]
fn the_background_never_holds_the_press() {
    let (clock, station, live) = station(&[(1, &[&[10], &[20]]), (2, &[&[11], &[21]])]);
    live.arm(&[key(1), key(2)]).expect("arm");
    clock.advance(Duration::from_millis(4500));
    let (held, handle) = gate();
    *station.open_gate.lock().unwrap() = Some(held);

    std::thread::scope(|scope| {
        let live = &live;
        scope.spawn(move || live.refresh());
        let entered = handle.entered.recv_timeout(STUCK);
        let (served_tx, served_rx) = std::sync::mpsc::channel();
        if entered.is_ok() {
            scope.spawn(move || {
                let _ = served_tx.send(live.grab(MonitorId(2), HOT));
            });
        }
        let served = served_rx.recv_timeout(STUCK);
        // Toujours relâcher avant de juger : un appui retenu ne finirait jamais.
        let _ = handle.release.send(());
        assert!(
            entered.is_ok(),
            "the background pass never started a reopening (4.5 s of silence)"
        );
        let served = served.expect("the press waited on the background reopening");
        assert_eq!(
            value_of(&served.expect("served")),
            11,
            "the living session is served while the background reopens"
        );
    });
}

/// Point 8 — l'arrière-plan cède à l'appui : pendant qu'un appui est en cours (tenu dans sa
/// prise par la porte de la station), la passe n'ouvre rien ; l'appui fini, elle reprend.
#[test]
fn the_background_yields_to_a_press_in_flight() {
    let (clock, station, live) = station(&[(1, &[&[10], &[20]]), (2, &[&[11], &[21]])]);
    live.arm(&[key(1), key(2)]).expect("arm");
    clock.advance(Duration::from_millis(4500));
    let (held, handle) = gate();
    *station.take_gate.lock().unwrap() = Some(held);

    let during = std::thread::scope(|scope| {
        let live = &live;
        let press = scope.spawn(move || live.grab(MonitorId(1), HOT));
        let entered = handle.entered.recv_timeout(STUCK);
        let during = if entered.is_ok() {
            Some(live.refresh())
        } else {
            None
        };
        let _ = handle.release.send(());
        let served = press.join().expect("press thread");
        assert!(entered.is_ok(), "the press never reached its take");
        assert_eq!(value_of(&served.expect("served")), 10);
        during
    });
    assert_eq!(
        during,
        Some(0),
        "a press is in flight: the background opens nothing"
    );
    assert_eq!((station.opens(1), station.opens(2)), (1, 1));
    assert_eq!(
        live.refresh(),
        2,
        "the press done, the background reopens both screens"
    );
}

/// Point 9 — la session jugée n'est remplacée que si elle est toujours en place : un armement
/// (écran redimensionné) pendant la réouverture d'arrière-plan n'est pas écrasé.
#[test]
fn the_background_never_replaces_a_session_it_did_not_judge() {
    let (clock, station, live) = station(&[(1, &[&[10], &[20], &[30]])]);
    live.arm(&[key(1)]).expect("arm");
    clock.advance(Duration::from_millis(4500));
    let (held, handle) = gate();
    *station.open_gate.lock().unwrap() = Some(held);
    let resized = TopologyKey {
        id: 1,
        width: 2,
        height: 1,
    };

    let reopened = std::thread::scope(|scope| {
        let live = &live;
        let pass = scope.spawn(move || live.refresh());
        let entered = handle.entered.recv_timeout(STUCK);
        // L'armement part sur son fil : retenu par la passe, il ne bloque pas le test.
        let (armed_tx, armed_rx) = std::sync::mpsc::channel();
        if entered.is_ok() {
            scope.spawn(move || {
                let _ = armed_tx.send(live.arm(&[resized]));
            });
        }
        let armed = armed_rx.recv_timeout(STUCK);
        let _ = handle.release.send(());
        let reopened = pass.join().expect("pass thread");
        assert!(
            entered.is_ok(),
            "the background pass never started a reopening"
        );
        armed
            .expect("the arming waited on the background reopening")
            .expect("the resized screen is armed");
        reopened
    });
    assert_eq!(
        reopened, 0,
        "the session it judged was replaced meanwhile: nothing written"
    );
    assert_eq!(
        live.armed(),
        vec![resized],
        "the arming's session stays in place"
    );
    let served = live.grab(MonitorId(1), HOT).expect("served");
    assert_eq!(
        value_of(&served),
        20,
        "the arming's image, not the background's (30)"
    );
}

/// Point 9 — l'autre visage de la même garde : un écran retiré par un armement pendant la
/// réouverture d'arrière-plan ne revient pas. La session neuve n'a plus de place où se poser —
/// elle se ferme, aucune session fantôme n'est armée pour un écran qui n'est plus listé.
#[test]
fn the_background_never_brings_back_a_removed_screen() {
    let (clock, station, live) = station(&[(1, &[&[10], &[20]]), (2, &[&[11]])]);
    live.arm(&[key(1)]).expect("arm");
    clock.advance(Duration::from_millis(4500));
    let (held, handle) = gate();
    *station.open_gate.lock().unwrap() = Some(held);

    let reopened = std::thread::scope(|scope| {
        let live = &live;
        let pass = scope.spawn(move || live.refresh());
        let entered = handle.entered.recv_timeout(STUCK);
        let (armed_tx, armed_rx) = std::sync::mpsc::channel();
        if entered.is_ok() {
            // L'écran 1 est retiré, l'écran 2 branché, pendant que la passe rouvre l'écran 1.
            scope.spawn(move || {
                let _ = armed_tx.send(live.arm(&[key(2)]));
            });
        }
        let armed = armed_rx.recv_timeout(STUCK);
        let _ = handle.release.send(());
        let reopened = pass.join().expect("pass thread");
        assert!(
            entered.is_ok(),
            "the background pass never started a reopening"
        );
        armed
            .expect("the arming waited on the background reopening")
            .expect("screen 2 is armed");
        reopened
    });
    assert_eq!(
        reopened, 0,
        "the screen it reopened was removed meanwhile: nothing written"
    );
    assert_eq!(
        live.armed(),
        vec![key(2)],
        "only the listed screen is armed — the removed one does not come back"
    );
    assert_eq!(station.opens(1), 2, "the background did reopen screen 1, then dropped it");
}
