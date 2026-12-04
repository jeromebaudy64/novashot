//! Scan captured frames for the Windows Graphics Capture yellow border.

use novashot_core::Frame;

/// Counts of edge pixels that look like the WGC yellow chrome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct YellowBorderScan {
    pub edge_pixels: u32,
    pub yellow_pixels: u32,
}

impl YellowBorderScan {
    /// Enough contiguous-looking yellow on the rim to call the border present.
    pub fn present(&self) -> bool {
        self.yellow_pixels >= 12
    }
}

/// Inspect a 3-pixel-wide rim. Yellow ≈ high R/G, low B (WGC gold).
pub fn scan_wgc_yellow_border(frame: &Frame) -> YellowBorderScan {
    let width = frame.width;
    let height = frame.height;
    if width == 0 || height == 0 {
        return YellowBorderScan {
            edge_pixels: 0,
            yellow_pixels: 0,
        };
    }
    let depth = 3u32.min(width).min(height);
    let mut edge_pixels = 0u32;
    let mut yellow_pixels = 0u32;
    for y in 0..height {
        for x in 0..width {
            if x >= depth && x < width - depth && y >= depth && y < height - depth {
                continue;
            }
            edge_pixels += 1;
            let i = ((y * width + x) * 4) as usize;
            if i + 2 >= frame.rgba.len() {
                continue;
            }
            if is_wgc_yellow(frame.rgba[i], frame.rgba[i + 1], frame.rgba[i + 2]) {
                yellow_pixels += 1;
            }
        }
    }
    YellowBorderScan {
        edge_pixels,
        yellow_pixels,
    }
}

fn is_wgc_yellow(r: u8, g: u8, b: u8) -> bool {
    r >= 180 && g >= 140 && b <= 110 && r >= b.saturating_add(80) && g > b.saturating_add(40)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(width: u32, height: u32, rgba: [u8; 4]) -> Frame {
        let mut buf = Vec::with_capacity((width * height * 4) as usize);
        for _ in 0..(width * height) {
            buf.extend_from_slice(&rgba);
        }
        Frame {
            width,
            height,
            rgba: buf,
        }
    }

    fn with_border(width: u32, height: u32, inner: [u8; 4], border: [u8; 4], depth: u32) -> Frame {
        let mut frame = solid(width, height, inner);
        for y in 0..height {
            for x in 0..width {
                if x < depth || x >= width - depth || y < depth || y >= height - depth {
                    let i = ((y * width + x) * 4) as usize;
                    frame.rgba[i..i + 4].copy_from_slice(&border);
                }
            }
        }
        frame
    }

    #[test]
    fn black_frame_has_no_yellow_border() {
        let scan = scan_wgc_yellow_border(&solid(40, 30, [0, 0, 0, 255]));
        assert!(!scan.present());
        assert_eq!(scan.yellow_pixels, 0);
    }

    #[test]
    fn gold_rim_is_detected() {
        let frame = with_border(40, 30, [255, 255, 255, 255], [255, 212, 0, 255], 3);
        let scan = scan_wgc_yellow_border(&frame);
        assert!(scan.present(), "gold rim should count as WGC yellow");
        assert!(scan.yellow_pixels >= 12);
    }
}
