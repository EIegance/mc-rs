//! The game loop runs world generation on the main thread (the sandbox loads the chunks around the camera, a portal's other side
//! is generated at once): structure placement and the cascading population recurse deeply - the Nether's fortresses and
//! the End's island overflow the main thread's default stack on Windows (1 MiB). The world loader's worker has 64 MiB; the main
//! thread gets 256 MiB (reserved address space, committed as it is used).

fn main() {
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
