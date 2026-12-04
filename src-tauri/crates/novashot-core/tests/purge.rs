//! Lot 4.3 — occupation and auto-purge are functions, not wiring.
//! Bound swept and declared: delays {1, 7, 30} days (24 h | 7 j | 30 j).

use std::time::{Duration, UNIX_EPOCH};

use novashot_core::{
    auto_purge_wanted, generated_file_name, is_generated_name, is_purgeable, occupation_from_sizes,
    older_than, purge_max_age, EntryKind, GeneratedKind, Occupation, PURGE_DELAY_DAYS,
};

#[test]
fn occupation_from_sizes_sums_count_and_bytes() {
    assert_eq!(
        occupation_from_sizes(std::iter::empty()),
        Occupation { count: 0, bytes: 0 },
        "an empty temp is 0 files, 0 bytes — not a mockup figure"
    );
    assert_eq!(
        occupation_from_sizes([512]),
        Occupation {
            count: 1,
            bytes: 512
        }
    );
    assert_eq!(
        occupation_from_sizes([100, 200, 300]),
        Occupation {
            count: 3,
            bytes: 600
        }
    );
}

#[test]
fn purge_delay_days_is_the_closed_product_set() {
    assert_eq!(
        PURGE_DELAY_DAYS,
        [1, 7, 30],
        "auto-purge delays are 24 h | 7 j | 30 j, nothing else"
    );
}

#[test]
fn purge_max_age_sweeps_the_three_declared_delays() {
    // Bound: the product offers exactly these three delays. A 1-hour unit
    // would pass a sample of "7" and fail 24 h.
    assert_eq!(purge_max_age(1), Duration::from_secs(24 * 3600), "24 h");
    assert_eq!(
        purge_max_age(7),
        Duration::from_secs(7 * 24 * 3600),
        "7 j"
    );
    assert_eq!(
        purge_max_age(30),
        Duration::from_secs(30 * 24 * 3600),
        "30 j"
    );
    for days in PURGE_DELAY_DAYS {
        assert_eq!(
            purge_max_age(days),
            Duration::from_secs(u64::from(days) * 24 * 3600),
            "days={days}"
        );
    }
}

#[test]
fn older_than_is_strict_on_each_declared_delay() {
    let now = UNIX_EPOCH + Duration::from_secs(10_000_000);
    for days in PURGE_DELAY_DAYS {
        let max_age = purge_max_age(days);
        let stale = now - max_age - Duration::from_secs(1);
        let fresh = now - max_age + Duration::from_secs(1);
        let edge = now - max_age;
        assert!(
            older_than(stale, now, max_age),
            "days={days}: a file older than the delay is stale"
        );
        assert!(
            !older_than(fresh, now, max_age),
            "days={days}: a file younger than the delay is kept"
        );
        assert!(
            !older_than(edge, now, max_age),
            "days={days}: exactly the delay is not older than (strict)"
        );
    }
}

#[test]
fn auto_purge_off_never_wants_a_delete() {
    assert!(
        !auto_purge_wanted(false, true),
        "OFF = 0 auto, even when the file is stale"
    );
    assert!(!auto_purge_wanted(false, false));
    assert!(
        auto_purge_wanted(true, true),
        "ON deletes only stale files"
    );
    assert!(
        !auto_purge_wanted(true, false),
        "ON keeps files inside the delay"
    );
}

// ───────────── Purge prudente : noms générés seulement, aucun lien ─────────────

/// Near misses of the two generated motifs: none was written by NovaShot.
const NEAR_MISSES: [&str; 15] = [
    "capture.png",
    "capture-1.png",
    "capture-1-2-3.png",
    "capture-a-2.png",
    "capture--2.png",
    "capture-1-.png",
    "capture-1-2.png.bak",
    "capture-1-2.PNG",
    "Capture-1-2.png",
    "x-capture-1-2.png",
    "capture-1-2.jpg",
    "annotated-1.png",
    "notes.txt",
    "photo.png",
    "",
];

#[test]
fn generated_names_round_trip_for_every_kind() {
    for kind in GeneratedKind::ALL {
        for (nanos, seq) in [(0u128, 0u64), (1, 2), (u128::MAX, u64::MAX)] {
            let name = generated_file_name(kind, nanos, seq);
            assert!(name.starts_with(kind.prefix()), "{name}");
            assert!(name.ends_with(".png"), "{name}");
            assert!(is_generated_name(&name), "{kind:?}: {name} is generated");
        }
    }
    assert_eq!(generated_file_name(GeneratedKind::Capture, 12, 3), "capture-12-3.png");
    assert_eq!(generated_file_name(GeneratedKind::Annotated, 12, 3), "annotated-12-3.png");
}

#[test]
fn is_generated_name_refuses_every_near_miss() {
    for name in NEAR_MISSES {
        assert!(!is_generated_name(name), "{name:?} was not written by NovaShot");
    }
}

#[test]
fn purge_takes_only_regular_files_with_a_generated_name() {
    let kinds = [EntryKind::File, EntryKind::Directory, EntryKind::Link];
    let mut names = vec![
        generated_file_name(GeneratedKind::Capture, 1, 2),
        generated_file_name(GeneratedKind::Annotated, 3, 4),
    ];
    names.extend(NEAR_MISSES.iter().map(|name| name.to_string()));
    for kind in kinds {
        for name in &names {
            let expected = kind == EntryKind::File && is_generated_name(name);
            assert_eq!(
                is_purgeable(name, kind),
                expected,
                "{kind:?} {name:?}: only a regular file with a generated name"
            );
        }
    }
    assert!(is_purgeable("capture-1-2.png", EntryKind::File));
    assert!(!is_purgeable("capture-1-2.png", EntryKind::Link), "a link is never followed");
    assert!(!is_purgeable("capture-1-2.png", EntryKind::Directory));
    assert!(!is_purgeable("photo.png", EntryKind::File));
}
