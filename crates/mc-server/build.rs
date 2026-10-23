//! `mc_serve` generates a new world's spawn area on its main thread: structure placement and the cascading population recurse
//! deeply and overflow Windows' default 1 MiB stack. The main thread gets 256 MiB (reserved address space, committed as it is
//! used), as the client's does (`crates/client/build.rs`).

#[path = "../../build-support/icon.rs"]
mod icon;

fn main() {
    icon::apply("server");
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
