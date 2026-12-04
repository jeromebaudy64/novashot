//! CA-3 guards. Kept next to `capture.rs` so that module stays under 600 lines.
//!
//! Oracle : `.claude/specs/perf-gel-chaud.md` § 3 · CA-3-a…f

/// Body of `fn {name}` — the identifier, not a prefix. Comments stripped: a commented
/// `CreateCaptureSession` must neither satisfy nor hide the hot-path ban.
fn fn_block(src: &str, name: &str) -> String {
    let raw = fn_block_raw(src, name);
    strip_rust_comments(raw)
}

fn fn_block_raw<'a>(src: &'a str, name: &str) -> &'a str {
    let needle = format!("fn {name}");
    let mut from = 0;
    loop {
        let rel = src[from..]
            .find(&needle)
            .unwrap_or_else(|| panic!("{name} missing"));
        let start = from + rel;
        let after = start + needle.len();
        if src[after..]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            from = after;
            continue;
        }
        let rest = &src[start..];
        let brace = rest.find('{').expect("{");
        let mut depth = 0i32;
        for (i, ch) in rest.char_indices().skip(brace) {
            match ch {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return &rest[..=i];
                    }
                }
                _ => {}
            }
        }
        panic!("{name}: unclosed");
    }
}

fn strip_rust_comments(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let bytes = src.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}

fn capture_prod() -> &'static str {
    include_str!("capture.rs")
        .split("#[cfg(test)]")
        .next()
        .expect("prod")
}

/// CA-3-a — the hot path must not open a disposable WGC session (xcap's `capture_image`).
/// Zone = body of `capture_screen`. Arm may create; this body may not.
#[test]
fn capture_screen_hot_path_does_not_create_a_wgc_session() {
    let body = fn_block(capture_prod(), "capture_screen");
    for forbidden in [
        "CreateCaptureSession",
        "StartCapture",
        "CreateFreeThreaded",
        "capture_image",
        "Monitor::all",
    ] {
        assert!(
            !body.contains(forbidden),
            "capture_screen is the Alt+S hit: {forbidden} belongs at arm, not here:\n{body}"
        );
    }
    assert!(
        body.contains("grab_screen"),
        "capture_screen must take the persistent session via grab_screen:\n{body}"
    );
}

/// CA-3-e — `placements()` is the enumerator of `begin`. The hit must not re-list.
#[test]
fn capture_screen_and_find_monitor_do_not_call_monitor_all() {
    let screen = fn_block(capture_prod(), "capture_screen");
    assert!(
        !screen.contains("Monitor::all"),
        "capture_screen must not re-enumerate monitors:\n{screen}"
    );
    let find = fn_block(capture_prod(), "find_monitor");
    assert!(
        !find.contains("Monitor::all"),
        "find_monitor must not re-enumerate: cache or the list from placements():\n{find}"
    );
}

/// CA-3-b — setup arms beside overlay prewarm.
#[test]
fn setup_arms_wgc_beside_overlay_prewarm() {
    let lib = include_str!("../../../src/lib.rs");
    let setup_at = lib
        .find(".setup(|app|")
        .expect("lib.rs must declare the Tauri setup hook");
    let setup = &lib[setup_at..];
    let end = setup.find(".invoke_handler").unwrap_or(setup.len());
    let setup = strip_rust_comments(&setup[..end]);
    let prewarm = setup
        .find("overlay::prewarm")
        .expect("setup must prewarm overlays");
    let arm = setup
        .find("arm_attached")
        .or_else(|| setup.find("WindowsCapture::arm"))
        .expect("setup must arm WGC sessions beside overlay::prewarm");
    assert!(
        prewarm != arm,
        "prewarm and arm are two calls: overlays and capture sessions"
    );
}
