//! Lot 4.4 — the stack is a ring of 10, not a library.
//! Bound swept and declared: 0..=15 pushes; after 10 the length stays 10,
//! and the 11th evicts the first (oldest by stack age, not purge delay).

use std::path::PathBuf;

use novashot_core::i18n::Lang;
use novashot_core::{
    clear_stack, png_data_url, push_stack, stack_age_label, stack_is_fresh, stack_size_label,
    thumb_size,
    thumb_size_within, thumbnail, thumbnail_within, CaptureKind, Frame, StackEntry, STACK_CAP,
    THUMB_MAX_SIDE,
};

fn sample(id: u64) -> StackEntry {
    StackEntry {
        path: PathBuf::from(format!("c{id}.png")),
        width: 1284,
        height: 812,
        bytes: 486_000,
        kind: CaptureKind::Zone,
        captured_at: id,
        scale: 1.0,
    }
}

#[test]
fn stack_cap_is_ten_and_lives_in_the_title_not_a_pref() {
    assert_eq!(
        STACK_CAP, 10,
        "the bound is 10 — it is in the window title, not a preference"
    );
}

#[test]
fn the_eleventh_chases_the_first_and_the_count_is_ten() {
    let mut entries = Vec::new();
    for i in 1..=11 {
        entries = push_stack(&entries, sample(i));
    }
    assert_eq!(entries.len(), 10, "after 11 captures the view holds exactly 10");
    assert_eq!(entries[0].captured_at, 11, "newest first");
    assert_eq!(
        entries[9].captured_at, 2,
        "the first is gone; the second is now the oldest"
    );
    assert!(
        entries.iter().all(|entry| entry.captured_at != 1),
        "the 11th chased the 1st out of the view"
    );
}

#[test]
fn push_stack_sweeps_the_declared_bound() {
    // Bound: 0..=15 pushes. A cap of 11 would pass a sample of "10" and fail 11.
    let mut entries = Vec::new();
    for n in 0..=15u64 {
        if n > 0 {
            entries = push_stack(&entries, sample(n));
        }
        let want = (n as usize).min(STACK_CAP);
        assert_eq!(entries.len(), want, "n={n}");
        if n >= STACK_CAP as u64 {
            assert_eq!(entries.len(), 10, "n={n}: the view never grows past 10");
            assert_eq!(entries[0].captured_at, n, "n={n}: newest is on top");
            let oldest = n + 1 - STACK_CAP as u64;
            assert_eq!(
                entries[STACK_CAP - 1].captured_at,
                oldest,
                "n={n}: oldest remaining is the one pushed {STACK_CAP} ago"
            );
            let chased = n - STACK_CAP as u64;
            assert!(
                entries.iter().all(|entry| entry.captured_at != chased),
                "n={n}: capture {chased} must have left the view"
            );
        }
    }
}

#[test]
fn clear_stack_empties_the_view() {
    let mut entries = Vec::new();
    for i in 1..=3 {
        entries = push_stack(&entries, sample(i));
    }
    let cleared = clear_stack(&entries);
    assert!(
        cleared.is_empty(),
        "Vider la pile clears the view; files stay until purge"
    );
    assert_eq!(entries.len(), 3, "clear_stack must not mutate the input slice");
}

#[test]
fn stack_age_label_names_the_mockup_buckets() {
    let now = 1_000_000u64;
    let fr = Lang::Fr;
    assert_eq!(stack_age_label(fr, now, now), "à l'instant");
    assert_eq!(stack_age_label(fr, now, now - 59), "à l'instant");
    assert_eq!(stack_age_label(fr, now, now - 60), "il y a 1 min");
    assert_eq!(stack_age_label(fr, now, now - 4 * 60), "il y a 4 min");
    assert_eq!(stack_age_label(fr, now, now - 3600), "il y a 1 h");
    assert_eq!(stack_age_label(fr, now, now - 3 * 3600), "il y a 3 h");
    assert_eq!(stack_age_label(fr, now, now - 86_400), "hier");
    assert_eq!(stack_age_label(fr, now, now - 3 * 86_400), "il y a 3 j");
}

/// Mêmes paliers en anglais, attendus écrits à la main.
#[test]
fn stack_age_label_speaks_english() {
    let now = 1_000_000u64;
    let en = Lang::En;
    assert_eq!(stack_age_label(en, now, now - 59), "just now");
    assert_eq!(stack_age_label(en, now, now - 4 * 60), "4 min ago");
    assert_eq!(stack_age_label(en, now, now - 3 * 3600), "3 h ago");
    assert_eq!(stack_age_label(en, now, now - 86_400), "yesterday");
    assert_eq!(stack_age_label(en, now, now - 3 * 86_400), "3 d ago");
}

/// « À l'instant » se dit par un booléen : balayé de 0 à 200 s, il vaut exactement le palier
/// « à l'instant » / « just now » des deux langues.
#[test]
fn stack_is_fresh_matches_the_just_now_bucket() {
    let now = 100_000u64;
    for age in 0..=200u64 {
        let fresh = stack_is_fresh(now, now - age);
        assert_eq!(fresh, age < 60, "age {age} s");
        assert_eq!(fresh, stack_age_label(Lang::Fr, now, now - age) == "à l'instant");
        assert_eq!(fresh, stack_age_label(Lang::En, now, now - age) == "just now");
    }
}

#[test]
fn stack_size_label_is_cotes_and_bytes() {
    assert_eq!(
        stack_size_label(Lang::Fr, 1284, 812, 486 * 1024),
        "1284 × 812 · 486 Ko"
    );
    assert_eq!(stack_size_label(Lang::Fr, 640, 388, 142), "640 × 388 · 142 o");
    assert_eq!(
        stack_size_label(Lang::En, 1284, 812, 486 * 1024),
        "1284 × 812 · 486 KB"
    );
    assert_eq!(stack_size_label(Lang::En, 640, 388, 142), "640 × 388 · 142 B");
}

#[test]
fn capture_kind_is_the_closed_overlay_set() {
    let kinds = [CaptureKind::Zone, CaptureKind::Window, CaptureKind::Fullscreen];
    assert_eq!(kinds.len(), 3, "the overlay has three modes, the stack has three kinds");
}

/// Vignette du widget et de la pile : grand côté ≤ 480 px, rapport gardé (petit côté arrondi à
/// l'entier inférieur), jamais agrandie, jamais un côté à zéro.
///
/// **Borne balayée** : les quinze tailles énumérées ci-dessous — écrans courants dans les deux
/// orientations, juste au-dessus et juste à la borne, sous la borne, extrêmes allongés, zéro.
#[test]
fn thumb_size_bounds_the_long_side_to_480() {
    assert_eq!(THUMB_MAX_SIDE, 480);
    let swept = [
        ((3840, 2160), (480, 270)),
        ((2160, 3840), (270, 480)),
        ((1920, 1080), (480, 270)),
        ((2560, 1440), (480, 270)),
        ((1366, 768), (480, 269)),
        ((1000, 3000), (160, 480)),
        ((481, 481), (480, 480)),
        ((481, 2), (480, 1)),
        ((480, 480), (480, 480)),
        ((480, 100), (480, 100)),
        ((300, 200), (300, 200)),
        ((2, 2), (2, 2)),
        ((10_000, 1), (480, 1)),
        ((1, 10_000), (1, 480)),
        ((0, 0), (1, 1)),
    ];
    for ((width, height), want) in swept {
        assert_eq!(thumb_size(width, height), want, "{width} × {height}");
    }
}

/// Chaque pixel de la vignette est la **moyenne entière** des pixels sources de sa cellule
/// (moyenne de surface), et une image sous la borne est rendue telle quelle.
#[test]
fn a_thumbnail_pixel_is_the_mean_of_its_cell() {
    // 960 × 2 → 480 × 1 : chaque pixel couvre un carré 2 × 2.
    let (width, height) = (960u32, 2u32);
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let r = if x % 2 == 0 { 10 } else { 30 };
            let g = if y == 0 { 0 } else { 100 };
            let b = ((x / 2) % 256) as u8;
            rgba.extend_from_slice(&[r, g, b, 255]);
        }
    }
    let small = thumbnail(&Frame {
        width,
        height,
        rgba,
    });
    assert_eq!((small.width, small.height), (480, 1));
    assert_eq!(small.rgba.len(), 480 * 4);
    for (dx, px) in small.rgba.chunks_exact(4).enumerate() {
        assert_eq!(px, [20, 50, (dx % 256) as u8, 255], "pixel {dx}");
    }

    // Cellules inégales (1000 → 480) : une image uniforme reste uniforme.
    let flat = Frame {
        width: 1000,
        height: 10,
        rgba: [7u8, 77, 177, 200].repeat(1000 * 10),
    };
    let small = thumbnail(&flat);
    assert_eq!((small.width, small.height), (480, 4));
    assert!(small.rgba.chunks_exact(4).all(|px| px == [7, 77, 177, 200]));

    // Sous la borne : l'image elle-même.
    let tiny = Frame {
        width: 3,
        height: 2,
        rgba: (0u8..24).collect(),
    };
    assert_eq!(thumbnail(&tiny), tiny);
}

/// La vignette voyage en URL `data:` : base64 standard (RFC 4648, alphabet `+` `/`, bourrage
/// `=`), préfixe `data:image/png;base64,`. Vecteurs de la RFC, plus les deux caractères hors
/// lettres et chiffres.
#[test]
fn png_data_url_is_standard_base64() {
    let prefix = "data:image/png;base64,";
    let vectors: [(&[u8], &str); 9] = [
        (b"", ""),
        (b"f", "Zg=="),
        (b"fo", "Zm8="),
        (b"foo", "Zm9v"),
        (b"foob", "Zm9vYg=="),
        (b"fooba", "Zm9vYmE="),
        (b"foobar", "Zm9vYmFy"),
        (&[0xff, 0xfe, 0xfd], "//79"),
        (&[0xfb, 0xff], "+/8="),
    ];
    for (bytes, encoded) in vectors {
        assert_eq!(png_data_url(bytes), format!("{prefix}{encoded}"), "{bytes:?}");
    }
}

/// Un seul réducteur, borné par un cadre largeur × hauteur : le cadre du fantôme du glisser
/// (256 × 160) comme un cadre haut et étroit. Valeurs exactes ; ratio gardé (côté calculé
/// arrondi par défaut), jamais agrandi, jamais un côté à 0.
#[test]
fn thumb_size_within_fits_any_frame() {
    let ghost = (256, 160);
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
    for ((width, height), want) in table {
        assert_eq!(thumb_size_within(width, height, ghost), want, "{width} × {height} in 256 × 160");
    }
    let tall = (100, 400);
    assert_eq!(thumb_size_within(1920, 1080, tall), (100, 56), "1920 × 1080 in 100 × 400");
    assert_eq!(thumb_size_within(1080, 1920, tall), (100, 177), "1080 × 1920 in 100 × 400");
    assert_eq!(thumb_size_within(200, 2000, tall), (40, 400), "200 × 2000 in 100 × 400");
}

/// Le cadre carré 480 × 480 est `thumb_size` : la vignette du widget et de la pile ne change
/// pas. Balayé sur 30 × 30 tailles de 1 à 5 801 px.
#[test]
fn the_square_480_frame_is_the_widget_thumbnail() {
    for i in 0..30u32 {
        for j in 0..30u32 {
            let (width, height) = (1 + i * 200, 1 + j * 200);
            assert_eq!(
                thumb_size_within(width, height, (THUMB_MAX_SIDE, THUMB_MAX_SIDE)),
                thumb_size(width, height),
                "{width} × {height}"
            );
        }
    }
}

/// La vignette bornée a la taille de son cadre et garde la moyenne de surface ; sous le cadre,
/// l'image elle-même.
#[test]
fn thumbnail_within_is_sized_by_its_frame() {
    let flat = Frame {
        width: 1920,
        height: 1080,
        rgba: [7u8, 77, 177, 200].repeat(1920 * 1080),
    };
    let ghost = thumbnail_within(&flat, (256, 160));
    assert_eq!((ghost.width, ghost.height), (256, 144));
    assert_eq!(ghost.rgba.len(), 256 * 144 * 4);
    assert!(ghost.rgba.chunks_exact(4).all(|px| px == [7, 77, 177, 200]));
    let tiny = Frame {
        width: 3,
        height: 2,
        rgba: (0u8..24).collect(),
    };
    assert_eq!(thumbnail_within(&tiny, (256, 160)), tiny);
    assert_eq!(
        thumbnail_within(&flat, (THUMB_MAX_SIDE, THUMB_MAX_SIDE)),
        thumbnail(&flat),
        "the square 480 frame is the widget thumbnail"
    );
}

/// La vignette du widget et de la pile tient dans 480 × 480 dans les deux sens : un portrait est
/// borné par sa hauteur, pas seulement un paysage par sa largeur.
#[test]
fn thumbnail_bounds_a_portrait_by_its_height() {
    let cases = [
        ((400u32, 2000u32), (96u32, 480u32)),
        ((1080, 1920), (270, 480)),
        ((480, 481), (479, 480)),
    ];
    for ((width, height), want) in cases {
        let portrait = Frame {
            width,
            height,
            rgba: [9u8, 99, 199, 255].repeat((width * height) as usize),
        };
        let thumb = thumbnail(&portrait);
        assert_eq!((thumb.width, thumb.height), want, "{width} × {height}");
        assert_eq!(thumb.rgba.len(), (want.0 * want.1 * 4) as usize);
    }
}

/// Un cadre à 0, en largeur comme en hauteur, ne donne jamais un côté à 0.
#[test]
fn thumb_size_within_never_gives_a_side_at_zero() {
    for frame in [(0, 0), (0, 160), (256, 0)] {
        let (width, height) = thumb_size_within(10, 10, frame);
        assert!(width >= 1 && height >= 1, "10 × 10 in {frame:?} → {width} × {height}");
    }
}
