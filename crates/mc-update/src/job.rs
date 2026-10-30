//! The player's side of an update, shared by the game and the launcher: download the announced bundle from the server's game port, check it,
//! stage it, and hand over to the updater (`mc-launcher --apply-update`), which swaps the files and starts the game again.

use crate::announce::Announce;
use crate::bundle::{self, STAGING_DIR};
use crate::sha::hex;
use crate::swap::{self, Relaunch};
use crate::{proto, UpdateError};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

/// What the download thread works on.
#[derive(Clone)]
pub struct Job {
    /// `host:port` of the game port.
    pub address: String,
    pub announce: Announce,
    pub game_dir: PathBuf,
    pub install_dir: PathBuf,
    pub pubkey: Option<[u8; 32]>,
    pub own_compat: u32,
    pub relaunch: Relaunch,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    Downloading,
    Checking,
    Ready,
    Failed(String),
}

/// Downloads, checks and stages the update; leaves it waiting for the launcher (`update-pending` in the install folder). Returns the staging folder.
pub fn run_job(job: &Job, cancel: &AtomicBool, progress: &mut dyn FnMut(Phase, u64, u64)) -> Result<PathBuf, UpdateError> {
    let dl_dir = job.game_dir.join("update-download");
    std::fs::create_dir_all(&dl_dir)?;
    let part = dl_dir.join(format!("{}.mcu.part", &hex(&job.announce.sha256)[..16]));
    proto::download(&job.address, &job.announce.sha256, job.announce.size, &part, cancel, &mut |h, t| progress(Phase::Downloading, h, t))?;
    progress(Phase::Checking, 0, 0);
    let staging = job.game_dir.join(STAGING_DIR);
    bundle::stage(&part, &staging, job.pubkey.as_ref(), job.own_compat, job.announce.compat, &mut |d, t| progress(Phase::Checking, d, t))?;
    let _ = std::fs::remove_dir_all(&dl_dir);
    swap::write_relaunch(&staging, &job.relaunch)?;
    swap::write_pending(&job.install_dir, &staging)?;
    Ok(staging)
}

/// Starts the launcher as the updater: it swaps the files and starts the new client (joining `connect`, if given).
pub fn launch_updater(install: &Path, staging: &Path, connect: Option<&str>) -> Result<(), String> {
    let launcher = install.join(if cfg!(windows) { "mc-launcher.exe" } else { "mc-launcher" });
    if !launcher.is_file() {
        return Err(format!("the update is ready, but {} was not found next to the game: start the launcher to install it", launcher.display()));
    }
    let mut cmd = std::process::Command::new(&launcher);
    cmd.arg("--apply-update").arg(staging);
    if let Some(c) = connect {
        cmd.arg("--then-connect").arg(c);
    }
    cmd.current_dir(install).spawn().map(|_| ()).map_err(|e| format!("could not start the launcher: {e}"))
}

/// The folder the game's files are in (next to the launcher and the client executable).
pub fn install_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_else(|| PathBuf::from("."))
}

/// The file in the game folder that remembers the server the player joined last (`host:port`), for the launcher's check before the game starts.
pub const LAST_SERVER_FILE: &str = "last-server.txt";

/// Remembers `address` as the last server joined (a failure to write is ignored).
pub fn remember_server(game_dir: &Path, address: &str) {
    let address = address.trim();
    if address.is_empty() || address.contains(['\n', '\r']) {
        return;
    }
    let path = game_dir.join(LAST_SERVER_FILE);
    if std::fs::read_to_string(&path).ok().is_some_and(|t| t.trim() == address) {
        return;
    }
    let _ = std::fs::write(path, format!("{address}\n"));
}

/// The last server joined, if the file names one.
pub fn last_server(game_dir: &Path) -> Option<String> {
    let t = std::fs::read_to_string(game_dir.join(LAST_SERVER_FILE)).ok()?;
    let line = t.lines().next()?.trim();
    (!line.is_empty() && line.len() <= 300 && !line.contains(char::is_whitespace)).then(|| line.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_server_is_remembered_and_read_back() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(last_server(d.path()), None);
        remember_server(d.path(), "play.example.com:25565");
        assert_eq!(last_server(d.path()).as_deref(), Some("play.example.com:25565"));
        remember_server(d.path(), "  ");
        remember_server(d.path(), "a\nb");
        assert_eq!(last_server(d.path()).as_deref(), Some("play.example.com:25565"), "nonsense does not replace it");
        std::fs::write(d.path().join(LAST_SERVER_FILE), "two words\n").unwrap();
        assert_eq!(last_server(d.path()), None);
        // a missing game folder is no crash
        remember_server(&d.path().join("nope"), "x:1");
    }
}
