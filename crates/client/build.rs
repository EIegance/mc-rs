//! The game loop runs world generation on the main thread (the sandbox loads the chunks around the camera, a portal's other side
//! is generated at once): structure placement and the cascading population recurse deeply - the Nether's fortresses and
//! the End's island overflow the main thread's default stack on Windows (1 MiB). The world loader's worker has 64 MiB; the main
//! thread gets 256 MiB (reserved address space, committed as it is used).

#[path = "../../build-support/icon.rs"]
mod icon;

fn main() {
    icon::apply("client");
    // the build version (VERSION at the repo root, docs/BUILDS.md) for the start-up log line: MC_VERSION
    let manifest = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let version_file = manifest.join("..").join("..").join("VERSION");
    let version = std::fs::read_to_string(&version_file).unwrap_or_else(|e| panic!("{}: {e}", version_file.display()));
    println!("cargo:rustc-env=MC_VERSION={}", version.trim());
    println!("cargo:rerun-if-changed={}", version_file.display());
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if os == "windows" {
        if env == "msvc" {
            println!("cargo:rustc-link-arg-bins=/STACK:268435456");
        } else {
            println!("cargo:rustc-link-arg-bins=-Wl,--stack,268435456");
        }
    }
    println!("cargo:rerun-if-changed=build.rs");
}
