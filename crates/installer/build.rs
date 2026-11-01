//! The setup's executable and window icon: the launcher's art (build-support/icon.rs).

#[path = "../../build-support/icon.rs"]
mod icon;

fn main() {
    icon::apply("launcher");
    println!("cargo:rerun-if-changed=build.rs");
}
