//! INST-3: the launcher replaces itself. A running exe cannot be overwritten, so the update leaves the new launcher staged
//! (`.staging/files/<exe>`, INST-1's `defer`) and the running launcher starts a COPY of itself as the helper:
//! `<copy> --apply-self-update <install> <exe> <sha256>`, then closes. The helper
//!
//! 1. checks the staged file against the signed hash it was given,
//! 2. waits until the old launcher has exited (its exe can be opened for writing again; at most [`WAIT`]),
//! 3. renames the old launcher to `<exe>.old`, moves the staged one in and checks it,
//! 4. starts the new launcher; if anything fails (the move, the hash, the start) the old launcher is put back and started again;
//! 5. waits for the new launcher to say it is up ([`STARTED_FILE`], written by [`mark_started`] once its window shows): a new launcher that is not
//!    running and never said so crashed at start, and the old one is put back and started (update audit 2026-11-16, finding 5).
//!
//! The new launcher deletes the `.old` file once it is up ([`mark_started`]) and the helper copy on its start ([`cleanup`]). A launcher that stays
//! staged because the helper failed is applied again at the next start ([`retry_at_start`], at most [`MAX_TRIES`] times).

use crate::suite_ctl;
use mc_update::sha::hex;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long the helper waits for the old launcher to exit.
pub const WAIT: Duration = Duration::from_secs(60);
pub const HELPER: &str = "launcher-updater";
pub const LOG: &str = "launcher-update.log";
/// How long the helper waits for the new launcher's "I am up" file.
pub const STARTED_WAIT: Duration = Duration::from_secs(15);
/// The file the new launcher writes in `.staging` when its window shows.
pub const STARTED_FILE: &str = "launcher-started.ok";
/// How often a staged launcher is applied again at start before it is left alone (the Updates page then offers the update again).
pub const MAX_TRIES: u32 = 2;
const TRIES_FILE: &str = "self-update-tries";
/// The helper's optional fourth argument: start the new launcher without administrator rights.
pub const DEELEVATE: &str = "--deelevate";

/// The program and arguments that start the launcher at `target`: itself, or (`deelevate`) Explorer opening it, which starts it at the user's normal level
/// even from an elevated process.
pub fn restart_invocation(target: &Path, deelevate: bool) -> (PathBuf, Vec<std::ffi::OsString>) {
    if deelevate {
        (PathBuf::from("explorer.exe"), vec![target.as_os_str().to_owned()])
    } else {
        (target.to_path_buf(), Vec::new())
    }
}

fn staging(install: &Path) -> PathBuf {
    install.join(mc_update::suite::STAGING_DIR)
}

/// Where INST-1 leaves the staged launcher.
pub fn staged_path(install: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(staging(install).join("files"), |p, c| p.join(c))
}

fn target_path(install: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(install.to_path_buf(), |p, c| p.join(c))
}

fn with_suffix(p: &Path, suffix: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

fn file_hash(p: &Path) -> io::Result<String> {
    mc_update::bundle::file_sha256(p).map(|h| hex(&h)).map_err(|e| io::Error::other(e.to_string()))
}

fn log(install: &Path, line: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(install.join(LOG)) {
        let _ = writeln!(f, "{line}");
    }
}

/// Starts the helper (a copy of the running launcher in `.staging`) and returns; the caller then closes the launcher. `sha256` is the signed hash of
/// the staged file. `deelevate`: the caller runs as administrator (an update of a Program Files install, `elevated_update.rs`); the helper then starts
/// the new launcher through Explorer, so the launcher and the game it starts do not run as administrator.
pub fn start_helper(install: &Path, rel: &str, sha256: &str, deelevate: bool) -> Result<(), String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    if !staged_path(install, rel).is_file() {
        return Err("the new launcher is not staged".into());
    }
    let copy = staging(install).join(if cfg!(windows) { format!("{HELPER}.exe") } else { HELPER.to_string() });
    std::fs::create_dir_all(staging(install)).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&copy);
    std::fs::copy(&me, &copy).map_err(|e| format!("could not copy the launcher for the update step: {e}"))?;
    let mut cmd = std::process::Command::new(&copy);
    cmd.arg("--apply-self-update").arg(install).arg(rel).arg(sha256).current_dir(install);
    if deelevate {
        cmd.arg(DEELEVATE);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // (CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP: it outlives this launcher and shows nothing)
        cmd.creation_flags(0x0800_0000 | 0x0000_0200);
    }
    cmd.spawn().map(|_| ()).map_err(|e| format!("could not start the update step: {e}"))
}

/// What the swap needs from the outside (the tests replace them).
pub struct Env<'a> {
    /// Whether the launcher file is still running.
    pub in_use: &'a dyn Fn(&Path) -> bool,
    /// Starts the launcher at the path.
    pub restart: &'a mut dyn FnMut(&Path) -> io::Result<()>,
    pub wait: Duration,
    pub poll: Duration,
    /// How long to wait for the new launcher to report that it is up.
    pub started_wait: Duration,
}

/// The helper's work (steps 1-4 above). Ok means the new launcher is in place and was started; Err means the old one is as it was (and was
/// started again when the failure came after the swap).
pub fn apply(install: &Path, rel: &str, sha256: &str, env: &mut Env) -> Result<(), String> {
    let r = swap_in(install, rel, sha256, env);
    if r.is_err() {
        // (the launcher the user closed is not running and is the old, intact one again: start it, so a failed update does not end the app)
        let target = target_path(install, rel);
        if target.is_file() && !(env.in_use)(&target) {
            let _ = (env.restart)(&target);
        }
    }
    r
}

fn swap_in(install: &Path, rel: &str, sha256: &str, env: &mut Env) -> Result<(), String> {
    let staged = staged_path(install, rel);
    let target = target_path(install, rel);
    let old = with_suffix(&target, ".old");
    // 1. the staged file must be the signed one
    let got = file_hash(&staged).map_err(|e| format!("the staged launcher cannot be read: {e}"))?;
    if got != sha256.to_ascii_lowercase() {
        return Err("the staged launcher is not the signed one; not installed".into());
    }
    // 2. the old launcher must have exited
    let start = Instant::now();
    while (env.in_use)(&target) {
        if start.elapsed() >= env.wait {
            return Err("the old launcher did not close; the update stays staged".into());
        }
        std::thread::sleep(env.poll);
    }
    // 3. swap, the old file kept until the new one runs
    let _ = std::fs::remove_file(&old);
    rename_retry(&target, &old).map_err(|e| format!("could not move the old launcher aside: {e}"))?;
    let placed = std::fs::rename(&staged, &target).or_else(|_| std::fs::copy(&staged, &target).map(|_| ()));
    let verified = placed.and_then(|()| file_hash(&target).and_then(|h| if h == got { Ok(()) } else { Err(io::Error::other("the installed launcher differs from the staged one")) }));
    if let Err(e) = verified {
        rollback(&target, &old);
        return Err(format!("the new launcher was not installed, the old one is back: {e}"));
    }
    // 4. start it; a launcher that does not start is not kept
    let marker = staging(install).join(STARTED_FILE);
    let _ = std::fs::remove_file(&marker);
    if let Err(e) = (env.restart)(&target) {
        rollback(&target, &old);
        return Err(format!("the new launcher did not start, the old one is back: {e}"));
    }
    // 5. the old file goes only when the new launcher is up (or is still starting); one that is gone without a word crashed
    let start = Instant::now();
    loop {
        if marker.is_file() {
            let _ = std::fs::remove_file(&marker);
            let _ = std::fs::remove_file(&old);
            return Ok(());
        }
        if start.elapsed() >= env.started_wait {
            break;
        }
        std::thread::sleep(env.poll);
    }
    // No "I am up" file yet: slow, or (a Program Files install, where the de-elevated new launcher cannot write into the admin-only `.staging`) never
    // coming. The helper keeps watching for four times as long: a launcher that exits early crashed (rolled back below); one that still runs when the
    // time is up is kept, and the helper, which can write there, deletes the rollback copy itself (installer audit 2026-11-22, finding 6).
    let grace = env.started_wait * 4;
    while (env.in_use)(&target) {
        if marker.is_file() {
            let _ = std::fs::remove_file(&marker);
            let _ = std::fs::remove_file(&old);
            return Ok(());
        }
        if start.elapsed() >= grace {
            let _ = std::fs::remove_file(&old);
            return Ok(());
        }
        std::thread::sleep(env.poll);
    }
    rollback(&target, &old);
    Err("the new launcher crashed at start, the old one is back".into())
}

/// The new launcher's "I am up" (its window shows): tells the helper, deletes the rollback copy of itself and forgets the retry count.
pub fn mark_started(install: &Path) {
    let st = staging(install);
    let _ = std::fs::create_dir_all(&st);
    let _ = std::fs::write(st.join(STARTED_FILE), b"ok");
    let _ = std::fs::remove_file(st.join(TRIES_FILE));
    if let Ok(me) = std::env::current_exe() {
        let _ = std::fs::remove_file(with_suffix(&me, ".old"));
    }
}

/// The signed hash of a launcher that sits staged (the helper failed or never ran) and is not what runs now: `Some(sha256)` when
/// `.staging/files/<rel>` is exactly the file the install record lists for `rel` and `me` (the running launcher) is a different file.
pub fn staged_launcher(install: &Path, rel: &str, me: &Path, key: Option<&[u8; 32]>) -> Option<String> {
    let staged = staged_path(install, rel);
    if !staged.is_file() {
        return None;
    }
    let record = mc_update::suite::read_installed(install, key)?;
    let want = record.manifest.files.iter().find(|f| f.path.eq_ignore_ascii_case(rel))?.sha256.clone();
    (file_hash(&staged).ok()? == want && file_hash(me).ok()? != want).then_some(want)
}

/// Counts one more try for a staged launcher; false when [`MAX_TRIES`] are used.
fn take_try(install: &Path) -> bool {
    let f = staging(install).join(TRIES_FILE);
    let n: u32 = std::fs::read_to_string(&f).ok().and_then(|t| t.trim().parse().ok()).unwrap_or(0);
    if n >= MAX_TRIES {
        return false;
    }
    std::fs::write(&f, (n + 1).to_string()).is_ok()
}

/// At the launcher's start: a new launcher that stayed staged is applied now (the helper is started and this launcher must close). True when it was.
pub fn retry_at_start(install: &Path, key: Option<&[u8; 32]>) -> bool {
    let Some(rel) = suite_ctl::own_manifest_path(install) else { return false };
    let Ok(me) = std::env::current_exe() else { return false };
    let Some(sha) = staged_launcher(install, &rel, &me, key) else { return false };
    if !take_try(install) {
        log(install, "the staged launcher was not applied again: too many tries");
        return false;
    }
    log(install, &format!("applying the staged {rel} again"));
    start_helper(install, &rel, &sha, false).is_ok()
}

fn rollback(target: &Path, old: &Path) {
    let _ = std::fs::remove_file(target);
    let _ = std::fs::rename(old, target);
}

fn rename_retry(from: &Path, to: &Path) -> io::Result<()> {
    let mut last = None;
    for _ in 0..5 {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) => last = Some(e),
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err(last.expect("the loop ran"))
}

/// `mc-launcher --apply-self-update <install> <rel> <sha256>`: the exit code (0 = the new launcher runs).
pub fn helper_main(install: &Path, rel: &str, sha256: &str, deelevate: bool) -> i32 {
    log(install, &format!("replacing {rel}"));
    let mut restart = |p: &Path| {
        let (program, args) = restart_invocation(p, deelevate && cfg!(windows));
        std::process::Command::new(program).args(args).current_dir(install).spawn().map(|_| ())
    };
    let mut env = Env { in_use: &suite_ctl::exe_in_use, restart: &mut restart, wait: WAIT, poll: Duration::from_millis(250), started_wait: STARTED_WAIT };
    match apply(install, rel, sha256, &mut env) {
        Ok(()) => {
            log(install, "the new launcher is installed and started");
            0
        }
        Err(e) => {
            log(install, &format!("NOT installed: {e}"));
            1
        }
    }
}

/// At the launcher's start: the helper copy and the empty staging folders of a finished self-update go (best effort).
pub fn cleanup(install: &Path) {
    let st = staging(install);
    let _ = std::fs::remove_file(st.join(if cfg!(windows) { format!("{HELPER}.exe") } else { HELPER.to_string() }));
    let _ = std::fs::remove_file(st.join(STARTED_FILE));
    let files = st.join("files");
    if files.is_dir() && !has_file(&files) {
        let _ = std::fs::remove_dir_all(&files);
    }
    let _ = std::fs::remove_dir(&st);
}

fn has_file(dir: &Path) -> bool {
    std::fs::read_dir(dir).map(|rd| rd.flatten().any(|e| e.path().is_file() || (e.path().is_dir() && has_file(&e.path())))).unwrap_or(true)
}

#[cfg(test)]
#[path = "self_update_tests.rs"]
mod tests;
