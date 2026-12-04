//! Thumbnail of a committed capture, as the `data:` URL the widget and the stack show.

use novashot_core::Frame;

/// The thumbnail of `frame` (long side ≤ 480 px, `novashot_core::thumbnail`) as a PNG `data:`
/// URL. `None` when it cannot be encoded: the widget and the stack then show no image rather
/// than load the full file.
#[cfg(windows)]
pub fn thumb_url(frame: &Frame) -> Option<String> {
    let small = novashot_core::thumbnail(frame);
    let png = novashot_windows::encode_png(&small).ok()?;
    Some(novashot_core::png_data_url(&png))
}

#[cfg(not(windows))]
pub fn thumb_url(_frame: &Frame) -> Option<String> {
    None
}

#[cfg(all(test, windows))]
mod tests {
    use super::thumb_url;
    use novashot_core::Frame;

    /// Standard base64 back to bytes (the test's own reading, independent of the encoder).
    fn decode_base64(text: &str) -> Vec<u8> {
        let value = |c: u8| -> u32 {
            match c {
                b'A'..=b'Z' => u32::from(c - b'A'),
                b'a'..=b'z' => u32::from(c - b'a') + 26,
                b'0'..=b'9' => u32::from(c - b'0') + 52,
                b'+' => 62,
                b'/' => 63,
                other => panic!("not base64: {other}"),
            }
        };
        let mut out = Vec::new();
        for quad in text.as_bytes().chunks(4) {
            let pad = quad.iter().filter(|c| **c == b'=').count();
            let n = quad
                .iter()
                .map(|c| if *c == b'=' { 0 } else { value(*c) })
                .fold(0u32, |acc, v| (acc << 6) | v);
            let bytes = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
            out.extend_from_slice(&bytes[..3 - pad]);
        }
        out
    }

    /// La fonction de production, de bout en bout : une capture 4K devient une URL `data:` dont
    /// le PNG fait 480 × 270, et la couleur d'une image uniforme y survit. Le temps relevé est
    /// celui d'un build de test (non optimisé) : un plafond, reporté au rapport, pas une borne.
    #[test]
    fn a_4k_capture_becomes_a_480_px_png_data_url() {
        let frame = Frame {
            width: 3840,
            height: 2160,
            rgba: [12u8, 120, 210, 255].repeat(3840 * 2160),
        };
        let started = std::time::Instant::now();
        let url = thumb_url(&frame).expect("a valid frame always has a thumbnail");
        eprintln!("thumb_url 3840×2160: {:?} (test build)", started.elapsed());
        let base64 = url
            .strip_prefix("data:image/png;base64,")
            .expect("a PNG data: URL");
        let png = novashot_windows::frame_from_png(&decode_base64(base64)).expect("a PNG");
        assert_eq!((png.width, png.height), (480, 270));
        assert!(png.rgba.chunks_exact(4).all(|px| px == [12, 120, 210, 255]));
    }
}
