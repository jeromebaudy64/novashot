//! RGBA8 capture buffer.

/// Failure from [`Frame::crop`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CropError(pub String);

impl std::fmt::Display for CropError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CropError {}

/// One captured frame in packed RGBA8 (`width * height * 4` bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Frame {
    /// Crop in physical px. Errors if out of bounds or width/height < 1.
    pub fn crop(&self, x: u32, y: u32, width: u32, height: u32) -> Result<Frame, CropError> {
        if width < 1 || height < 1 {
            return Err(CropError("crop size must be at least 1×1".into()));
        }
        let x2 = x
            .checked_add(width)
            .ok_or_else(|| CropError("crop out of bounds".into()))?;
        let y2 = y
            .checked_add(height)
            .ok_or_else(|| CropError("crop out of bounds".into()))?;
        if x2 > self.width || y2 > self.height {
            return Err(CropError("crop out of bounds".into()));
        }
        let mut rgba = Vec::with_capacity((width as usize) * (height as usize) * 4);
        let src_stride = self.width as usize * 4;
        let dst_stride = width as usize * 4;
        let start_x = x as usize * 4;
        for row in 0..height as usize {
            let src_row = (y as usize + row) * src_stride + start_x;
            rgba.extend_from_slice(&self.rgba[src_row..src_row + dst_stride]);
        }
        Ok(Frame {
            width,
            height,
            rgba,
        })
    }

    /// Pixelate the rectangle: each `tile`×`tile` square is filled with the
    /// integer mean of its own pixels. Tiles never blend across their edges —
    /// this is not a gaussian. `tile` is the stroke (2, 4 or 6). `tile == 0`
    /// is a no-op. The region is clipped to the frame.
    ///
    /// Swept in `tests/mosaic.rs` at `tile ∈ {2, 4, 6}`.
    pub fn mosaic(&mut self, x: u32, y: u32, width: u32, height: u32, tile: u32) {
        if tile == 0 || width == 0 || height == 0 {
            return;
        }
        let x1 = x.min(self.width);
        let y1 = y.min(self.height);
        let x2 = x.saturating_add(width).min(self.width);
        let y2 = y.saturating_add(height).min(self.height);
        if x2 <= x1 || y2 <= y1 {
            return;
        }
        let mut ty = y1;
        while ty < y2 {
            let th = tile.min(y2 - ty);
            let mut tx = x1;
            while tx < x2 {
                let tw = tile.min(x2 - tx);
                self.fill_tile_mean(tx, ty, tw, th);
                tx = tx.saturating_add(tile);
            }
            ty = ty.saturating_add(tile);
        }
    }

    fn fill_tile_mean(&mut self, x: u32, y: u32, w: u32, h: u32) {
        let mut sum = [0u64; 4];
        let mut n = 0u64;
        for row in y..y + h {
            for col in x..x + w {
                let i = ((row * self.width + col) * 4) as usize;
                sum[0] += u64::from(self.rgba[i]);
                sum[1] += u64::from(self.rgba[i + 1]);
                sum[2] += u64::from(self.rgba[i + 2]);
                sum[3] += u64::from(self.rgba[i + 3]);
                n += 1;
            }
        }
        if n == 0 {
            return;
        }
        let mean = [
            (sum[0] / n) as u8,
            (sum[1] / n) as u8,
            (sum[2] / n) as u8,
            (sum[3] / n) as u8,
        ];
        for row in y..y + h {
            for col in x..x + w {
                let i = ((row * self.width + col) * 4) as usize;
                self.rgba[i..i + 4].copy_from_slice(&mean);
            }
        }
    }

    /// Mean of RGB channels across the buffer. Alpha is ignored.
    pub fn luminance_mean(&self) -> f64 {
        let mut sum = 0u64;
        let mut channels = 0u64;
        for pixel in self.rgba.chunks_exact(4) {
            sum += u64::from(pixel[0]) + u64::from(pixel[1]) + u64::from(pixel[2]);
            channels += 3;
        }
        if channels == 0 {
            0.0
        } else {
            sum as f64 / channels as f64
        }
    }
}
