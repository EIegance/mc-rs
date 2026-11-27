//! INST-3: the launcher as the hub of the suite (no window code; `suite_ui.rs` draws it).
//!
//! - the update source (`host:port` of the Server Manager's build host, default `minecraft.boak.website:25580`) and the check against it: the
//!   signed manifest is compared with the install record and the files (INST-1's engine), giving "up to date" or "version X available";
//! - the install rule: an update installs only while no other app of THIS install runs ([`running_apps`]);
//! - the update itself ([`run_update`]): INST-1's delta download into `.staging`, the launcher's own exe deferred, then the install record;
//! - starting the Server Manager and World Studio as separate programs ([`start_app`]).
//!
//! The launcher's own replacement is `self_update.rs`.

use mc_update::suite::{self, SuiteVerified};
use mc_update::suite_update::{self, Progress, Report};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// Where updates come from unless the user changes it (the user's host; `localhost:25580` on the main PC).
pub const DEFAULT_SOURCE: &str = "minecraft.boak.website:25580";
/// The host's default port (an address typed without one gets it).
pub const DEFAULT_PORT: u16 = mc_update::suite_update::DEFAULT_PORT;
/// The automatic check while the launcher is open.
pub const CHECK_EVERY: Duration = Duration::from_secs(30 * 60);

/// The programs of the suite besides the launcher (the engine re-checks them right before the swap), and the helpers around them.
pub use mc_update::suite_update::{exe_file, running_apps};

pub const SERVER_MANAGER: &str = "mc-server-manager";
pub const WORLD_STUDIO: &str = "mc-world-studio";

/// The base URL of the host for the address the user typed (`host`, `host:port`, `http://host:port`, optional trailing `/`). A missing port is
/// the host's default (25580); https is refused (the host is plain http).
pub fn base_url(source: &str) -> Result<String, String> {
    let s = source.trim();
    if s.is_empty() {
        return Err("no update address".into());
    }
    if s.to_ascii_lowercase().starts_with("https://") {
        return Err("the update host is plain http; use host:port".into());
    }
    let s = s.strip_prefix("http://").unwrap_or(s).trim_end_matches('/');
    if s.is_empty() || s.contains(char::is_whitespace) || s.contains('/') {
        return Err("the update address is host:port (for example localhost:25580)".into());
    }
    let has_port = if s.starts_with('[') { s.contains("]:") } else { s.matches(':').count() == 1 };
    Ok(if has_port { format!("http://{s}") } else { format!("http://{s}:{DEFAULT_PORT}") })
}

/// Whether `install` is a copy the suite may update. A source checkout (a development tree: `.git` or `Cargo.toml` next to the exe) is never
/// updated, so a launcher run from the project cannot overwrite the project with a published build.
pub fn is_suite_install(install: &Path) -> bool {
    !install.join(".git").exists() && !install.join("Cargo.toml").exists()
}

/// Whether the file at `path` is a running program. A running executable cannot be opened for writing (Windows: sharing violation; Linux:
/// "text file busy"), which tells this install's processes apart from same-named ones elsewhere without listing processes.
pub fn exe_in_use(path: &Path) -> bool {
    mc_update::swap::exe_in_use(path)
}

/// The install rule as a sentence for the user, or None when nothing blocks.
pub fn blocked_by(running: &[&str]) -> Option<String> {
    (!running.is_empty()).then(|| mc_update::suite_update::blocked_text(running))
}

/// Starts an app of the suite (`mc-server-manager`, `mc-world-studio`) as its own process in the install folder; it is never embedded and the
/// launcher does not wait for it. Err names what is wrong.
pub fn start_app(install: &Path, stem: &str) -> Result<(), String> {
    let exe = install.join(exe_file(stem));
    if !exe.is_file() {
        return Err(format!("{} is not next to the launcher", exe_file(stem)));
    }
    std::process::Command::new(&exe).current_dir(install).spawn().map(|_| ()).map_err(|e| format!("could not start {}: {e}", exe_file(stem)))
}

/// An update the host offers.
#[derive(Clone, Debug)]
pub struct Available {
    pub version: String,
    pub commit: String,
    /// "What's new" (the manifest's notes).
    pub notes: String,
    pub changed: usize,
    pub removed: usize,
    pub download_bytes: u64,
    pub verified: SuiteVerified,
    /// The host's build is OLDER than the installed one (update audit 2026-11-11, finding 4): installing it is a downgrade, which only happens
    /// when the user asked for it ([`Check::Older`], the "Install the older version" button). [`run_update`] refuses it otherwise.
    pub downgrade: bool,
}

#[derive(Clone, Debug)]
pub enum Check {
    /// `restore`: files a server-offered update replaced by newer builds exist (the check hides them, they are not damage); installing this puts the
    /// suite's own versions back (update audit 2026-11-16, finding 12). Only a full check fills it.
    UpToDate { version: String, restore: Option<Box<Available>> },
    Available(Box<Available>),
    /// The host serves a build older than the installed one (a replayed old signed manifest, or the owner rolled the host back). Not an update:
    /// shown as such, installed only by an explicit request.
    Older(Box<Available>),
}

/// Asks the host and compares. A cheap check (`full` false) trusts the install record: the record equal to the host's manifest means up to date
/// without hashing the files; otherwise (and always with `full`, the "Check now" button) the files themselves are compared, which also finds
/// a damaged or hand-edited file. An install without a record whose files are all the host's gets the record (it is then a suite install).
pub fn check(install: &Path, base: &str, key: Option<&[u8; 32]>, full: bool) -> Result<Check, String> {
    let v = suite_update::fetch_manifest(base, key).map_err(|e| e.to_string())?;
    let record = suite::read_installed(install, key);
    if !full {
        if let Some(r) = &record {
            // (the record is written before the launcher replaces itself: a failed or rolled-back replacement must not read as "up to date")
            // (an antivirus program that quarantined a program leaves the record untouched: a missing file is an update to fetch, audit 2026-11-27 #5)
            if r.manifest_bytes == v.manifest_bytes && own_launcher_current(install, &v.manifest) && missing_programs(install, &v.manifest).is_empty() {
                return Ok(Check::UpToDate { version: v.manifest.version.clone(), restore: None });
            }
        }
    }
    let mut plan = suite_update::plan(install, &v.manifest, key);
    let fresh = record.as_ref().map(|r| suite::freshness(&v.manifest, &r.manifest));
    let mut bundle_files: Vec<suite::SuiteFile> = Vec::new();
    if fresh == Some(suite::Freshness::Same) {
        // (an executable that a server-offered bundle replaced is newer than the suite's, not damaged: putting the suite's back would be a downgrade)
        let (kept, hidden): (Vec<_>, Vec<_>) = plan.changed.drain(..).partition(|f| !mc_update::swap::applied_bundle_matches(install, &f.path));
        plan.changed = kept;
        plan.unchanged += hidden.len();
        bundle_files = hidden;
    }
    // (an old signed manifest, replayed: never an update. Only a build that is newer than the record, or the same one repairing damaged files, is.)
    let older = fresh == Some(suite::Freshness::Older);
    let newer = fresh.is_none_or(|f| f == suite::Freshness::Newer);
    if plan.is_empty() && !older && (record.is_none() || !newer) {
        if record.as_ref().is_none_or(|r| r.manifest_bytes != v.manifest_bytes) {
            // (the files are exactly the signed ones: remember that, so removed files can be cleaned at the next update)
            let _ = suite::write_installed(install, &v);
        }
        let restore = (!bundle_files.is_empty()).then(|| {
            let blobs: std::collections::BTreeMap<&str, u64> = bundle_files.iter().map(|f| (f.sha256.as_str(), f.size)).collect();
            Box::new(Available {
                downgrade: false,
                version: v.manifest.version.clone(),
                commit: v.manifest.commit.clone(),
                notes: v.manifest.notes.clone(),
                changed: bundle_files.len(),
                removed: 0,
                download_bytes: blobs.values().sum(),
                verified: v.clone(),
            })
        });
        return Ok(Check::UpToDate { version: v.manifest.version.clone(), restore });
    }
    let a = Box::new(Available {
        downgrade: older,
        version: v.manifest.version.clone(),
        commit: v.manifest.commit.clone(),
        notes: v.manifest.notes.clone(),
        changed: plan.changed.len(),
        removed: plan.remove.len(),
        download_bytes: plan.download_bytes(),
        verified: v,
    });
    Ok(if older { Check::Older(a) } else { Check::Available(a) })
}

/// The manifest's programs (`.exe` / `.dll`) that are not in the install folder at all: a stat per file, no hashing, so the cheap check can see
/// what an antivirus program removed.
fn missing_programs(install: &Path, m: &suite::SuiteManifest) -> Vec<String> {
    m.files
        .iter()
        .filter(|f| {
            let p = f.path.to_ascii_lowercase();
            p.ends_with(".exe") || p.ends_with(".dll")
        })
        .filter(|f| !install.join(&f.path).is_file())
        .map(|f| f.path.clone())
        .collect()
}

/// Whether the running launcher's file is the manifest's (true when it does not run from the install folder or the manifest does not list it).
fn own_launcher_current(install: &Path, m: &suite::SuiteManifest) -> bool {
    launcher_file_current(install, m, own_manifest_path(install).as_deref())
}

/// [`own_launcher_current`] for the launcher file `rel` (None = not in the install folder).
fn launcher_file_current(install: &Path, m: &suite::SuiteManifest, rel: Option<&str>) -> bool {
    let Some(rel) = rel else { return true };
    m.files.iter().find(|f| f.path.eq_ignore_ascii_case(rel)).is_none_or(|f| suite_update::is_current(install, f))
}

/// What an installed update leaves to do.
#[derive(Debug)]
pub struct Outcome {
    pub report: Report,
    /// The launcher's own file is staged: the self-update step must run.
    pub launcher_staged: bool,
}

/// The launcher's own file as a manifest path (`mc-launcher.exe` for a launcher in the install folder).
pub fn own_manifest_path(install: &Path) -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let rel = exe.strip_prefix(install).ok()?;
    let parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Downloads and installs `a` (INST-1's engine), keeping the launcher's own file staged, then writes the install record. Refuses a source checkout
/// and, as the install rule, any time another app of this install runs (`in_use`, see [`running_apps`]); nothing is touched then.
#[allow(clippy::too_many_arguments)]
pub fn run_update(
    install: &Path,
    in_use: &dyn Fn(&Path) -> bool,
    base: &str,
    a: &Available,
    key: Option<&[u8; 32]>,
    own: Option<&str>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(&Progress),
) -> Result<Outcome, String> {
    if !is_suite_install(install) {
        return Err("this folder is a source checkout, not an installed copy; it is not updated".into());
    }
    // (the rollback rule holds here too, whoever calls: an older build than the record is installed only when `check` marked it as the user's request)
    if let Some(r) = suite::read_installed(install, key) {
        if !a.downgrade && suite::freshness(&a.verified.manifest, &r.manifest) == suite::Freshness::Older {
            return Err(format!("version {} is older than the installed version {}; it is not installed unless you ask for the older version", a.version, r.manifest.version));
        }
    }
    if let Some(why) = blocked_by(&running_apps(install, in_use)) {
        return Err(why);
    }
    let defer: Vec<String> = own.map(|o| vec![o.to_string()]).unwrap_or_default();
    // (the engine takes `.staging/update.lock` and checks `in_use` again right before the swap: the download can take minutes)
    let mut report = suite_update::update_guarded(install, base, &a.verified, key, &defer, cancel, progress, in_use).map_err(|e| e.to_string())?;
    // (the engine writes the record of the suite as installed; a launcher still staged is replaced by the helper next, and a failed replacement shows as
    // a difference in the next check. When the write failed (a full disk right after the swap) the files are installed all the same: it is tried once
    // more and otherwise reported as a warning, not as a failed update; the next "Check now" writes it. Installer audit 2026-11-22, finding 7)
    if report.record_error.is_some() && suite::write_installed(install, &a.verified).is_ok() {
        report.record_error = None;
    }
    // (a server update staged before this suite update would put older binaries over the new ones at the next launcher start)
    mc_update::swap::discard_pending(install);
    let launcher_staged = own.is_some_and(|o| report.deferred.iter().any(|d| d.eq_ignore_ascii_case(o)));
    Ok(Outcome { report, launcher_staged })
}

/// `bytes` as "12.3 MB".
pub fn size_text(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1024.0 && u + 1 < UNITS.len() {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{bytes} B")
    } else {
        format!("{v:.1} {}", UNITS[u])
    }
}

/// The path of an app's exe in the install folder (for the tooltips and the enabled state of the buttons).
pub fn app_path(install: &Path, stem: &str) -> PathBuf {
    install.join(exe_file(stem))
}

#[cfg(test)]
#[path = "suite_ctl_tests.rs"]
mod tests;
