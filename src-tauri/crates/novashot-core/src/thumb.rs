//! Thumbnail of a capture, for the widget and the stack.
//!
//! Le widget et la pile montrent une image de 256 × 160 et 74 px de haut : leur faire décoder la
//! capture pleine (4K, plusieurs mégaoctets) ne sert à rien. La vignette se fait une fois, au
//! commit, depuis l'image en mémoire.

use crate::frame::Frame;

/// Longest side of a thumbnail, in pixels.
pub const THUMB_MAX_SIDE: u32 = 480;

/// Size of the thumbnail of a `width` × `height` image: the long side at most
/// [`THUMB_MAX_SIDE`], ratio kept (the short side rounded down), never enlarged, never a side
/// at zero.
pub fn thumb_size(width: u32, height: u32) -> (u32, u32) {
    thumb_size_within(width, height, (THUMB_MAX_SIDE, THUMB_MAX_SIDE))
}

/// Size of the thumbnail of a `width` × `height` image held in a `max_width` × `max_height`
/// frame: ratio kept (the computed side rounded down), never enlarged, never a side at zero.
pub fn thumb_size_within(width: u32, height: u32, frame: (u32, u32)) -> (u32, u32) {
    let (max_w, max_h) = (frame.0.max(1), frame.1.max(1));
    let (width, height) = (width.max(1), height.max(1));
    if width <= max_w && height <= max_h {
        return (width, height);
    }
    let (w, h) = (u64::from(width), u64::from(height));
    // Le côté qui bute le premier sur le cadre décide ; sur un cadre carré, c'est le grand côté.
    if w * u64::from(max_h) >= h * u64::from(max_w) {
        (max_w, (h * u64::from(max_w) / w).max(1) as u32)
    } else {
        ((w * u64::from(max_h) / h).max(1) as u32, max_h)
    }
}

/// The thumbnail of `frame` held in `bound` (width, height), by area average as [`thumbnail`].
pub fn thumbnail_within(frame: &Frame, bound: (u32, u32)) -> Frame {
    reduce(frame, thumb_size_within(frame.width, frame.height, bound))
}

/// The thumbnail of `frame`, sized by [`thumb_size`]: each pixel is the integer mean of the
/// source pixels of its cell (area average), channel by channel, alpha included. A frame
/// already within the bound — or whose bytes do not match its size — is returned as is.
pub fn thumbnail(frame: &Frame) -> Frame {
    thumbnail_within(frame, (THUMB_MAX_SIDE, THUMB_MAX_SIDE))
}

/// `frame` reduced to `(width, height)` by area average — the one reducer of the thumbnails.
fn reduce(frame: &Frame, (width, height): (u32, u32)) -> Frame {
    let (src_w, src_h) = (frame.width as usize, frame.height as usize);
    let fits = (width, height) == (frame.width, frame.height);
    if fits || src_w == 0 || src_h == 0 || frame.rgba.len() != src_w * src_h * 4 {
        return frame.clone();
    }
    let (dst_w, dst_h) = (width as usize, height as usize);
    // Bornes des cellules : la colonne `dx` couvre [cols[dx], cols[dx + 1]) — jamais vide, la
    // vignette n'étant jamais plus large que la source.
    let cols: Vec<usize> = (0..=dst_w).map(|dx| dx * src_w / dst_w).collect();
    let mut rgba = Vec::with_capacity(dst_w * dst_h * 4);
    let mut sums = vec![0u64; dst_w * 4];
    for dy in 0..dst_h {
        let (y0, y1) = (dy * src_h / dst_h, (dy + 1) * src_h / dst_h);
        sums.fill(0);
        for y in y0..y1 {
            let row = &frame.rgba[y * src_w * 4..(y + 1) * src_w * 4];
            for dx in 0..dst_w {
                let cell = &row[cols[dx] * 4..cols[dx + 1] * 4];
                let sum = &mut sums[dx * 4..dx * 4 + 4];
                for px in cell.chunks_exact(4) {
                    sum[0] += u64::from(px[0]);
                    sum[1] += u64::from(px[1]);
                    sum[2] += u64::from(px[2]);
                    sum[3] += u64::from(px[3]);
                }
            }
        }
        for dx in 0..dst_w {
            let count = ((cols[dx + 1] - cols[dx]) * (y1 - y0)).max(1) as u64;
            for channel in &sums[dx * 4..dx * 4 + 4] {
                rgba.push((channel / count) as u8);
            }
        }
    }
    Frame {
        width,
        height,
        rgba,
    }
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `png` as a `data:image/png;base64,…` URL (standard base64, RFC 4648, `=` padding).
pub fn png_data_url(png: &[u8]) -> String {
    const PREFIX: &str = "data:image/png;base64,";
    let mut out = String::with_capacity(PREFIX.len() + png.len().div_ceil(3) * 4);
    out.push_str(PREFIX);
    for chunk in png.chunks(3) {
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        let n = (u32::from(chunk[0]) << 16) | (u32::from(b1) << 8) | u32::from(b2);
        let sextet = |shift: u32| char::from(BASE64[((n >> shift) & 63) as usize]);
        out.push(sextet(18));
        out.push(sextet(12));
        out.push(if chunk.len() > 1 { sextet(6) } else { '=' });
        out.push(if chunk.len() > 2 { sextet(0) } else { '=' });
    }
    out
}
