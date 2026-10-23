//! The server manager's executable and window icon (build-support/icon.rs).

#[path = "../../build-support/icon.rs"]
mod icon;

fn main() {
    icon::apply("servermanager");
    println!("cargo:rerun-if-changed=build.rs");
}
