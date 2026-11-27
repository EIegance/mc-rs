//! INSTALL-FIX-C: a crash guard around the Vulkan start-up.
//!
//! A driver that crashes the process inside `vk_backend::init` (not a returned error: those already fall back to OpenGL) would kill the
//! client on every start. A marker file is written before the init and removed after it returned (`Ok` or `Err`). A marker left over for the
//! same build and the same `vulkan-1.dll` means the last try never came back: this start goes to OpenGL (the existing fallback and its
//! title-screen note) and the marker stays, so the next starts do not crash again either. A new build or a new loader (a driver update
//! usually replaces `vulkan-1.dll`) is tried again; so is the game after the player deletes the file.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// The marker's file name, in the game folder.
pub const MARKER: &str = "vk-init.guard";

/// The key of this build and this machine's loader: the version, the client exe's and `vulkan-1.dll`'s modification times (seconds).
pub fn key(version: &str, exe_mtime: Option<u64>, loader_mtime: Option<u64>) -> String {
    let t = |m: Option<u64>| m.map_or_else(|| "-".to_string(), |v| v.to_string());
    format!("{version}|{}|{}", t(exe_mtime), t(loader_mtime))
}

/// The key of the running client (reads the two modification times).
pub fn current_key() -> String {
    let secs = |p: &Path| std::fs::metadata(p).ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs());
    let exe = std::env::current_exe().ok().and_then(|p| secs(&p));
    let loader = loader_path().and_then(|p| secs(&p));
    key(env!("MC_VERSION"), exe, loader)
}

fn loader_path() -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    std::env::var_os("SystemRoot").map(|r| PathBuf::from(r).join("System32").join("vulkan-1.dll"))
}

/// Whether the marker's text (the file's content, `None` when there is no file) says the last try with this `key` never came back.
pub fn last_try_crashed(marker: Option<&str>, key: &str) -> bool {
    marker.is_some_and(|m| m.trim() == key)
}

/// Whether the guard applies at all: not for screenshot / scene / menu-scene runs and not when a test environment variable (`MC_VK_*`,
/// `MC_SCENE_FBO`) is set. `vars` are the names of the process's environment variables.
pub fn applies(test_run: bool, vars: impl IntoIterator<Item = String>) -> bool {
    !test_run && !vars.into_iter().any(|n| n.starts_with("MC_VK_") || n == "MC_SCENE_FBO")
}

/// [`applies`] with the real environment.
pub fn applies_here(test_run: bool) -> bool {
    applies(test_run, std::env::vars_os().filter_map(|(k, _)| k.into_string().ok()))
}

pub fn marker_path(dir: &Path) -> PathBuf {
    dir.join(MARKER)
}

/// The marker's content, `None` when there is none.
pub fn read(dir: &Path) -> Option<String> {
    std::fs::read_to_string(marker_path(dir)).ok()
}

/// Writes the marker for `key` (before the init). A failed write is ignored: the guard is then simply off.
pub fn arm(dir: &Path, key: &str) {
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(marker_path(dir), key);
}

/// Removes the marker (after the init returned).
pub fn disarm(dir: &Path) {
    let _ = std::fs::remove_file(marker_path(dir));
}

/// The reason the fallback note gives when the guard skipped Vulkan.
pub const SKIP_REASON: &str = "the last start crashed inside the graphics driver; delete vk-init.guard in the game folder to try Vulkan again";

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mcrs-vkguard-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn marker_round_trip_and_match_skips() {
        let d = tmp("rt");
        assert!(read(&d).is_none());
        let k = key("0.7.1", Some(10), Some(20));
        assert!(!last_try_crashed(read(&d).as_deref(), &k));
        arm(&d, &k);
        assert_eq!(read(&d).as_deref(), Some(k.as_str()));
        assert!(last_try_crashed(read(&d).as_deref(), &k));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn other_build_or_loader_tries_again() {
        let k = key("0.7.1", Some(10), Some(20));
        let m = Some(k.as_str());
        assert!(!last_try_crashed(m, &key("0.7.2", Some(10), Some(20))));
        assert!(!last_try_crashed(m, &key("0.7.1", Some(11), Some(20))));
        assert!(!last_try_crashed(m, &key("0.7.1", Some(10), Some(21))));
        assert!(!last_try_crashed(m, &key("0.7.1", Some(10), None)));
        assert!(last_try_crashed(Some(&format!("{k}\n")), &k));
    }

    #[test]
    fn marker_removed_after_ok() {
        let d = tmp("ok");
        arm(&d, "k");
        assert!(marker_path(&d).exists());
        disarm(&d);
        assert!(!marker_path(&d).exists());
        disarm(&d); // no marker: no panic
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn test_runs_ignore_the_guard() {
        let none = || Vec::<String>::new();
        assert!(applies(false, none()));
        assert!(!applies(true, none()), "--screenshot / --scene");
        assert!(!applies(false, ["MC_VK_WINDOW".to_string()]));
        assert!(!applies(false, ["PATH".to_string(), "MC_VK_ANYTHING".to_string()]));
        assert!(!applies(false, ["MC_SCENE_FBO".to_string()]));
        assert!(applies(false, ["MC_GFX_RENDERER".to_string()]));
    }

    #[test]
    fn current_key_has_three_parts() {
        assert_eq!(current_key().split('|').count(), 3);
    }
}
