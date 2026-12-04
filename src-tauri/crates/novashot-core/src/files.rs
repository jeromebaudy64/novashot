//! Temporary PNG files for a capture.

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use crate::frame::Frame;
use crate::geom::FilesError;

/// Write a capture to a temp PNG and purge that folder only.
pub trait Files {
    fn write_temp(&self, image: &Frame) -> Result<PathBuf, FilesError>;
    fn purge(&self) -> Result<u32, FilesError>;
}

/// Count and aggregated byte size of files in the temp folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Occupation {
    pub count: u32,
    pub bytes: u64,
}

/// Product auto-purge delays, in days: 24 h | 7 j | 30 j.
pub const PURGE_DELAY_DAYS: [u32; 3] = [1, 7, 30];

/// Sum file sizes into an occupation. Directories are not in `sizes`.
pub fn occupation_from_sizes(sizes: impl IntoIterator<Item = u64>) -> Occupation {
    let mut count = 0u32;
    let mut bytes = 0u64;
    for size in sizes {
        count = count.saturating_add(1);
        bytes = bytes.saturating_add(size);
    }
    Occupation { count, bytes }
}

/// Delay as a [`Duration`]. 1 day = 24 h.
pub fn purge_max_age(days: u32) -> Duration {
    Duration::from_secs(u64::from(days).saturating_mul(24 * 60 * 60))
}

/// Spec: « plus vieux que le délai » — strictly older.
pub fn older_than(mtime: SystemTime, now: SystemTime, max_age: Duration) -> bool {
    now.duration_since(mtime)
        .map(|age| age > max_age)
        .unwrap_or(false)
}

/// Auto-purge is a conjunction: OFF means 0 deletion, even for stale files.
pub fn auto_purge_wanted(enabled: bool, older: bool) -> bool {
    enabled && older
}

/// What NovaShot writes into the temp folder, each kind with its name prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GeneratedKind {
    /// The PNG of a capture (and of each frozen screen).
    Capture,
    /// The PNG of an annotated image (editor Copier, Terminé, Glisser).
    Annotated,
}

impl GeneratedKind {
    /// Every kind: the closed list of names the temp folder receives from NovaShot.
    pub const ALL: [GeneratedKind; 2] = [GeneratedKind::Capture, GeneratedKind::Annotated];

    /// Name prefix of this kind.
    pub fn prefix(self) -> &'static str {
        match self {
            GeneratedKind::Capture => "capture-",
            GeneratedKind::Annotated => "annotated-",
        }
    }
}

/// `<prefix><nanos>-<seq>.png`: the one naming every temp producer goes through.
pub fn generated_file_name(kind: GeneratedKind, nanos: u128, seq: u64) -> String {
    format!("{}{nanos}-{seq}.png", kind.prefix())
}

/// Whether `name` is exactly a name [`generated_file_name`] gives: a prefix of
/// [`GeneratedKind::ALL`], two non-empty runs of ASCII digits joined by `-`, then `.png`.
pub fn is_generated_name(name: &str) -> bool {
    let Some(rest) = GeneratedKind::ALL
        .iter()
        .find_map(|kind| name.strip_prefix(kind.prefix()))
    else {
        return false;
    };
    let Some(stem) = rest.strip_suffix(".png") else {
        return false;
    };
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    let mut parts = stem.split('-');
    matches!(
        (parts.next(), parts.next(), parts.next()),
        (Some(nanos), Some(seq), None) if digits(nanos) && digits(seq)
    )
}

/// An entry of the temp folder as read **without** following links.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Directory,
    /// A symbolic link, a junction, or any other reparse point.
    Link,
}

/// Purge and occupation take an entry only when it is a regular file with a generated name.
pub fn is_purgeable(name: &str, kind: EntryKind) -> bool {
    kind == EntryKind::File && is_generated_name(name)
}

/// What one purge did. It never stops at the first failure: it counts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PurgeReport {
    pub removed: u32,
    pub failed: u32,
}
