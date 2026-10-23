//! Bakes the build version (VERSION at the repo root, see docs/BUILDS.md) into the launcher as MC_VERSION.

#[path = "../../build-support/icon.rs"]
mod icon;

use std::path::PathBuf;

fn main() {
    icon::apply("launcher");
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let version_file = manifest.join("..").join("..").join("VERSION");
    let text = std::fs::read_to_string(&version_file).unwrap_or_else(|e| panic!("{}: {e}", version_file.display()));
    let version = text.trim();
    let numbers: Vec<&str> = version.split('.').collect();
    assert!(
        numbers.len() == 3 && numbers.iter().all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())),
        "VERSION must hold 0.MINOR.PATCH, found {version:?}"
    );
    println!("cargo:rustc-env=MC_VERSION={version}");
    println!("cargo:rerun-if-changed={}", version_file.display());
    println!("cargo:rerun-if-changed=build.rs");
}
