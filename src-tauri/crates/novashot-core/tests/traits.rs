use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use novashot_core::{
    commit_crop, commit_frame, freeze_screen, on_hotkey, recopy_image, Capture, CaptureError,
    Clipboard, ClipboardError, CopyFailure, Files, FilesError, Frame, MonitorId, PhysicalPx,
    Region, SurfaceId, SurfaceLevel, WindowId, Windowing, WindowingError,
};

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

struct MockCapture {
    log: Arc<CallLog>,
    frame: Frame,
}

impl Capture for MockCapture {
    fn capture_screen(&self, _monitor: MonitorId) -> Result<Frame, CaptureError> {
        self.log.push("capture_screen");
        Ok(self.frame.clone())
    }

    fn capture_window(&self, _window: WindowId) -> Result<Frame, CaptureError> {
        self.log.push("capture_window");
        Ok(self.frame.clone())
    }

    fn capture_region(&self, region: Region) -> Result<Frame, CaptureError> {
        self.log.push("capture_region");
        // Pixels physiques : 200×100 reste 200×100. Un mock ×1.5 (300×150) ferait échouer le test.
        let width = region.width.0;
        let height = region.height.0;
        Ok(Frame {
            width,
            height,
            rgba: vec![0; (width as usize) * (height as usize) * 4],
        })
    }
}

struct MockClipboard {
    log: Arc<CallLog>,
}

impl Clipboard for MockClipboard {
    fn write_image_and_path(&self, _image: &Frame, _path: &Path) -> Result<(), ClipboardError> {
        self.log.push("write_image_and_path");
        Ok(())
    }

    fn write_file(&self, _path: &Path) -> Result<(), ClipboardError> {
        self.log.push("write_file");
        Ok(())
    }
}

struct MockWindowing {
    log: Arc<CallLog>,
}

impl Windowing for MockWindowing {
    fn create_overlay(&self) -> Result<SurfaceId, WindowingError> {
        self.log.push("create_overlay");
        Ok(SurfaceId(1))
    }

    fn create_widget(&self) -> Result<SurfaceId, WindowingError> {
        self.log.push("create_widget");
        Ok(SurfaceId(2))
    }

    fn set_level(&self, _surface: SurfaceId, _level: SurfaceLevel) -> Result<(), WindowingError> {
        self.log.push("set_level");
        Ok(())
    }
}

struct MockFiles {
    log: Arc<CallLog>,
    path: PathBuf,
}

impl Files for MockFiles {
    fn write_temp(&self, _image: &Frame) -> Result<PathBuf, FilesError> {
        self.log.push("write_temp");
        Ok(self.path.clone())
    }

    fn purge(&self) -> Result<u32, FilesError> {
        self.log.push("purge");
        Ok(0)
    }
}

fn black_frame() -> Frame {
    Frame {
        width: 10,
        height: 10,
        rgba: vec![0; 10 * 10 * 4],
    }
}

/// Pixel (x, y) = [x, y, 7, 255]. Top-left 10×10 of a larger frame matches a 10×10 frame.
fn unique_rgba_frame(width: u32, height: u32) -> Frame {
    let mut rgba = Vec::with_capacity((width as usize) * (height as usize) * 4);
    for y in 0..height {
        for x in 0..width {
            rgba.extend_from_slice(&[x as u8, y as u8, 7, 255]);
        }
    }
    Frame {
        width,
        height,
        rgba,
    }
}

struct PanicCapture;

impl Capture for PanicCapture {
    fn capture_screen(&self, _monitor: MonitorId) -> Result<Frame, CaptureError> {
        panic!("commit_crop must not call capture_screen");
    }

    fn capture_window(&self, _window: WindowId) -> Result<Frame, CaptureError> {
        panic!("commit_crop must not call capture_window");
    }

    fn capture_region(&self, _region: Region) -> Result<Frame, CaptureError> {
        panic!("commit_crop must not call capture_region");
    }
}

fn white_opaque_frame() -> Frame {
    let mut rgba = Vec::with_capacity(10 * 10 * 4);
    for _ in 0..100 {
        rgba.extend_from_slice(&[255, 255, 255, 255]);
    }
    Frame {
        width: 10,
        height: 10,
        rgba,
    }
}

/// Opaque black: RGB 0, alpha 255. Averaging alpha would yield 63.75, not 0.
fn opaque_black_frame() -> Frame {
    let mut rgba = Vec::with_capacity(10 * 10 * 4);
    for _ in 0..100 {
        rgba.extend_from_slice(&[0, 0, 0, 255]);
    }
    Frame {
        width: 10,
        height: 10,
        rgba,
    }
}

fn sample_region() -> Region {
    Region {
        monitor: MonitorId(0),
        x: PhysicalPx(0),
        y: PhysicalPx(0),
        width: PhysicalPx(10),
        height: PhysicalPx(10),
    }
}

#[test]
fn luminance_mean_black_10x10_is_zero() {
    assert_eq!(black_frame().luminance_mean(), 0.0);
}

#[test]
fn luminance_mean_white_opaque_10x10_is_255() {
    assert_eq!(white_opaque_frame().luminance_mean(), 255.0);
}

#[test]
fn luminance_mean_opaque_black_ignores_alpha() {
    assert_eq!(opaque_black_frame().luminance_mean(), 0.0);
}

#[test]
fn capture_region_200x100_yields_frame_200x100() {
    let capture = MockCapture {
        log: CallLog::new(),
        frame: black_frame(),
    };
    let region = Region {
        monitor: MonitorId(0),
        x: PhysicalPx(0),
        y: PhysicalPx(0),
        width: PhysicalPx(200),
        height: PhysicalPx(100),
    };
    let frame = capture.capture_region(region).unwrap();
    assert_eq!(
        (frame.width, frame.height),
        (200, 100),
        "physical pixels, not DPI-scaled 300×150"
    );
}

#[test]
fn mock_implements_all_ten_methods() {
    let log = CallLog::new();
    let frame = black_frame();
    let capture = MockCapture {
        log: Arc::clone(&log),
        frame: frame.clone(),
    };
    let clipboard = MockClipboard {
        log: Arc::clone(&log),
    };
    let windowing = MockWindowing {
        log: Arc::clone(&log),
    };
    let files = MockFiles {
        log: Arc::clone(&log),
        path: PathBuf::from("temp.png"),
    };

    capture.capture_screen(MonitorId(0)).unwrap();
    capture.capture_window(WindowId(1)).unwrap();
    capture.capture_region(sample_region()).unwrap();
    clipboard
        .write_image_and_path(&frame, Path::new("temp.png"))
        .unwrap();
    clipboard.write_file(Path::new("temp.png")).unwrap();
    windowing.create_overlay().unwrap();
    windowing.create_widget().unwrap();
    windowing
        .set_level(SurfaceId(1), SurfaceLevel::Overlay)
        .unwrap();
    files.write_temp(&frame).unwrap();
    files.purge().unwrap();

    let names = log.names();
    assert_eq!(
        names,
        [
            "capture_screen",
            "capture_window",
            "capture_region",
            "write_image_and_path",
            "write_file",
            "create_overlay",
            "create_widget",
            "set_level",
            "write_temp",
            "purge",
        ]
    );
}

#[test]
fn freeze_screen_calls_capture_screen_once() {
    let log = CallLog::new();
    let capture = MockCapture {
        log: Arc::clone(&log),
        frame: black_frame(),
    };

    let frame = freeze_screen(&capture, MonitorId(0)).unwrap();
    assert_eq!(frame, black_frame());
    assert_eq!(log.names(), ["capture_screen"]);
    assert!(!log.names().contains(&"capture_region"));
    assert!(!log.names().contains(&"capture_window"));
}

#[test]
fn on_hotkey_captures_writes_temp_then_image_and_path_not_file() {
    let log = CallLog::new();
    let capture = MockCapture {
        log: Arc::clone(&log),
        frame: black_frame(),
    };
    let clipboard = MockClipboard {
        log: Arc::clone(&log),
    };
    let files = MockFiles {
        log: Arc::clone(&log),
        path: PathBuf::from("temp.png"),
    };

    let path = on_hotkey(&capture, &files, &clipboard, sample_region()).unwrap();
    assert_eq!(path, PathBuf::from("temp.png"));
    assert_eq!(
        log.names(),
        ["capture_region", "write_temp", "write_image_and_path"]
    );
    assert!(!log.names().contains(&"write_file"));
}

#[test]
fn core_has_no_points_to_px() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut hits = Vec::new();
    collect_rs(&root, &mut hits);
    assert!(
        !hits.is_empty(),
        "expected Rust sources under {}",
        root.display()
    );
    let forbidden = ["points", "to", "px"].join("_");
    for path in hits {
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            !text.contains(&forbidden),
            "{} must not define {forbidden}",
            path.display()
        );
    }
}

#[test]
fn crop_10x10_from_origin_is_top_left_pixels() {
    let frozen = unique_rgba_frame(20, 20);
    let cropped = frozen
        .crop(0, 0, 10, 10)
        .expect("10×10 from origin is in bounds");
    assert_eq!((cropped.width, cropped.height), (10, 10));
    assert_eq!(
        cropped.rgba,
        unique_rgba_frame(10, 10).rgba,
        "crop(0,0,10,10) must be the top-left 10×10 pixels"
    );
}

#[test]
fn crop_out_of_bounds_err() {
    let frozen = unique_rgba_frame(20, 20);
    assert!(frozen.crop(11, 0, 10, 10).is_err());
    assert!(frozen.crop(0, 11, 10, 10).is_err());
    assert!(frozen.crop(0, 0, 21, 10).is_err());
    assert!(frozen.crop(0, 0, 10, 21).is_err());
    assert!(frozen.crop(0, 0, 0, 10).is_err());
    assert!(frozen.crop(0, 0, 10, 0).is_err());
}

#[test]
fn commit_crop_does_not_call_capture() {
    let log = CallLog::new();
    let files = MockFiles {
        log: Arc::clone(&log),
        path: PathBuf::from("crop.png"),
    };
    let clipboard = MockClipboard {
        log: Arc::clone(&log),
    };
    let frozen = unique_rgba_frame(20, 20);
    // In scope so a future signature that threads Capture through this test panics.
    let capture = PanicCapture;

    let path = commit_crop(&frozen, 0, 0, 10, 10, &files, &clipboard)
        .expect("in-bounds crop commit");
    assert_eq!(path, PathBuf::from("crop.png"));
    assert_eq!(log.names(), ["write_temp", "write_image_and_path"]);
    assert!(!log.names().contains(&"write_file"));
    let _ = &capture;
}

#[test]
fn recopy_after_commit_writes_image_and_path_twice() {
    let log = CallLog::new();
    let files = MockFiles {
        log: Arc::clone(&log),
        path: PathBuf::from("crop.png"),
    };
    let clipboard = MockClipboard {
        log: Arc::clone(&log),
    };
    let frozen = unique_rgba_frame(20, 20);
    let path = commit_crop(&frozen, 0, 0, 10, 10, &files, &clipboard)
        .expect("in-bounds crop commit");
    let cropped = frozen.crop(0, 0, 10, 10).expect("crop");
    recopy_image(&cropped, &path, &clipboard).expect("recopy");
    let writes = log
        .names()
        .into_iter()
        .filter(|name| *name == "write_image_and_path")
        .count();
    assert_eq!(
        writes, 2,
        "Copier after commit must call write_image_and_path again"
    );
    assert!(!log.names().contains(&"write_file"));
}

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if path.is_dir() {
            if name == "target" {
                continue;
            }
            collect_rs(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

// ───────────── Copie : presse-papiers refusé ≠ écriture échouée ─────────────

struct RefusingClipboard {
    log: Arc<CallLog>,
}

impl Clipboard for RefusingClipboard {
    fn write_image_and_path(&self, _image: &Frame, _path: &Path) -> Result<(), ClipboardError> {
        self.log.push("write_image_and_path");
        Err(ClipboardError("OpenClipboard failed".into()))
    }

    fn write_file(&self, _path: &Path) -> Result<(), ClipboardError> {
        self.log.push("write_file");
        Err(ClipboardError("OpenClipboard failed".into()))
    }
}

struct FailingFiles {
    log: Arc<CallLog>,
}

impl Files for FailingFiles {
    fn write_temp(&self, _image: &Frame) -> Result<PathBuf, FilesError> {
        self.log.push("write_temp");
        Err(FilesError("disk full".into()))
    }

    fn purge(&self) -> Result<u32, FilesError> {
        Ok(0)
    }
}

/// Point 1: two failures, and only two, each with its own stable code.
#[test]
fn copy_failure_codes_are_closed_and_distinct() {
    assert_eq!(
        CopyFailure::ALL,
        [CopyFailure::WriteFailed, CopyFailure::ClipboardRefused]
    );
    let codes: Vec<&str> = CopyFailure::ALL.iter().map(|f| f.code()).collect();
    assert_eq!(codes, ["write_failed", "clipboard_refused"]);
    assert_ne!(codes[0], codes[1], "the two failures must be told apart");
}

/// Point 2: a failed write never reaches the clipboard; a refused clipboard keeps the path.
#[test]
fn commit_frame_tells_a_refused_clipboard_from_a_failed_write() {
    let log = CallLog::new();
    let files = FailingFiles {
        log: Arc::clone(&log),
    };
    let clipboard = MockClipboard {
        log: Arc::clone(&log),
    };
    let err = commit_frame(&black_frame(), &files, &clipboard).expect_err("write fails");
    assert_eq!(err.failure, CopyFailure::WriteFailed);
    assert_eq!(err.written, None, "nothing was written");
    assert_eq!(log.names(), ["write_temp"], "a failed write never reaches the clipboard");

    let log = CallLog::new();
    let path = PathBuf::from("capture-1-2.png");
    let files = MockFiles {
        log: Arc::clone(&log),
        path: path.clone(),
    };
    let clipboard = RefusingClipboard {
        log: Arc::clone(&log),
    };
    let err = commit_frame(&black_frame(), &files, &clipboard).expect_err("clipboard refuses");
    assert_eq!(err.failure, CopyFailure::ClipboardRefused);
    assert_eq!(err.written, Some(path), "the file is written: the commit keeps its path");
    assert_eq!(log.names(), ["write_temp", "write_image_and_path"]);
}
