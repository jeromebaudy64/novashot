//! CA-2 guards. Kept next to `overlay.rs` so that module stays under 600 lines.

use super::*;

/// Body of `fn {name}` — the identifier, not a prefix (`prewarm` ≠ `prewarm_label`).
fn fn_block<'a>(src: &'a str, name: &str) -> &'a str {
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

/// CA-2-a / CA-2-b — one overlay per listed monitor at physical bounds; N = M creates none.
#[test]
fn prewarm_attaches_one_real_overlay_per_monitor_never_eight_by_eight() {
    let prod = include_str!("overlay.rs")
        .split("#[cfg(test)]")
        .next()
        .expect("prod");
    assert!(
        !prod.contains("inner_size(8.0, 8.0)"),
        "prewarm must not start at 8×8"
    );
    let prewarm = fn_block(prod, "prewarm");
    assert!(
        prewarm.contains("placements()"),
        "prewarm lists attached monitors:\n{prewarm}"
    );
    assert!(
        prewarm.contains("listed")
            && (prewarm.contains("enumerate") || prewarm.contains("for (k, hit)")),
        "prewarm must iterate listed monitors, not attach overlay-0 alone:\n{prewarm}"
    );
    assert!(
        prewarm.contains("overlay_label(k)"),
        "prewarm must attach overlay-k for each listed index, not only overlay-0:\n{prewarm}"
    );
    let attach = fn_block(prod, "prewarm_label");
    assert!(
        attach.contains("PhysicalSize") && attach.contains("PhysicalPosition"),
        "each prewarmed overlay is sized and placed in physical px"
    );
    assert!(!prewarm.contains(".show()"), "prewarm stays hidden");
    let existing: Vec<String> = (0..3).map(overlay_label).collect();
    let plan = reconcile(&existing, 3);
    assert!(
        plan.create.is_empty(),
        "N = M: open_all reuses, does not create"
    );
    assert_eq!(plan.reuse, existing);
}

/// CA-2-d — local marquee on the pointer screen; zone_trace at most once per frame.
#[test]
fn the_pointer_overlay_paints_locally_and_cadences_zone_trace() {
    let tsx = include_str!("../../src/overlay.tsx");
    assert!(
        tsx.contains("requestAnimationFrame"),
        "zone_trace is rAF-cadenced"
    );
    assert!(
        tsx.contains("function gestureLocal") || tsx.contains("const gestureLocal"),
        "the pointer screen paints locally, without waiting for painted"
    );
    assert!(
        !tsx.contains("cssRect && painted"),
        "marquee must not wait for overlay-trace"
    );
    let move_at = tsx.find("const onPointerMove").expect("onPointerMove");
    let up_at = tsx[move_at..]
        .find("const onPointerUp")
        .map(|rel| move_at + rel)
        .unwrap();
    let move_body = &tsx[move_at..up_at];
    assert!(
        !move_body.contains("reportTrace") && !move_body.contains("zone_trace"),
        "onPointerMove must not invoke zone_trace"
    );
    assert!(
        move_body.contains("scheduleTrace"),
        "onPointerMove schedules the rAF helper"
    );
    let up_end = tsx[up_at..]
        .find("const localVirtual")
        .map(|rel| up_at + rel)
        .unwrap();
    let up_body = &tsx[up_at..up_end];
    let report_at = up_body.find("reportTrace").expect("reportTrace");
    let then_at = up_body.find(".then").expect(".then");
    let commit_at = up_body.find("commit_zone").expect("commit_zone");
    assert!(
        report_at < then_at && then_at < commit_at,
        "pointerup must reportTrace(...).then before commit_zone:\n{up_body}"
    );
    assert!(up_body.contains("cancelScheduledTrace") || up_body.contains("cancelAnimationFrame"));
    assert!(tsx.contains("zoneHud(painted.width, painted.height)"));
}
