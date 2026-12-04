//! Enregistrer file names: fill the pattern, keep a name Windows accepts, suffix on collision.
//!
//! Pure: no file system. The writer reserves each candidate with `create_new`, in order.

/// Characters Windows refuses in a file name, control characters aside.
pub const FORBIDDEN_CHARS: [char; 9] = ['\\', '/', ':', '*', '?', '"', '<', '>', '|'];

/// Device names Windows reserves whatever the extension (30).
pub const RESERVED_NAMES: [&str; 30] = [
    "CON", "PRN", "AUX", "NUL", "COM0", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7",
    "COM8", "COM9", "COM¹", "COM²", "COM³", "LPT0", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5",
    "LPT6", "LPT7", "LPT8", "LPT9", "LPT¹", "LPT²", "LPT³",
];

/// Highest collision suffix tried: ` (2)` … ` (999)`.
pub const MAX_COLLISION_SUFFIX: u32 = 999;

/// Longest stem, in UTF-16 units: stem + ` (999)` + `.jpeg` stays under NTFS's 255.
pub const MAX_STEM_UTF16: usize = 200;

/// Stem used when a pattern leaves nothing.
pub const FALLBACK_STEM: &str = "capture";

/// Image extensions a pattern may already carry; the format's own replaces them.
const IMAGE_EXTENSIONS: [&str; 3] = [".png", ".jpg", ".jpeg"];

/// The stem a pattern gives at `date` / `time`: tokens filled (`{heure}` and `{time}` alike,
/// whatever the interface language), last path segment only (a pattern cannot leave
/// `save_dir`), image extension dropped, then [`sanitize_stem`].
pub fn pattern_stem(pattern: &str, date: &str, time: &str) -> String {
    let filled = pattern
        .replace("{date}", date)
        .replace("{heure}", time)
        .replace("{time}", time);
    let segment = filled.rsplit(['\\', '/']).next().unwrap_or("");
    let lower = segment.to_ascii_lowercase();
    let without_ext = IMAGE_EXTENSIONS
        .iter()
        .find(|ext| lower.ends_with(*ext))
        .map(|ext| &segment[..segment.len() - ext.len()])
        .unwrap_or(segment);
    sanitize_stem(without_ext)
}

/// A stem Windows writes as given: forbidden and control characters become `_`, trailing
/// dots and spaces go, length bounded to [`MAX_STEM_UTF16`], a reserved device name gets a
/// leading `_`, and an empty result becomes [`FALLBACK_STEM`].
pub fn sanitize_stem(raw: &str) -> String {
    let replaced: String = raw
        .chars()
        .map(|c| {
            if FORBIDDEN_CHARS.contains(&c) || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let mut stem = String::new();
    let mut units = 0usize;
    for c in replaced.chars() {
        units += c.len_utf16();
        if units > MAX_STEM_UTF16 {
            break;
        }
        stem.push(c);
    }
    let stem = stem.trim_end_matches(['.', ' ']);
    if stem.is_empty() {
        return FALLBACK_STEM.into();
    }
    if is_reserved(stem) {
        let mut prefixed = format!("_{stem}");
        if prefixed.encode_utf16().count() > MAX_STEM_UTF16 {
            prefixed.pop();
        }
        return prefixed.trim_end_matches(['.', ' ']).to_string();
    }
    stem.to_string()
}

/// Whether the part of `stem` before its first dot (trailing spaces ignored) is a reserved
/// device name, case-insensitively.
pub fn is_reserved(stem: &str) -> bool {
    let head = stem.split('.').next().unwrap_or(stem).trim_end();
    RESERVED_NAMES
        .iter()
        .any(|reserved| head.eq_ignore_ascii_case(reserved))
}

/// `stem.ext` for `n <= 1`, `stem (n).ext` after.
pub fn candidate_name(stem: &str, ext: &str, n: u32) -> String {
    if n <= 1 {
        format!("{stem}.{ext}")
    } else {
        format!("{stem} ({n}).{ext}")
    }
}

/// `(stem, ext)` of a file name, split on its last dot (a leading dot is not one).
pub fn split_name(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(dot) if dot > 0 => (&name[..dot], &name[dot + 1..]),
        _ => (name, ""),
    }
}

/// Whether `@1x` resizes a capture of origin `scale`: only above 1 (and finite).
pub fn one_x_resizes(scale: f32) -> bool {
    scale.is_finite() && scale > 1.0
}

/// Size of a saved file at `@1x`: each side divided by the origin `scale`, rounded, never
/// below 1. A scale ≤ 1 (or not finite) keeps the size: `@1x` never enlarges.
pub fn one_x_size(width: u32, height: u32, scale: f32) -> (u32, u32) {
    if !one_x_resizes(scale) {
        return (width, height);
    }
    let side = |n: u32| ((f64::from(n) / f64::from(scale)).round() as u32).max(1);
    (side(width), side(height))
}
