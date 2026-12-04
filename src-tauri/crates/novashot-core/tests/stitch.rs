//! Lot 2.4 — composition d'une zone à cheval sur plusieurs moniteurs.
//!
//! Chaque cas est asserté **par valeur** sur des buffers connus : le damier porte l'identité
//! du moniteur dans le canal rouge et les coordonnées source dans le vert et le bleu, si bien
//! qu'un pixel de sortie dit à lui seul d'où il vient. Les bornes balayées sont déclarées en
//! tête de chaque balayage — une assertion de valeur sur une entrée rate la valeur suivante.

use novashot_core::{
    stitch, stitch_plan, stitch_size, Frame, FrozenShot, LocalRect, MonitorId, Placement,
    StitchPiece, StitchPlan, VirtualRect,
};

/// Buffer où le pixel (x, y) vaut `[tag, x, y, 255]` : chaque pixel nomme sa source.
fn checker(tag: u8, width: u32, height: u32) -> Frame {
    let mut rgba = Vec::with_capacity((width as usize) * (height as usize) * 4);
    for y in 0..height {
        for x in 0..width {
            rgba.extend_from_slice(&[tag, x as u8, y as u8, 255]);
        }
    }
    Frame {
        width,
        height,
        rgba,
    }
}

#[allow(clippy::too_many_arguments)]
fn shot(tag: u8, id: u32, x: i32, y: i32, width: u32, height: u32, scale: f32) -> FrozenShot {
    FrozenShot {
        placement: Placement {
            monitor: MonitorId(id),
            x,
            y,
            width,
            height,
            scale,
        },
        frame: checker(tag, width, height),
    }
}

fn rect(x: i32, y: i32, width: u32, height: u32) -> VirtualRect {
    VirtualRect {
        x,
        y,
        width,
        height,
    }
}

fn px(frame: &Frame, x: u32, y: u32) -> [u8; 4] {
    let start = ((y as usize) * (frame.width as usize) + (x as usize)) * 4;
    [
        frame.rgba[start],
        frame.rgba[start + 1],
        frame.rgba[start + 2],
        frame.rgba[start + 3],
    ]
}

/// Deux écrans de même échelle : la composition est le collage exact, pixel pour pixel.
#[test]
fn a_zone_across_two_screens_of_one_scale_is_the_exact_paste() {
    let shots = [
        shot(10, 1, 0, 0, 4, 4, 1.0),
        shot(20, 2, 4, 0, 4, 4, 1.0),
    ];
    let out = stitch(&shots, rect(2, 0, 4, 4)).expect("the rect touches both screens");
    assert_eq!((out.width, out.height), (4, 4));

    // Colonnes 0..2 : moniteur A, sources x = 2 puis 3. Colonnes 2..4 : moniteur B, x = 0, 1.
    for y in 0..4u32 {
        assert_eq!(px(&out, 0, y), [10, 2, y as u8, 255], "row {y}, column 0");
        assert_eq!(px(&out, 1, y), [10, 3, y as u8, 255], "row {y}, column 1");
        assert_eq!(px(&out, 2, y), [20, 0, y as u8, 255], "row {y}, column 2");
        assert_eq!(px(&out, 3, y), [20, 1, y as u8, 255], "row {y}, column 3");
    }
}

/// Une zone qui ne touche qu'un écran rend exactement ce que `Frame::crop` rend : la
/// composition ne change rien au chemin d'un seul moniteur (régression phase 1 / lot 2.1).
#[test]
fn a_zone_on_a_single_screen_is_byte_for_byte_the_plain_crop() {
    let shots = [
        shot(10, 1, 0, 0, 8, 8, 1.0),
        shot(20, 2, 8, 0, 8, 8, 1.0),
    ];
    let out = stitch(&shots, rect(9, 2, 3, 4)).expect("the rect falls on B");
    let plain = shots[1].frame.crop(1, 2, 3, 4).expect("crop");
    assert_eq!(out, plain, "one screen: composition and crop are the same bytes");
}

/// L'échelle de sortie est la plus haute des écrans touchés, et l'autre buffer est
/// rééchantillonné à cette échelle. **Borne balayée** : sept couples d'échelles, dont trois
/// à rapport non entier (1.5, 2.0, 2.5). Un huitième couple n'est pas couvert par ce test.
#[test]
fn the_output_scale_is_the_highest_touched_and_the_other_buffer_is_resampled() {
    // (échelle A, échelle B, largeur attendue de la part A, largeur attendue de la part B).
    // Les parts sont carrées (damier 4×4), donc la hauteur de chacune vaut sa largeur.
    let couples = [
        (1.0f32, 1.0f32, 4u32, 4u32),
        (1.0, 2.0, 8, 4),
        (2.0, 1.0, 4, 8),
        (1.0, 4.0, 16, 4),
        (2.0, 3.0, 6, 4),
        (1.0, 1.5, 6, 4),
        (2.0, 5.0, 10, 4),
    ];
    for (scale_a, scale_b, side_a, side_b) in couples {
        let shots = [
            shot(10, 1, 0, 0, 4, 4, scale_a),
            shot(20, 2, 4, 0, 4, 4, scale_b),
        ];
        let out = stitch(&shots, rect(0, 0, 8, 4)).expect("both screens are touched");
        assert_eq!(
            (out.width, out.height),
            (side_a + side_b, side_a.max(side_b)),
            "scales {scale_a} / {scale_b}"
        );
        // Le pixel de sortie (0, 0) vient toujours de A, celui de (side_a, 0) toujours de B :
        // l'agrandissement ne déplace pas les parts l'une dans l'autre.
        assert_eq!(px(&out, 0, 0), [10, 0, 0, 255], "scales {scale_a} / {scale_b}");
        assert_eq!(
            px(&out, side_a, 0),
            [20, 0, 0, 255],
            "scales {scale_a} / {scale_b}"
        );
    }
}

/// Un facteur qui ne tombe pas juste est **arrondi au plus proche**, jamais tronqué : une
/// troncature perdrait une colonne et une ligne de la part agrandie.
///
/// Mesuré : sans ce cas, la mutation M11 du lot 2.4 (`.round()` → `.floor()`) survivait — tous
/// les couples du balayage voisin donnent des tailles entières, et une garde ne voit que les
/// valeurs qu'on lui donne.
#[test]
fn a_scaled_extent_that_falls_between_two_pixels_is_rounded_not_truncated() {
    let shots = [
        shot(10, 1, 0, 0, 3, 3, 1.0),
        shot(20, 2, 3, 0, 3, 3, 1.5),
    ];
    // Part A : 3 px à l'échelle 1, ramenée à 1.5 → 4,5 px. Arrondi : 5. Tronqué : 4.
    let out = stitch(&shots, rect(0, 0, 6, 3)).expect("both screens are touched");
    assert_eq!(
        (out.width, out.height),
        (8, 5),
        "3 × 1.5 = 4.5 rounds to 5, so the canvas is 5 + 3 wide and 5 tall"
    );
    assert_eq!(stitch_size(&shots, rect(0, 0, 6, 3)), Some((8, 5)));
}

/// Rééchantillonnage **plus proche voisin**, vérifié pixel par pixel sur un damier 4×4 :
/// à facteur 2, chaque pixel source occupe exactement un bloc 2×2.
#[test]
fn the_low_density_screen_is_upsampled_by_nearest_neighbour() {
    let shots = [
        shot(10, 1, 0, 0, 4, 4, 1.0),
        shot(20, 2, 4, 0, 4, 4, 2.0),
    ];
    let out = stitch(&shots, rect(0, 0, 8, 4)).expect("both screens are touched");
    // A : 4×4 à l'échelle 1 → 8×8 à l'échelle 2. B : 4×4 déjà à l'échelle 2 → inchangé.
    assert_eq!((out.width, out.height), (12, 8));

    for y in 0..8u32 {
        for x in 0..8u32 {
            assert_eq!(
                px(&out, x, y),
                [10, (x / 2) as u8, (y / 2) as u8, 255],
                "A upsampled ×2 at ({x}, {y})"
            );
        }
    }
    for y in 0..4u32 {
        for x in 0..4u32 {
            assert_eq!(
                px(&out, 8 + x, y),
                [20, x as u8, y as u8, 255],
                "B untouched at ({x}, {y})"
            );
        }
    }
}

/// Ce qu'aucun écran ne couvre est noir opaque, **jamais** un pixel emprunté au voisin.
/// C'est le cas des écrans d'échelles différentes : la part la moins dense, une fois
/// agrandie, est plus haute que l'autre, et le complément n'appartient à personne.
#[test]
fn what_no_screen_covers_is_opaque_black() {
    let shots = [
        shot(10, 1, 0, 0, 4, 4, 1.0),
        shot(20, 2, 4, 0, 4, 4, 2.0),
    ];
    let out = stitch(&shots, rect(0, 0, 8, 4)).expect("both screens are touched");
    for y in 4..8u32 {
        for x in 8..12u32 {
            assert_eq!(px(&out, x, y), [0, 0, 0, 255], "below B at ({x}, {y})");
        }
    }
}

/// Le franchissement vertical suit la même règle que l'horizontal.
#[test]
fn a_zone_across_a_horizontal_edge_composes_the_same_way() {
    let shots = [
        shot(10, 1, 0, 0, 4, 4, 1.0),
        shot(20, 2, 0, 4, 4, 4, 1.0),
    ];
    let out = stitch(&shots, rect(1, 2, 2, 4)).expect("the rect crosses the horizontal edge");
    assert_eq!((out.width, out.height), (2, 4));
    for x in 0..2u32 {
        assert_eq!(px(&out, x, 0), [10, (x + 1) as u8, 2, 255]);
        assert_eq!(px(&out, x, 1), [10, (x + 1) as u8, 3, 255]);
        assert_eq!(px(&out, x, 2), [20, (x + 1) as u8, 0, 255]);
        assert_eq!(px(&out, x, 3), [20, (x + 1) as u8, 1, 255]);
    }
}

/// Quatre écrans en carré, une zone qui touche les quatre : le collage reste exact.
#[test]
fn a_zone_over_a_two_by_two_grid_pastes_all_four_parts() {
    let shots = [
        shot(10, 1, 0, 0, 4, 4, 1.0),
        shot(20, 2, 4, 0, 4, 4, 1.0),
        shot(30, 3, 0, 4, 4, 4, 1.0),
        shot(40, 4, 4, 4, 4, 4, 1.0),
    ];
    let out = stitch(&shots, rect(3, 3, 2, 2)).expect("the rect touches all four screens");
    assert_eq!((out.width, out.height), (2, 2));
    assert_eq!(px(&out, 0, 0), [10, 3, 3, 255]);
    assert_eq!(px(&out, 1, 0), [20, 0, 3, 255]);
    assert_eq!(px(&out, 0, 1), [30, 3, 0, 255]);
    assert_eq!(px(&out, 1, 1), [40, 0, 0, 255]);
}

/// Une zone qui déborde du bureau ne rend que la part couverte : pas de bande noire au bord.
#[test]
fn a_zone_hanging_off_the_desktop_yields_only_the_covered_part() {
    let shots = [shot(10, 1, 0, 0, 4, 4, 1.0)];
    let out = stitch(&shots, rect(2, 2, 10, 10)).expect("part of the rect is on screen");
    assert_eq!((out.width, out.height), (2, 2));
    assert_eq!(px(&out, 0, 0), [10, 2, 2, 255]);
    assert_eq!(px(&out, 1, 1), [10, 3, 3, 255]);
}

/// Une zone qui ne touche aucun écran ne compose rien — il n'y a pas d'image vide à livrer.
#[test]
fn a_zone_touching_no_screen_composes_nothing() {
    let shots = [shot(10, 1, 0, 0, 4, 4, 1.0)];
    assert_eq!(stitch(&shots, rect(100, 100, 4, 4)), None);
    assert_eq!(stitch_size(&shots, rect(100, 100, 4, 4)), None);
    assert_eq!(stitch(&[], rect(0, 0, 4, 4)), None);
}

/// `stitch_size` est la géométrie que `stitch` construit **réellement** — même parcours, une
/// seule source. Le HUD lit `stitch_size`, l'image livrée sort de `stitch` : si les deux
/// pouvaient diverger, le HUD mentirait sur ce qui part au presse-papiers.
///
/// **Borne balayée** : onze rectangles, sur deux écrans d'échelles 1.0 et 2.0 — intra-écran,
/// à cheval, débordant, et dégénérés. Un douzième rectangle n'est pas couvert par ce test.
#[test]
fn the_size_the_hud_shows_is_the_size_the_image_really_has() {
    let shots = [
        shot(10, 1, 0, 0, 8, 8, 1.0),
        shot(20, 2, 8, 0, 8, 8, 2.0),
    ];
    let rects = [
        rect(0, 0, 4, 4),
        rect(6, 0, 4, 8),
        rect(7, 3, 2, 2),
        rect(0, 0, 16, 8),
        rect(9, 1, 3, 5),
        rect(-4, -4, 8, 8),
        rect(4, 4, 20, 20),
        rect(7, 7, 2, 1),
        rect(0, 0, 8, 8),
        rect(8, 0, 8, 8),
        rect(5, 2, 6, 3),
    ];
    for probe in rects {
        let composed = stitch(&shots, probe);
        let announced = stitch_size(&shots, probe);
        match (&composed, announced) {
            (Some(frame), Some((width, height))) => assert_eq!(
                (frame.width, frame.height),
                (width, height),
                "HUD and image disagree on {probe:?}"
            ),
            (None, None) => {}
            _ => panic!("HUD and image disagree on the very existence of {probe:?}"),
        }
    }
}

/// Le buffer rendu est bien un RGBA8 compact : `width × height × 4` octets, sans marge.
#[test]
fn the_composed_buffer_is_packed_rgba8() {
    let shots = [
        shot(10, 1, 0, 0, 4, 4, 1.0),
        shot(20, 2, 4, 0, 4, 4, 2.0),
    ];
    let out = stitch(&shots, rect(0, 0, 8, 4)).expect("both screens are touched");
    assert_eq!(
        out.rgba.len(),
        (out.width as usize) * (out.height as usize) * 4
    );
}

// ---- Écrans décalés : chaque part garde sa place virtuelle (spec de feature du 2026-11-11, lot 1) ----
//
// Constat #2 de la comparaison du 2026-11-11 : `axis_offsets` cumulait les étendues des
// pistes. Deux écrans côte à côte décalés en y ont deux débuts y distincts mais se recouvrent
// en y ; cumuler leurs hauteurs posait la part du second SOUS celle du premier. Banc d'origine
// (poste à deux écrans) : A en (0, 0) 5120 × 1440, B en (5120, 352) 1920 × 1080, échelles 1,
// tracé (4400, 0) → (7034, 1431) livré en 2634 × 2510 au lieu de 2634 × 1431.

/// Pixel attendu d'un damier `tag` en coordonnées source (x, y) : le damier tronque en `u8`.
fn source(tag: u8, x: u32, y: u32) -> [u8; 4] {
    [tag, x as u8, y as u8, 255]
}

const OPAQUE_BLACK: [u8; 4] = [0, 0, 0, 255];

fn local(x: u32, y: u32, width: u32, height: u32) -> LocalRect {
    LocalRect {
        x,
        y,
        width,
        height,
    }
}

fn piece(shot: usize, local: LocalRect, out: LocalRect) -> StitchPiece {
    StitchPiece { shot, local, out }
}

/// L'écran large du banc d'origine : (0, 0) 5120 × 1440, échelle 1.
fn wide_primary() -> FrozenShot {
    shot(10, 1, 0, 0, 5120, 1440, 1.0)
}

/// Le scénario de la spec : A (0, 0) 2560 × 1440, B (2560, 352) 2560 × 1440, échelle 1. L'image
/// a la hauteur de l'**union** des parts (1440), pas la somme des pistes (1440 + 1088).
#[test]
fn two_screens_of_one_scale_offset_in_height_keep_each_part_at_its_virtual_place() {
    let shots = [
        shot(10, 1, 0, 0, 2560, 1440, 1.0),
        shot(20, 2, 2560, 352, 2560, 1440, 1.0),
    ];
    // Parts : A x 2000..2560, y 0..1440 ; B x 2560..3500, y 352..1440.
    let zone = rect(2000, 0, 1500, 1440);
    let out = stitch(&shots, zone).expect("the rect touches both screens");

    assert_eq!(
        (out.width, out.height),
        (1500, 1440),
        "the height of the union of the parts, not the sum of the tracks"
    );
    assert_eq!(stitch_size(&shots, zone), Some((1500, 1440)));
    assert_eq!(px(&out, 0, 0), source(10, 2000, 0), "A at (0, 0)");
    assert_eq!(px(&out, 559, 1439), source(10, 2559, 1439), "last pixel of A");
    assert_eq!(px(&out, 560, 352), source(20, 0, 0), "B at its virtual place (560, 352)");
    assert_eq!(px(&out, 560, 351), OPAQUE_BLACK, "the row just above B");
    assert_eq!(px(&out, 1499, 1439), source(20, 939, 1087), "last pixel of B");
}

/// Le banc d'origine : B plus BAS que A de 352 px. Image 2634 × 1431, part de B en (720, 352),
/// noir opaque là où aucun écran n'existe (x ≥ 720, y < 352).
#[test]
fn a_zone_across_a_lower_right_screen_keeps_its_vertical_offset() {
    let shots = [wide_primary(), shot(20, 2, 5120, 352, 1920, 1080, 1.0)];
    let zone = rect(4400, 0, 2634, 1431);
    let out = stitch(&shots, zone).expect("the rect touches both screens");

    assert_eq!((out.width, out.height), (2634, 1431), "the canvas is the traced rect");
    assert_eq!(stitch_size(&shots, zone), Some((2634, 1431)));
    for k in [0u32, 1, 100, 500, 1078] {
        assert_eq!(
            px(&out, 720 + k, 352 + k),
            source(20, k, k),
            "B at ({}, {})",
            720 + k,
            352 + k
        );
    }
    assert_eq!(px(&out, 2633, 1430), source(20, 1913, 1078), "last pixel of B");
    assert_eq!(px(&out, 1500, 100), OPAQUE_BLACK, "nothing above B");
    assert_eq!(px(&out, 720, 351), OPAQUE_BLACK, "the row just above B");
    assert_eq!(px(&out, 300, 700), source(10, 4700, 700));
    assert_eq!(px(&out, 719, 1430), source(10, 5119, 1430), "last pixel of A");
}

/// Le cas symétrique : B plus HAUT que A (y négatif). La part de A descend de 300, celle de B
/// reste en haut ; le noir couvre ce qu'aucun écran ne montre.
#[test]
fn a_zone_across_a_higher_right_screen_keeps_its_vertical_offset() {
    let shots = [wide_primary(), shot(20, 2, 5120, -352, 1920, 1080, 1.0)];
    // Tracé (4400, −300) → (7034, 1131) : A couvre y 0..1131, B couvre y −300..728.
    let zone = rect(4400, -300, 2634, 1431);
    let out = stitch(&shots, zone).expect("the rect touches both screens");

    assert_eq!((out.width, out.height), (2634, 1431));
    assert_eq!(stitch_size(&shots, zone), Some((2634, 1431)));
    for k in [0u32, 1, 100, 1027] {
        assert_eq!(px(&out, 720 + k, k), source(20, k, 52 + k), "B at row {k}");
    }
    assert_eq!(px(&out, 0, 300), source(10, 4400, 0), "A at (0, 300)");
    assert_eq!(px(&out, 300, 700), source(10, 4700, 400));
    assert_eq!(px(&out, 719, 1430), source(10, 5119, 1130), "last pixel of A");
    assert_eq!(px(&out, 100, 100), OPAQUE_BLACK, "nothing above A");
    assert_eq!(px(&out, 0, 299), OPAQUE_BLACK, "the row just above A");
    assert_eq!(px(&out, 1500, 1200), OPAQUE_BLACK, "nothing below B");
    assert_eq!(px(&out, 720, 1028), OPAQUE_BLACK, "the row just below B");
}

/// Le cas aligné en haut passait déjà : il ne doit pas bouger (non-régression, vert avant).
#[test]
fn a_zone_across_a_top_aligned_right_screen_is_unchanged() {
    let shots = [wide_primary(), shot(20, 2, 5120, 0, 1920, 1080, 1.0)];
    let zone = rect(4400, 0, 2634, 1431);
    let out = stitch(&shots, zone).expect("the rect touches both screens");

    assert_eq!((out.width, out.height), (2634, 1431));
    assert_eq!(px(&out, 720, 0), source(20, 0, 0));
    assert_eq!(px(&out, 2633, 1079), source(20, 1913, 1079));
    assert_eq!(px(&out, 300, 700), source(10, 4700, 700));
    assert_eq!(px(&out, 1500, 1200), OPAQUE_BLACK, "nothing below B");
}

/// Trois écrans de même échelle, décalés en y dans les deux sens : chaque part est à
/// `son début virtuel − le début de la boîte`, au pixel près.
#[test]
fn three_screens_of_one_scale_offset_both_ways_paste_exactly() {
    let shots = [
        shot(10, 1, 0, 0, 1920, 1080, 1.0),
        shot(20, 2, 1920, -200, 1920, 1080, 1.0),
        shot(30, 3, 3840, 500, 1920, 1080, 1.0),
    ];
    // Boîte des parts : x 1000..5000, y −100..1400.
    let zone = rect(1000, -100, 4000, 1500);
    let out = stitch(&shots, zone).expect("the rect touches the three screens");

    assert_eq!((out.width, out.height), (4000, 1500));
    assert_eq!(px(&out, 0, 100), source(10, 1000, 0), "A at (0, 100)");
    assert_eq!(px(&out, 0, 99), OPAQUE_BLACK, "nothing above A");
    assert_eq!(px(&out, 100, 1300), OPAQUE_BLACK, "nothing below A");
    assert_eq!(px(&out, 920, 0), source(20, 0, 100), "B at (920, 0)");
    assert_eq!(px(&out, 2839, 979), source(20, 1919, 1079), "last pixel of B");
    assert_eq!(px(&out, 2840, 600), source(30, 0, 0), "C at (2840, 600)");
    assert_eq!(px(&out, 2840, 599), OPAQUE_BLACK, "nothing above C");
    assert_eq!(px(&out, 3999, 1499), source(30, 1159, 899), "last pixel of C");
}

/// Le canevas finit au bord le plus lointain de TOUTES ses parts, pas à celui de la dernière
/// posée : un écran haut à gauche, un écran plus court décalé à droite.
#[test]
fn the_canvas_ends_at_the_farthest_part_not_at_the_last_one_placed() {
    let shots = [
        shot(10, 1, 0, 0, 1920, 1440, 1.0),
        shot(20, 2, 1920, 100, 1920, 1080, 1.0),
    ];
    let zone = rect(1000, 0, 2000, 1440);
    let out = stitch(&shots, zone).expect("the rect touches both screens");

    assert_eq!((out.width, out.height), (2000, 1440));
    assert_eq!(px(&out, 919, 1439), source(10, 1919, 1439), "last pixel of A");
    assert_eq!(px(&out, 920, 100), source(20, 0, 0), "B at (920, 100)");
    assert_eq!(px(&out, 1999, 1179), source(20, 1079, 1079), "last pixel of B");
    assert_eq!(px(&out, 1500, 1300), OPAQUE_BLACK, "nothing below B");
}

/// Un trou en x entre deux écrans de même échelle reste un trou, noir opaque, de sa largeur
/// virtuelle : les parts ne sont pas collées l'une à l'autre.
#[test]
fn a_gap_between_two_screens_of_one_scale_stays_an_opaque_black_gap() {
    let shots = [
        shot(10, 1, 0, 0, 100, 100, 1.0),
        shot(20, 2, 150, 20, 100, 100, 1.0),
    ];
    // Parts : A x 50..100, y 0..100 ; B x 150..200, y 20..120.
    let zone = rect(50, 0, 150, 120);
    let out = stitch(&shots, zone).expect("the rect touches both screens");

    assert_eq!((out.width, out.height), (150, 120));
    assert_eq!(px(&out, 49, 99), source(10, 99, 99), "last pixel of A");
    assert_eq!(px(&out, 50, 50), OPAQUE_BLACK, "the gap starts where A ends");
    assert_eq!(px(&out, 99, 50), OPAQUE_BLACK, "the gap is 50 wide");
    assert_eq!(px(&out, 100, 20), source(20, 0, 0), "B at (100, 20)");
    assert_eq!(px(&out, 149, 119), source(20, 49, 99), "last pixel of B");
}

/// À une échelle commune de 1,5, la géométrie est celle de l'échelle 1 : la place virtuelle ne
/// dépend que de l'**égalité** des échelles, pas de leur valeur.
#[test]
fn at_one_common_scale_of_one_and_a_half_the_parts_keep_their_virtual_place() {
    let shots = [wide_primary(), shot(20, 2, 5120, 352, 1920, 1080, 1.0)];
    let mut dense = shots.clone();
    for frozen in &mut dense {
        frozen.placement.scale = 1.5;
    }
    let zone = rect(4400, 0, 2634, 1431);
    let plan = stitch_plan(&dense, zone).expect("the rect touches both screens");
    let reference = stitch_plan(&shots, zone).expect("same zone at scale 1");

    assert_eq!(plan.scale, 1.5);
    assert_eq!(
        (plan.width, plan.height, plan.pieces.clone()),
        (reference.width, reference.height, reference.pieces),
        "one common scale: the same geometry whatever its value"
    );
    assert_eq!((plan.width, plan.height), (2634, 1431));
    assert_eq!(plan.pieces[1].out, local(720, 352, 1914, 1079));
}

/// La bascule : la place virtuelle vaut quand toutes les parts **touchées** ont la même
/// échelle — un écran d'une autre échelle hors de la zone n'y change rien ; une seule part
/// d'une autre échelle fait passer toute la zone à la composition cumulée d'avant.
#[test]
fn the_virtual_place_applies_only_when_every_touched_part_has_one_scale() {
    let zone = rect(4400, 0, 2634, 1431);

    // Deux parts ×1, un troisième écran ×2 hors de la zone : place virtuelle.
    let untouched_dense = [
        wide_primary(),
        shot(20, 2, 5120, 352, 1920, 1080, 1.0),
        shot(30, 3, 0, 1440, 1920, 1080, 2.0),
    ];
    let plan = stitch_plan(&untouched_dense, zone).expect("the rect touches A and B");
    assert_eq!((plan.width, plan.height), (2634, 1431));
    assert_eq!(plan.pieces[1].out, local(720, 352, 1914, 1079));

    // Une part ×1,25 : le plan cumulé d'avant, valeur pour valeur.
    let mixed = [wide_primary(), shot(20, 2, 5120, 352, 1920, 1080, 1.25)];
    assert_eq!(
        stitch_plan(&mixed, zone),
        Some(StitchPlan {
            width: 2814,
            height: 2868,
            scale: 1.25,
            pieces: vec![
                piece(0, local(4400, 0, 720, 1431), local(0, 0, 900, 1789)),
                piece(1, local(0, 0, 1914, 1079), local(900, 1789, 1914, 1079)),
            ],
        })
    );
}

/// **Hors périmètre, déclaré** (spec de feature du 2026-11-11, § Lot 1) : échelles mixtes **et**
/// décalées. La règle qui remplacera la composition cumulée n'est pas tranchée ; ce test
/// **épingle** le comportement d'avant le lot, valeur pour valeur. Il ne dit pas que ces plans
/// sont justes — il dit qu'ils n'ont pas bougé.
///
/// **Borne balayée** : trois couples (B plus bas, B plus haut, B plus bas d'un pixel avec
/// l'écran dense à gauche), échelles 1 et 2. Chaque plan attendu a été lu vert sur le code
/// d'avant le correctif (commit `[TEST]`), pas seulement déduit à la main.
#[test]
fn at_mixed_scales_and_offset_screens_the_cumulative_plan_is_kept() {
    let cases = [
        (
            "×1 left, ×2 right, 2 lower",
            [shot(10, 1, 0, 0, 4, 4, 1.0), shot(20, 2, 4, 2, 4, 4, 2.0)],
            rect(0, 0, 8, 6),
            StitchPlan {
                width: 12,
                height: 12,
                scale: 2.0,
                pieces: vec![
                    piece(0, local(0, 0, 4, 4), local(0, 0, 8, 8)),
                    piece(1, local(0, 0, 4, 4), local(8, 8, 4, 4)),
                ],
            },
        ),
        (
            "×1 left, ×2 right, 2 higher",
            [shot(10, 1, 0, 0, 4, 4, 1.0), shot(20, 2, 4, -2, 4, 4, 2.0)],
            rect(0, -2, 8, 6),
            StitchPlan {
                width: 12,
                height: 12,
                scale: 2.0,
                pieces: vec![
                    piece(0, local(0, 0, 4, 4), local(0, 4, 8, 8)),
                    piece(1, local(0, 0, 4, 4), local(8, 0, 4, 4)),
                ],
            },
        ),
        (
            "×2 left, ×1 right, 1 lower",
            [shot(10, 1, 0, 0, 4, 4, 2.0), shot(20, 2, 4, 1, 4, 4, 1.0)],
            rect(0, 0, 8, 5),
            StitchPlan {
                width: 12,
                height: 12,
                scale: 2.0,
                pieces: vec![
                    piece(0, local(0, 0, 4, 4), local(0, 0, 4, 4)),
                    piece(1, local(0, 0, 4, 4), local(4, 4, 8, 8)),
                ],
            },
        ),
    ];
    for (name, shots, zone, expected) in cases {
        assert_eq!(stitch_plan(&shots, zone), Some(expected.clone()), "{name}");
        let out = stitch(&shots, zone).expect("both screens are touched");
        assert_eq!((out.width, out.height), (expected.width, expected.height), "{name}");
    }
}
