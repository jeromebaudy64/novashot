//! Lot 2.2 — `⏎` prend le moniteur du curseur, entier, dans le gel.
//!
//! Oracle : `.claude/specs/phase-2-modes-multi-ecrans.md` § 2.2.

use novashot_core::{screen_ranks, whole_shot_at, Frame, FrozenShot, LocalRect, MonitorId, Placement};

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

fn shot(placement: Placement, frame_width: u32, frame_height: u32) -> FrozenShot {
    FrozenShot {
        frame: Frame {
            width: frame_width,
            height: frame_height,
            rgba: vec![
                placement.monitor.0 as u8;
                (frame_width as usize) * (frame_height as usize) * 4
            ],
        },
        placement,
    }
}

/// A (primaire), B à droite, C à gauche. Le moniteur C porte volontairement un `Frame` plus
/// petit que ses bounds : le rectangle rendu doit suivre le **Frame gelé**, jamais le placement
/// — c'est lui que `Frame::crop` doit pouvoir découper.
fn three_shots() -> Vec<FrozenShot> {
    vec![
        shot(placement(11, 0, 0, 1920, 1080, 1.0), 1920, 1080),
        shot(placement(12, 1920, -581, 2560, 1440, 2.0), 2560, 1440),
        shot(placement(13, -1920, 0, 1920, 1080, 1.25), 1918, 1078),
    ]
}

/// Balayage COMPLET du domaine : les trois moniteurs présents, plus un id absent. Pour un
/// ensemble gelé donné, le domaine des ids de curseur est fermé — c'est cet ensemble, plus
/// « hors ensemble ». Rien d'autre n'est atteignable.
#[test]
fn whole_shot_at_returns_the_whole_frozen_frame_of_the_cursor_monitor() {
    let shots = three_shots();

    let expected = [
        (
            11u32,
            0usize,
            LocalRect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            },
        ),
        (
            12,
            1,
            LocalRect {
                x: 0,
                y: 0,
                width: 2560,
                height: 1440,
            },
        ),
        (
            13,
            2,
            LocalRect {
                x: 0,
                y: 0,
                width: 1918,
                height: 1078,
            },
        ),
    ];

    for (cursor, index, rect) in expected {
        assert_eq!(
            whole_shot_at(&shots, MonitorId(cursor)),
            Some((index, rect)),
            "the cursor on monitor {cursor} must take the whole frozen frame of shot {index}"
        );
    }

    assert_eq!(
        whole_shot_at(&shots, MonitorId(999)),
        None,
        "an unlisted cursor monitor takes nothing: no screen may be captured by default"
    );
    assert_eq!(
        whole_shot_at(&[], MonitorId(11)),
        None,
        "no freeze, no fullscreen capture"
    );
}

/// La cote rendue vient du `Frame`, pas du `Placement` : le crop doit toujours tenir dans le
/// tampon gelé. Le moniteur C a des bounds 1920×1080 et un Frame 1918×1078.
#[test]
fn whole_shot_at_measures_the_frame_never_the_placement() {
    let shots = three_shots();

    let (index, rect) = whole_shot_at(&shots, MonitorId(13)).expect("monitor C is frozen");

    assert_eq!(index, 2);
    assert_eq!(rect.width, 1918, "1920 would be the placement, not the frame");
    assert_eq!(rect.height, 1078, "1080 would be the placement, not the frame");
    let cropped = shots[index]
        .frame
        .crop(rect.x, rect.y, rect.width, rect.height)
        .expect("the fullscreen rect must always be croppable in its own frozen frame");
    assert_eq!((cropped.width, cropped.height), (1918, 1078));
}

/// Un `Frame` vide n'est pas une capture : `Frame::crop` refuse en dessous de 1×1, et un
/// `LocalRect` de 0 px ferait remonter une erreur d'écriture au lieu d'un refus net.
#[test]
fn whole_shot_at_refuses_an_empty_frozen_frame() {
    for (width, height) in [(0u32, 1080u32), (1920, 0), (0, 0)] {
        let shots = vec![shot(placement(11, 0, 0, 1920, 1080, 1.0), width, height)];

        assert_eq!(
            whole_shot_at(&shots, MonitorId(11)),
            None,
            "a {width}×{height} frozen frame is not a capture"
        );
    }
}

/// Le gel reste la seule source de pixels : la résolution du plein écran ne rappelle aucune
/// méthode de `Capture`. Le trait en compte exactement trois — la liste ci-dessous est donc
/// l'énumération entière, pas un échantillon.
#[test]
fn fullscreen_resolution_calls_no_capture_method() {
    let capture_trait = include_str!("../src/capture.rs");
    assert_eq!(
        capture_trait.matches("fn capture_").count(),
        3,
        "the Capture trait must still hold exactly three methods, otherwise the list below \
         stops being the whole enumeration"
    );

    let src = include_str!("../src/multi.rs");
    let prod = src.split("#[cfg(test)]").next().expect("prod source");
    let fullscreen = fn_block(prod, "whole_shot_at");
    for method in ["capture_screen", "capture_window", "capture_region"] {
        assert!(
            !fullscreen.contains(method),
            "whole_shot_at must read the frozen set, never call {method}"
        );
    }
}

/// Amendement du 2026-08-24 : le HUD nomme l'écran par son RANG. Balayage complet du domaine
/// discriminant — le primaire à **chacune** de ses positions possibles sur 3 écrans, plus un
/// quatrième écran où il est dernier, plus les deux replis déclarés et les tailles limites.
#[test]
fn screen_ranks_give_one_to_the_primary_and_number_the_others_from_two() {
    assert_eq!(screen_ranks(3, Some(0)), vec![1, 2, 3]);
    assert_eq!(
        screen_ranks(3, Some(1)),
        vec![2, 1, 3],
        "le primaire n'est pas forcément le premier de la liste : c'est LE cas qui discrimine"
    );
    assert_eq!(screen_ranks(3, Some(2)), vec![2, 3, 1]);
    assert_eq!(screen_ranks(4, Some(3)), vec![2, 3, 4, 1]);
    assert_eq!(screen_ranks(1, Some(0)), vec![1]);
    assert_eq!(screen_ranks(0, Some(0)), Vec::<u32>::new(), "no monitor, no rank");
    assert_eq!(
        screen_ranks(3, None),
        vec![1, 2, 3],
        "repli DÉCLARÉ : sans primaire rapporté, le premier écran listé tient le rang 1"
    );
    assert_eq!(
        screen_ranks(3, Some(9)),
        vec![1, 2, 3],
        "un index de primaire hors bornes retombe sur le même repli, jamais sur un panic"
    );
}

/// Les rangs sont une permutation de 1..=N : deux écrans ne peuvent pas porter le même rang,
/// et aucun rang ne manque. Borne balayée : tailles {1, 2, 3, 5, 8, 13} × chaque position de
/// primaire, soit 32 cas. Au-delà de 13 écrans, la propriété n'est pas exercée.
#[test]
fn screen_ranks_are_a_permutation_of_one_to_n() {
    let mut swept = 0usize;
    for count in [1usize, 2, 3, 5, 8, 13] {
        for primary in 0..count {
            let ranks = screen_ranks(count, Some(primary));
            assert_eq!(ranks.len(), count, "one rank per monitor at N = {count}");
            assert_eq!(
                ranks[primary], 1,
                "the primary screen ranks 1 wherever it sits in the list"
            );
            let mut sorted = ranks.clone();
            sorted.sort_unstable();
            let expected: Vec<u32> = (1..=count as u32).collect();
            assert_eq!(
                sorted, expected,
                "ranks must be a permutation of 1..={count}, got {ranks:?}"
            );
            swept += 1;
        }
    }
    assert_eq!(swept, 32, "the sweep itself must run: 1+2+3+5+8+13 cases");
}

/// Body of `fn <name>`, braces balanced — « après le nom » laisserait entrer le code voisin.
fn fn_block<'a>(src: &'a str, name: &str) -> &'a str {
    let needle = format!("fn {name}");
    let start = src
        .find(&needle)
        .unwrap_or_else(|| panic!("{name} missing"));
    let rest = &src[start..];
    let brace = rest.find('{').expect("opening brace");
    let mut depth = 0i32;
    for (i, ch) in rest.char_indices().skip(brace) {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return &rest[..=i];
                }
            }
            _ => {}
        }
    }
    panic!("{name}: unclosed block");
}
