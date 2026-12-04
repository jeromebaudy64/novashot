//! Banc opérateur « session WGC morte » : arme et capture chaque
//! écran à intervalle fixe, comme un appui de production (placements → arm → capture_screen),
//! pendant que l'opérateur tue les sessions (verrouillage, écran débranché, TDR).
//!
//! Aucune image n'est écrite : chaque capture est réduite à une empreinte FNV-1a 64 de ses
//! octets RGBA. La console du banc imprime une ligne par tour — l'écran qui la montre change
//! donc à chaque tour : deux empreintes égales de suite sur cet écran sont une image gelée.
//!
//! Usage : `session_death_bench <dossier_de_preuves> [durée_s=120] [intervalle_ms=1000]`.
//! Écrit `rounds.csv` (tour par tour), `meta.txt`, `summary.txt` dans le dossier (créé s'il
//! manque ; refuse d'écraser un `rounds.csv` existant). Recette :
//! `docs/bancs/2026-11-11-session-wgc-morte.md`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use novashot_core::Capture;
use novashot_windows::{session_serial, WindowsCapture};

fn main() {
    if let Err(err) = run() {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}

/// What one screen did over the run.
#[derive(Default)]
struct Tally {
    rounds: u32,
    served: u32,
    failed: u32,
    reopened: u32,
    longest_same_hash: u32,
    same_hash_run: u32,
    last_hash: Option<u64>,
    max_capture_ms: f64,
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let dir = PathBuf::from(args.get(1).ok_or("usage: session_death_bench <evidence_dir> [duration_s] [interval_ms]")?);
    let duration = Duration::from_secs(parse(args.get(2), 120)?);
    let interval = Duration::from_millis(parse(args.get(3), 1000)?);
    std::fs::create_dir_all(&dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    let rounds_path = dir.join("rounds.csv");
    // Écrit tour par tour : un plantage (TDR) laisse les tours déjà joués.
    let mut rows = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&rounds_path)
        .map_err(|err| format!("{}: {err} (one run per evidence folder)", rounds_path.display()))?;

    let started_unix = unix_now();
    let listed = WindowsCapture::placements().map_err(|err| err.0)?;
    let mut meta = String::new();
    let _ = writeln!(meta, "argv={:?}", args);
    let _ = writeln!(meta, "started_unix={started_unix}");
    let _ = writeln!(meta, "duration_s={} interval_ms={}", duration.as_secs(), interval.as_millis());
    for hit in &listed {
        let _ = writeln!(meta, "monitor_at_start id={} size={}x{}", hit.id.0, hit.width, hit.height);
    }

    write(&dir.join("meta.txt"), &meta)?;
    let mut csv = String::from("t_ms,round,monitor,width,height,serial_before,serial_after,capture_ms,fnv1a64,outcome\n");
    flush(&mut rows, &mut csv, &rounds_path)?;
    let mut tallies: BTreeMap<u32, Tally> = BTreeMap::new();
    let capture = WindowsCapture::new();
    let clock = Instant::now();
    let mut round = 0u32;
    while clock.elapsed() < duration {
        round += 1;
        // Comme un appui de production (`session::begin`) : la topologie est relue et armée.
        let listed = match WindowsCapture::placements().and_then(|listed| {
            WindowsCapture::arm(&listed)?;
            Ok(listed)
        }) {
            Ok(listed) => listed,
            Err(err) => {
                let _ = writeln!(csv, "{},{round},-,-,-,-,-,-,-,arm_error:{}", clock.elapsed().as_millis(), clean(&err.0));
                println!("round {round}: arm error: {}", err.0);
                flush(&mut rows, &mut csv, &rounds_path)?;
                std::thread::sleep(interval);
                continue;
            }
        };
        let mut line = format!("round {round}:");
        for hit in &listed {
            let before = session_serial(hit.id);
            let shot = Instant::now();
            let result = capture.capture_screen(hit.id);
            let capture_ms = shot.elapsed().as_secs_f64() * 1000.0;
            let after = session_serial(hit.id);
            let tally = tallies.entry(hit.id.0).or_default();
            tally.rounds += 1;
            tally.max_capture_ms = tally.max_capture_ms.max(capture_ms);
            if before.is_some() && before != after {
                tally.reopened += 1;
            }
            let (hash, outcome) = match &result {
                Ok(frame) => {
                    tally.served += 1;
                    let hash = fnv1a64(&frame.rgba);
                    if tally.last_hash == Some(hash) {
                        tally.same_hash_run += 1;
                    } else {
                        tally.same_hash_run = 1;
                    }
                    tally.longest_same_hash = tally.longest_same_hash.max(tally.same_hash_run);
                    tally.last_hash = Some(hash);
                    (format!("{hash:016x}"), "served".to_string())
                }
                Err(err) => {
                    tally.failed += 1;
                    tally.same_hash_run = 0;
                    tally.last_hash = None;
                    ("-".to_string(), format!("error:{}", clean(&err.0)))
                }
            };
            let (width, height) = result
                .as_ref()
                .map(|frame| (frame.width.to_string(), frame.height.to_string()))
                .unwrap_or_else(|_| ("-".into(), "-".into()));
            let _ = writeln!(
                csv,
                "{},{round},{},{width},{height},{},{},{capture_ms:.1},{hash},{outcome}",
                clock.elapsed().as_millis(),
                hit.id.0,
                serial(before),
                serial(after),
            );
            let _ = write!(line, " m{}={}({capture_ms:.0} ms, s{})", hit.id.0, short(&outcome), serial(after));
        }
        println!("{line}");
        flush(&mut rows, &mut csv, &rounds_path)?;
        std::thread::sleep(interval);
    }

    let mut summary = String::new();
    for (id, tally) in &tallies {
        let _ = writeln!(
            summary,
            "monitor={id} rounds={} served={} failed={} reopened={} longest_same_hash={} max_capture_ms={:.1}",
            tally.rounds, tally.served, tally.failed, tally.reopened, tally.longest_same_hash, tally.max_capture_ms
        );
    }
    let _ = writeln!(meta, "ended_unix={} rounds={round}", unix_now());
    write(&dir.join("meta.txt"), &meta)?;
    write(&dir.join("summary.txt"), &summary)?;
    print!("{summary}");
    Ok(())
}

fn parse(arg: Option<&String>, default: u64) -> Result<u64, String> {
    arg.map_or(Ok(default), |raw| raw.parse().map_err(|_| format!("not a number: {raw}")))
}

/// Appends the rows of the round to `rounds.csv`, on disk before the next round starts.
fn flush(rows: &mut std::fs::File, csv: &mut String, path: &Path) -> Result<(), String> {
    use std::io::Write as _;
    rows.write_all(csv.as_bytes())
        .and_then(|()| rows.flush())
        .map_err(|err| format!("{}: {err}", path.display()))?;
    csv.clear();
    Ok(())
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|err| format!("{}: {err}", path.display()))
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_secs())
        .unwrap_or(0)
}

fn serial(value: Option<u64>) -> String {
    value.map_or_else(|| "-".into(), |serial| serial.to_string())
}

/// One CSV field: no comma, no line break.
fn clean(text: &str) -> String {
    text.replace([',', '\n', '\r'], " ")
}

fn short(outcome: &str) -> &str {
    if outcome == "served" {
        "ok"
    } else {
        "ERR"
    }
}

/// FNV-1a 64 of `bytes`: identity of an image within a run, never its content.
fn fnv1a64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}
