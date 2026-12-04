//! Lot 0.6 outgoing drag: native file drag from a mousedown, Cancel deletes that temp.

use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;

use novashot_core::{Files, Frame};
use tauri::{AppHandle, Manager, Runtime, Window};

use crate::platform::OsServices;

/// Result of a native drag session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragResult {
    Dropped,
    Cancel,
}

/// Cleanup hook after a drag ends. Cancel must delete `path` only.
pub fn on_drag_finished(result: DragResult, path: &Path) {
    if result == DragResult::Cancel {
        let _ = std::fs::remove_file(path);
    }
}

/// Plugin 2.1.1 (permissions + crate pin). Drag-out itself uses `drag::start_drag`.
pub fn plugin<R: Runtime>() -> tauri::plugin::TauriPlugin<R> {
    tauri_plugin_drag::init()
}

fn probe_frame() -> Frame {
    const W: u32 = 32;
    const H: u32 = 32;
    let mut rgba = Vec::with_capacity((W * H * 4) as usize);
    for _ in 0..(W * H) {
        rgba.extend_from_slice(&[255, 138, 61, 255]);
    }
    Frame {
        width: W,
        height: H,
        rgba,
    }
}

/// Largest drag ghost, in physical pixels: the frame of the widget (256 × 160).
pub const DRAG_PREVIEW_MAX: (u32, u32) = (256, 160);

/// PNG bytes of the drag ghost of the file at `path`. Empty when no ghost can be made: the
/// crate `drag` then lays no image and the system shows its generic one.
///
/// Un seul réducteur : celui des vignettes du widget et de la pile, borné ici au cadre du
/// fantôme.
#[cfg(windows)]
pub fn drag_preview_png(path: &Path) -> Vec<u8> {
    let ghost = || -> Option<Vec<u8>> {
        let bytes = std::fs::read(path).ok()?;
        let frame = novashot_windows::frame_from_png(&bytes).ok()?;
        let small = novashot_core::thumbnail_within(&frame, DRAG_PREVIEW_MAX);
        novashot_windows::encode_png(&small).ok()
    };
    ghost().unwrap_or_default()
}

#[cfg(not(windows))]
pub fn drag_preview_png(path: &Path) -> Vec<u8> {
    let _ = path;
    Vec::new()
}

fn map_result(result: drag::DragResult) -> DragResult {
    match result {
        drag::DragResult::Dropped => DragResult::Dropped,
        drag::DragResult::Cancel => DragResult::Cancel,
    }
}

/// Write a probe PNG and start a file drag of that path on the main thread.
#[tauri::command]
pub fn start_drag_out<R: Runtime>(app: AppHandle<R>, window: Window<R>) -> Result<(), String> {
    let path: PathBuf = {
        let os = app.state::<OsServices>();
        os.files.write_temp(&probe_frame()).map_err(|e| e.0)?
    };
    start_drag_file(app, window, path, true)
}

/// Native file drag. `delete_on_cancel` is true for the Banc probe, false for the committed capture.
pub fn start_drag_file<R: Runtime>(
    app: AppHandle<R>,
    window: Window<R>,
    path: PathBuf,
    delete_on_cancel: bool,
) -> Result<(), String> {
    let preview = drag_preview_png(&path);
    let (tx, rx) = channel();
    let path_for_drag = path.clone();
    let path_for_cb = path.clone();

    app.run_on_main_thread(move || {
        #[cfg(target_os = "linux")]
        let raw_window = window.gtk_window();
        #[cfg(not(target_os = "linux"))]
        let raw_window = tauri::Result::Ok(window.clone());

        let started = match raw_window {
            Ok(w) => drag::start_drag(
                &w,
                drag::DragItem::Files(vec![path_for_drag.clone()]),
                drag::Image::Raw(preview),
                move |result, _cursor| {
                    if delete_on_cancel {
                        on_drag_finished(map_result(result), &path_for_cb);
                    }
                },
                drag::Options::default(),
            )
            .map_err(|e| e.to_string()),
            Err(e) => Err(e.to_string()),
        };
        if started.is_err() && delete_on_cancel {
            let _ = std::fs::remove_file(&path_for_drag);
        }
        let _ = tx.send(started);
    })
    .map_err(|e| e.to_string())?;

    rx.recv().map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    fn unique_root(name: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir()
            .join("novashot-drag-test")
            .join(format!("{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[cfg(windows)]
    fn sample_frame() -> novashot_core::Frame {
        novashot_core::Frame {
            width: 2,
            height: 2,
            rgba: vec![
                255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
            ],
        }
    }

    #[cfg(windows)]
    #[test]
    fn cancel_deletes_only_this_temp_file() {
        use novashot_windows::WindowsFiles;

        let root = unique_root("cancel");
        let files = WindowsFiles::with_root(root);
        let a = files.write_temp(&sample_frame()).unwrap();
        let b = files.write_temp(&sample_frame()).unwrap();
        assert!(a.exists());
        assert!(b.exists());

        on_drag_finished(DragResult::Cancel, &a);

        assert!(!a.exists(), "Cancel must delete this drag's temp file");
        assert!(b.exists(), "Cancel must not purge sibling temp files");
    }

    /// Point 11: the ghost fits the widget frame, ratio kept, never enlarged, never a side at 0.
    /// The size is the one `thumbnail_within` gives in [`DRAG_PREVIEW_MAX`]. Table of exact
    /// values, then a sweep of 40 × 40 sizes from 1 to 7 801 px for the bounds.
    #[test]
    fn drag_ghost_size_fits_the_widget_frame() {
        let ghost_size = |w, h| novashot_core::thumb_size_within(w, h, DRAG_PREVIEW_MAX);
        let table = [
            ((1920, 1080), (256, 144)),
            ((3840, 2160), (256, 144)),
            ((1080, 1920), (90, 160)),
            ((300, 160), (256, 136)),
            ((256, 160), (256, 160)),
            ((100, 50), (100, 50)),
            ((10_000, 1), (256, 1)),
            ((1, 10_000), (1, 160)),
            ((0, 0), (1, 1)),
        ];
        for ((w, h), expected) in table {
            assert_eq!(ghost_size(w, h), expected, "ghost of {w}×{h}");
        }
        let (max_w, max_h) = DRAG_PREVIEW_MAX;
        assert_eq!((max_w, max_h), (256, 160), "the frame of the widget");
        for i in 0..40u32 {
            for j in 0..40u32 {
                let (w, h) = (1 + i * 200, 1 + j * 200);
                let (pw, ph) = ghost_size(w, h);
                assert!(pw >= 1 && ph >= 1, "{w}×{h} → {pw}×{ph}: a side at 0");
                assert!(pw <= max_w && ph <= max_h, "{w}×{h} → {pw}×{ph} exceeds the frame");
                assert!(pw <= w && ph <= h, "{w}×{h} → {pw}×{ph} is enlarged");
                // Ratio kept to the pixel: the computed side is floored from the exact one.
                let exact_h = f64::from(h) * f64::from(pw) / f64::from(w);
                let exact_w = f64::from(w) * f64::from(ph) / f64::from(h);
                assert!(
                    (f64::from(ph) - exact_h).abs() <= 1.0 || (f64::from(pw) - exact_w).abs() <= 1.0,
                    "{w}×{h} → {pw}×{ph} loses the ratio"
                );
            }
        }
    }

    /// Point 11: the ghost of a real capture file is its thumbnail, not the file's image.
    #[cfg(windows)]
    #[test]
    fn drag_preview_png_is_a_thumbnail_of_the_file() {
        let root = unique_root("preview");
        for ((w, h), expected) in [((1920u32, 1080u32), (256u32, 144u32)), ((100, 50), (100, 50))] {
            let frame = novashot_core::Frame {
                width: w,
                height: h,
                rgba: vec![128; (w * h * 4) as usize],
            };
            let path = root.join(format!("shot-{w}x{h}.png"));
            std::fs::write(&path, novashot_windows::encode_png(&frame).unwrap()).unwrap();
            let started = std::time::Instant::now();
            let ghost = drag_preview_png(&path);
            let spent = started.elapsed();
            let decoded = novashot_windows::frame_from_png(&ghost)
                .unwrap_or_else(|_| panic!("the ghost of {w}×{h} is a PNG"));
            assert_eq!((decoded.width, decoded.height), expected, "ghost of {w}×{h}");
            eprintln!("drag ghost {w}×{h} → {expected:?} in {spent:?}");
        }
    }

    /// Point 13: no ghost can be made → empty bytes, the crate lays no image, the drag goes on.
    #[cfg(windows)]
    #[test]
    fn drag_preview_png_is_empty_when_the_file_cannot_be_read() {
        let root = unique_root("no-preview");
        assert!(drag_preview_png(&root.join("missing.png")).is_empty());
        let garbage = root.join("garbage.png");
        std::fs::write(&garbage, b"not a png at all").unwrap();
        assert!(
            drag_preview_png(&garbage).is_empty(),
            "an unreadable file gives no ghost, never its raw bytes"
        );
    }

    fn prod_of(source: &str) -> &str {
        source.split("#[cfg(test)]").next().expect("prod")
    }

    /// Point 12: one site starts a native drag, and it carries the thumbnail, never the file
    /// image. Inventory swept over every `.rs` of `src/`: `drag::start_drag(` only in drag.rs,
    /// `start_drag_file(` called from the declared callers only.
    #[test]
    fn every_drag_carries_the_thumbnail() {
        let prod = prod_of(include_str!("drag.rs"));
        assert!(
            !prod.contains("Image::File"),
            "the full file image is never the ghost"
        );
        let site = prod
            .split("pub fn start_drag_file")
            .nth(1)
            .and_then(|rest| rest.split("\n}").next())
            .expect("start_drag_file");
        assert!(
            site.contains("drag::Image::Raw(preview)"),
            "the drag carries the in-memory ghost:\n{site}"
        );
        assert!(
            site.contains("let preview = drag_preview_png(&path);"),
            "the ghost is made from the dragged file, before the main thread:\n{site}"
        );
        let ghost = prod
            .split("pub fn drag_preview_png")
            .nth(1)
            .and_then(|rest| rest.split("\n}").next())
            .expect("drag_preview_png");
        assert!(
            ghost.contains("thumbnail_within(&frame, DRAG_PREVIEW_MAX)"),
            "the ghost goes through the one bounded reducer of the core:\n{ghost}"
        );
        assert!(
            !ghost.contains("resize_frame"),
            "no second reducer for the ghost:\n{ghost}"
        );
        // (file, calls of start_drag_file outside its definition) — declared by hand.
        let declared = [("drag.rs", 1usize), ("session.rs", 2usize)];
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut seen = Vec::new();
        for entry in std::fs::read_dir(&dir).expect("src") {
            let path = entry.expect("entry").path();
            if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                continue;
            }
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let source = std::fs::read_to_string(&path).expect("read");
            let body = prod_of(&source);
            let starts = body.matches("drag::start_drag(").count();
            assert_eq!(
                starts,
                usize::from(name == "drag.rs"),
                "{name}: drag::start_drag( must live in drag.rs alone"
            );
            let calls = body.matches("start_drag_file(").count()
                - body.matches("fn start_drag_file(").count();
            if calls > 0 {
                seen.push((name, calls));
            }
        }
        seen.sort();
        let declared: Vec<(String, usize)> =
            declared.iter().map(|(n, c)| (n.to_string(), *c)).collect();
        assert_eq!(seen, declared, "callers of start_drag_file");
    }

    #[test]
    fn host_manifest_pins_drag_2_1_1() {
        let toml = include_str!("../Cargo.toml");
        assert!(
            toml.lines().any(|line| {
                line.contains("tauri-plugin-drag") && line.contains("2.1.1")
            }),
            "src-tauri/Cargo.toml must depend on tauri-plugin-drag 2.1.1"
        );
    }

    #[test]
    fn app_tsx_mousedown_starts_drag_out() {
        let app = include_str!("../../src/App.tsx");
        assert!(
            app.contains("onMouseDown"),
            "App.tsx must start drag on mousedown"
        );
        assert!(
            app.contains("start_drag_out"),
            "App.tsx must invoke start_drag_out"
        );
    }
}
