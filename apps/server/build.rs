//! Only for the `standalone` feature: the web UI must be exported before it can go
//! into the binary. The hosted server does not have it.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var_os("CARGO_FEATURE_STANDALONE").is_none() {
        return;
    }
    println!("cargo::rerun-if-changed=../web/out");
    let release = std::env::var("PROFILE").is_ok_and(|p| p == "release");
    if release && !std::path::Path::new("../web/out/dashboard.html").exists() {
        println!(
            "cargo::error=apps/web/out is missing. Run `make standalone-build`, which exports the web UI first."
        );
    }
}
