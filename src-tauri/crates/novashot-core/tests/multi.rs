//! Lot 2.1 — gel de N moniteurs et géométrie local ↔ virtuel.
//!
//! Oracle : `.claude/specs/phase-2-modes-multi-ecrans.md` § 2.1.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use novashot_core::{
    clip_to_local, freeze_all_then_show, widget_shot_for, Capture, CaptureError, Frame,
    LocalRect, MonitorId, OrchestrateError, Placement, VirtualRect,
};

struct CallLog(Mutex<Vec<String>>);

impl CallLog {
    fn new() -> Arc<Self> {
        Arc::new(Self(Mutex::new(Vec::new())))
    }

    fn push(&self, entry: String) {
        self.0.lock().expect("call log").push(entry);
    }

    fn names(&self) -> Vec<String> {
        self.0.lock().expect("call log").clone()
    }

    fn count(&self, prefix: &str) -> usize {
        self.names()
            .iter()
            .filter(|entry| entry.starts_with(prefix))
            .count()
    }

    fn position(&self, entry: &str) -> Option<usize> {
        self.names().iter().position(|name| name == entry)
    }
}

/// Capture qui journalise chaque appel et rend une image marquée par l'id du moniteur.
struct MockCapture {
    log: Arc<CallLog>,
    fail_on: Option<MonitorId>,
    delay: Duration,
}

impl MockCapture {
    fn new(log: &Arc<CallLog>) -> Self {
        Self {
            log: Arc::clone(log),
            fail_on: None,
            delay: Duration::ZERO,
        }
    }

    fn failing(log: &Arc<CallLog>, monitor: MonitorId) -> Self {
        Self {
            log: Arc::clone(log),
            fail_on: Some(monitor),
            delay: Duration::ZERO,
        }
    }

    fn delayed(log: &Arc<CallLog>, delay: Duration) -> Self {
        Self {
            log: Arc::clone(log),
            fail_on: None,
            delay,
        }
    }
}

/// Image 1×1 dont le canal rouge porte l'id du moniteur : le pairing frame↔moniteur se prouve.
fn tagged_frame(monitor: MonitorId) -> Frame {
    Frame {
        width: 1,
        height: 1,
        rgba: vec![monitor.0 as u8, 0, 0, 255],
    }
}

impl Capture for MockCapture {
    fn capture_screen(&self, monitor: MonitorId) -> Result<Frame, CaptureError> {
        if !self.delay.is_zero() {
            std::thread::sleep(self.delay);
        }
        self.log.push(format!("capture_screen({})", monitor.0));
        if self.fail_on == Some(monitor) {
            return Err(CaptureError("capture failed".into()));
        }
        Ok(tagged_frame(monitor))
    }

    fn capture_window(&self, _window: novashot_core::WindowId) -> Result<Frame, CaptureError> {
        self.log.push("capture_window".into());
        Ok(tagged_frame(MonitorId(0)))
    }

    fn capture_region(&self, _region: novashot_core::Region) -> Result<Frame, CaptureError> {
        self.log.push("capture_region".into());
        Ok(tagged_frame(MonitorId(0)))
    }
}

fn placement(id: u32, x: i32, y: i32, width: u32, height: u32, scale: f32) -> Placement {
    Placement {
        monitor: MonitorId(id),
        x,
        y,
        width,
        height,
        scale,
    }
}

/// Trois moniteurs : primaire, un à droite, un à gauche (origine virtuelle négative).
fn three_monitors() -> Vec<Placement> {
    vec![
        placement(11, 0, 0, 1920, 1080, 1.0),
        placement(12, 1920, -581, 5120, 1440, 1.0),
        placement(13, -1920, 0, 1920, 1080, 1.25),
    ]
}

/// Collect the shots `show` received, so a test can read them after the freeze.
fn keep(sink: &Arc<Mutex<Vec<novashot_core::FrozenShot>>>, shots: Vec<novashot_core::FrozenShot>) {
    *sink.lock().expect("sink") = shots;
}

#[test]
fn freeze_all_captures_every_monitor_once_before_the_first_show() {
    let log = CallLog::new();
    let capture = MockCapture::new(&log);
    let monitors = three_monitors();
    let seen = Arc::new(Mutex::new(Vec::new()));

    freeze_all_then_show(&capture, &monitors, |shots| {
        log.push("show".into());
        keep(&seen, shots);
        Ok(())
    })
    .expect("freeze must succeed");

    assert_eq!(seen.lock().expect("sink").len(), 3, "one shot per monitor");
    assert_eq!(
        log.count("capture_screen"),
        3,
        "capture_screen exactly once per monitor, got {:?}",
        log.names()
    );
    for monitor in [11u32, 12, 13] {
        assert_eq!(
            log.count(&format!("capture_screen({monitor})")),
            1,
            "monitor {monitor} must be captured exactly once"
        );
    }
    let show = log.position("show").expect("show must run");
    let last_capture = log
        .names()
        .iter()
        .rposition(|entry| entry.starts_with("capture_screen"))
        .expect("captures");
    assert!(
        last_capture < show,
        "the N freezes must all land before the first overlay is shown: {:?}",
        log.names()
    );
    assert_eq!(log.count("show"), 1, "show runs once, not once per monitor");
}

/// CA-3-d — N = 3 mocks at 50 ms each: wall time < 100 ms proves overlap, show after join,
/// shot order follows placements. Sequential freeze would land around 150 ms.
#[test]
fn freeze_all_captures_three_monitors_in_parallel_before_show() {
    let log = CallLog::new();
    let capture = MockCapture::delayed(&log, Duration::from_millis(50));
    let monitors = three_monitors();
    let seen = Arc::new(Mutex::new(Vec::new()));

    let started = Instant::now();
    freeze_all_then_show(&capture, &monitors, |shots| {
        log.push("show".into());
        assert_eq!(shots.len(), 3, "one shot per placement");
        keep(&seen, shots);
        Ok(())
    })
    .expect("freeze must succeed");
    let wall = started.elapsed();

    assert!(
        wall < Duration::from_millis(100),
        "three 50 ms captures must overlap (wall < 100 ms), got {wall:?}: {:?}",
        log.names()
    );
    let shots = seen.lock().expect("sink").clone();
    assert_eq!(shots.len(), 3);
    for (index, shot) in shots.iter().enumerate() {
        assert_eq!(
            shot.placement, monitors[index],
            "shot order must follow the placement order"
        );
    }

    let names = log.names();
    let show = log.position("show").expect("show must run");
    let last_capture = names
        .iter()
        .rposition(|entry| entry.starts_with("capture_screen"))
        .expect("captures");
    assert!(
        last_capture < show,
        "every capture_screen must finish before show: {names:?}"
    );
    assert_eq!(log.count("show"), 1);
}

#[test]
fn freeze_all_hands_each_monitor_its_own_frame() {
    let log = CallLog::new();
    let capture = MockCapture::new(&log);
    let monitors = three_monitors();
    let seen = Arc::new(Mutex::new(Vec::new()));

    freeze_all_then_show(&capture, &monitors, |shots| {
        keep(&seen, shots);
        Ok(())
    })
    .expect("freeze must succeed");

    let shots = seen.lock().expect("sink").clone();
    let pairs: Vec<(u32, u8)> = shots
        .iter()
        .map(|shot| (shot.placement.monitor.0, shot.frame.rgba[0]))
        .collect();
    assert_eq!(
        pairs,
        vec![(11, 11u8), (12, 12u8), (13, 13u8)],
        "overlay k must receive the Frame of monitor k"
    );
    for (index, shot) in shots.iter().enumerate() {
        assert_eq!(
            shot.placement, monitors[index],
            "shot order must follow the placement order"
        );
    }
}

#[test]
fn freeze_all_never_captures_a_window_or_a_region() {
    let log = CallLog::new();
    let capture = MockCapture::new(&log);

    freeze_all_then_show(&capture, &three_monitors(), |_| Ok(())).expect("freeze must succeed");

    assert_eq!(log.count("capture_window"), 0, "0 capture_window at freeze");
    assert_eq!(log.count("capture_region"), 0, "0 capture_region at freeze");
}

#[test]
fn freeze_all_with_one_monitor_freezes_once_and_shows_once() {
    let log = CallLog::new();
    let capture = MockCapture::new(&log);
    let monitors = vec![placement(11, 0, 0, 1920, 1080, 1.0)];

    freeze_all_then_show(&capture, &monitors, |shots| {
        log.push("show".into());
        assert_eq!(shots.len(), 1, "N = 1 shows exactly one overlay");
        Ok(())
    })
    .expect("freeze must succeed");

    assert_eq!(log.count("capture_screen"), 1);
    assert_eq!(log.count("show"), 1);
}

#[test]
fn freeze_all_failure_shows_nothing() {
    let log = CallLog::new();
    let capture = MockCapture::failing(&log, MonitorId(12));

    let failure = freeze_all_then_show(&capture, &three_monitors(), |_| {
        log.push("show".into());
        Ok(())
    })
    .expect_err("a failed freeze must not succeed");

    assert_eq!(
        log.count("show"),
        0,
        "no overlay may be shown when a freeze fails"
    );
    assert_eq!(failure, OrchestrateError("capture failed".into()));
    assert_eq!(
        log.count("capture_screen"),
        3,
        "parallel freeze joins every monitor before failing: {:?}",
        log.names()
    );
}

#[test]
fn freeze_all_reports_a_show_failure() {
    let log = CallLog::new();
    let capture = MockCapture::new(&log);

    let failure = freeze_all_then_show(&capture, &three_monitors(), |shots| {
        assert_eq!(shots.len(), 3, "show owns every shot when it fails");
        Err(OrchestrateError("overlay failed".into()))
    })
    .expect_err("a failed show must surface");

    assert_eq!(failure, OrchestrateError("overlay failed".into()));
}

#[test]
fn clip_to_local_inside_a_monitor_is_that_monitor_local_rect() {
    let right = placement(12, 1920, 0, 2560, 1440, 1.0);
    let rect = VirtualRect {
        x: 2000,
        y: 100,
        width: 50,
        height: 40,
    };

    assert_eq!(
        clip_to_local(rect, &right),
        Some(LocalRect {
            x: 80,
            y: 100,
            width: 50,
            height: 40
        })
    );
}

#[test]
fn clip_to_local_on_another_monitor_is_none() {
    let primary = placement(11, 0, 0, 1920, 1080, 1.0);
    let rect = VirtualRect {
        x: 2000,
        y: 100,
        width: 50,
        height: 40,
    };

    assert_eq!(
        clip_to_local(rect, &primary),
        None,
        "a rect entirely on B must not crop A"
    );
}

#[test]
fn clip_to_local_straddling_an_edge_keeps_only_the_local_part() {
    let primary = placement(11, 0, 0, 1920, 1080, 1.0);
    let right = placement(12, 1920, 0, 2560, 1440, 1.0);
    let rect = VirtualRect {
        x: 1900,
        y: 100,
        width: 60,
        height: 40,
    };

    assert_eq!(
        clip_to_local(rect, &primary),
        Some(LocalRect {
            x: 1900,
            y: 100,
            width: 20,
            height: 40
        }),
        "A keeps the 20 px left of the edge"
    );
    assert_eq!(
        clip_to_local(rect, &right),
        Some(LocalRect {
            x: 0,
            y: 100,
            width: 40,
            height: 40
        }),
        "B keeps the 40 px right of the edge"
    );
}

#[test]
fn clip_to_local_on_a_negative_origin_monitor() {
    let left = placement(13, -1920, 0, 1920, 1080, 1.0);
    let rect = VirtualRect {
        x: -100,
        y: 10,
        width: 50,
        height: 60,
    };

    assert_eq!(
        clip_to_local(rect, &left),
        Some(LocalRect {
            x: 1820,
            y: 10,
            width: 50,
            height: 60
        })
    );
}

#[test]
fn clip_to_local_clamps_a_rect_wider_than_the_monitor() {
    let primary = placement(11, 0, 0, 1920, 1080, 1.0);
    let rect = VirtualRect {
        x: -500,
        y: -200,
        width: 4000,
        height: 3000,
    };

    assert_eq!(
        clip_to_local(rect, &primary),
        Some(LocalRect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080
        }),
        "the crop never leaves the frozen frame"
    );
}

#[test]
fn clip_to_local_of_an_empty_rect_is_none() {
    let primary = placement(11, 0, 0, 1920, 1080, 1.0);
    for rect in [
        VirtualRect {
            x: 10,
            y: 10,
            width: 0,
            height: 40,
        },
        VirtualRect {
            x: 10,
            y: 10,
            width: 40,
            height: 0,
        },
    ] {
        assert_eq!(clip_to_local(rect, &primary), None, "0 px is not a crop");
    }
}

#[test]
fn clip_to_local_touching_the_edge_from_outside_is_none() {
    let primary = placement(11, 0, 0, 1920, 1080, 1.0);
    let rect = VirtualRect {
        x: 1920,
        y: 0,
        width: 10,
        height: 10,
    };

    assert_eq!(
        clip_to_local(rect, &primary),
        None,
        "x = width is already the next monitor"
    );
}

/// Le gel est la seule source de pixels : aucun chemin de commit ne rappelle `Capture`.
#[test]
fn multi_module_has_no_capture_at_commit() {
    let src = include_str!("../src/multi.rs");
    let prod = src.split("#[cfg(test)]").next().expect("prod source");
    assert!(
        prod.contains("capture_screen"),
        "freeze uses capture_screen"
    );
    assert!(
        !prod.contains("capture_region"),
        "the frozen set is the only source of pixels"
    );
    assert!(
        !prod.contains("capture_window"),
        "the frozen set is the only source of pixels"
    );
}

/// Le crop d'un `LocalRect` reste dans le `Frame` gelé du même moniteur.
#[test]
fn clipped_rect_always_crops_the_frozen_frame() {
    let primary = placement(11, 0, 0, 8, 6, 1.0);
    let frame = Frame {
        width: 8,
        height: 6,
        rgba: vec![9; 8 * 6 * 4],
    };
    let rect = VirtualRect {
        x: -3,
        y: -3,
        width: 100,
        height: 100,
    };
    let local = clip_to_local(rect, &primary).expect("intersection");

    let cropped = frame
        .crop(local.x, local.y, local.width, local.height)
        .expect("a clipped rect must always be croppable");
    assert_eq!((cropped.width, cropped.height), (8, 6));
}
// ────────────────────── Lot 2.4 — sur quel écran le widget se pose ──────────────────────

fn shot_at(id: u32, x: i32, y: i32, width: u32, height: u32) -> novashot_core::FrozenShot {
    novashot_core::FrozenShot {
        placement: placement(id, x, y, width, height, 1.0),
        frame: Frame {
            width,
            height,
            rgba: vec![id as u8; (width as usize) * (height as usize) * 4],
        },
    }
}

/// A à l'origine, B à droite, C à gauche — la topologie du poste de banc.
fn three_shots_abc() -> Vec<novashot_core::FrozenShot> {
    vec![
        shot_at(11, 0, 0, 1920, 1080),
        shot_at(12, 1920, 0, 2560, 1440),
        shot_at(13, -1920, 0, 1920, 1080),
    ]
}

/// Une zone entièrement sur un écran pose le widget sur CET écran, curseur ou pas.
/// Balayage des trois écrans du banc — le domaine des écrans est fermé, celui des zones non.
#[test]
fn a_zone_on_one_screen_places_the_widget_on_that_screen() {
    let shots = three_shots_abc();
    let cases = [
        (VirtualRect { x: 100, y: 50, width: 400, height: 300 }, 0usize),
        (VirtualRect { x: 2020, y: 60, width: 800, height: 600 }, 1),
        (VirtualRect { x: -1800, y: 10, width: 200, height: 100 }, 2),
    ];
    for (rect, want) in cases {
        for cursor in [None, Some(MonitorId(11)), Some(MonitorId(12)), Some(MonitorId(13))] {
            assert_eq!(
                widget_shot_for(&shots, rect, cursor),
                Some(want),
                "{rect:?} lies on one screen: the cursor {cursor:?} decides nothing"
            );
        }
    }
}

/// Zone à cheval : le widget se pose sur le moniteur qui porte **le plus grand nombre de px**
/// de la zone. Les deux sens sont exercés, pour qu'un renversement de comparaison morde.
#[test]
fn a_straddling_zone_places_the_widget_on_the_screen_holding_the_most_pixels() {
    let shots = three_shots_abc();
    // 500 px de large sur A (1420 → 1920), 500 px sur B, mais A est deux fois plus haut ici.
    let mostly_a = VirtualRect { x: 1420, y: 100, width: 1000, height: 200 };
    assert_eq!(widget_shot_for(&shots, mostly_a, None), Some(0));
    // Décalé vers B : 200 px sur A, 800 px sur B.
    let mostly_b = VirtualRect { x: 1720, y: 100, width: 1000, height: 200 };
    assert_eq!(widget_shot_for(&shots, mostly_b, None), Some(1));
    // Vers la gauche : 100 px sur C, 900 px sur A.
    let mostly_a_again = VirtualRect { x: -100, y: 0, width: 1000, height: 200 };
    assert_eq!(widget_shot_for(&shots, mostly_a_again, None), Some(0));
    // Et l'inverse : 900 px sur C, 100 px sur A.
    let mostly_c = VirtualRect { x: -900, y: 0, width: 1000, height: 200 };
    assert_eq!(widget_shot_for(&shots, mostly_c, None), Some(2));
}

/// **Égalité exacte de surface** : c'est le moniteur qui porte le curseur au relâchement qui
/// l'emporte. Les deux branches de l'égalité sont exercées — curseur sur A, puis sur B — pour
/// qu'une constante ne puisse pas passer pour une lecture du curseur.
#[test]
fn an_exact_tie_is_broken_by_the_monitor_carrying_the_cursor() {
    let shots = three_shots_abc();
    // 500 px sur A, 500 px sur B, même hauteur : surfaces strictement égales.
    let tie = VirtualRect { x: 1420, y: 0, width: 1000, height: 100 };
    assert_eq!(
        widget_shot_for(&shots, tie, Some(MonitorId(11))),
        Some(0),
        "the cursor is on A when the release happens"
    );
    assert_eq!(
        widget_shot_for(&shots, tie, Some(MonitorId(12))),
        Some(1),
        "the cursor is on B when the release happens"
    );
}

/// À égalité, un curseur posé sur un écran **qui ne porte pas la zone** ne peut pas décider :
/// le repli est le premier écran gelé, et il est **déclaré**, pas laissé à l'ordre d'itération.
#[test]
fn a_tie_with_the_cursor_elsewhere_falls_back_to_the_first_frozen_screen() {
    let shots = three_shots_abc();
    let tie = VirtualRect { x: 1420, y: 0, width: 1000, height: 100 };
    assert_eq!(widget_shot_for(&shots, tie, Some(MonitorId(13))), Some(0));
    assert_eq!(widget_shot_for(&shots, tie, None), Some(0));
    assert_eq!(widget_shot_for(&shots, tie, Some(MonitorId(999))), Some(0));
}

/// Le curseur ne renverse **jamais** une majorité franche : il ne départage qu'une égalité.
#[test]
fn the_cursor_never_overrides_a_clear_majority() {
    let shots = three_shots_abc();
    let mostly_b = VirtualRect { x: 1720, y: 100, width: 1000, height: 200 };
    for cursor in [MonitorId(11), MonitorId(12), MonitorId(13)] {
        assert_eq!(
            widget_shot_for(&shots, mostly_b, Some(cursor)),
            Some(1),
            "cursor {cursor:?} must not move the widget off the majority screen"
        );
    }
}

/// Une zone hors de tout écran gelé ne pose aucun widget.
#[test]
fn a_zone_outside_every_frozen_screen_places_no_widget() {
    let shots = three_shots_abc();
    for rect in [
        VirtualRect { x: 10_000, y: 0, width: 100, height: 100 },
        VirtualRect { x: 0, y: 5_000, width: 100, height: 100 },
        VirtualRect { x: -9_000, y: 0, width: 10, height: 10 },
    ] {
        assert_eq!(widget_shot_for(&shots, rect, None), None, "{rect:?}");
        assert_eq!(
            widget_shot_for(&shots, rect, Some(MonitorId(11))),
            None,
            "{rect:?} — a cursor cannot conjure a screen that carries no pixel"
        );
    }
    assert_eq!(
        widget_shot_for(&[], VirtualRect { x: 0, y: 0, width: 10, height: 10 }, None),
        None,
        "no freeze, no widget"
    );
}
