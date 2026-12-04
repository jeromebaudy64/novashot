fn manifest() -> &'static str {
    include_str!("../Cargo.toml")
}

fn section<'a>(toml: &'a str, name: &str) -> &'a str {
    let header = format!("[{name}]");
    let start = toml
        .find(&header)
        .unwrap_or_else(|| panic!("missing [{name}] in novashot-windows/Cargo.toml"));
    let rest = &toml[start + header.len()..];
    let end = rest.find("\n[").unwrap_or(rest.len());
    &rest[..end]
}

#[test]
fn default_features_include_wgc() {
    let features = section(manifest(), "features");
    assert!(
        features.contains("default = [\"wgc\"]"),
        "[features] default must be [\"wgc\"], got:\n{features}"
    );
}

#[test]
fn wgc_feature_enables_xcap_wgc() {
    let features = section(manifest(), "features");
    let mapped = features.lines().any(|line| {
        let trimmed = line.trim();
        trimmed == "wgc = [\"xcap/wgc\"]" || trimmed.starts_with("wgc = [\"xcap/wgc\"")
    });
    assert!(mapped, "wgc must map to xcap/wgc, got:\n{features}");
}

#[test]
fn xcap_does_not_force_wgc_outside_feature() {
    let deps = section(manifest(), "dependencies");
    let mut saw_xcap = false;
    for line in deps.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("xcap") {
            saw_xcap = true;
            assert!(
                !trimmed.contains("features = [") && !trimmed.contains("features=["),
                "xcap must not force features on the dependency line: {trimmed}"
            );
            assert!(
                trimmed.contains("default-features = false"),
                "xcap must set default-features = false: {trimmed}"
            );
        }
    }
    assert!(saw_xcap, "xcap dependency missing");
}
