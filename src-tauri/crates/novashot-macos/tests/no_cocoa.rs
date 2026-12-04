#[test]
fn macos_manifest_has_no_cocoa() {
    let toml = include_str!("../Cargo.toml");
    assert!(
        !toml.contains("cocoa"),
        "novashot-macos must not depend on cocoa"
    );
}
