//! Banc gel chaud : N captures WGC persistantes en parallèle, puis encode Fast.
//! Imprime `capture_ms`, `encode_ms`, `n`, dimensions (premier hit après arm, puis chaud),
//! puis `idle` et `silent` : 12 s sans appui, puis un gel. Un écran immobile ne livre rien ;
//! au-delà de 5 s de silence sa session n'est plus prouvée vivante. `idle` dit ce que ces 12 s
//! ont coûté au process (CPU) et combien de sessions ont été rouvertes avant l'appui ;
//! `silent` dit combien l'ont été à l'appui (`reopened_at_press`), c'est-à-dire payées par le
//! gel. La ligne `arm` (ouverture + première image) donne le coût d'une réouverture.

use std::time::{Duration, Instant};

use novashot_core::{Capture, Files};
use novashot_windows::{session_serial, WindowsCapture, WindowsFiles};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

/// Longer than the 5 s silence after which a session is no longer proven alive.
const SILENCE: Duration = Duration::from_secs(12);

/// How often the serials are read during the silence (a reopening changes a serial).
const SAMPLE: Duration = Duration::from_millis(100);

fn main() {
    if let Err(err) = run() {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let listed = WindowsCapture::placements().map_err(|err| err.0)?;
    if listed.is_empty() {
        return Err("no monitor".into());
    }
    // L'armement ouvre chaque session et attend sa première image : c'est aussi ce que coûte
    // une réouverture (session morte, ou muette au-delà de 5 s).
    // Le CPU de l'armement borne celui d'une réouverture d'arrière-plan (création du
    // périphérique comprise, que la réouverture n'a pas à payer).
    let arm_cpu = cpu_ms()?;
    let armed = Instant::now();
    WindowsCapture::arm(&listed).map_err(|err| err.0)?;
    println!(
        "arm arm_ms={:.1} cpu_ms={:.1} n={}",
        armed.elapsed().as_secs_f64() * 1000.0,
        cpu_ms()? - arm_cpu,
        listed.len()
    );
    let capture = WindowsCapture::new();
    let files = WindowsFiles::new();

    let (capture_ms, encode_ms, dims) = freeze_once(&capture, &files, &listed)?;
    println!(
        "first capture_ms={capture_ms:.1} encode_ms={encode_ms:.1} n={} dimensions={}",
        listed.len(),
        format_dims(&dims)
    );

    let (capture_ms, encode_ms, dims) = freeze_once(&capture, &files, &listed)?;
    println!(
        "warm capture_ms={capture_ms:.1} encode_ms={encode_ms:.1} n={} dimensions={}",
        listed.len(),
        format_dims(&dims)
    );

    // Le silence : aucun appui pendant 12 s. Les numéros de série sont relus toutes les
    // 100 ms ; chaque changement est une réouverture faite hors de l'appui.
    let cpu_before = cpu_ms()?;
    let idle_started = Instant::now();
    let mut seen = serials(&listed);
    let mut reopened_before_press = 0usize;
    while idle_started.elapsed() < SILENCE {
        std::thread::sleep(SAMPLE);
        let now = serials(&listed);
        reopened_before_press += changes(&seen, &now);
        seen = now;
    }
    let idle_ms = idle_started.elapsed().as_secs_f64() * 1000.0;
    let idle_cpu = cpu_ms()? - cpu_before;
    println!(
        "idle over_ms={idle_ms:.0} cpu_ms={idle_cpu:.1} cpu_ms_per_s={:.2} \
         reopened_before_press={reopened_before_press} n={}",
        idle_cpu * 1000.0 / idle_ms,
        listed.len()
    );

    let (capture_ms, encode_ms, dims) = freeze_once(&capture, &files, &listed)?;
    let reopened_at_press = changes(&seen, &serials(&listed));
    println!(
        "silent capture_ms={capture_ms:.1} encode_ms={encode_ms:.1} n={} \
         reopened_at_press={reopened_at_press} after_ms={} dimensions={}",
        listed.len(),
        SILENCE.as_millis(),
        format_dims(&dims)
    );
    Ok(())
}

/// Serial of each screen's open session, in `listed` order.
fn serials(listed: &[novashot_windows::MonitorPlacement]) -> Vec<Option<u64>> {
    listed.iter().map(|hit| session_serial(hit.id)).collect()
}

/// How many screens changed session between two readings.
fn changes(was: &[Option<u64>], now: &[Option<u64>]) -> usize {
    was.iter().zip(now).filter(|(was, now)| was != now).count()
}

/// User + kernel CPU time of this process, in milliseconds.
fn cpu_ms() -> Result<f64, String> {
    let mut creation = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut creation,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    }
    .map_err(|err| format!("GetProcessTimes: {err}"))?;
    let ticks = |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    // FILETIME compte des tranches de 100 ns.
    Ok((ticks(kernel) + ticks(user)) as f64 / 10_000.0)
}

fn freeze_once(
    capture: &WindowsCapture,
    files: &WindowsFiles,
    listed: &[novashot_windows::MonitorPlacement],
) -> Result<(f64, f64, Vec<(u32, u32)>), String> {
    let started = Instant::now();
    let frames: Vec<_> = std::thread::scope(|scope| {
        listed
            .iter()
            .map(|hit| {
                let capture = capture;
                let id = hit.id;
                scope.spawn(move || capture.capture_screen(id))
            })
            .map(|join| join.join().expect("capture thread"))
            .collect()
    });
    let capture_ms = started.elapsed().as_secs_f64() * 1000.0;

    let mut dims = Vec::with_capacity(frames.len());
    let enc_started = Instant::now();
    for frame in frames {
        let frame = frame.map_err(|err| err.0)?;
        dims.push((frame.width, frame.height));
        let path = files.write_temp(&frame).map_err(|err| err.0)?;
        let _ = std::fs::remove_file(path);
    }
    let encode_ms = enc_started.elapsed().as_secs_f64() * 1000.0;
    Ok((capture_ms, encode_ms, dims))
}

fn format_dims(dims: &[(u32, u32)]) -> String {
    dims.iter()
        .map(|(width, height)| format!("{width}x{height}"))
        .collect::<Vec<_>>()
        .join(",")
}
