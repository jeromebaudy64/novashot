//! Banc 0.3 : capture fenêtre / région, PNG, `width height luminance_mean`.

use std::env;
use std::path::{Path, PathBuf};

use novashot_core::{Capture, PhysicalPx, Region};

use crate::yellow::scan_wgc_yellow_border;
use crate::WindowsCapture;

pub fn run_capture_bench(backend: &str) {
    if let Err(err) = run_inner(backend) {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}

struct Args {
    title: Option<String>,
    out: Option<PathBuf>,
    region: Option<(u32, u32)>,
    monitor: Option<u32>,
    x: u32,
    y: u32,
    list: bool,
}

fn run_inner(backend: &str) -> Result<(), String> {
    let args = parse_args()?;
    if args.list {
        list()?;
        return Ok(());
    }

    let capture = WindowsCapture::new();
    let frame = if let Some((width, height)) = args.region {
        let monitor = pick_monitor(args.monitor)?;
        let region = Region {
            monitor: monitor.id,
            x: PhysicalPx(args.x),
            y: PhysicalPx(args.y),
            width: PhysicalPx(width),
            height: PhysicalPx(height),
        };
        eprintln!(
            "backend={backend} region={}x{} origin={},{} monitor={} scale={:.2} {}x{}",
            width,
            height,
            args.x,
            args.y,
            monitor.id.0,
            monitor.scale,
            monitor.width,
            monitor.height
        );
        capture.capture_region(region).map_err(|e| e.0)?
    } else {
        let window = match args.title {
            Some(title) => WindowsCapture::find_window_by_title_substr(&title).map_err(|e| e.0)?,
            None => WindowsCapture::find_default_bench_window().map_err(|e| e.0)?,
        };
        eprintln!(
            "backend={backend} window_id={} title={:?}",
            window.id.0, window.title
        );
        capture.capture_window(window.id).map_err(|e| e.0)?
    };

    let yellow = scan_wgc_yellow_border(&frame);
    eprintln!(
        "yellow_border={} hits={} edge={}",
        if yellow.present() { "yes" } else { "no" },
        yellow.yellow_pixels,
        yellow.edge_pixels
    );

    let out = args
        .out
        .unwrap_or_else(|| PathBuf::from(format!("capture-{backend}.png")));
    save_png(&frame, &out)?;
    eprintln!("wrote={}", out.display());

    println!(
        "{} {} {:.2}",
        frame.width,
        frame.height,
        frame.luminance_mean()
    );
    Ok(())
}

fn list() -> Result<(), String> {
    eprintln!("monitors:");
    for monitor in WindowsCapture::list_monitors().map_err(|e| e.0)? {
        eprintln!(
            "  id={} {} {}x{} scale={:.2} primary={}",
            monitor.id.0,
            monitor.name,
            monitor.width,
            monitor.height,
            monitor.scale,
            monitor.primary
        );
    }
    eprintln!("windows:");
    for window in xcap::Window::all().map_err(|e| e.to_string())? {
        if window.is_minimized().unwrap_or(true) {
            continue;
        }
        let title = window.title().unwrap_or_default();
        if title.is_empty() {
            continue;
        }
        let id = window.id().unwrap_or(0);
        eprintln!("  id={id} title={title:?}");
    }
    Ok(())
}

fn pick_monitor(id: Option<u32>) -> Result<crate::MonitorInfo, String> {
    let monitors = WindowsCapture::list_monitors().map_err(|e| e.0)?;
    if monitors.is_empty() {
        return Err("no monitor found".into());
    }
    if let Some(id) = id {
        return monitors
            .into_iter()
            .find(|m| m.id.0 == id)
            .ok_or_else(|| format!("monitor {id} not found"));
    }
    Ok(monitors
        .iter()
        .find(|m| m.primary)
        .cloned()
        .unwrap_or_else(|| monitors[0].clone()))
}

fn save_png(frame: &novashot_core::Frame, path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    let buffer = image::RgbaImage::from_raw(frame.width, frame.height, frame.rgba.clone())
        .ok_or_else(|| "frame byte length does not match dimensions".to_string())?;
    buffer.save(path).map_err(|e| e.to_string())
}

fn parse_args() -> Result<Args, String> {
    let mut title = None;
    let mut out = None;
    let mut region = None;
    let mut monitor = None;
    let mut x = 50u32;
    let mut y = 50u32;
    let mut list = false;
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--list" => list = true,
            "--title" => title = Some(required_value("--title", args.next())?),
            "--out" => out = Some(PathBuf::from(required_value("--out", args.next())?)),
            "--monitor" => {
                monitor = Some(
                    required_value("--monitor", args.next())?
                        .parse()
                        .map_err(|_| "invalid --monitor".to_string())?,
                );
            }
            "--x" => {
                x = required_value("--x", args.next())?
                    .parse()
                    .map_err(|_| "invalid --x".to_string())?;
            }
            "--y" => {
                y = required_value("--y", args.next())?
                    .parse()
                    .map_err(|_| "invalid --y".to_string())?;
            }
            "--region" => {
                let spec = required_value("--region", args.next())?;
                region = Some(parse_region(&spec)?);
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(Args {
        title,
        out,
        region,
        monitor,
        x,
        y,
        list,
    })
}

fn required_value(flag: &str, value: Option<String>) -> Result<String, String> {
    value.ok_or_else(|| format!("{flag} requires a value"))
}

fn parse_region(spec: &str) -> Result<(u32, u32), String> {
    let sep = spec
        .find('x')
        .or_else(|| spec.find('×'))
        .or_else(|| spec.find(','))
        .ok_or_else(|| format!("invalid --region {spec} (expected WxH)"))?;
    let width: u32 = spec[..sep]
        .parse()
        .map_err(|_| format!("invalid --region width in {spec}"))?;
    let height: u32 = spec[sep + 1..]
        .parse()
        .map_err(|_| format!("invalid --region height in {spec}"))?;
    if width == 0 || height == 0 {
        return Err("--region must be non-zero".into());
    }
    Ok((width, height))
}
