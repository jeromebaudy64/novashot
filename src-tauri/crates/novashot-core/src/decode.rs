//! Bounds every image decode is held to: bytes in, pixels out. Pure — the decoder lives in the
//! platform crate and asks these predicates before it reads a header or allocates a buffer.

/// Longest encoded image accepted, in bytes: 512 MiB.
pub const MAX_DECODE_BYTES: usize = 512 * 1024 * 1024;

/// Most pixels an image may declare: 100 000 000 (three 8K screens side by side).
pub const MAX_DECODE_PIXELS: u64 = 100_000_000;

/// The two limits of one decode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodeBounds {
    pub max_bytes: usize,
    pub max_pixels: u64,
}

impl DecodeBounds {
    /// The bounds of the product.
    pub const PRODUCT: DecodeBounds = DecodeBounds {
        max_bytes: MAX_DECODE_BYTES,
        max_pixels: MAX_DECODE_PIXELS,
    };
}

/// Why a decode was refused before it started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeRefusal {
    TooManyBytes,
    TooManyPixels,
}

/// Whether `len` encoded bytes may be handed to a decoder.
pub fn check_encoded_len(len: usize, bounds: DecodeBounds) -> Result<(), DecodeRefusal> {
    if len > bounds.max_bytes {
        return Err(DecodeRefusal::TooManyBytes);
    }
    Ok(())
}

/// Whether a header of `width` × `height` may be decoded.
pub fn check_dimensions(width: u32, height: u32, bounds: DecodeBounds) -> Result<(), DecodeRefusal> {
    // u32 × u32 tient dans u64 : aucun débordement, même sur l'en-tête le plus grand.
    if u64::from(width) * u64::from(height) > bounds.max_pixels {
        return Err(DecodeRefusal::TooManyPixels);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bound swept and declared: 512 MiB — `max - 1` and `max` admitted, `max + 1` refused.
    #[test]
    fn encoded_len_bound_is_swept_at_its_edge() {
        let product = DecodeBounds::PRODUCT;
        assert_eq!(MAX_DECODE_BYTES, 536_870_912);
        assert_eq!(check_encoded_len(0, product), Ok(()));
        assert_eq!(check_encoded_len(MAX_DECODE_BYTES - 1, product), Ok(()));
        assert_eq!(check_encoded_len(MAX_DECODE_BYTES, product), Ok(()));
        assert_eq!(
            check_encoded_len(MAX_DECODE_BYTES + 1, product),
            Err(DecodeRefusal::TooManyBytes)
        );
        assert_eq!(
            check_encoded_len(usize::MAX, product),
            Err(DecodeRefusal::TooManyBytes)
        );
        let small = DecodeBounds {
            max_bytes: 10,
            max_pixels: 10,
        };
        assert_eq!(check_encoded_len(10, small), Ok(()));
        assert_eq!(check_encoded_len(11, small), Err(DecodeRefusal::TooManyBytes));
    }

    /// Bound swept and declared: 100 000 000 px — `max - 1` and `max` admitted, `max + 1` and
    /// `u32::MAX²` refused, without overflow.
    #[test]
    fn pixel_bound_is_swept_at_its_edge() {
        let product = DecodeBounds::PRODUCT;
        assert_eq!(MAX_DECODE_PIXELS, 100_000_000);
        assert_eq!(check_dimensions(10_000, 10_000, product), Ok(()), "exactly max");
        assert_eq!(check_dimensions(99_999_999, 1, product), Ok(()), "max - 1");
        assert_eq!(check_dimensions(1, 100_000_000, product), Ok(()), "max, one column");
        assert_eq!(
            check_dimensions(100_000_001, 1, product),
            Err(DecodeRefusal::TooManyPixels),
            "max + 1"
        );
        assert_eq!(
            check_dimensions(10_001, 10_000, product),
            Err(DecodeRefusal::TooManyPixels)
        );
        assert_eq!(
            check_dimensions(u32::MAX, u32::MAX, product),
            Err(DecodeRefusal::TooManyPixels),
            "no overflow on the largest header"
        );
        let small = DecodeBounds {
            max_bytes: 10,
            max_pixels: 9,
        };
        assert_eq!(check_dimensions(3, 3, small), Ok(()));
        assert_eq!(check_dimensions(5, 2, small), Err(DecodeRefusal::TooManyPixels));
    }

    /// The largest declared capture is admitted, and the least compressible PNG of any admitted
    /// image fits the byte bound: no capture the pixels admit is refused for its weight.
    #[test]
    fn product_bounds_admit_the_largest_declared_capture() {
        let product = DecodeBounds::PRODUCT;
        let (width, height) = (3 * 7680u32, 4320u32);
        assert_eq!(u64::from(width) * u64::from(height), 99_532_800);
        assert_eq!(check_dimensions(width, height, product), Ok(()));
        // Pire cas : 4 octets par pixel, 1 octet de filtre par ligne (au plus 1 ligne par
        // pixel), + 1 % de surcoût zlib pour des blocs stockés.
        let pixels = MAX_DECODE_PIXELS;
        let worst = (4 * pixels + pixels) * 101 / 100;
        assert!(
            worst <= MAX_DECODE_BYTES as u64,
            "worst PNG of an admitted image ({worst} o) exceeds the byte bound"
        );
        assert_eq!(check_encoded_len(worst as usize, product), Ok(()));
    }
}
