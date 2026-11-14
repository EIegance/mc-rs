//! Bakes the build version (`VERSION` at the repo root, docs/BUILDS.md) and the commit it was built from into the crate, for the world
//! stamp (`build_stamp`). The commit is read when this script runs (it is not re-run on every commit, so a dev build can name an older one;
//! only the version decides "newer"); `MC_COMMIT` in the environment overrides it, a build without git says `unknown`.

fn main() {
    let manifest = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let version_file = manifest.join("..").join("..").join("VERSION");
    let version = std::fs::read_to_string(&version_file).unwrap_or_else(|_| "0.0.0".into());
    println!("cargo:rustc-env=MC_STAMP_VERSION={}", version.trim());
    println!("cargo:rerun-if-changed={}", version_file.display());
    let commit = std::env::var("MC_COMMIT").ok().filter(|c| !c.trim().is_empty()).or_else(|| {
        let out = std::process::Command::new("git").args(["rev-parse", "--short=8", "HEAD"]).current_dir(&manifest).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string()).filter(|c| !c.is_empty())
    });
    println!("cargo:rustc-env=MC_STAMP_COMMIT={}", commit.unwrap_or_else(|| "unknown".into()));
    println!("cargo:rerun-if-env-changed=MC_COMMIT");
    println!("cargo:rerun-if-changed=build.rs");
}
