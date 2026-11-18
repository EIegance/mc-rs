//! The install itself: the suite into the folder (INST-1's engine: only what differs, staged, all-or-nothing), the data folder, the install
//! record, the uninstaller, the shortcuts and the Windows uninstall entry. Offline setups unpack the appended package into the engine's staging
//! folder first, so the engine finds every blob there and never opens a connection; web setups let it download them.

use crate::os::{Elevate, EnvDir, Folder, Os, Scope, Shortcut, UninstallEntry, NAME};
use crate::payload::{self, Payload};
use mc_update::suite::{self, SuiteVerified, DATA_DIR, INSTALL_INFO, STAGING_DIR};
use mc_update::suite_update::{self, Phase, Progress, Report};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

pub const UNINSTALLER: &str = "uninstall.exe";
pub use portable_import::INITIAL_LAUNCHER_JSON;
/// An address the engine never connects to (every blob is already staged).
const NO_HOST: &str = "http://127.0.0.1:9";

/// What the setup did outside the suite's own files: the uninstaller reads it to undo exactly that.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallInfo {
    pub format: u32,
    pub scope: Scope,
    pub version: String,
    /// The shortcut files made.
    pub shortcuts: Vec<PathBuf>,
    /// The Start menu folder of the product (removed when empty).
    pub start_menu_dir: Option<PathBuf>,
    pub uninstall_entry: bool,
}

pub fn read_info(install: &Path) -> Option<InstallInfo> {
    serde_json::from_slice(&std::fs::read(install.join(INSTALL_INFO)).ok()?).ok()
}

/// Program Files means everybody's (and admin); any other folder is the user's.
pub fn scope_for(os: &dyn Os, dir: &Path) -> Scope {
    match os.env_dir(EnvDir::ProgramFiles) {
        Some(pf) if path_starts_with_ci(dir, &pf) => Scope::Machine,
        _ => Scope::User,
    }
}

fn path_starts_with_ci(p: &Path, base: &Path) -> bool {
    let a: Vec<String> = p.components().map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase()).collect();
    let b: Vec<String> = base.components().map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase()).collect();
    !b.is_empty() && a.len() >= b.len() && a[..b.len()] == b[..]
}

#[derive(Clone, Debug)]
pub struct Options {
    pub dir: PathBuf,
    pub desktop_shortcut: bool,
    /// The user said yes to installing a version OLDER than the installed one ([`older_question`]); without it that install is refused.
    pub allow_older: bool,
}

/// The question to ask before installing `v` into `dir` when the install there is NEWER than `v` (an old `Setup-0.7.x.exe` run over a newer install,
/// update audit 2026-11-16, finding 7), else None. The answer defaults to No.
pub fn older_question(dir: &Path, v: &SuiteVerified, pubkey: Option<&[u8; 32]>) -> Option<String> {
    let installed = suite::read_installed(dir, pubkey)?;
    (suite::freshness(&v.manifest, &installed.manifest) == suite::Freshness::Older)
        .then(|| format!("Version {} is older than the installed version {}. Install it anyway?", v.manifest.version, installed.manifest.version))
}

#[derive(Clone, Debug)]
pub enum Source {
    Offline(Payload),
    /// `host:port` (or `http://...`) of the update host.
    Web(String),
}

#[derive(Debug)]
pub struct Outcome {
    pub report: Report,
    pub info: InstallInfo,
    /// Things that did not work but do not stop the game from running (a shortcut that could not be made).
    pub warnings: Vec<String>,
}

/// The programs (`.exe` / `.dll` files of the suite, other than this setup) of an existing install in `dir` that run now; `in_use` tells whether a file does.
pub fn programs_in_use(dir: &Path, v: &SuiteVerified, self_exe: &Path, in_use: &dyn Fn(&Path) -> bool) -> Vec<String> {
    v.manifest
        .files
        .iter()
        .filter(|f| {
            let l = f.path.to_ascii_lowercase();
            l.ends_with(".exe") || l.ends_with(".dll")
        })
        .filter_map(|f| {
            let p = dir.join(&f.path);
            (p != self_exe && in_use(&p)).then(|| f.path.clone())
        })
        .collect()
}

pub fn total_bytes(v: &SuiteVerified) -> u64 {
    v.manifest.files.iter().map(|f| f.size).sum()
}

/// Installs (or repairs / updates in place) the suite `v` into `opts.dir`. `self_exe` is this setup program (the source of the uninstaller).
/// Needs an elevated process for Program Files: the caller relaunches elevated first ([`ensure_elevated`]).
#[allow(clippy::too_many_arguments)]
pub fn install(
    os: &dyn Os,
    opts: &Options,
    v: &SuiteVerified,
    source: &Source,
    self_exe: &Path,
    pubkey: Option<&[u8; 32]>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(&Progress),
) -> Result<Outcome, String> {
    let dir = &opts.dir;
    let scope = scope_for(os, dir);
    if scope == Scope::Machine && !os.is_elevated() {
        return Err("Installing into Program Files needs administrator rights.".into());
    }
    if !opts.allow_older {
        if let Some(q) = older_question(dir, v, pubkey) {
            return Err(format!("{q} (setup was not told to; nothing was changed)"));
        }
    }
    // (setup over a running install: a held program file makes the swap roll back with a bare "Access denied", and the apps that stay open run old
    // code over new files: ask to close them first, as the launcher does)
    let running = programs_in_use(dir, v, self_exe, &|p| mc_update::swap::exe_in_use(p));
    if !running.is_empty() {
        return Err(format!("Close {} (it is running from this install), then run setup again.", running.join(", ")));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let report = match source {
        Source::Offline(p) => {
            seed_staging(p, dir, v, pubkey, cancel, progress)?;
            suite_update::update(dir, NO_HOST, v, pubkey, &[], cancel, progress).map_err(|e| e.to_string())?
        }
        Source::Web(addr) => suite_update::update_guarded(dir, addr, v, pubkey, &[], cancel, progress, &|p| mc_update::swap::exe_in_use(p)).map_err(|e| e.to_string())?,
    };
    suite::write_installed(dir, v).map_err(|e| format!("could not write the install record: {e}"))?;
    let mut warnings = Vec::new();
    // the data folder: made once, never part of the manifest, never touched by updates
    let data = dir.join(DATA_DIR);
    std::fs::create_dir_all(&data).map_err(|e| format!("{}: {e}", data.display()))?;
    if scope == Scope::Machine {
        if let Err(e) = os.allow_users_to_write(&data) {
            warnings.push(format!("The data folder may not be writable for ordinary users: {e}"));
        }
    }
    let launcher_json = data.join("launcher.json");
    if !launcher_json.exists() {
        if let Err(e) = std::fs::write(&launcher_json, INITIAL_LAUNCHER_JSON) {
            warnings.push(format!("launcher.json: {e}"));
        }
    }
    if let Err(e) = copy_uninstaller(self_exe, dir) {
        warnings.push(format!("The uninstaller could not be copied: {e}"));
    }
    let (shortcuts, start_menu_dir) = make_shortcuts(os, scope, dir, opts.desktop_shortcut, &mut warnings);
    let version = v.manifest.version.clone();
    let entry = UninstallEntry {
        display_name: NAME.into(),
        version: version.clone(),
        install_dir: dir.clone(),
        uninstall_exe: dir.join(UNINSTALLER),
        icon: dir.join("mc-launcher.exe"),
        size_kb: u32::try_from(total_bytes(v) / 1024).unwrap_or(u32::MAX),
    };
    let uninstall_entry = match os.write_uninstall_entry(scope, &entry) {
        Ok(()) => true,
        Err(e) => {
            warnings.push(format!("The entry in Windows' app list could not be made: {e}"));
            false
        }
    };
    let info = InstallInfo { format: 1, scope, version, shortcuts, start_menu_dir, uninstall_entry };
    let text = serde_json::to_vec_pretty(&info).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(INSTALL_INFO), text).map_err(|e| format!("could not write {INSTALL_INFO}: {e}"))?;
    Ok(Outcome { report, info, warnings })
}

/// Unpacks every blob the engine would download into `<dir>/.staging/blobs/<sha256>`, verified.
fn seed_staging(p: &Payload, dir: &Path, v: &SuiteVerified, pubkey: Option<&[u8; 32]>, cancel: &AtomicBool, progress: &mut dyn FnMut(&Progress)) -> Result<(), String> {
    let plan = suite_update::plan(dir, &v.manifest, pubkey);
    let blobs_dir = dir.join(STAGING_DIR).join("blobs");
    std::fs::create_dir_all(&blobs_dir).map_err(|e| format!("{}: {e}", blobs_dir.display()))?;
    let total = plan.download_bytes();
    let mut ar = p.archive()?;
    let mut done = 0u64;
    for f in plan.blobs() {
        let dst = blobs_dir.join(&f.sha256);
        if std::fs::metadata(&dst).map(|m| m.len() == f.size).unwrap_or(false) {
            // (left from an interrupted run; the engine checks its hash)
            done += f.size;
            continue;
        }
        let mut file_done = 0u64;
        payload::extract_blob(&mut ar, &f.sha256, f.size, &dst, cancel, &mut |n| {
            file_done += n;
            progress(&Progress { phase: Phase::Downloading, bytes_done: done + file_done, bytes_total: total, file: f.path.clone() });
        })?;
        done += f.size;
    }
    Ok(())
}

/// `uninstall.exe` = the setup program without the appended package.
fn copy_uninstaller(self_exe: &Path, dir: &Path) -> std::io::Result<()> {
    use std::io::Read;
    let len = Payload::program_len(self_exe)?;
    let dst = dir.join(UNINSTALLER);
    let part = dir.join("uninstall.exe.part");
    let mut out = std::fs::File::create(&part)?;
    std::io::copy(&mut std::fs::File::open(self_exe)?.take(len), &mut out)?;
    drop(out);
    std::fs::rename(&part, &dst).inspect_err(|_| {
        let _ = std::fs::remove_file(&part);
    })
}

fn add_shortcut(os: &dyn Os, dir: &Path, lnk: PathBuf, exe: &str, what: &str, made: &mut Vec<PathBuf>, warnings: &mut Vec<String>) {
    let target = dir.join(exe);
    if !target.is_file() {
        return;
    }
    match os.create_shortcut(&Shortcut { lnk: lnk.clone(), target, workdir: dir.to_path_buf(), description: what.into() }) {
        Ok(()) => made.push(lnk),
        Err(e) => warnings.push(format!("The shortcut {} could not be made: {e}", lnk.display())),
    }
}

fn make_shortcuts(os: &dyn Os, scope: Scope, dir: &Path, desktop: bool, warnings: &mut Vec<String>) -> (Vec<PathBuf>, Option<PathBuf>) {
    let mut made = Vec::new();
    let menu = os.folder(Folder::StartMenuPrograms, scope).map(|p| p.join(NAME));
    if let Some(menu) = &menu {
        let items: [(String, &str, &str); 4] = [
            (format!("{NAME}.lnk"), "mc-launcher.exe", NAME),
            ("Server Manager.lnk".into(), "mc-server-manager.exe", "Minecraft 1.6.4 RS Server Manager"),
            ("World Studio.lnk".into(), "mc-world-studio.exe", "Minecraft 1.6.4 RS World Studio"),
            (format!("Uninstall {NAME}.lnk"), UNINSTALLER, "Uninstall Minecraft 1.6.4 RS"),
        ];
        for (file, exe, what) in items {
            add_shortcut(os, dir, menu.join(file), exe, what, &mut made, warnings);
        }
    } else {
        warnings.push("The Start menu folder was not found; no Start menu entries were made.".into());
    }
    if desktop {
        match os.folder(Folder::Desktop, scope) {
            Some(d) => add_shortcut(os, dir, d.join(format!("{NAME}.lnk")), "mc-launcher.exe", NAME, &mut made, warnings),
            None => warnings.push("The desktop folder was not found; no desktop shortcut was made.".into()),
        }
    }
    (made, menu)
}

/// If the folder needs administrator rights and this process has none: asks for them by starting the setup again elevated with `args`.
/// Ok(true) = the elevated copy has started (this process should close), Ok(false) = nothing to do here, Err = declined or failed.
pub fn ensure_elevated(os: &dyn Os, dir: &Path, args: &[String]) -> Result<bool, String> {
    if scope_for(os, dir) == Scope::User || os.is_elevated() {
        return Ok(false);
    }
    match os.relaunch_elevated(args) {
        Ok(()) => Ok(true),
        Err(Elevate::Declined) => Err("Administrator rights were declined; Program Files needs them. Pick another folder or try again.".into()),
        Err(Elevate::Failed(e)) => Err(format!("Could not ask for administrator rights: {e}")),
    }
}

#[cfg(test)]
pub(crate) mod testkit {
    use super::*;
    use mc_update::suite::testing::{manifest_for, signed, write_host_dir};

    pub const SEED: [u8; 32] = [3; 32];

    pub fn key() -> [u8; 32] {
        mc_update::ed25519::public_key(&SEED)
    }

    pub type FileList = Vec<(&'static str, Vec<u8>)>;

    pub fn suite_files() -> FileList {
        vec![
            ("mc-launcher.exe", b"MZ launcher".to_vec()),
            ("mc-client.exe", b"MZ client".to_vec()),
            ("mc-server-manager.exe", b"MZ manager".to_vec()),
            ("mc-world-studio.exe", b"MZ studio".to_vec()),
            ("vendor-private/1.6.4/1.6.4.json", b"{}".to_vec()),
            ("vendor-private/1.6.4/assets/virtual/legacy/sound.ogg", vec![5u8; 3000]),
        ]
    }

    /// A signed suite, its host folder and an offline setup exe with it appended.
    pub fn offline(dir: &Path, files: &FileList) -> (SuiteVerified, Payload, PathBuf) {
        let refs: Vec<(&str, &[u8])> = files.iter().map(|(n, d)| (*n, d.as_slice())).collect();
        let m = manifest_for("0.7.0", &refs);
        let v = signed(&SEED, &m);
        let host = dir.join("suite-host");
        write_host_dir(&host, &SEED, &m, &refs);
        let exe = dir.join("Setup.exe");
        payload::build_offline(b"MZ setup program", &host, &exe);
        (v, Payload::find(&exe).unwrap(), exe)
    }
}

#[cfg(test)]
mod tests {
    use super::testkit::*;
    use super::*;
    use crate::os::FakeOs;

    fn run(os: &FakeOs, dir: &Path, v: &SuiteVerified, p: &Payload, exe: &Path, desktop: bool) -> Result<Outcome, String> {
        let k = key();
        install(os, &Options { dir: dir.to_path_buf(), desktop_shortcut: desktop, allow_older: false }, v, &Source::Offline(p.clone()), exe, Some(&k), &AtomicBool::new(false), &mut |_| {})
    }

    #[test]
    fn setup_over_a_running_install_names_the_programs_to_close() {
        let tmp = tempfile::tempdir().unwrap();
        let (v, _p, setup) = offline(tmp.path(), &suite_files());
        let dir = tmp.path().join("inst");
        let running = |p: &Path| p.ends_with("mc-client.exe") || p.ends_with("mc-launcher.exe");
        let mut both = programs_in_use(&dir, &v, &setup, &running);
        both.sort();
        assert_eq!(both, ["mc-client.exe", "mc-launcher.exe"]);
        // this setup program itself is never a program to close
        let me = dir.join("mc-launcher.exe");
        assert_eq!(programs_in_use(&dir, &v, &me, &running), ["mc-client.exe"]);
        assert!(programs_in_use(&dir, &v, &setup, &|_| false).is_empty());
        // a file nobody runs (or one that is missing) is not in use
        assert!(programs_in_use(&dir, &v, &setup, &|p| mc_update::swap::exe_in_use(p)).is_empty());
    }

    #[test]
    fn an_offline_install_writes_everything_the_plan_promises() {
        let t = tempfile::tempdir().unwrap();
        let files = suite_files();
        let (v, p, exe) = offline(t.path(), &files);
        let os = FakeOs::new(t.path());
        let dir = t.path().join("D").join(NAME);
        let out = run(&os, &dir, &v, &p, &exe, true).unwrap();
        for (name, data) in &files {
            assert_eq!(&std::fs::read(dir.join(name)).unwrap(), data, "{name}");
        }
        assert_eq!(out.report.installed, files.len());
        // the record (so the next update knows which files are ours), the data folder, the first-start settings
        let k = key();
        assert_eq!(suite::read_installed(&dir, Some(&k)).unwrap().manifest.version, "0.7.0");
        assert!(dir.join(DATA_DIR).is_dir());
        assert_eq!(std::fs::read_to_string(dir.join("data/launcher.json")).unwrap(), INITIAL_LAUNCHER_JSON);
        // the uninstaller is the setup program WITHOUT the package
        assert_eq!(std::fs::read(dir.join(UNINSTALLER)).unwrap(), b"MZ setup program");
        // shortcuts: the menu folder with the three programs and the uninstaller, and the desktop
        let menu = t.path().join("user/Programs").join(NAME);
        for n in [format!("{NAME}.lnk"), "Server Manager.lnk".into(), "World Studio.lnk".into(), format!("Uninstall {NAME}.lnk")] {
            assert!(menu.join(&n).is_file(), "{n}");
        }
        assert!(std::fs::read_to_string(menu.join(format!("{NAME}.lnk"))).unwrap().starts_with(&dir.join("mc-launcher.exe").display().to_string()));
        assert!(t.path().join("user/Desktop").join(format!("{NAME}.lnk")).is_file());
        // the app-list entry (user hive) and the info the uninstaller reads
        let reg = os.registry.borrow();
        let e = reg.get(&crate::os::uninstall_key(Scope::User)).expect("entry");
        assert_eq!((e.version.as_str(), &e.install_dir), ("0.7.0", &dir));
        assert_eq!(read_info(&dir).unwrap(), out.info);
        assert_eq!(out.info.scope, Scope::User);
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);
        assert!(!os.logged().iter().any(|l| l.starts_with("allow-write")), "a user folder needs no ACL change");
        // nothing is left staged
        assert!(!dir.join(STAGING_DIR).join("blobs").exists() || std::fs::read_dir(dir.join(STAGING_DIR).join("blobs")).unwrap().next().is_none());
    }

    #[test]
    fn no_desktop_shortcut_when_not_wanted_and_a_shortcut_failure_is_only_a_warning() {
        let t = tempfile::tempdir().unwrap();
        let (v, p, exe) = offline(t.path(), &suite_files());
        let mut os = FakeOs::new(t.path());
        let dir = t.path().join("A");
        let out = run(&os, &dir, &v, &p, &exe, false).unwrap();
        assert!(!t.path().join("user/Desktop").exists());
        assert_eq!(out.info.shortcuts.len(), 4);
        os.fail_shortcuts = true;
        let out = run(&os, &t.path().join("B"), &v, &p, &exe, true).unwrap();
        assert!(out.info.shortcuts.is_empty() && out.warnings.len() == 5, "{:?}", out.warnings);
        assert!(t.path().join("B/mc-launcher.exe").is_file(), "the game is installed anyway");
    }

    #[test]
    fn a_missing_program_gets_no_shortcut() {
        let t = tempfile::tempdir().unwrap();
        let mut files = suite_files();
        files.retain(|(n, _)| *n != "mc-world-studio.exe");
        let (v, p, exe) = offline(t.path(), &files);
        let os = FakeOs::new(t.path());
        let out = run(&os, &t.path().join("A"), &v, &p, &exe, false).unwrap();
        assert!(!out.info.shortcuts.iter().any(|s| s.ends_with("World Studio.lnk")));
    }

    #[test]
    fn program_files_needs_admin_and_gets_the_machine_hive_and_a_writable_data_folder() {
        let t = tempfile::tempdir().unwrap();
        let (v, p, exe) = offline(t.path(), &suite_files());
        let mut os = FakeOs::new(t.path());
        let dir = t.path().join("Program Files").join(NAME);
        assert_eq!(scope_for(&os, &dir), Scope::Machine);
        assert_eq!(scope_for(&os, &t.path().join("LocalAppData").join(NAME)), Scope::User);
        assert!(run(&os, &dir, &v, &p, &exe, true).unwrap_err().contains("administrator"));
        assert!(!dir.exists(), "nothing was written without admin rights");
        os.elevated = true;
        let out = run(&os, &dir, &v, &p, &exe, true).unwrap();
        assert_eq!(out.info.scope, Scope::Machine);
        assert!(os.registry.borrow().contains_key(&crate::os::uninstall_key(Scope::Machine)));
        assert!(os.logged().iter().any(|l| l == &format!("allow-write {}", dir.join("data").display())));
        assert!(t.path().join("all/Programs").join(NAME).is_dir() && t.path().join("all/Desktop").is_dir());
    }

    #[test]
    fn the_uac_relaunch_happens_only_for_program_files_without_admin() {
        let t = tempfile::tempdir().unwrap();
        let mut os = FakeOs::new(t.path());
        let args = vec!["--auto".to_string()];
        assert_eq!(ensure_elevated(&os, &t.path().join("LocalAppData/x"), &args), Ok(false));
        let pf = t.path().join("Program Files/x");
        assert_eq!(ensure_elevated(&os, &pf, &args), Ok(true));
        assert_eq!(os.logged(), vec!["elevate --auto".to_string()]);
        os.elevated = true;
        assert_eq!(ensure_elevated(&os, &pf, &args), Ok(false));
        os.elevated = false;
        os.uac_accepts = false;
        assert!(ensure_elevated(&os, &pf, &args).unwrap_err().contains("declined"));
    }

    #[test]
    fn a_reinstall_over_an_install_keeps_data_and_changes_only_what_differs() {
        let t = tempfile::tempdir().unwrap();
        let files = suite_files();
        let (v, p, exe) = offline(t.path(), &files);
        let os = FakeOs::new(t.path());
        let dir = t.path().join("A");
        run(&os, &dir, &v, &p, &exe, false).unwrap();
        std::fs::create_dir_all(dir.join("data/client-rust/saves/W")).unwrap();
        std::fs::write(dir.join("data/client-rust/saves/W/level.dat"), b"world").unwrap();
        std::fs::write(dir.join("data/launcher.json"), b"{\"build\":\"Rust\",\"mine\":1}").unwrap();
        std::fs::write(dir.join("mc-client.exe"), b"damaged").unwrap();
        let out = run(&os, &dir, &v, &p, &exe, false).unwrap();
        assert_eq!(out.report.installed, 1, "only the damaged file");
        assert_eq!(std::fs::read(dir.join("mc-client.exe")).unwrap(), b"MZ client");
        assert_eq!(std::fs::read(dir.join("data/client-rust/saves/W/level.dat")).unwrap(), b"world");
        assert_eq!(std::fs::read_to_string(dir.join("data/launcher.json")).unwrap(), "{\"build\":\"Rust\",\"mine\":1}", "the user's settings are not reset");
    }

    /// A host that serves `files/<sha256>` from `dir` (no ranges: nothing is partial on a first install); returns its `127.0.0.1:port`.
    fn serve_blobs(dir: PathBuf) -> String {
        use std::io::{BufRead, BufReader, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            for conn in l.incoming().flatten() {
                let dir = dir.clone();
                std::thread::spawn(move || {
                    let mut r = BufReader::new(conn.try_clone().unwrap());
                    let mut line = String::new();
                    r.read_line(&mut line).unwrap();
                    loop {
                        let mut h = String::new();
                        if r.read_line(&mut h).unwrap_or(0) <= 2 {
                            break;
                        }
                    }
                    let path = line.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let body = std::fs::read(dir.join(path.trim_start_matches('/'))).ok();
                    let mut c = conn;
                    match body {
                        Some(b) => {
                            let _ = write!(c, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", b.len());
                            let _ = c.write_all(&b);
                        }
                        None => {
                            let _ = write!(c, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                        }
                    }
                });
            }
        });
        addr
    }

    #[test]
    fn a_web_install_downloads_what_the_host_serves_and_installs_it_the_same_way() {
        let t = tempfile::tempdir().unwrap();
        let files = suite_files();
        let (v, _p, exe) = offline(t.path(), &files);
        let addr = serve_blobs(t.path().join("suite-host"));
        let os = FakeOs::new(t.path());
        let dir = t.path().join("W");
        let k = key();
        let mut last = 0;
        let out = install(&os, &Options { dir: dir.clone(), desktop_shortcut: true, allow_older: false }, &v, &Source::Web(addr), &exe, Some(&k), &AtomicBool::new(false), &mut |p| last = p.bytes_done).unwrap();
        for (name, data) in &files {
            assert_eq!(&std::fs::read(dir.join(name)).unwrap(), data, "{name}");
        }
        assert_eq!(last, files.iter().map(|(_, d)| d.len() as u64).sum::<u64>(), "progress reached the total");
        assert!(out.warnings.is_empty() && dir.join(DATA_DIR).is_dir() && read_info(&dir).is_some());
        assert!(suite::read_installed(&dir, Some(&k)).is_some());
    }

    #[test]
    fn a_web_install_from_a_host_that_is_not_there_changes_nothing() {
        let t = tempfile::tempdir().unwrap();
        let (v, _p, exe) = offline(t.path(), &suite_files());
        let os = FakeOs::new(t.path());
        let dir = t.path().join("W");
        let k = key();
        // (a port nothing listens on)
        let err = install(&os, &Options { dir: dir.clone(), desktop_shortcut: false, allow_older: false }, &v, &Source::Web("127.0.0.1:9".into()), &exe, Some(&k), &AtomicBool::new(false), &mut |_| {}).unwrap_err();
        assert!(!err.is_empty());
        assert!(!dir.join("mc-launcher.exe").exists() && read_info(&dir).is_none() && os.registry.borrow().is_empty());
    }

    #[test]
    fn a_cancel_installs_nothing() {
        let t = tempfile::tempdir().unwrap();
        let (v, p, exe) = offline(t.path(), &suite_files());
        let os = FakeOs::new(t.path());
        let dir = t.path().join("A");
        let cancel = AtomicBool::new(true);
        let k = key();
        let err = install(&os, &Options { dir: dir.clone(), desktop_shortcut: false, allow_older: false }, &v, &Source::Offline(p), &exe, Some(&k), &cancel, &mut |_| {}).unwrap_err();
        assert!(err.contains("cancel"), "{err}");
        assert!(!dir.join("mc-launcher.exe").exists() && read_info(&dir).is_none());
        assert!(os.registry.borrow().is_empty());
    }

    #[test]
    fn an_older_setup_over_a_newer_install_asks_first_and_is_refused_without_the_yes() {
        use mc_update::suite::testing::{manifest_for, signed};
        let t = tempfile::tempdir().unwrap();
        let (v, p, exe) = offline(t.path(), &suite_files());
        let os = FakeOs::new(t.path());
        let dir = t.path().join("N");
        let k = key();
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(older_question(&dir, &v, Some(&k)), None, "no record: nothing is older");
        // the install is version 0.7.9, this setup is 0.7.0
        let refs: Vec<(&str, &[u8])> = vec![("mc-launcher.exe", b"MZ launcher")];
        suite::write_installed(&dir, &signed(&SEED, &manifest_for("0.7.9", &refs))).unwrap();
        let q = older_question(&dir, &v, Some(&k)).expect("older");
        assert!(q.contains("0.7.0") && q.contains("0.7.9") && q.ends_with("Install it anyway?"), "{q}");
        let err = run(&os, &dir, &v, &p, &exe, false).unwrap_err();
        assert!(err.contains("older"), "{err}");
        assert!(!dir.join("mc-client.exe").exists(), "nothing was installed");
        assert_eq!(suite::read_installed(&dir, Some(&k)).unwrap().manifest.version, "0.7.9");
        // the yes
        install(&os, &Options { dir: dir.clone(), desktop_shortcut: false, allow_older: true }, &v, &Source::Offline(p), &exe, Some(&k), &AtomicBool::new(false), &mut |_| {}).unwrap();
        assert!(dir.join("mc-client.exe").is_file());
    }
}
