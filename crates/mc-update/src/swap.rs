//! Installing a staged update: the swap of the files with rollback, and the updater's main.
//!
//! The client stages a verified update in `<game dir>/update-staging/` ([`crate::bundle::stage`]), writes `relaunch.json` (how to start the game
//! again) and leaves; the launcher, started with `--apply-update <staging> --then-connect host:port`, runs [`updater_main`]: it checks the staging
//! folder again, swaps the files, starts the new client with the connect target and exits. The launcher's own start applies a staged update
//! the same way ([`pending_at`]). On Windows a running executable cannot be overwritten but can be renamed, so each file in the way is first
//! renamed to `<name>.old`; any failure puts every renamed file back.

use crate::bundle::{self, Manifest, STAGING_DIR};
use crate::UpdateError;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const RELAUNCH_FILE: &str = "relaunch.json";
/// In the install folder: the staging folder of an update that is waiting for the launcher (its path, one line).
pub const PENDING_FILE: &str = "update-pending";
pub const LOG_FILE: &str = "update-apply.log";

/// How to start the game again after the update.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Relaunch {
    /// The client's command line without the program (a `--connect` in it is replaced by `connect`).
    pub args: Vec<String>,
    /// The working directory the client ran in (its relative paths mean this folder).
    pub cwd: Option<String>,
    /// `host:port` to join once the new client is up.
    pub connect: Option<String>,
}

impl Relaunch {
    /// The arguments of the new client: the old ones without `--connect`, then `--connect <target>`.
    pub fn client_args(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut skip = false;
        for a in &self.args {
            if skip {
                skip = false;
                continue;
            }
            if a == "--connect" {
                skip = true;
                continue;
            }
            out.push(a.clone());
        }
        if let Some(c) = &self.connect {
            out.push("--connect".into());
            out.push(c.clone());
        }
        out
    }
}

pub fn write_relaunch(staging: &Path, r: &Relaunch) -> Result<(), UpdateError> {
    std::fs::write(staging.join(RELAUNCH_FILE), serde_json::to_vec_pretty(r).map_err(|e| UpdateError::Io(e.to_string()))?)?;
    Ok(())
}

pub fn read_relaunch(staging: &Path) -> Option<Relaunch> {
    serde_json::from_slice(&std::fs::read(staging.join(RELAUNCH_FILE)).ok()?).ok()
}

/// Notes that a staged update waits in `staging` (for the launcher's next start).
pub fn write_pending(install: &Path, staging: &Path) -> Result<(), UpdateError> {
    std::fs::write(install.join(PENDING_FILE), format!("{}\n", staging.display()))?;
    Ok(())
}

/// The staging folder of a waiting update, if the pointer exists and the folder still has its marker.
pub fn pending_at(install: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(install.join(PENDING_FILE)).ok()?;
    let p = PathBuf::from(text.trim());
    (p.file_name().and_then(|n| n.to_str()) == Some(STAGING_DIR) && p.join(bundle::STAGED_MARK).is_file()).then_some(p)
}

/// Forgets a waiting update: the pointer and the staging folder it names (best effort). Used when the update can never apply (an older build than
/// the install, see [`apply_staged_checked`]) and after a suite update, which brings newer binaries than any update staged before it.
pub fn discard_pending(install: &Path) {
    if let Some(staging) = pending_at(install) {
        let _ = std::fs::remove_dir_all(staging);
    }
    let _ = std::fs::remove_file(install.join(PENDING_FILE));
}

/// The client's executable name in the install folder.
pub fn client_exe() -> &'static str {
    if cfg!(windows) {
        "mc-client.exe"
    } else {
        "mc-client"
    }
}

fn old_name(target: &Path, n: u32) -> PathBuf {
    let mut s = target.as_os_str().to_owned();
    s.push(if n == 0 { ".old".to_string() } else { format!(".old{n}") });
    PathBuf::from(s)
}

/// `fs::rename` that tries again for a second (a virus scanner or the exiting game may hold the file for a moment).
fn rename_retry(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut last = None;
    for _ in 0..5 {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) => last = Some(e),
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    Err(last.expect("the loop ran"))
}

/// One file in place: the new file is moved (or copied, across volumes) over the target's name.
pub(crate) fn place(src: &Path, dst: &Path) -> std::io::Result<()> {
    if std::fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    std::fs::copy(src, dst)?;
    let _ = std::fs::remove_file(src);
    Ok(())
}

// ---- the swap journal (installer audit 2026-11-22, finding 3) ----

/// `<install>/.staging/swap-journal.jsonl`: one line per file, written (and flushed) BEFORE the file is touched. A swap that dies half way (power
/// loss, Task Manager) leaves it; [`recover_journal`] at the next start puts every file back, nested ones included (the `.old` scan of
/// [`cleanup_old`] only knows programs). It is removed when the swap ends, committed or rolled back.
pub const JOURNAL_FILE: &str = "swap-journal.jsonl";

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq)]
struct JournalEntry {
    /// The file, relative to the install folder (`/` separated).
    target: String,
    /// Where the old copy is moved to (None: the file is new).
    old: Option<String>,
    /// Where the new file came from, relative to the install folder (a staging folder inside it): an undone new file goes back there, so the
    /// download is not repeated. None for a staging folder elsewhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    src: Option<String>,
}

fn journal_path(install: &Path) -> PathBuf {
    install.join(crate::suite::STAGING_DIR).join(JOURNAL_FILE)
}

/// A relative path made of plain names only (a journal is a local file, but it names files to delete and rename).
fn safe_rel(p: &str) -> bool {
    !p.is_empty() && !p.contains(':') && !p.contains('\\') && Path::new(p).components().all(|c| matches!(c, std::path::Component::Normal(_)))
}

struct Journal {
    file: std::fs::File,
}

impl Journal {
    fn create(install: &Path) -> std::io::Result<Journal> {
        let p = journal_path(install);
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d)?;
        }
        Ok(Journal { file: std::fs::OpenOptions::new().write(true).create(true).truncate(true).open(p)? })
    }

    fn note(&mut self, target: &str, old: Option<&str>, src: Option<String>) -> std::io::Result<()> {
        let e = JournalEntry { target: target.to_string(), old: old.map(String::from), src };
        let mut line = serde_json::to_string(&e).map_err(std::io::Error::other)?;
        line.push('\n');
        self.file.write_all(line.as_bytes())?;
        self.file.sync_data()
    }
}

/// The swap ended (committed or rolled back): the journal goes. If it cannot be deleted it is emptied, so a later start never undoes a finished swap.
fn end_journal(install: &Path, j: Journal) {
    drop(j);
    let p = journal_path(install);
    if std::fs::remove_file(&p).is_err() {
        let _ = std::fs::write(&p, b"");
    }
    // (the folder only if nothing else is in it: the lock, blobs and files of an update stay)
    let _ = std::fs::remove_dir(install.join(crate::suite::STAGING_DIR));
}

/// Undoes the swap a journal in `install` records: for each entry, newest first, the file is put back from its `.old` (a new file is removed). Returns
/// false when something could not be done (the journal then stays for the next try). Does not look at the update lock: see [`recover_journal`].
pub(crate) fn recover_unlocked(install: &Path) -> bool {
    let p = journal_path(install);
    let Ok(text) = std::fs::read_to_string(&p) else { return true };
    // (a last line cut by the crash is dropped: its action had not started)
    let entries: Vec<JournalEntry> =
        text.lines().filter_map(|l| serde_json::from_str::<JournalEntry>(l).ok()).filter(|e| safe_rel(&e.target) && e.old.as_deref().is_none_or(safe_rel) && e.src.as_deref().is_none_or(safe_rel)).collect();
    let mut ok = true;
    for e in entries.iter().rev() {
        let target = install.join(&e.target);
        // (a new file goes back to its staged place when that is free, else it is deleted)
        let drop_new = |target: &Path| -> bool {
            if let Some(src) = e.src.as_deref().map(|s| install.join(s)) {
                if !src.exists() && std::fs::rename(target, &src).is_ok() {
                    return true;
                }
            }
            std::fs::remove_file(target).is_ok()
        };
        match &e.old {
            Some(o) => {
                let old = install.join(o);
                // (the old copy is not there: it was never moved aside, the target is still the original)
                if old.is_file() {
                    if target.exists() && !drop_new(&target) {
                        ok = false;
                        continue;
                    }
                    ok &= std::fs::rename(&old, &target).is_ok();
                }
            }
            None => {
                if target.is_file() {
                    ok &= drop_new(&target);
                }
            }
        }
    }
    if ok {
        let _ = std::fs::remove_file(&p);
        let _ = std::fs::remove_dir(install.join(crate::suite::STAGING_DIR));
    }
    ok
}

/// Rolls back a swap that was interrupted (the journal of [`apply_files`] is still there). Does nothing while another update of the folder runs (its
/// lock is held). Returns whether the install is consistent now.
pub fn recover_journal(install: &Path) -> bool {
    if !journal_path(install).is_file() {
        return true;
    }
    let Ok(_lock) = crate::suite_update::UpdateLock::acquire(install) else { return false };
    recover_unlocked(install)
}

/// Replaces `names` in `install` by the files of `files_dir`. Each existing target is renamed to `<name>.old` first (a running executable can be
/// renamed); if anything fails, everything done so far is undone and the install is as it was (a new file that was already placed goes back to
/// `files_dir`, so a retry does not download it again). A journal of the steps lets the next start undo a swap that was killed. `place_file` puts
/// one file in place (the real one is [`place`]; the tests inject a failure).
pub fn apply_files(install: &Path, files_dir: &Path, names: &[String], place_file: &mut dyn FnMut(&Path, &Path) -> std::io::Result<()>) -> Result<(), UpdateError> {
    // (a journal that is still here belongs to a swap that died, or to one that runs right now: the caller undoes it first under the update lock, see
    // `recover_unlocked` / `recover_journal`; truncating it here would lose what is needed to undo it)
    if std::fs::metadata(journal_path(install)).is_ok_and(|m| m.len() > 0) {
        return Err(UpdateError::Io("an earlier interrupted update has not been undone yet; start the launcher again".into()));
    }
    let mut journal = Journal::create(install)?;
    let src_rel = |name: &str| files_dir.strip_prefix(install).ok().map(|d| format!("{}/{name}", d.to_string_lossy().replace('\\', "/")));
    // (renamed old file or None, the target, the staged source)
    let mut done: Vec<(Option<PathBuf>, PathBuf, PathBuf)> = Vec::new();
    let result = (|| -> std::io::Result<()> {
        for name in names {
            let target = install.join(name);
            let src = files_dir.join(name);
            let mut old = None;
            if target.exists() {
                // (an `.old` left by an earlier update that could not be deleted: take the next free name)
                let mut n = 0;
                let (o, o_rel) = loop {
                    let o = old_name(&target, n);
                    if !o.exists() || std::fs::remove_file(&o).is_ok() {
                        break (o, if n == 0 { format!("{name}.old") } else { format!("{name}.old{n}") });
                    }
                    n += 1;
                    if n > 20 {
                        return Err(std::io::Error::other(format!("no free name for the old {name}")));
                    }
                };
                journal.note(name, Some(&o_rel), src_rel(name))?;
                rename_retry(&target, &o)?;
                old = Some(o);
            } else {
                journal.note(name, None, src_rel(name))?;
            }
            done.push((old, target.clone(), src.clone()));
            place_file(&src, &target)?;
        }
        Ok(())
    })();
    match result {
        Ok(()) => {
            // (committed: the journal goes first, so a crash from here on never undoes a finished swap)
            end_journal(install, journal);
            // (the old copies go; a running executable's cannot be deleted on Windows and is cleaned at the next start)
            for (old, _, _) in &done {
                if let Some(o) = old {
                    let _ = std::fs::remove_file(o);
                }
            }
            Ok(())
        }
        Err(e) => {
            let mut all_back = true;
            for (old, target, src) in done.iter().rev() {
                // (the new file returns to the staging folder when it was moved from there; a half-copied one is deleted)
                if target.is_file() && (src.exists() || std::fs::rename(target, src).is_err()) {
                    let _ = std::fs::remove_file(target);
                }
                if let Some(o) = old {
                    all_back &= std::fs::rename(o, target).is_ok();
                }
            }
            if all_back {
                end_journal(install, journal);
            }
            Err(UpdateError::Io(format!("the update was not installed, the old files are back: {e}")))
        }
    }
}

/// The executable an `.old` / `.oldN` file belongs to (`mc-client.exe.old2` -> `mc-client.exe`, and the number), if the name is an executable's or a DLL's.
fn old_target(name: &str) -> Option<(&str, u32)> {
    let stem = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let n = name[stem.len()..].parse().unwrap_or(0);
    let base = stem.strip_suffix(".old")?;
    (base.ends_with(".exe") || base.ends_with(".dll")).then_some((base, n))
}

/// Removes the `.old` files an earlier update left (best effort). An update killed between "rename the file to `.old`" and "put the new file
/// in place" leaves an `.old` and no file: that copy is the only one, so it is renamed back instead of deleted (update audit 2026-11-16, finding 4).
pub fn cleanup_old(install: &Path) {
    cleanup_old_keeping(install, None);
}

/// [`cleanup_old`] that leaves `<keep>.old` alone: the running launcher's own old file is the rollback of a self-update whose new launcher has not
/// shown a window yet (it is deleted when it has, see the launcher's `self_update::mark_started`). A swap journal left by a killed update is undone
/// first ([`recover_journal`]); the scan then also covers the sub-folders of the install (programs and libraries there), never `data/`, the staging
/// folders or a linked folder.
pub fn cleanup_old_keeping(install: &Path, keep: Option<&str>) {
    // (a swap that is not undone yet (another update runs, or a file could not be put back) keeps its `.old` copies: they are what undoes it)
    if !recover_journal(install) {
        return;
    }
    cleanup_dir(install, keep, 0);
}

fn cleanup_dir(dir: &Path, keep: Option<&str>, depth: u32) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut olds: Vec<(String, u32, PathBuf)> = Vec::new();
    let mut subs: Vec<PathBuf> = Vec::new();
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        // (the entry's own type: a link is neither a file nor a folder here, so it is never followed)
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            let lc = name.to_ascii_lowercase();
            let skip = depth == 0 && (lc == crate::suite::DATA_DIR || lc == crate::suite::STAGING_DIR || lc == STAGING_DIR);
            if !skip && depth < 6 {
                subs.push(e.path());
            }
        } else if ft.is_file() {
            if let Some((base, n)) = old_target(&name) {
                if depth == 0 && keep.is_some_and(|k| k.eq_ignore_ascii_case(base)) {
                    continue;
                }
                olds.push((base.to_string(), n, e.path()));
            }
        }
    }
    // (the highest number is the newest copy: `apply_files` takes the first free name)
    olds.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    let mut restored: Option<String> = None;
    for (base, _, path) in olds {
        if restored.as_deref() != Some(base.as_str()) && !dir.join(&base).exists() && std::fs::rename(&path, dir.join(&base)).is_ok() {
            restored = Some(base);
            continue;
        }
        let _ = std::fs::remove_file(path);
    }
    for s in subs {
        cleanup_dir(&s, keep, depth + 1);
    }
}

/// Checks the staging folder again and swaps its files into `install`; on success the staging folder and the pending pointer are removed.
pub fn apply_staged(install: &Path, staging: &Path, pubkey: Option<&[u8; 32]>) -> Result<(Manifest, Option<Relaunch>), UpdateError> {
    // The update lock covers the verify and the swap (install audit 2026-11-27 #9): a second launcher window that starts a suite update during this
    // swap must not undo it. Busy -> Refused; the pointer and the staging folder stay for the next start and the install is not touched.
    let _lock = crate::suite_update::UpdateLock::acquire(install)?;
    let manifest = bundle::verify_staged(staging, pubkey)?;
    // (an interrupted swap of an earlier update is undone first; the lock is already ours, so the unlocked variant is used)
    recover_unlocked(install);
    let relaunch = read_relaunch(staging);
    let names: Vec<String> = manifest.files.iter().map(|f| f.name.clone()).collect();
    apply_files(install, &staging.join("files"), &names, &mut place)?;
    record_applied(install, &manifest);
    let _ = std::fs::remove_dir_all(staging);
    let _ = std::fs::remove_file(install.join(PENDING_FILE));
    Ok((manifest, relaunch))
}

/// Whether failing to open an executable for writing means "it is running" (Windows `ERROR_SHARING_VIOLATION` 32; Linux / macOS `ETXTBSY` 26). Any
/// other failure (an install in Program Files refuses a normal user with "access denied" whether the program runs or not) says nothing about it: the
/// elevated install step checks again.
pub fn is_busy_error(e: &std::io::Error) -> bool {
    #[cfg(windows)]
    const BUSY: i32 = 32;
    #[cfg(not(windows))]
    const BUSY: i32 = 26;
    e.raw_os_error() == Some(BUSY)
}

/// Whether the file at `path` is a running program: it cannot be opened for writing (see [`is_busy_error`]).
pub fn exe_in_use(path: &Path) -> bool {
    path.is_file() && std::fs::OpenOptions::new().write(true).open(path).is_err_and(|e| is_busy_error(&e))
}

/// The files a server-offered bundle put into the install, with their hashes (`<name> <sha256>` per line). The suite record is not changed by a
/// bundle, so without this the launcher's "Check now" would see the newer executables as damaged files of the suite and offer to put the older
/// ones back (update audit 2026-11-15, finding 11).
pub const APPLIED_FILE: &str = "bundle-applied.txt";

fn record_applied(install: &Path, manifest: &Manifest) {
    let mut lines: Vec<String> = std::fs::read_to_string(install.join(APPLIED_FILE))
        .unwrap_or_default()
        .lines()
        .filter(|l| l.split_once(' ').is_some_and(|(n, _)| !manifest.files.iter().any(|f| f.name.eq_ignore_ascii_case(n))))
        .map(String::from)
        .collect();
    lines.extend(manifest.files.iter().map(|f| format!("{} {}", f.name, f.sha256)));
    let _ = std::fs::write(install.join(APPLIED_FILE), lines.join("\n") + "\n");
}

/// True when the file `name` of the install is exactly what the last server-offered bundle put there (not a damaged or hand-edited file).
pub fn applied_bundle_matches(install: &Path, name: &str) -> bool {
    let Ok(text) = std::fs::read_to_string(install.join(APPLIED_FILE)) else { return false };
    let Some(sha) = text.lines().filter_map(|l| l.split_once(' ')).find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, h)| h.trim().to_string()) else {
        return false;
    };
    bundle::file_sha256(&install.join(name)).is_ok_and(|h| crate::sha::hex(&h) == sha)
}

/// [`apply_staged`] for an install that already runs `own_compat` (the applying launcher's [`crate::COMPAT`]): update audit 2026-11-11, finding 5.
/// A bundle staged long ago stays staged (the pointer survives a failed apply) and used to be applied at a later launcher start, AFTER a suite
/// update had installed newer binaries: a silent downgrade. The staged bundle is therefore checked again NOW, at apply time:
/// - its compat must be above both the launcher's own and the compat of the installed suite record (the same rule the client used to stage it);
/// - its version must be above the installed suite record's (numbers, so `0.7.10` beats `0.7.9`).
///
/// A bundle that fails this can never become applicable (the install only moves forward): its staging folder and pointer are dropped.
pub fn apply_staged_checked(install: &Path, staging: &Path, pubkey: Option<&[u8; 32]>, own_compat: u32) -> Result<(Manifest, Option<Relaunch>), UpdateError> {
    let manifest = bundle::verify_staged(staging, pubkey)?;
    let record = crate::suite::read_installed(install, pubkey).map(|r| r.manifest);
    let floor = own_compat.max(record.as_ref().map_or(0, |r| r.compat));
    let stale = bundle::check_compat(&manifest, floor, 0).err().or_else(|| {
        record.as_ref().filter(|r| crate::suite::version_numbers(&manifest.version) <= crate::suite::version_numbers(&r.version)).map(|r| {
            UpdateError::Refused(format!("the staged update (version {}) is not newer than the installed suite (version {})", manifest.version, r.version))
        })
    });
    if let Some(e) = stale {
        discard_pending(install);
        let _ = std::fs::remove_dir_all(staging);
        return Err(e);
    }
    apply_staged(install, staging, pubkey)
}

fn log(install: &Path, line: &str) {
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(install.join(LOG_FILE)) {
        let _ = writeln!(f, "{line}");
    }
}

/// The updater's main (the launcher's `--apply-update <staging> [--then-connect host:port]`). Returns the process exit code: 0 when the update
/// was installed (or there was nothing to do), 1 when it was not (the old files are back). Writes `update-apply.log` in the install folder.
/// With `start_client` the new client is started (with the staged relaunch arguments and `then_connect`).
pub fn updater_main(install: &Path, staging: &Path, then_connect: Option<&str>, pubkey: Option<&[u8; 32]>, start_client: bool) -> i32 {
    updater_main_with(install, staging, then_connect, pubkey, start_client, crate::COMPAT)
}

/// [`updater_main`] with the compat of the build that applies (the launcher's; a test passes its own).
pub fn updater_main_with(install: &Path, staging: &Path, then_connect: Option<&str>, pubkey: Option<&[u8; 32]>, start_client: bool, own_compat: u32) -> i32 {
    log(install, &format!("applying {}", staging.display()));
    match apply_staged_checked(install, staging, pubkey, own_compat) {
        Ok((m, relaunch)) => {
            log(install, &format!("installed v{} (compat {}): {}", m.version, m.compat, m.files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>().join(", ")));
            if start_client {
                let mut r = relaunch.unwrap_or_default();
                if let Some(c) = then_connect {
                    r.connect = Some(c.to_string());
                }
                let mut cmd = std::process::Command::new(install.join(client_exe()));
                cmd.args(r.client_args());
                cmd.current_dir(r.cwd.as_deref().map(Path::new).filter(|p| p.is_dir()).unwrap_or(install));
                match cmd.spawn() {
                    Ok(_) => log(install, "started the new client"),
                    Err(e) => {
                        log(install, &format!("could not start the new client: {e}"));
                        return 1;
                    }
                }
            }
            0
        }
        Err(e) => {
            log(install, &format!("NOT installed: {e}"));
            // (an in-game update must not end the game: the old files are back, so the client starts again, on the title screen, with the reason)
            if start_client {
                let mut r = read_relaunch(staging).unwrap_or_default();
                r.connect = None;
                let mut cmd = std::process::Command::new(install.join(client_exe()));
                cmd.args(failed_client_args(&r, &e.to_string()));
                cmd.current_dir(r.cwd.as_deref().map(Path::new).filter(|p| p.is_dir()).unwrap_or(install));
                match cmd.spawn() {
                    Ok(_) => log(install, "started the old client (update failed)"),
                    Err(e2) => log(install, &format!("could not start the client: {e2}")),
                }
            }
            1
        }
    }
}

/// The client's flag that carries the reason of a failed in-game update to the title screen.
pub const UPDATE_FAILED_ARG: &str = "--update-failed";

/// The command line of the client after a failed update: the old one without `--connect` (the player is not sent back to the server), then the reason.
pub fn failed_client_args(relaunch: &Relaunch, reason: &str) -> Vec<String> {
    let mut args = Relaunch { connect: None, ..relaunch.clone() }.client_args();
    // (a reason from an earlier failure in the same command line is replaced)
    if let Some(i) = args.iter().position(|a| a == UPDATE_FAILED_ARG) {
        args.drain(i..(i + 2).min(args.len()));
    }
    args.push(UPDATE_FAILED_ARG.into());
    args.push(reason.chars().take(300).collect());
    args
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bundle::testing::good_bundle;
    use crate::ed25519;

    const SEED: [u8; 32] = [31; 32];

    fn staged(dir: &Path) -> (PathBuf, [u8; 32]) {
        let b = dir.join("u.mcu");
        good_bundle(&b, &SEED, "0.7.0", 2);
        let pk = ed25519::public_key(&SEED);
        let st = dir.join(STAGING_DIR);
        bundle::stage(&b, &st, Some(&pk), 1, 2, &mut |_, _| {}).unwrap();
        (st, pk)
    }

    fn install_with_old(dir: &Path) -> PathBuf {
        let inst = dir.join("install");
        std::fs::create_dir_all(&inst).unwrap();
        std::fs::write(inst.join("mc-client.exe"), b"old client").unwrap();
        std::fs::write(inst.join("mc-launcher.exe"), b"old launcher").unwrap();
        std::fs::write(inst.join("play.bat"), b"unrelated").unwrap();
        inst
    }

    #[test]
    fn a_staged_update_replaces_the_files_and_leaves_the_rest() {
        let d = tempfile::tempdir().unwrap();
        let (st, pk) = staged(d.path());
        let inst = install_with_old(d.path());
        write_pending(&inst, &st).unwrap();
        assert_eq!(pending_at(&inst), Some(st.clone()));
        let (m, _) = apply_staged(&inst, &st, Some(&pk)).unwrap();
        assert_eq!(m.version, "0.7.0");
        assert_eq!(std::fs::read(inst.join("mc-client.exe")).unwrap(), b"MZ new client binary");
        assert_eq!(std::fs::read(inst.join("mc-launcher.exe")).unwrap(), b"MZ new launcher binary");
        assert_eq!(std::fs::read(inst.join("play.bat")).unwrap(), b"unrelated");
        assert!(!inst.join("mc-client.exe.old").exists(), "the old copy is deleted");
        assert!(!st.exists() && !inst.join(PENDING_FILE).exists(), "staging and pointer are gone");
        assert_eq!(pending_at(&inst), None);
        // the launcher's "Check now" does not take the bundle's newer files for damaged ones of the suite
        assert!(applied_bundle_matches(&inst, "mc-client.exe") && applied_bundle_matches(&inst, "mc-launcher.exe"));
        assert!(!applied_bundle_matches(&inst, "play.bat"));
        std::fs::write(inst.join("mc-client.exe"), b"hand edited").unwrap();
        assert!(!applied_bundle_matches(&inst, "mc-client.exe"), "a changed file is not the bundle's any more");
    }

    #[test]
    fn a_failure_halfway_puts_every_old_file_back() {
        let d = tempfile::tempdir().unwrap();
        let (st, _pk) = staged(d.path());
        let inst = install_with_old(d.path());
        let names = vec!["mc-client.exe".to_string(), "mc-launcher.exe".to_string(), "mc-world-studio.exe".to_string()];
        std::fs::write(st.join("files/mc-world-studio.exe"), b"MZ studio").unwrap();
        let mut calls = 0;
        let r = apply_files(&inst, &st.join("files"), &names, &mut |s, t| {
            calls += 1;
            if calls == 2 {
                // the second file fails after the first was placed
                return Err(std::io::Error::other("disk full"));
            }
            place(s, t)
        });
        assert!(matches!(r, Err(UpdateError::Io(ref m)) if m.contains("old files are back")), "{r:?}");
        assert_eq!(std::fs::read(inst.join("mc-client.exe")).unwrap(), b"old client", "the first file is the old one again");
        assert_eq!(std::fs::read(inst.join("mc-launcher.exe")).unwrap(), b"old launcher");
        assert!(!inst.join("mc-world-studio.exe").exists());
        let left: Vec<_> = std::fs::read_dir(&inst).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert!(left.iter().all(|n| !n.contains(".old")), "no .old left: {left:?}");
    }

    #[test]
    fn a_tampered_staging_folder_installs_nothing() {
        let d = tempfile::tempdir().unwrap();
        let (st, pk) = staged(d.path());
        let inst = install_with_old(d.path());
        std::fs::write(st.join("files/mc-client.exe"), b"MZ evil").unwrap();
        assert!(apply_staged(&inst, &st, Some(&pk)).is_err());
        assert_eq!(std::fs::read(inst.join("mc-client.exe")).unwrap(), b"old client");
        // and a build without a key installs nothing either
        let (st2, _) = (st, pk);
        assert!(matches!(apply_staged(&inst, &st2, None), Err(UpdateError::NoPublicKey)));
    }

    #[test]
    fn apply_staged_while_another_update_holds_the_lock_is_refused_and_keeps_everything() {
        let d = tempfile::tempdir().unwrap();
        let (st, pk) = staged(d.path());
        let inst = install_with_old(d.path());
        write_pending(&inst, &st).unwrap();
        let before = std::fs::read(inst.join("mc-client.exe")).unwrap();
        let lock = crate::suite_update::UpdateLock::acquire(&inst).unwrap();
        let e = apply_staged(&inst, &st, Some(&pk)).unwrap_err();
        assert!(matches!(e, UpdateError::Refused(_)), "{e}");
        assert!(st.join("files").is_dir(), "the staging folder is kept");
        assert_eq!(pending_at(&inst), Some(st.clone()), "the pointer is kept for the next start");
        assert_eq!(std::fs::read(inst.join("mc-client.exe")).unwrap(), before, "the install is unchanged");
        assert!(!inst.join("mc-client.exe.old").exists());
        drop(lock);
        apply_staged(&inst, &st, Some(&pk)).unwrap();
        assert_eq!(std::fs::read(inst.join("mc-client.exe")).unwrap(), b"MZ new client binary");
    }

    #[test]
    fn a_new_file_is_added_and_a_leftover_old_name_is_taken_care_of() {
        let d = tempfile::tempdir().unwrap();
        let (st, pk) = staged(d.path());
        let inst = install_with_old(d.path());
        // an `.old` from an earlier update that could not be deleted
        std::fs::write(inst.join("mc-client.exe.old"), b"older").unwrap();
        std::fs::remove_file(inst.join("mc-launcher.exe")).unwrap();
        apply_staged(&inst, &st, Some(&pk)).unwrap();
        assert_eq!(std::fs::read(inst.join("mc-launcher.exe")).unwrap(), b"MZ new launcher binary", "a file the install lacked is added");
        assert_eq!(std::fs::read(inst.join("mc-client.exe")).unwrap(), b"MZ new client binary");
        std::fs::write(inst.join("mc-client.exe.old2"), b"x").unwrap();
        std::fs::write(inst.join("readme.old"), b"keep").unwrap();
        cleanup_old(&inst);
        assert!(!inst.join("mc-client.exe.old2").exists());
        assert!(inst.join("readme.old").exists(), "only executables' and DLLs' old copies are removed");
    }

    #[test]
    fn the_relaunch_replaces_the_connect_target() {
        let r = Relaunch {
            args: vec!["--jar".into(), "a.jar".into(), "--connect".into(), "old:1".into(), "--username".into(), "Bob".into()],
            cwd: Some("C:/game".into()),
            connect: Some("play.example.com:25565".into()),
        };
        assert_eq!(r.client_args(), vec!["--jar", "a.jar", "--username", "Bob", "--connect", "play.example.com:25565"]);
        let none = Relaunch { connect: None, ..r };
        assert!(!none.client_args().contains(&"--connect".to_string()));
        let d = tempfile::tempdir().unwrap();
        write_relaunch(d.path(), &none).unwrap();
        assert_eq!(read_relaunch(d.path()), Some(none));
    }

    /// The end of the whole flow with a real process: after the swap the updater starts the client again with the old command line in the old folder
    /// and the server to rejoin (a stand-in client script records what it was started with).
    #[cfg(unix)]
    #[test]
    fn the_updater_restarts_the_client_and_rejoins_the_server() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let (st, pk) = staged(d.path());
        let inst = install_with_old(d.path());
        let game = d.path().join("game");
        std::fs::create_dir_all(&game).unwrap();
        write_relaunch(
            &st,
            &Relaunch {
                args: vec!["--username".into(), "Bob".into(), "--connect".into(), "old:1".into()],
                cwd: Some(game.display().to_string()),
                connect: Some("play.example.com:25565".into()),
            },
        )
        .unwrap();
        let client = inst.join(client_exe());
        std::fs::write(&client, "#!/bin/sh\npwd > started.tmp\nfor a in \"$@\"; do echo \"$a\" >> started.tmp; done\nmv started.tmp started.txt\n").unwrap();
        std::fs::set_permissions(&client, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(updater_main_with(&inst, &st, None, Some(&pk), true, 1), 0);
        assert_eq!(std::fs::read(inst.join("mc-client.exe")).unwrap(), b"MZ new client binary", "the files were swapped first");
        let started = game.join("started.txt");
        for _ in 0..200 {
            if started.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let text = std::fs::read_to_string(&started).expect("the client was started");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], std::fs::canonicalize(&game).unwrap().display().to_string(), "in the folder it ran in");
        assert_eq!(&lines[1..], ["--username", "Bob", "--connect", "play.example.com:25565"], "the old command line, rejoining the server");
        assert!(std::fs::read_to_string(inst.join(LOG_FILE)).unwrap().contains("started the new client"));
    }

    #[test]
    fn the_updater_installs_and_reports() {
        let d = tempfile::tempdir().unwrap();
        let (st, pk) = staged(d.path());
        let inst = install_with_old(d.path());
        assert_eq!(updater_main_with(&inst, &st, Some("127.0.0.1:1"), Some(&pk), false, 1), 0);
        assert_eq!(std::fs::read(inst.join("mc-client.exe")).unwrap(), b"MZ new client binary");
        let log = std::fs::read_to_string(inst.join(LOG_FILE)).unwrap();
        assert!(log.contains("installed v0.7.0"), "{log}");
        // nothing staged any more: the second run fails and says so, the install is untouched
        assert_eq!(updater_main_with(&inst, &st, None, Some(&pk), false, 1), 1);
        assert!(std::fs::read_to_string(inst.join(LOG_FILE)).unwrap().contains("NOT installed"));
        assert_eq!(std::fs::read(inst.join("mc-client.exe")).unwrap(), b"MZ new client binary");
    }

    // ---- update audit 2026-11-11, finding 5: a staged bundle is re-checked at apply time ----

    /// An install whose suite record is `version` / `compat` (what a suite update left behind).
    fn with_record(inst: &Path, version: &str, compat: u32) {
        let mut m = crate::suite::testing::manifest_for(version, &[("mc-client.exe", b"x")]);
        m.compat = compat;
        crate::suite::write_installed(inst, &crate::suite::testing::signed(&SEED, &m)).unwrap();
    }

    #[test]
    fn an_old_staged_bundle_is_not_applied_over_newer_binaries() {
        let d = tempfile::tempdir().unwrap();
        let (st, pk) = staged(d.path()); // a bundle: version 0.7.0, compat 2
        let inst = install_with_old(d.path());
        write_pending(&inst, &st).unwrap();
        assert!(pending_at(&inst).is_some());
        // the launcher that applies it is already newer (compat 5): refused, nothing changed, the pointer and the staging folder are dropped
        let e = apply_staged_checked(&inst, &st, Some(&pk), 5).unwrap_err();
        assert!(matches!(e, UpdateError::Refused(_)), "{e}");
        assert_eq!(std::fs::read(inst.join("mc-client.exe")).unwrap(), b"old client");
        assert!(pending_at(&inst).is_none() && !st.exists() && !inst.join(PENDING_FILE).exists());
        let log_exit = {
            std::fs::create_dir_all(d.path().join("again")).unwrap();
            let (st2, pk2) = staged(&d.path().join("again"));
            write_pending(&inst, &st2).unwrap();
            updater_main_with(&inst, &st2, None, Some(&pk2), false, 5)
        };
        assert_eq!(log_exit, 1);
        assert_eq!(std::fs::read(inst.join("mc-client.exe")).unwrap(), b"old client");
    }

    #[test]
    fn the_suite_record_also_sets_the_floor_and_a_newer_bundle_still_applies() {
        let d = tempfile::tempdir().unwrap();
        let (st, pk) = staged(d.path());
        let inst = install_with_old(d.path());
        // the installed suite is already compat 3: the bundle (compat 2) is older, whatever the running launcher says
        with_record(&inst, "0.6.9", 3);
        assert!(matches!(apply_staged_checked(&inst, &st, Some(&pk), 1), Err(UpdateError::Refused(_))));
        // a record of an OLDER suite (compat 1, version 0.6.9): the same bundle is an update and installs
        let d2 = tempfile::tempdir().unwrap();
        let (st2, pk2) = staged(d2.path());
        let inst2 = install_with_old(d2.path());
        with_record(&inst2, "0.6.9", 1);
        write_pending(&inst2, &st2).unwrap();
        let (m, _) = apply_staged_checked(&inst2, &st2, Some(&pk2), 1).unwrap();
        assert_eq!(m.version, "0.7.0");
        assert_eq!(std::fs::read(inst2.join("mc-client.exe")).unwrap(), b"MZ new client binary");
        assert!(pending_at(&inst2).is_none());
    }

    #[test]
    fn a_bundle_that_is_not_newer_by_version_is_refused_even_at_a_higher_compat() {
        let d = tempfile::tempdir().unwrap();
        let (st, pk) = staged(d.path()); // 0.7.0, compat 2
        let inst = install_with_old(d.path());
        with_record(&inst, "0.7.10", 1); // 0.7.10 > 0.7.0 by number
        assert!(matches!(apply_staged_checked(&inst, &st, Some(&pk), 1), Err(UpdateError::Refused(m)) if m.contains("not newer")));
    }

    #[test]
    fn discarding_nothing_is_fine_and_a_tampered_staging_is_still_an_error() {
        let d = tempfile::tempdir().unwrap();
        discard_pending(d.path());
        let (st, pk) = staged(d.path());
        std::fs::remove_file(st.join(bundle::STAGED_MARK)).unwrap();
        assert!(apply_staged_checked(d.path(), &st, Some(&pk), 1).is_err());
    }

    #[test]
    fn cleanup_restores_an_old_file_whose_program_is_missing_and_deletes_the_rest() {
        let d = tempfile::tempdir().unwrap();
        let w = |n: &str, c: &[u8]| std::fs::write(d.path().join(n), c).unwrap();
        // killed between "move the old file aside" and "place the new one": the .old is the only copy
        w("mc-client.exe.old", b"only copy");
        // a finished swap: the program is there, the .old is garbage (also a numbered one and a dll)
        w("mc-launcher.exe", b"new");
        w("mc-launcher.exe.old", b"old");
        w("a.dll", b"new");
        w("a.dll.old1", b"older");
        w("notes.txt.old", b"not ours");
        cleanup_old(d.path());
        assert_eq!(std::fs::read(d.path().join("mc-client.exe")).unwrap(), b"only copy", "restored, not deleted");
        assert!(!d.path().join("mc-client.exe.old").exists());
        assert!(!d.path().join("mc-launcher.exe.old").exists() && !d.path().join("a.dll.old1").exists());
        assert_eq!(std::fs::read(d.path().join("mc-launcher.exe")).unwrap(), b"new");
        assert!(d.path().join("notes.txt.old").exists(), "only programs and libraries are touched");
    }

    #[test]
    fn cleanup_keeping_spares_the_running_launchers_rollback_copy() {
        let d = tempfile::tempdir().unwrap();
        let w = |n: &str| std::fs::write(d.path().join(n), b"x").unwrap();
        w("mc-launcher.exe");
        w("mc-launcher.exe.old");
        w("mc-client.exe");
        w("mc-client.exe.old");
        cleanup_old_keeping(d.path(), Some("MC-Launcher.exe"));
        assert!(d.path().join("mc-launcher.exe.old").exists());
        assert!(!d.path().join("mc-client.exe.old").exists());
    }

    #[test]
    fn cleanup_restores_the_only_copy_of_an_executable_and_deletes_the_rest() {
        let d = tempfile::tempdir().unwrap();
        let inst = d.path();
        // killed between the rename and the placing: the `.old` is all that is left of the client
        std::fs::write(inst.join("mc-client.exe.old"), b"the only client").unwrap();
        // the launcher is there, so its `.old`s are leftovers
        std::fs::write(inst.join("mc-launcher.exe"), b"launcher").unwrap();
        std::fs::write(inst.join("mc-launcher.exe.old"), b"older launcher").unwrap();
        // two copies of a missing DLL: the newer (higher number) comes back
        std::fs::write(inst.join("x.dll.old"), b"stale").unwrap();
        std::fs::write(inst.join("x.dll.old1"), b"newest").unwrap();
        std::fs::write(inst.join("readme.old"), b"keep").unwrap();
        cleanup_old(inst);
        assert_eq!(std::fs::read(inst.join("mc-client.exe")).unwrap(), b"the only client");
        assert!(!inst.join("mc-client.exe.old").exists());
        assert_eq!(std::fs::read(inst.join("mc-launcher.exe")).unwrap(), b"launcher", "an existing file is never replaced");
        assert!(!inst.join("mc-launcher.exe.old").exists());
        assert_eq!(std::fs::read(inst.join("x.dll")).unwrap(), b"newest");
        assert!(!inst.join("x.dll.old").exists() && !inst.join("x.dll.old1").exists());
        assert!(inst.join("readme.old").exists());
        // (a second pass changes nothing)
        cleanup_old(inst);
        assert_eq!(std::fs::read(inst.join("mc-client.exe")).unwrap(), b"the only client");
    }

    #[test]
    fn a_failed_update_starts_the_client_again_with_the_reason_and_without_connect() {
        let r = Relaunch { args: vec!["--username".into(), "Bob".into(), "--connect".into(), "old:1".into()], cwd: None, connect: Some("play.example.com:25565".into()) };
        let args = failed_client_args(&r, "the bundle is stale");
        assert_eq!(args, ["--username", "Bob", "--update-failed", "the bundle is stale"], "no --connect: the game opens on the title screen");
        // an earlier reason in the command line is replaced, not stacked
        let r2 = Relaunch { args: args.clone(), ..Relaunch::default() };
        assert_eq!(failed_client_args(&r2, "again"), ["--username", "Bob", "--update-failed", "again"]);
        // the updater does not panic or hang when the client cannot be started either (no client in the install), and still returns 1
        let d = tempfile::tempdir().unwrap();
        let inst = d.path().join("install");
        std::fs::create_dir_all(&inst).unwrap();
        let st = d.path().join(STAGING_DIR);
        assert_eq!(updater_main_with(&inst, &st, None, None, true, 1), 1);
        let log = std::fs::read_to_string(inst.join(LOG_FILE)).unwrap();
        assert!(log.contains("NOT installed") && log.contains("could not start the client"), "{log}");
    }


    // ---- the swap journal (installer audit 2026-11-22, finding 3) ----

    /// An install with nested files and the new files staged in `<install>/.staging/files`.
    fn nested_install(dir: &Path) -> (PathBuf, PathBuf, Vec<String>) {
        let inst = dir.join("install");
        let w = |root: &Path, n: &str, c: &[u8]| {
            let p = root.join(n);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, c).unwrap();
        };
        let files = inst.join(".staging").join("files");
        for (n, old) in [("mc-client.exe", "old client"), ("tools/a.dll", "old dll"), ("assets/lang/en.txt", "old lang"), ("updates/x.mcu", "old mcu")] {
            w(&inst, n, old.as_bytes());
            w(&files, n, format!("NEW {n}").as_bytes());
        }
        w(&files, "tools/brand-new.txt", b"NEW brand new");
        w(&inst, "data/saves/level.dat", b"PRECIOUS");
        let names = ["mc-client.exe", "tools/a.dll", "assets/lang/en.txt", "tools/brand-new.txt", "updates/x.mcu"].map(String::from).to_vec();
        (inst, files, names)
    }

    fn snapshot(inst: &Path) -> Vec<(String, Vec<u8>)> {
        fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                let rel = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                if rel == ".staging" {
                    continue;
                }
                if p.is_dir() {
                    walk(root, &p, out);
                } else {
                    out.push((rel, std::fs::read(&p).unwrap()));
                }
            }
        }
        let mut v = Vec::new();
        walk(inst, inst, &mut v);
        v.sort();
        v
    }

    #[test]
    fn a_swap_killed_at_any_step_is_undone_at_the_next_start_nested_files_included() {
        for die_at in 0..5 {
            let d = tempfile::tempdir().unwrap();
            let (inst, files, names) = nested_install(d.path());
            let before = snapshot(&inst);
            let mut calls = 0;
            let died = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _ = apply_files(&inst, &files, &names, &mut |s, t| {
                    if calls == die_at {
                        panic!("power loss");
                    }
                    calls += 1;
                    place(s, t)
                });
            }));
            assert!(died.is_err());
            assert!(inst.join(".staging").join(JOURNAL_FILE).is_file(), "the journal is left (step {die_at})");
            if die_at > 0 {
                assert_ne!(snapshot(&inst), before, "the install is a mix of old and new at step {die_at}");
            }
            // the next start (the launcher's / the client's cleanup) puts everything back
            cleanup_old(&inst);
            assert_eq!(snapshot(&inst), before, "step {die_at}: every file is the old one again, no .old, no new file");
            assert!(!inst.join(".staging").join(JOURNAL_FILE).exists());
            // the new files that were placed went back to the staging folder: nothing is downloaded again
            assert!(files.join("mc-client.exe").is_file() && files.join("tools/brand-new.txt").is_file(), "step {die_at}: staged files are back");
            // (and a second start changes nothing)
            cleanup_old(&inst);
            assert_eq!(snapshot(&inst), before);
        }
    }

    #[test]
    fn a_finished_swap_leaves_no_journal_and_a_failed_one_returns_the_new_files_to_staging() {
        let d = tempfile::tempdir().unwrap();
        let (inst, files, names) = nested_install(d.path());
        apply_files(&inst, &files, &names, &mut place).unwrap();
        assert!(!inst.join(".staging").join(JOURNAL_FILE).exists());
        assert_eq!(std::fs::read(inst.join("tools/a.dll")).unwrap(), b"NEW tools/a.dll");
        let d2 = tempfile::tempdir().unwrap();
        let (inst2, files2, names2) = nested_install(d2.path());
        let before = snapshot(&inst2);
        let mut n = 0;
        let r = apply_files(&inst2, &files2, &names2, &mut |s, t| {
            n += 1;
            if n == 3 {
                return Err(std::io::Error::other("access denied"));
            }
            place(s, t)
        });
        assert!(r.is_err());
        assert_eq!(snapshot(&inst2), before);
        assert!(!inst2.join(".staging").join(JOURNAL_FILE).exists(), "rolled back: the journal goes");
        assert_eq!(std::fs::read(files2.join("mc-client.exe")).unwrap(), b"NEW mc-client.exe", "the placed new files are back in staging");
        assert_eq!(std::fs::read(files2.join("tools/a.dll")).unwrap(), b"NEW tools/a.dll");
    }

    #[test]
    fn a_journal_is_not_undone_while_another_update_holds_the_lock_and_never_names_files_outside_the_install() {
        let d = tempfile::tempdir().unwrap();
        let (inst, files, names) = nested_install(d.path());
        let before = snapshot(&inst);
        let mut calls = 0;
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = apply_files(&inst, &files, &names, &mut |s, t| {
                calls += 1;
                if calls == 3 {
                    panic!("kill");
                }
                place(s, t)
            });
        }));
        let lock = crate::suite_update::UpdateLock::acquire(&inst).unwrap();
        cleanup_old(&inst);
        assert_ne!(snapshot(&inst), before, "a running update's swap is not touched");
        drop(lock);
        // a journal naming a path outside the install is ignored line by line
        let j = inst.join(".staging").join(JOURNAL_FILE);
        let mut text = std::fs::read_to_string(&j).unwrap();
        text.push_str("{\"target\":\"../outside.txt\",\"old\":null}\n{\"target\":\"x\",\"old\":\"/etc/passwd\"}\n{\"target\": cut");
        std::fs::write(&j, text).unwrap();
        std::fs::write(d.path().join("outside.txt"), b"mine").unwrap();
        cleanup_old(&inst);
        assert_eq!(snapshot(&inst), before);
        assert_eq!(std::fs::read(d.path().join("outside.txt")).unwrap(), b"mine");
    }

    #[test]
    fn cleanup_also_covers_programs_in_sub_folders_but_never_data_or_staging() {
        let d = tempfile::tempdir().unwrap();
        let w = |n: &str, c: &[u8]| {
            let p = d.path().join(n);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, c).unwrap();
        };
        w("tools/b.dll.old", b"only copy");
        w("tools/deep/c.exe", b"new");
        w("tools/deep/c.exe.old1", b"stale");
        w("data/d.dll.old", b"user data");
        w(".staging/e.dll.old", b"staging");
        w("tools/readme.old", b"keep");
        cleanup_old(d.path());
        assert_eq!(std::fs::read(d.path().join("tools/b.dll")).unwrap(), b"only copy");
        assert!(!d.path().join("tools/deep/c.exe.old1").exists());
        assert!(d.path().join("data/d.dll.old").exists() && d.path().join(".staging/e.dll.old").exists());
        assert!(d.path().join("tools/readme.old").exists());
    }
}
