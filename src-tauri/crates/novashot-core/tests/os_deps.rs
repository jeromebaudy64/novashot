const FORBIDDEN: &[&str] = &[
    "xcap", "windows", "clipboard-win", "objc2", "objc2-app-kit",
    "objc2-foundation", "cocoa", "screencapturekit", "windows-capture",
];

#[test]
fn core_manifest_has_no_os_crates() {
    let toml = include_str!("../Cargo.toml");
    for name in FORBIDDEN {
        assert!(
            !toml.contains(&format!("\n{name} "))
                && !toml.contains(&format!("\n{name}="))
                && !toml.contains(&format!("\"{name}\"")),
            "novashot-core must not depend on {name}"
        );
    }
}
