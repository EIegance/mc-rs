//! The studio's executable and window icon (build-support/icon.rs; the art is `mc-rs.worldstudio.icon.png` in the user's
//! icon directory, never committed) and the build version (VERSION at the repo root, see docs/BUILDS.md) as MC_VERSION.

#[path = "../../build-support/icon.rs"]
mod icon;

use std::path::PathBuf;

fn main() {
    icon::apply("worldstudio");
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let version_file = manifest.join("..").join("..").join("VERSION");
    let text = std::fs::read_to_string(&version_file).unwrap_or_else(|e| panic!("{}: {e}", version_file.display()));
    println!("cargo:rustc-env=MC_VERSION={}", text.trim());
    println!("cargo:rerun-if-changed={}", version_file.display());
    println!("cargo:rerun-if-changed=build.rs");
}
