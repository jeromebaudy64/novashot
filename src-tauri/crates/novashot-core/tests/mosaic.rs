//! Lot 3.2 — blur is a mosaic: the tile is the stroke, never a gaussian.
//!
//! Swept `tile ∈ {2, 4, 6}` — the three thicknesses of the spec. That bound is
//! declared; the space of integers is not closed.

use novashot_core::Frame;

fn solid(width: u32, height: u32, px: [u8; 4]) -> Frame {
    let mut rgba = Vec::with_capacity((width as usize) * (height as usize) * 4);
    for _ in 0..(width * height) {
        rgba.extend_from_slice(&px);
    }
    Frame {
        width,
        height,
        rgba,
    }
}

fn pixel(frame: &Frame, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * frame.width + x) * 4) as usize;
    [
        frame.rgba[i],
        frame.rgba[i + 1],
        frame.rgba[i + 2],
        frame.rgba[i + 3],
    ]
}

fn set_pixel(frame: &mut Frame, x: u32, y: u32, px: [u8; 4]) {
    let i = ((y * frame.width + x) * 4) as usize;
    frame.rgba[i..i + 4].copy_from_slice(&px);
}

/// 8×4: four red columns, four blue columns.
fn split_red_blue() -> Frame {
    let mut frame = solid(8, 4, [0, 0, 255, 255]);
    for y in 0..4 {
        for x in 0..4 {
            set_pixel(&mut frame, x, y, [255, 0, 0, 255]);
        }
    }
    frame
}

/// Known buffer: hard tile edges. A gaussian would tint (3,0) and (4,0)
/// toward each other. Mosaic keeps them red and blue.
#[test]
fn mosaic_known_buffer_hard_tile_edges() {
    let mut frame = split_red_blue();
    frame.mosaic(0, 0, 8, 4, 4);
    assert_eq!(
        pixel(&frame, 3, 0),
        [255, 0, 0, 255],
        "tile edge (3,0) stays red — 0 gaussian bleed"
    );
    assert_eq!(
        pixel(&frame, 4, 0),
        [0, 0, 255, 255],
        "tile edge (4,0) stays blue — 0 gaussian bleed"
    );
    for y in 0..4 {
        for x in 0..4 {
            assert_eq!(pixel(&frame, x, y), [255, 0, 0, 255], "left tile ({x},{y})");
        }
        for x in 4..8 {
            assert_eq!(pixel(&frame, x, y), [0, 0, 255, 255], "right tile ({x},{y})");
        }
    }
}

/// Isolated white pixel in a black field. The neighboring tile stays 0 —
/// a 3×3 kernel or gaussian would write a value > 0 there.
#[test]
fn mosaic_isolated_pixel_does_not_bleed_into_the_next_tile() {
    let mut frame = solid(8, 8, [0, 0, 0, 255]);
    set_pixel(&mut frame, 1, 1, [255, 255, 255, 255]);
    frame.mosaic(0, 0, 8, 8, 4);
    assert_eq!(
        pixel(&frame, 5, 1),
        [0, 0, 0, 255],
        "neighbor tile stays black — mosaic, not a gaussian"
    );
    assert_eq!(
        pixel(&frame, 4, 0),
        [0, 0, 0, 255],
        "the tile that starts at x=4 does not see the white pixel"
    );
    let mean = (255u16 / 16) as u8;
    assert_eq!(
        pixel(&frame, 0, 0),
        [mean, mean, mean, 255],
        "the tile holding the white pixel is the integer mean of 16"
    );
    assert_eq!(
        pixel(&frame, 3, 3),
        [mean, mean, mean, 255],
        "every pixel of that tile is the same mean"
    );
}

/// The tile follows the stroke. Swept `tile ∈ {2, 4, 6}`. If mosaic ignored
/// `tile`, 2 and 4 would produce the same buffer.
///
/// A checkerboard would mean the same 127 for tile 2 and tile 4. Each pixel
/// is therefore unique (`R=x`, `G=y`) so a 2×2 mean cannot equal a 4×4 mean.
#[test]
fn mosaic_tile_is_the_stroke_swept_2_4_6() {
    fn unique() -> Frame {
        let mut frame = solid(8, 8, [0, 0, 0, 255]);
        for y in 0..8 {
            for x in 0..8 {
                set_pixel(&mut frame, x, y, [x as u8, y as u8, 7, 255]);
            }
        }
        frame
    }
    let mut a = unique();
    let mut b = unique();
    let mut c = unique();
    a.mosaic(0, 0, 8, 8, 2);
    b.mosaic(0, 0, 8, 8, 4);
    c.mosaic(0, 0, 8, 8, 6);
    assert_ne!(
        a.rgba, b.rgba,
        "mosaic(tile=2) must differ from mosaic(tile=4) — the tile is the stroke"
    );
    assert_ne!(
        b.rgba, c.rgba,
        "mosaic(tile=4) must differ from mosaic(tile=6) — the tile is the stroke"
    );
    assert_eq!(
        pixel(&a, 0, 0),
        pixel(&a, 1, 1),
        "tile=2: the 2×2 square is uniform"
    );
}

/// Mean of the tile, not a neighborhood kernel: a 2×2 of 255,0 / 0,255 with
/// tile=2 becomes 127 everywhere in that square.
#[test]
fn mosaic_mean_of_the_tile_not_a_neighborhood_kernel() {
    let mut frame = solid(2, 2, [0, 0, 0, 255]);
    set_pixel(&mut frame, 0, 0, [255, 255, 255, 255]);
    set_pixel(&mut frame, 1, 1, [255, 255, 255, 255]);
    frame.mosaic(0, 0, 2, 2, 2);
    let mean = ((255u16 + 0 + 0 + 255) / 4) as u8;
    assert_eq!(mean, 127);
    for y in 0..2 {
        for x in 0..2 {
            assert_eq!(
                pixel(&frame, x, y),
                [mean, mean, mean, 255],
                "({x},{y}) is the mean of the tile, not a weighted kernel"
            );
        }
    }
}
