//! Ring of the last 10 captures. The bound is product, not a preference.

use std::path::PathBuf;

use crate::i18n::{fill, format_bytes, text, Lang, Text};

/// Product stack capacity. It lives in the window title, never in prefs.
pub const STACK_CAP: usize = 10;

/// How a capture was taken. Closed list of the three overlay modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureKind {
    Zone,
    Window,
    Fullscreen,
}

/// One ring entry. Newest is index 0.
#[derive(Debug, Clone, PartialEq)]
pub struct StackEntry {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
    pub kind: CaptureKind,
    pub captured_at: u64,
    pub scale: f32,
}

/// Push `next` as the newest. The 11th evicts the oldest from the view.
/// Files are not deleted — purge owns the disk.
pub fn push_stack(entries: &[StackEntry], next: StackEntry) -> Vec<StackEntry> {
    let mut out = Vec::with_capacity(STACK_CAP.min(entries.len() + 1));
    out.push(next);
    let keep = STACK_CAP.saturating_sub(1);
    out.extend(entries.iter().take(keep).cloned());
    out
}

/// Empty the view. Files stay until purge.
pub fn clear_stack(_entries: &[StackEntry]) -> Vec<StackEntry> {
    Vec::new()
}

/// True under a minute: the entry the stack marks as just taken.
pub fn stack_is_fresh(now: u64, captured_at: u64) -> bool {
    now.saturating_sub(captured_at) < 60
}

/// Age label for the stack meta line, in `lang`.
pub fn stack_age_label(lang: Lang, now: u64, captured_at: u64) -> String {
    let age = now.saturating_sub(captured_at);
    let (key, n) = if stack_is_fresh(now, captured_at) {
        (Text::AgeNow, 0)
    } else if age < 3600 {
        (Text::AgeMinutes, age / 60)
    } else if age < 86_400 {
        (Text::AgeHours, age / 3600)
    } else if age < 172_800 {
        (Text::AgeYesterday, 1)
    } else {
        (Text::AgeDays, age / 86_400)
    };
    fill(text(lang, key), &[("n", &n.to_string())])
}

/// Cotes + size: `1284 × 812 · 486 Ko` / `1284 × 812 · 486 KB`.
pub fn stack_size_label(lang: Lang, width: u32, height: u32, bytes: u64) -> String {
    format!("{width} × {height} · {}", format_bytes(lang, bytes))
}
