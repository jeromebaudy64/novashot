//! Journal de latence par appui du raccourci de capture.
//!
//! Chaque appui laisse UNE ligne : son rang depuis le lancement, ses jalons en millisecondes
//! depuis l'appui reçu (gel, overlays ouverts, overlays peints, fin) et son issue en code fermé.
//! Une ligne n'est faite que de nombres et de codes `&'static str` : aucun pixel, chemin, texte
//! ni titre de fenêtre n'a de champ où entrer.
//!
//! Le disque n'est touché que par un fil d'écriture dédié, nourri par une file bornée en
//! `try_send` : file pleine, la ligne est perdue — un journal ne retient jamais une capture.
//! Emplacement : `%LOCALAPPDATA%\NovaShot\logs\latency.log`, renommé `latency.log.1` au-delà de
//! [`LATENCY_MAX_BYTES`] (un seul ancien gardé).

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use novashot_core::CopyFailure;

/// File name of the latency journal inside its folder.
pub const LATENCY_FILE: &str = "latency.log";

/// File name of the one older journal kept after a rotation.
pub const LATENCY_OLD: &str = "latency.log.1";

/// Size from which the journal is rotated before the next line.
pub const LATENCY_MAX_BYTES: u64 = 256 * 1024;

/// Upper bound of one written line, timestamp and newline included.
pub const LINE_MAX: usize = 256;

/// Lines waiting for the writer; past it, a line is dropped, never waited for.
pub const LATENCY_QUEUE: usize = 64;

/// Whether a press is the first since the launch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heat {
    Cold,
    Hot,
}

impl Heat {
    pub fn code(self) -> &'static str {
        match self {
            Heat::Cold => "cold",
            Heat::Hot => "hot",
        }
    }
}

/// How one press ended. Closed list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The session machine refused the press: a session was already open.
    Refused,
    /// The freeze or the overlays failed before any selection.
    BeginFailed,
    /// Esc on an overlay.
    Cancelled,
    /// A validation written and copied.
    Committed,
    /// A validation written, its copy refused.
    ClipboardRefused,
    /// A validation that delivered no image.
    CommitFailed,
}

/// Every outcome, in declaration order.
pub const OUTCOMES: [Outcome; 6] = [
    Outcome::Refused,
    Outcome::BeginFailed,
    Outcome::Cancelled,
    Outcome::Committed,
    Outcome::ClipboardRefused,
    Outcome::CommitFailed,
];

impl Outcome {
    pub fn code(self) -> &'static str {
        match self {
            Outcome::Refused => "refused",
            Outcome::BeginFailed => "begin_failed",
            Outcome::Cancelled => "cancelled",
            Outcome::Committed => "committed",
            Outcome::ClipboardRefused => "clipboard_refused",
            Outcome::CommitFailed => "commit_failed",
        }
    }
}

/// The outcome of a validation, from what the commit command answers.
pub fn validation_outcome(result: &Result<PathBuf, String>) -> Outcome {
    match result {
        Ok(_) => Outcome::Committed,
        Err(code) if code == CopyFailure::ClipboardRefused.code() => Outcome::ClipboardRefused,
        Err(_) => Outcome::CommitFailed,
    }
}

/// One press, measured: numbers and closed codes only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LatencyLine {
    /// Rank of the press since the launch, refused ones included, from 1.
    pub press: u32,
    pub heat: Heat,
    /// Screens frozen by this press (0 when none).
    pub screens: u32,
    /// Press → every screen frozen.
    pub frozen_ms: Option<u64>,
    /// Press → the overlays opened.
    pub shown_ms: Option<u64>,
    /// Press → the last overlay said its frame is on screen.
    pub painted_ms: Option<u64>,
    /// Press → Esc taken, validation written and copied, or the opening failed.
    pub end_ms: Option<u64>,
    pub outcome: Outcome,
}

/// `-` for a milestone not reached, the integer otherwise.
fn millis(value: Option<u64>) -> String {
    value.map_or_else(|| "-".to_string(), |ms| ms.to_string())
}

/// The text of one line, without timestamp nor newline.
pub fn line(entry: &LatencyLine) -> String {
    format!(
        "press n={} heat={} screens={} frozen_ms={} shown_ms={} painted_ms={} end_ms={} outcome={}",
        entry.press,
        entry.heat.code(),
        entry.screens,
        millis(entry.frozen_ms),
        millis(entry.shown_ms),
        millis(entry.painted_ms),
        millis(entry.end_ms),
        entry.outcome.code()
    )
}

/// `secs` since the Unix epoch as `AAAA-MM-JJTHH:MM:SSZ`.
pub fn iso8601_utc(secs: u64) -> String {
    let days = secs / 86_400;
    let rest = secs % 86_400;
    // Jours depuis 1970-01-01 → date civile (calendrier grégorien proleptique).
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3_600,
        rest % 3_600 / 60,
        rest % 60
    )
}

/// The journal folder under the local app data folder `local`: `<local>\NovaShot\logs`.
pub fn folder_under(local: Option<OsString>) -> Option<PathBuf> {
    local
        .filter(|dir| !dir.is_empty())
        .map(|dir| PathBuf::from(dir).join("NovaShot").join("logs"))
}

/// The journal folder of this machine, `None` without `LOCALAPPDATA`.
pub fn default_folder() -> Option<PathBuf> {
    folder_under(std::env::var_os("LOCALAPPDATA"))
}

fn whole_millis(elapsed: Duration) -> u64 {
    u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
}

fn heat_of(press: u32) -> Heat {
    if press == 1 {
        Heat::Cold
    } else {
        Heat::Hot
    }
}

/// The clock of the open session: started at the press, marked once per milestone.
struct PressClock {
    press: u32,
    pressed: Instant,
    screens: u32,
    frozen: Option<u64>,
    shown: Option<u64>,
    painted: Option<u64>,
    /// Latest frame request number of each overlay, and whether that frame is on screen.
    requests: Vec<(Option<u32>, bool)>,
}

impl PressClock {
    fn since(&self) -> u64 {
        whole_millis(self.pressed.elapsed())
    }

    fn entry(&self, end_ms: Option<u64>, outcome: Outcome) -> LatencyLine {
        LatencyLine {
            press: self.press,
            heat: heat_of(self.press),
            screens: self.screens,
            frozen_ms: self.frozen,
            shown_ms: self.shown,
            painted_ms: self.painted,
            end_ms,
            outcome,
        }
    }
}

/// The probe of the presses: the press counter, the clock of the open session, the queue.
///
/// Chaque entrée ne fait que lire l'horloge sous un verrou court ; seules la fin de session et
/// l'appui refusé forment une ligne, poussée en `try_send`. Aucune entrée ne touche le disque.
pub struct LatencyProbe {
    folder: Option<PathBuf>,
    queue: OnceLock<Option<SyncSender<String>>>,
    presses: AtomicU32,
    open: Mutex<Option<PressClock>>,
}

impl LatencyProbe {
    /// A probe writing to `folder` (created at the first line), or nowhere.
    pub fn new(folder: Option<PathBuf>) -> Self {
        Self {
            folder,
            queue: OnceLock::new(),
            presses: AtomicU32::new(0),
            open: Mutex::new(None),
        }
    }

    /// A probe sending its lines to `queue` instead of a writer of its own.
    fn with_queue(queue: Option<SyncSender<String>>) -> Self {
        let probe = Self::new(None);
        let _ = probe.queue.set(queue);
        probe
    }

    fn clock(&self) -> MutexGuard<'_, Option<PressClock>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn next_press(&self) -> u32 {
        self.presses
            .fetch_add(1, Ordering::Relaxed)
            .saturating_add(1)
    }

    /// The machine refused a press received at `pressed`.
    pub fn refused(&self, pressed: Instant) {
        let press = self.next_press();
        let clock = PressClock {
            press,
            pressed,
            screens: 0,
            frozen: None,
            shown: None,
            painted: None,
            requests: Vec::new(),
        };
        self.emit(&clock.entry(None, Outcome::Refused));
    }

    /// A press received at `pressed` opened a session.
    pub fn opened(&self, pressed: Instant) {
        let press = self.next_press();
        *self.clock() = Some(PressClock {
            press,
            pressed,
            screens: 0,
            frozen: None,
            shown: None,
            painted: None,
            requests: Vec::new(),
        });
    }

    /// The `screens` screens are frozen.
    pub fn frozen(&self, screens: usize) {
        if let Some(clock) = self.clock().as_mut() {
            if clock.frozen.is_none() {
                clock.screens = u32::try_from(screens).unwrap_or(u32::MAX);
                clock.requests = vec![(None, false); screens];
                clock.frozen = Some(clock.since());
            }
        }
    }

    /// The overlays are opened.
    pub fn shown(&self) {
        if let Some(clock) = self.clock().as_mut() {
            if clock.frozen.is_some() && clock.shown.is_none() {
                clock.shown = Some(clock.since());
            }
        }
    }

    /// Overlay `index` asked for its frame under request number `seq`.
    pub fn requested(&self, index: usize, seq: u32) {
        if let Some(clock) = self.clock().as_mut() {
            if let Some(slot) = clock.requests.get_mut(index) {
                // Les numéros croissent par overlay : seule la dernière demande compte.
                if slot.0.map_or(true, |latest| seq > latest) {
                    *slot = (Some(seq), false);
                }
            }
        }
    }

    /// Overlay `index` says the frame of request `seq` is on screen.
    pub fn painted(&self, index: usize, seq: u32) {
        if let Some(clock) = self.clock().as_mut() {
            if clock.painted.is_some() {
                return;
            }
            let Some(slot) = clock.requests.get_mut(index) else {
                return;
            };
            if slot.0 != Some(seq) {
                return;
            }
            slot.1 = true;
            if clock.requests.iter().all(|(_, done)| *done) {
                clock.painted = Some(clock.since());
            }
        }
    }

    /// The open session ended with `outcome`.
    pub fn closed(&self, outcome: Outcome) {
        let clock = self.clock().take();
        if let Some(clock) = clock {
            self.emit(&clock.entry(Some(clock.since()), outcome));
        }
    }

    /// Queues one stamped line for the writer. Never waits: a full queue drops the line.
    fn emit(&self, entry: &LatencyLine) {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_secs())
            .unwrap_or(0);
        let text = format!("{} {}", iso8601_utc(secs), line(entry));
        let queue = self
            .queue
            .get_or_init(|| spawn_writer(self.folder.clone()));
        if let Some(queue) = queue {
            let _ = queue.try_send(text);
        }
    }
}

/// The writer of `folder`, on a thread of its own; `None` without a folder or a thread.
fn spawn_writer(folder: Option<PathBuf>) -> Option<SyncSender<String>> {
    let folder = folder?;
    let (queue, lines) = sync_channel(LATENCY_QUEUE);
    std::thread::Builder::new()
        .name("latency-journal".into())
        .spawn(move || write_loop(&folder, lines, LATENCY_MAX_BYTES))
        .ok()?;
    Some(queue)
}

/// Appends `text` as one line to the journal in `folder`, rotating it from `max` bytes on.
fn append_bounded(folder: &Path, text: &str, max: u64) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    let path = folder.join(LATENCY_FILE);
    if std::fs::metadata(&path).is_ok_and(|meta| meta.len() >= max) {
        // `rename` remplace l'ancien `.1` : un seul ancien est gardé.
        let _ = std::fs::rename(&path, folder.join(LATENCY_OLD));
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    writeln!(file, "{text}")
}

/// The writer: every queued line, appended in order, errors swallowed.
fn write_loop(folder: &Path, lines: Receiver<String>, max: u64) {
    for text in lines {
        let _ = append_bounded(folder, &text, max);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::sync_channel;
    use std::time::Duration;

    /// The six codes the spec declares, written by hand: the oracle is not `Outcome::code`.
    const CODES: [&str; 6] = [
        "refused",
        "begin_failed",
        "cancelled",
        "committed",
        "clipboard_refused",
        "commit_failed",
    ];

    /// Keys of a line, in their declared order.
    const KEYS: [&str; 8] = [
        "n",
        "heat",
        "screens",
        "frozen_ms",
        "shown_ms",
        "painted_ms",
        "end_ms",
        "outcome",
    ];

    fn digits(value: &str) -> bool {
        !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit())
    }

    /// Checks `text` (no timestamp) against the declared grammar of a line.
    fn grammar(text: &str) -> Result<(), String> {
        if let Some(bad) = text
            .bytes()
            .find(|b| !(b.is_ascii_lowercase() || b.is_ascii_digit() || b"_= -".contains(b)))
        {
            return Err(format!("byte {bad:#x} out of [a-z0-9_= -] in {text:?}"));
        }
        let mut parts = text.split(' ');
        if parts.next() != Some("press") {
            return Err(format!("a line starts with `press`: {text:?}"));
        }
        for key in KEYS {
            let part = parts
                .next()
                .ok_or_else(|| format!("{key} missing in {text:?}"))?;
            let value = part
                .strip_prefix(key)
                .and_then(|rest| rest.strip_prefix('='))
                .ok_or_else(|| format!("expected {key}= in {text:?}, got {part:?}"))?;
            let ok = match key {
                "n" | "screens" => digits(value),
                "heat" => value == "cold" || value == "hot",
                "outcome" => CODES.contains(&value),
                _ => value == "-" || digits(value),
            };
            if !ok {
                return Err(format!("{key}={value} is not allowed in {text:?}"));
            }
        }
        match parts.next() {
            None => Ok(()),
            Some(extra) => Err(format!("unexpected {extra:?} in {text:?}")),
        }
    }

    /// `AAAA-MM-JJTHH:MM:SSZ`, shape only.
    fn is_timestamp(stamp: &str) -> bool {
        let shape = "dddd-dd-ddTdd:dd:ddZ";
        stamp.len() == shape.len()
            && stamp
                .bytes()
                .zip(shape.bytes())
                .all(|(got, want)| match want {
                    b'd' => got.is_ascii_digit(),
                    other => got == other,
                })
    }

    fn value(text: &str, key: &str) -> String {
        text.split(' ')
            .skip(1)
            .filter_map(|part| part.split_once('='))
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.to_string())
            .unwrap_or_else(|| panic!("{key} missing in {text:?}"))
    }

    fn ms(text: &str, key: &str) -> Option<u64> {
        let raw = value(text, key);
        (raw != "-").then(|| raw.parse().expect("ms value"))
    }

    /// The line part of a queued text: after the timestamp.
    fn body(queued: &str) -> &str {
        let (stamp, rest) = queued.split_once(' ').expect("timestamp then line");
        assert!(is_timestamp(stamp), "timestamp {stamp:?}");
        rest
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "novashot-latency-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    /// Point 1.
    #[test]
    fn every_line_is_numbers_and_closed_codes() {
        let samples = [None, Some(0), Some(u64::MAX)];
        let mut seen = 0;
        for (rank, outcome) in OUTCOMES.into_iter().enumerate() {
            for heat in [Heat::Cold, Heat::Hot] {
                for sample in samples {
                    let entry = LatencyLine {
                        press: u32::MAX,
                        heat,
                        screens: u32::MAX,
                        frozen_ms: sample,
                        shown_ms: sample,
                        painted_ms: sample,
                        end_ms: sample,
                        outcome,
                    };
                    let text = line(&entry);
                    grammar(&text).unwrap_or_else(|err| panic!("{err}"));
                    assert_eq!(value(&text, "outcome"), CODES[rank]);
                    let heat_code = if heat == Heat::Cold { "cold" } else { "hot" };
                    assert_eq!(value(&text, "heat"), heat_code);
                    assert_eq!(value(&text, "n"), u32::MAX.to_string());
                    assert_eq!(value(&text, "screens"), u32::MAX.to_string());
                    let expected = sample.map_or("-".to_string(), |v| v.to_string());
                    for key in ["frozen_ms", "shown_ms", "painted_ms", "end_ms"] {
                        assert_eq!(value(&text, key), expected, "{key} in {text:?}");
                    }
                    let stamped = format!("{} {text}\n", iso8601_utc(4_102_444_799));
                    assert!(
                        stamped.len() <= LINE_MAX,
                        "{} bytes > {LINE_MAX}: {stamped:?}",
                        stamped.len()
                    );
                    seen += 1;
                }
            }
        }
        assert_eq!(seen, 6 * 2 * 3);
    }

    /// Point 2.
    #[test]
    fn outcomes_are_closed_and_a_validation_maps_to_its_own() {
        let codes: Vec<&str> = OUTCOMES.iter().map(|o| o.code()).collect();
        assert_eq!(codes, CODES.to_vec(), "the six declared codes, in order");
        let ok: Result<PathBuf, String> = Ok(PathBuf::from("x"));
        assert_eq!(validation_outcome(&ok), Outcome::Committed);
        assert_eq!(
            validation_outcome(&Err("clipboard_refused".into())),
            Outcome::ClipboardRefused
        );
        assert_eq!(
            validation_outcome(&Err("write_failed".into())),
            Outcome::CommitFailed
        );
        assert_eq!(
            validation_outcome(&Err("write failed".into())),
            Outcome::CommitFailed
        );
    }

    /// Point 3.
    #[test]
    fn a_press_clock_marks_each_milestone_once() {
        let (tx, rx) = sync_channel(LATENCY_QUEUE);
        let probe = LatencyProbe::with_queue(Some(tx));
        // Hors session : rien n'est noté, rien n'est écrit.
        probe.painted(0, 1);
        probe.closed(Outcome::Cancelled);
        assert!(rx.try_recv().is_err(), "no open session, no line");

        let pressed = Instant::now() - Duration::from_millis(100);
        probe.opened(pressed);
        // Avant le gel : aucune demande n'est attendue, rien n'est noté.
        probe.requested(0, 9);
        probe.painted(0, 9);
        probe.frozen(2);
        probe.frozen(5);
        probe.shown();
        probe.requested(0, 5);
        probe.requested(1, 3);
        probe.requested(1, 2);
        probe.painted(0, 5);
        probe.painted(1, 2);
        probe.painted(7, 1);
        std::thread::sleep(Duration::from_millis(20));
        probe.painted(1, 3);
        probe.closed(Outcome::Cancelled);
        let queued = rx.try_recv().expect("one line at the end of the session");
        assert!(rx.try_recv().is_err(), "exactly one line");
        let text = body(&queued);
        grammar(text).unwrap_or_else(|err| panic!("{err}"));
        assert_eq!(value(text, "n"), "1");
        assert_eq!(value(text, "heat"), "cold");
        assert_eq!(value(text, "screens"), "2", "the first freeze is the one counted");
        assert_eq!(value(text, "outcome"), "cancelled");
        let frozen = ms(text, "frozen_ms").expect("frozen");
        let shown = ms(text, "shown_ms").expect("shown");
        let painted = ms(text, "painted_ms").expect("painted once both overlays painted");
        let end = ms(text, "end_ms").expect("end");
        assert!(frozen >= 100, "{text}");
        assert!(frozen <= shown && shown <= painted && painted <= end, "{text}");
        assert!(painted >= shown + 20, "painted waited for the second overlay: {text}");

        // Échap avant la seconde peinture : `painted_ms=-`.
        probe.opened(Instant::now());
        probe.frozen(2);
        probe.shown();
        probe.requested(0, 1);
        probe.requested(1, 1);
        probe.painted(0, 1);
        probe.closed(Outcome::Cancelled);
        let queued = rx.try_recv().expect("second line");
        assert_eq!(ms(body(&queued), "painted_ms"), None, "{queued}");
        assert_eq!(value(body(&queued), "heat"), "hot");
        assert_eq!(value(body(&queued), "n"), "2");
    }

    /// Point 4.
    #[test]
    fn a_refused_press_leaves_its_own_line_and_spares_the_open_session() {
        let (tx, rx) = sync_channel(LATENCY_QUEUE);
        let probe = LatencyProbe::with_queue(Some(tx));
        probe.opened(Instant::now());
        probe.frozen(1);
        probe.refused(Instant::now());
        let refused = rx.try_recv().expect("the refused press writes at once");
        let text = body(&refused);
        grammar(text).unwrap_or_else(|err| panic!("{err}"));
        assert_eq!(value(text, "n"), "2");
        assert_eq!(value(text, "heat"), "hot");
        assert_eq!(value(text, "screens"), "0");
        assert_eq!(value(text, "outcome"), "refused");
        for key in ["frozen_ms", "shown_ms", "painted_ms", "end_ms"] {
            assert_eq!(value(text, key), "-", "{key} in {text}");
        }
        probe.shown();
        probe.closed(Outcome::Committed);
        let open = rx.try_recv().expect("the open session still ends with its line");
        let text = body(&open);
        assert_eq!(value(text, "n"), "1");
        assert_eq!(value(text, "screens"), "1");
        assert!(
            ms(text, "frozen_ms").is_some() && ms(text, "shown_ms").is_some(),
            "{text}"
        );
        assert_eq!(value(text, "outcome"), "committed");
        probe.closed(Outcome::Cancelled);
        assert!(
            rx.try_recv().is_err(),
            "an end without an open session writes nothing"
        );
    }

    /// Point 5.
    #[test]
    fn the_journal_rotates_past_its_bound_and_keeps_one_old_file() {
        let dir = scratch("rotate");
        let max = 1_000u64;
        let bound = max + LINE_MAX as u64;
        let mut olds: Vec<Vec<u8>> = Vec::new();
        for at in 0..60 {
            let text = format!("2026-11-11T00:00:00Z press n={at:03} {}", "x".repeat(80));
            append_bounded(&dir, &text, max).expect("append");
            let current = std::fs::metadata(dir.join(LATENCY_FILE))
                .expect("current")
                .len();
            assert!(current <= bound, "current {current} past the bound");
            if let Ok(old) = std::fs::read(dir.join(LATENCY_OLD)) {
                if olds.last() != Some(&old) {
                    olds.push(old);
                }
            }
            let total: u64 = std::fs::read_dir(&dir)
                .expect("dir")
                .map(|e| e.expect("entry").metadata().expect("meta").len())
                .sum();
            assert!(total <= 2 * bound, "total {total}");
        }
        assert!(olds.len() >= 2, "the journal rotated, and a second rotation replaced `.1`");
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .expect("dir")
            .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(
            names,
            vec![LATENCY_FILE.to_string(), LATENCY_OLD.to_string()],
            "one old file kept"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Point 6.
    #[test]
    fn the_written_journal_is_timestamped_lines_of_the_grammar() {
        assert_eq!(iso8601_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso8601_utc(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(iso8601_utc(1_700_000_000), "2023-11-14T22:13:20Z");
        assert_eq!(iso8601_utc(4_102_444_799), "2099-12-31T23:59:59Z");

        let dir = scratch("written");
        let probe = LatencyProbe::new(Some(dir.clone()));
        for outcome in [Outcome::Cancelled, Outcome::Committed, Outcome::BeginFailed] {
            probe.opened(Instant::now());
            probe.frozen(2);
            probe.shown();
            probe.closed(outcome);
        }
        let path = dir.join(LATENCY_FILE);
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut written = String::new();
        while Instant::now() < deadline {
            written = std::fs::read_to_string(&path).unwrap_or_default();
            if written.lines().count() >= 3 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let lines: Vec<&str> = written.lines().collect();
        assert_eq!(lines.len(), 3, "three sessions, three lines:\n{written}");
        for (at, text) in lines.iter().enumerate() {
            let rest = body(text);
            grammar(rest).unwrap_or_else(|err| panic!("{err}"));
            assert_eq!(value(rest, "n"), (at + 1).to_string());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Point 7.
    #[test]
    fn a_full_queue_drops_lines_and_never_blocks() {
        let (tx, rx) = sync_channel(1);
        let probe = LatencyProbe::with_queue(Some(tx));
        let started = Instant::now();
        for _ in 0..1_000 {
            probe.opened(Instant::now());
            probe.closed(Outcome::Cancelled);
        }
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "{:?}",
            started.elapsed()
        );
        assert_eq!(
            rx.try_iter().count(),
            1,
            "the queue keeps its capacity, the rest is dropped"
        );
        // Fil d'écriture mort : la fin de session rend quand même.
        drop(rx);
        probe.opened(Instant::now());
        probe.closed(Outcome::Cancelled);
    }

    /// Point 8.
    #[test]
    fn the_journal_lives_in_the_app_data_beside_the_purged_temp() {
        let local = PathBuf::from(r"C:\L");
        let folder = folder_under(Some(OsString::from(r"C:\L"))).expect("folder");
        assert_eq!(folder, local.join("NovaShot").join("logs"));
        assert!(!folder.starts_with(local.join("NovaShot").join("temp")));
        assert_eq!(folder_under(None), None);
        assert_eq!(folder_under(Some(OsString::new())), None);
    }

    fn prod() -> &'static str {
        include_str!("latency.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("prod source")
    }

    /// `{ … }` starting at `open` (a `{`), braces matched.
    fn braced(src: &str, open: usize) -> &str {
        let mut depth = 0usize;
        for (at, ch) in src[open..].char_indices() {
            match ch {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return &src[open..open + at + 1];
                    }
                }
                _ => {}
            }
        }
        panic!("unbalanced braces");
    }

    /// Body of `fn {name}`: the identifier, not a prefix.
    fn fn_body<'a>(src: &'a str, name: &str) -> &'a str {
        let needle = format!("fn {name}");
        let mut from = 0;
        loop {
            let at = from
                + src[from..]
                    .find(&needle)
                    .unwrap_or_else(|| panic!("fn {name} missing"));
            let next = src[at + needle.len()..].chars().next();
            if next.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                from = at + needle.len();
                continue;
            }
            let open = at + src[at..].find('{').expect("body");
            return braced(src, open);
        }
    }

    fn flat(text: &str) -> String {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    fn block_after<'a>(src: &'a str, head: &str) -> &'a str {
        let at = src.find(head).unwrap_or_else(|| panic!("{head} missing"));
        braced(src, at + src[at..].find('{').expect("block"))
    }

    /// Lines of a block that are neither comments nor blank, outer braces dropped.
    fn code_lines(block: &str) -> Vec<&str> {
        let inner = &block[1..block.len() - 1];
        inner
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with("//"))
            .collect()
    }

    /// Point 9.
    #[test]
    fn the_journal_has_no_field_nor_entry_for_captured_content() {
        let src = prod();
        let allowed = ["u32", "u64", "Option<u64>", "Heat", "Outcome"];
        let fields = code_lines(block_after(src, "pub struct LatencyLine"));
        assert_eq!(fields.len(), 8, "{fields:?}");
        for field in &fields {
            let (_, ty) = field
                .trim_end_matches(',')
                .split_once(':')
                .unwrap_or_else(|| panic!("field {field:?}"));
            assert!(
                allowed.contains(&ty.trim()),
                "field {field:?}: only numbers and closed codes"
            );
        }
        for name in ["pub enum Heat", "pub enum Outcome"] {
            for variant in code_lines(block_after(src, name)) {
                let ident = variant.trim_end_matches(',');
                assert!(
                    !ident.is_empty() && ident.chars().all(|c| c.is_ascii_alphanumeric()),
                    "{name}: unit variants only, got {variant:?}"
                );
            }
        }
        let probe = block_after(src, "impl LatencyProbe");
        let mut entries = Vec::new();
        for (at, _) in probe.match_indices("pub fn ") {
            let sig = &probe[at..at + probe[at..].find('{').expect("sig")];
            let open = sig.find('(').expect("params");
            let params = &sig[open + 1..sig.rfind(')').expect("params end")];
            let mut parts = params.split(',').map(str::trim).filter(|p| !p.is_empty());
            // Toute méthode compte : `&self`, `&mut self` ou `self`. Seuls les constructeurs
            // (sans receveur) restent hors de la liste des entrées.
            let receiver = parts.next().unwrap_or_default();
            if !receiver.ends_with("self") {
                continue;
            }
            let name = sig["pub fn ".len()..open].to_string();
            for param in parts {
                let ty = param.split_once(':').map_or("?", |(_, t)| t.trim());
                assert!(
                    ["Instant", "usize", "u32", "Outcome"].contains(&ty),
                    "{name}({param}): an entry takes a number, an instant or an outcome, never content"
                );
            }
            entries.push(name);
        }
        entries.sort();
        assert_eq!(
            entries,
            ["closed", "frozen", "opened", "painted", "refused", "requested", "shown"],
            "the entries of the probe, enumerated"
        );
    }

    /// Point 10.
    #[test]
    fn no_probe_entry_touches_the_disk_or_waits() {
        let src = prod();
        let spans: Vec<(usize, usize)> = ["append_bounded", "write_loop"]
            .iter()
            .map(|name| {
                let body = fn_body(src, name);
                let start = body.as_ptr() as usize - src.as_ptr() as usize;
                (start, start + body.len())
            })
            .collect();
        for needle in ["std::fs", "OpenOptions", "writeln!", "File::"] {
            for (at, _) in src.match_indices(needle) {
                assert!(
                    spans.iter().any(|(s, e)| (*s..*e).contains(&at)),
                    "`{needle}` at byte {at} is outside append_bounded / write_loop"
                );
            }
        }
        assert!(!src.contains(".send("), "a line is never waited for: try_send only");
        assert!(
            fn_body(src, "emit").contains(".try_send("),
            "emit queues with try_send"
        );
        let spawn = flat(fn_body(src, "spawn_writer"));
        assert!(
            spawn.contains("std::thread::Builder"),
            "the writer has its own thread:\n{spawn}"
        );
        assert!(spawn.contains("write_loop("), "{spawn}");
        assert_eq!(
            src.matches("write_loop(").count(),
            2,
            "write_loop is defined once and run once"
        );
    }

    /// Point 11.
    #[test]
    fn the_journal_is_wired_to_every_press_and_every_end() {
        let session = include_str!("session.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("session prod");
        let hotkey = include_str!("hotkey.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("hotkey prod");
        let lib = include_str!("lib.rs");
        let overlay = include_str!("../../src/overlay.tsx");

        let on_hit = fn_body(hotkey, "on_hit");
        let now = on_hit.find("Instant::now()").expect("on_hit stamps the press");
        let spawn = on_hit
            .find("std::thread::spawn")
            .expect("on_hit hands over to a worker");
        assert!(now < spawn, "the press is stamped before any change of thread:\n{on_hit}");
        assert!(
            on_hit.contains("crate::session::begin(&handle, pressed)"),
            "{on_hit}"
        );

        let begin = fn_body(session, "begin");
        let refused = block_after(begin, "if !step(app, SessionEvent::Press)");
        let note = refused
            .find("latency.refused(pressed)")
            .expect("a refused press is journaled");
        let back = refused.find("return Ok(());").expect("refused branch returns");
        assert!(note < back, "{refused}");
        let after_claim = begin.find(refused).expect("block") + refused.len();
        let opened = begin
            .find("latency.opened(pressed)")
            .expect("an accepted press opens its clock");
        let show = begin.find("freeze_all_then_show").expect("begin freezes");
        assert!(after_claim <= opened && opened < show, "opened right after the claim");
        let frozen = begin.find("latency.frozen(").expect("frozen is marked");
        let open_all = begin.find("overlay::open_all").expect("open_all");
        let shown = begin.find("latency.shown()").expect("shown is marked");
        assert!(
            show < frozen && frozen < open_all && open_all < shown,
            "{begin}"
        );

        let closes = |name: &str, outcome: &str| {
            let body = flat(fn_body(session, name));
            let at = body
                .find("latency.closed(")
                .unwrap_or_else(|| panic!("{name} closes the clock"));
            let call = &body[at..at + body[at..].find(';').expect("statement")];
            assert!(call.contains(outcome), "{name} closes with {outcome}: {call}");
        };
        closes("fail_begin", "Outcome::BeginFailed");
        closes("abort", "Outcome::Cancelled");
        closes("finish", "validation_outcome(&result)");
        let abort = flat(fn_body(session, "abort"));
        assert!(
            abort.find("SessionEvent::Cancel").expect("claim")
                < abort.find("latency.closed(").expect("close"),
            "only an accepted Esc ends the clock"
        );

        let frame = flat(fn_body(session, "invoke_overlay_frame"));
        let refusal = frame
            .find("\"no frozen frame\".to_string())?;")
            .expect("refusal");
        let requested = frame
            .find("latency.requested(")
            .expect("the request number is noted");
        assert!(refusal < requested, "a refused request notes nothing:\n{frame}");

        let at = session
            .find("pub async fn invoke_overlay_painted")
            .expect("overlay_painted is an async command");
        let head = &session[session[..at].rfind("#[tauri::command").expect("command attr")..at];
        assert!(head.contains("rename = \"overlay_painted\""), "{head}");
        let painted = flat(fn_body(session, "invoke_overlay_painted"));
        assert!(
            painted.contains("overlay::label_index(webview.label())"),
            "{painted}"
        );
        assert!(painted.contains("latency.painted(index, seq)"), "{painted}");
        let from = lib.find(".invoke_handler(").expect("invoke_handler");
        let handler = &lib[from..from + lib[from..].find(".run(").expect("run")];
        assert!(
            handler.contains("session::invoke_overlay_painted"),
            "registered:\n{handler}"
        );

        assert!(
            session.contains("pub latency: crate::latency::LatencyProbe,"),
            "the session owns the probe"
        );
        let new = flat(block_after(session, "impl SessionState"));
        assert!(
            new.contains("latency: crate::latency::LatencyProbe::new(crate::latency::default_folder())"),
            "the session probe writes to the app data journal: {new}"
        );

        let at = overlay.find("const paint = (").expect("paint");
        let end = at + overlay[at..].find("\n    };").expect("paint end");
        let paint = &overlay[at..end];
        let put = paint.find("putImageData").expect("putImageData");
        let raf = paint
            .find("requestAnimationFrame(")
            .expect("the signal waits one animation frame");
        let signal = paint
            .find("invoke(\"overlay_painted\", { seq })")
            .expect("the overlay signals its paint under its request number");
        assert!(put < raf && raf < signal, "{paint}");
    }

    /// Point 13 (indicative): the probe of a whole press, measured and printed.
    #[test]
    fn a_whole_press_costs_microseconds() {
        let (tx, rx) = sync_channel(LATENCY_QUEUE);
        let drain = std::thread::spawn(move || rx.into_iter().count());
        let probe = LatencyProbe::with_queue(Some(tx));
        let rounds = 10_000u32;
        let started = Instant::now();
        for _ in 0..rounds {
            probe.opened(Instant::now());
            probe.frozen(2);
            probe.shown();
            probe.requested(0, 1);
            probe.requested(1, 1);
            probe.painted(0, 1);
            probe.painted(1, 1);
            probe.closed(Outcome::Cancelled);
        }
        let mean = started.elapsed() / rounds;
        drop(probe);
        let written = drain.join().expect("drain");
        println!(
            "latency probe: mean {} ns per whole press, {written} lines queued",
            mean.as_nanos()
        );
        assert!(written > 0, "lines reached the queue");
        assert!(mean < Duration::from_micros(50), "mean {mean:?} per press");
    }
}
