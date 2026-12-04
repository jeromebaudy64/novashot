//! Lot 2.4 — géométrie de pose du widget, aux quatre coins d'une zone de travail.
//!
//! `widget_origin` est de la géométrie pure : elle ne connaît ni Windows, ni la barre des
//! tâches, ni le widget. Elle prend la zone de travail que la plateforme rend (`rcWork`, pas
//! `rcMonitor`), un coin, la taille du **cadre** et la marge en px physiques — et rend l'origine
//! du cadre. Le débord des pastilles (`--ns-corner-off`) est retiré par l'appelant : c'est du
//! chrome, pas de la géométrie de pose.

use novashot_core::{
    widget_margin, widget_origin, widget_scale, widget_window, Corner, Origin, WidgetSize,
    WidgetWindow, WorkArea, PRODUCT_CORNER, WIDGET_FRAME_LOGICAL, WIDGET_MARGIN_LOGICAL_PX,
    WIDGET_OVERHANG_LOGICAL,
};

fn work(x: i32, y: i32, width: u32, height: u32) -> WorkArea {
    WorkArea {
        x,
        y,
        width,
        height,
    }
}

fn size(width: u32, height: u32) -> WidgetSize {
    WidgetSize { width, height }
}

fn origin(x: i32, y: i32) -> Origin {
    Origin { x, y }
}

/// L'énumération des coins est **fermée à quatre**, et `all()` les parcourt dans l'ordre
/// d'affichage. Une cinquième variante ajoutée sans chaînage serait absente de cette liste,
/// ce que la docstring de `next` demande d'éviter — la garde dit donc quatre, pas « tous ».
#[test]
fn the_corner_enumeration_is_the_four_of_the_spec_in_order() {
    assert_eq!(
        Corner::all(),
        vec![
            Corner::TopLeft,
            Corner::TopRight,
            Corner::BottomLeft,
            Corner::BottomRight
        ]
    );
    assert_eq!(Corner::all().len(), 4);
}

/// Le coin que le chemin produit appelle. Le sélecteur de réglages est la phase 4 : les trois
/// autres coins existent et sont testés, mais rien ne les appelle (entrée `TO_WIRE.md`).
#[test]
fn the_product_corner_is_bottom_left() {
    assert_eq!(PRODUCT_CORNER, Corner::BottomLeft);
}

/// Les **quatre coins énumérés** sur quatre zones de travail connues, valeurs chiffrées.
///
/// **Borne balayée** : quatre `rcWork` — primaire amputé de sa barre des tâches, écran à
/// origine verticale négative, écran à origine horizontale négative, écran à l'échelle 2 avec
/// sa marge et son cadre doublés. Une cinquième zone de travail n'est pas couverte par ce test.
#[test]
fn widget_origin_answers_the_four_corners_on_four_work_areas() {
    let frame = size(256, 160);

    // 1. Primaire 1920×1080, barre des tâches de 40 px en bas, échelle 1.
    let primary = work(0, 0, 1920, 1040);
    assert_eq!(
        Corner::all()
            .into_iter()
            .map(|corner| widget_origin(primary, corner, frame, 16))
            .collect::<Vec<_>>(),
        vec![
            origin(16, 16),      // TopLeft     : left + margin, top + margin
            origin(1648, 16),    // TopRight    : right − margin − width
            origin(16, 864),     // BottomLeft  : bottom − margin − height  ← défaut produit
            origin(1648, 864),   // BottomRight
        ],
        "primary work area 1920×1040 at (0, 0)"
    );

    // 2. Écran secondaire à droite, posé plus haut que le primaire (origine y négative).
    //    Géométrie relevée au banc du lot 2.3 sur ce poste.
    let tall = work(1920, -581, 5120, 1440);
    assert_eq!(
        Corner::all()
            .into_iter()
            .map(|corner| widget_origin(tall, corner, frame, 16))
            .collect::<Vec<_>>(),
        vec![
            origin(1936, -565),
            origin(6768, -565),
            origin(1936, 683),
            origin(6768, 683),
        ],
        "work area 5120×1440 at (1920, −581)"
    );

    // 3. Écran à gauche du primaire : origine horizontale négative.
    let left = work(-1920, 0, 1920, 1080);
    assert_eq!(
        Corner::all()
            .into_iter()
            .map(|corner| widget_origin(left, corner, frame, 16))
            .collect::<Vec<_>>(),
        vec![
            origin(-1904, 16),
            origin(-272, 16),
            origin(-1904, 904),
            origin(-272, 904),
        ],
        "work area 1920×1080 at (−1920, 0)"
    );

    // 4. Écran à l'échelle 2 : la marge ET le cadre sont en px physiques, donc doublés.
    let dense = work(0, 0, 3840, 2120);
    assert_eq!(
        Corner::all()
            .into_iter()
            .map(|corner| widget_origin(dense, corner, size(512, 320), 32))
            .collect::<Vec<_>>(),
        vec![
            origin(32, 32),
            origin(3296, 32),
            origin(32, 1768),
            origin(3296, 1768),
        ],
        "work area 3840×2120 at (0, 0), scale 2"
    );
}

/// La marge est de **16 px logiques × l'échelle du moniteur de pose**.
///
/// **Borne balayée** : les six échelles que Windows propose entre 100 % et 200 %. Une
/// septième échelle (250 %, 300 %) n'est pas couverte par ce test — la formule est linéaire
/// et arrondie au plus proche, et c'est ce que la garde établit sur ces six-là.
#[test]
fn the_margin_is_sixteen_logical_px_times_the_monitor_scale() {
    assert_eq!(WIDGET_MARGIN_LOGICAL_PX, 16);
    let swept = [
        (1.0f32, 16i32),
        (1.25, 20),
        (1.5, 24),
        (1.75, 28),
        (2.0, 32),
        (1.1, 18),
    ];
    for (scale, expected) in swept {
        assert_eq!(widget_margin(scale), expected, "scale {scale}");
    }
}

/// Le cadre tient **entièrement** dans la zone de travail, aux quatre coins : c'est ce que
/// « au-dessus de la barre des tâches » veut dire quand la zone est `rcWork`.
#[test]
fn the_frame_stays_inside_the_work_area_at_every_corner() {
    let areas = [
        work(0, 0, 1920, 1040),
        work(1920, -581, 5120, 1440),
        work(-1920, 0, 1920, 1080),
        work(0, 0, 1280, 700),
    ];
    let frame = size(256, 160);
    for area in areas {
        for corner in Corner::all() {
            let placed = widget_origin(area, corner, frame, 16);
            assert!(
                placed.x >= area.x,
                "{corner:?} on {area:?} leaves the work area on the left"
            );
            assert!(
                placed.y >= area.y,
                "{corner:?} on {area:?} leaves the work area at the top"
            );
            assert!(
                placed.x + frame.width as i32 <= area.x + area.width as i32,
                "{corner:?} on {area:?} overflows on the right"
            );
            assert!(
                placed.y + frame.height as i32 <= area.y + area.height as i32,
                "{corner:?} on {area:?} overflows at the bottom — this is the taskbar case"
            );
        }
    }
}

/// Le bas de la zone de travail n'est **pas** le bas du moniteur : posé sur `rcWork`, le cadre
/// remonte exactement de la hauteur amputée. C'est le fait que `rcMonitor` détruirait.
#[test]
fn a_work_area_shorter_than_its_monitor_lifts_the_widget_by_that_much() {
    let monitor = work(0, 0, 1920, 1080);
    let taskbar = 48i32;
    let with_taskbar = work(0, 0, 1920, 1080 - taskbar as u32);
    let frame = size(256, 160);
    let on_monitor = widget_origin(monitor, Corner::BottomLeft, frame, 16);
    let on_work = widget_origin(with_taskbar, Corner::BottomLeft, frame, 16);
    assert_eq!(on_monitor.y - on_work.y, taskbar);
    assert_eq!(on_monitor.x, on_work.x, "the left margin does not move");
}

/// Le widget s'ouvre à l'échelle de **son** écran : deux écrans côte à côte, A à 100 % et B à
/// 150 %. Sur chacun, la fenêtre fait 270 × 174 px logiques (cadre 256 × 160 + débord 7 de chaque
/// côté) et se pose à 16 px logiques du coin de la zone de travail, le tout × l'échelle de
/// l'écran de pose.
///
/// **Borne balayée** : les six échelles de `the_margin_is_sixteen_logical_px_times_the_monitor_scale`,
/// aux quatre coins de B ; valeurs exactes calculées à la main pour A et B en bas à gauche, et B
/// en haut à droite.
#[test]
fn the_widget_window_follows_the_scale_of_its_own_screen() {
    assert_eq!(WIDGET_FRAME_LOGICAL, (256, 160));
    assert_eq!(WIDGET_OVERHANG_LOGICAL, 7);
    let a = work(0, 0, 1920, 1040);
    let b = work(1920, 0, 2560, 1380);

    // A, 100 % : cadre 256 × 160 à (16, 1040 − 16 − 160) ; fenêtre ôtée du débord 7.
    assert_eq!(
        widget_window(a, Corner::BottomLeft, 1.0),
        WidgetWindow {
            x: 9,
            y: 857,
            width: 270,
            height: 174
        }
    );
    // B, 150 % : cadre 384 × 240, marge 24, débord 10,5 → 11.
    assert_eq!(
        widget_window(b, Corner::BottomLeft, 1.5),
        WidgetWindow {
            x: 1933,
            y: 1105,
            width: 405,
            height: 261
        }
    );
    assert_eq!(
        widget_window(b, Corner::TopRight, 1.5),
        WidgetWindow {
            x: 4061,
            y: 13,
            width: 405,
            height: 261
        }
    );
    // Le défaut : posé sur B à l'échelle de A, le widget est plus petit et trop près du bord.
    assert_ne!(
        widget_window(b, Corner::BottomLeft, 1.0),
        widget_window(b, Corner::BottomLeft, 1.5)
    );

    for scale in [1.0f32, 1.25, 1.5, 1.75, 2.0, 1.1] {
        for corner in Corner::all() {
            let placed = widget_window(b, corner, scale);
            assert_eq!(
                placed.width,
                (270.0 * f64::from(scale)).round() as u32,
                "{corner:?} at {scale}: width is 270 logical px × the scale of its screen"
            );
            assert_eq!(
                placed.height,
                (174.0 * f64::from(scale)).round() as u32,
                "{corner:?} at {scale}: height is 174 logical px × the scale of its screen"
            );
            assert!(
                placed.x >= b.x && placed.y >= b.y,
                "{corner:?} at {scale}: the window stays on its screen ({placed:?})"
            );
            assert!(
                placed.x + placed.width as i32 <= b.x + b.width as i32
                    && placed.y + placed.height as i32 <= b.y + b.height as i32,
                "{corner:?} at {scale}: the window stays in the work area ({placed:?})"
            );
        }
    }
}

/// L'échelle retenue est celle de l'écran **cible** (celui de la capture), pas celle de l'écran
/// où la fenêtre réutilisée se trouvait encore.
#[test]
fn the_target_monitor_scale_wins_over_the_window_scale() {
    assert_eq!(widget_scale(Some(1.5), Some(1.0)), 1.5);
    assert_eq!(widget_scale(Some(1.0), Some(1.5)), 1.0);
    assert_eq!(widget_scale(Some(1.25), None), 1.25);
}

/// Repli déclaré : une échelle cible illisible (absente, nulle, négative, NaN, infinie) laisse
/// la place à celle de la fenêtre ; illisible elle aussi, 1. Jamais une taille nulle.
///
/// **Borne balayée** : les cinq formes illisibles énumérées, des deux côtés.
#[test]
fn an_unreadable_target_scale_falls_back_to_the_window_then_one() {
    let bad_targets = [None, Some(0.0f32), Some(-1.0), Some(f32::NAN), Some(f32::INFINITY)];
    let bad_windows = [None, Some(0.0f64), Some(-2.0), Some(f64::NAN), Some(f64::INFINITY)];
    for target in bad_targets {
        assert_eq!(widget_scale(target, Some(1.5)), 1.5, "target {target:?}");
        for window in bad_windows {
            assert_eq!(
                widget_scale(target, window),
                1.0,
                "target {target:?}, window {window:?}"
            );
        }
    }
}
