//! What the hosted server is built from.

// spec: standalone-mode.AC-003
#[test]
fn the_default_build_has_no_standalone_code() {
    let tree = std::process::Command::new(env!("CARGO"))
        .args(["tree", "--offline", "-e", "normal", "--prefix", "none"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("cargo tree");
    assert!(tree.status.success(), "{tree:?}");
    let tree = String::from_utf8(tree.stdout).unwrap();
    assert!(tree.contains("sqlx-postgres"));
    for package in ["sqlx-sqlite", "libsqlite3-sys", "rust-embed"] {
        assert!(!tree.contains(package), "{package} is in the default build");
    }
}
