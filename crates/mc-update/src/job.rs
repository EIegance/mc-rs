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
    // (an install the player may not write to, such as Program Files, fails at the end of the download otherwise: `update-pending` could not be written)
    if !install_writable(&job.install_dir) {
        return Err(UpdateError::Refused(format!("the game folder {} is not writable for this player: update from the launcher", job.install_dir.display())));
    }
    let dl_dir = job.game_dir.join("update-download");
    std::fs::create_dir_all(&dl_dir)?;
    let part = dl_dir.join(format!("{}.mcu.part", &hex(&job.announce.sha256)[..16]));
    // (audit 1124 S2: a server that announces a new hash at every join left one 200 MB part each, and a bundle that failed its check stayed too)
    clear_other_parts(&dl_dir, &part);
    let staging = job.game_dir.join(STAGING_DIR);
    let r = proto::download(&job.address, &job.announce.sha256, job.announce.size, &part, cancel, &mut |h, t| progress(Phase::Downloading, h, t)).and_then(|()| {
        progress(Phase::Checking, 0, 0);
        bundle::stage(&part, &staging, job.pubkey.as_ref(), job.own_compat, job.announce.compat, &mut |d, t| progress(Phase::Checking, d, t)).map(|_| ())
    });
    if let Err(e) = r {
        // (a cancelled or cut download resumes from its part next time; a bundle that is not good is never kept)
        if !matches!(e, UpdateError::Cancelled | UpdateError::Server(_) | UpdateError::Unreachable(_) | UpdateError::Io(_)) {
            let _ = std::fs::remove_file(&part);
        }
        return Err(e);
    }
    let _ = std::fs::remove_dir_all(&dl_dir);
    swap::write_relaunch(&staging, &job.relaunch)?;
    swap::write_pending(&job.install_dir, &staging)?;
    Ok(staging)
}

/// Deletes every file in `dir` but `keep` (the parts of announcements from earlier joins).
fn clear_other_parts(dir: &Path, keep: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p != keep && e.file_type().is_ok_and(|t| t.is_file()) {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Whether a file can be created in the install folder (the pointer `update-pending` lives there). Checked before anything is downloaded.
pub fn install_writable(install: &Path) -> bool {
    let probe = install.join(format!(".write-test-{}", std::process::id()));
    let ok = std::fs::OpenOptions::new().write(true).create_new(true).open(&probe).is_ok();
    let _ = std::fs::remove_file(probe);
    ok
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
    fn an_install_folder_that_cannot_be_written_fails_before_any_download() {
        let d = tempfile::tempdir().unwrap();
        assert!(install_writable(d.path()));
        assert!(std::fs::read_dir(d.path()).unwrap().next().is_none(), "the probe file is gone");
        let missing = d.path().join("no-such-install");
        assert!(!install_writable(&missing));
        let job = Job {
            address: "127.0.0.1:1".into(),
            announce: Announce { compat: 9, version: "0.9.0".into(), size: 10, sha256: [7; 32] },
            game_dir: d.path().join("game"),
            install_dir: missing,
            pubkey: None,
            own_compat: 1,
            relaunch: Relaunch::default(),
        };
        let r = run_job(&job, &AtomicBool::new(false), &mut |_, _, _| panic!("no progress: nothing is downloaded"));
        assert!(matches!(r, Err(UpdateError::Refused(ref m)) if m.contains("launcher")), "{r:?}");
        assert!(!job.game_dir.exists(), "no download folder was made");
    }

    /// Audit 1124 S2: a complete download that fails the check (unsigned) left its 200 MB part behind, and the parts of older announcements stayed forever.
    #[test]
    fn a_bundle_that_fails_its_check_and_the_parts_of_older_announcements_are_deleted() {
        let d = tempfile::tempdir().unwrap();
        let (game, install) = (d.path().join("game"), d.path().join("install"));
        std::fs::create_dir_all(&install).unwrap();
        let bytes = b"not a zip, but the announced hash matches".to_vec();
        let sha = crate::sha::sha256(&bytes);
        let dl = game.join("update-download");
        std::fs::create_dir_all(&dl).unwrap();
        let part = dl.join(format!("{}.mcu.part", &hex(&sha)[..16]));
        std::fs::write(&part, &bytes).unwrap();
        let stale = dl.join("0123456789abcdef.mcu.part");
        std::fs::write(&stale, b"an older announcement").unwrap();
        let job = Job {
            address: "127.0.0.1:1".into(),
            announce: Announce { compat: 9, version: "0.9.0".into(), size: bytes.len() as u64, sha256: sha },
            game_dir: game,
            install_dir: install,
            pubkey: None,
            own_compat: 1,
            relaunch: Relaunch::default(),
        };
        let r = run_job(&job, &AtomicBool::new(false), &mut |_, _, _| {});
        assert!(r.is_err(), "{r:?}");
        assert!(!part.exists(), "the bad bundle is deleted");
        assert!(!stale.exists(), "the part of an older announcement is deleted");
    }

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
