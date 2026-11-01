//! INST polish: updates of an install that needs administrator rights (the setup's Program Files folder; INST plan: "Program Files needs admin for install
//! and updates"). The launcher runs as the normal user and cannot write there, so ONLY in that case the update step is relaunched elevated (the UAC
//! prompt, once per update):
//!
//! 1. the normal launcher finds that the install folder is not writable ([`needs_admin`]) and starts `mc-launcher --elevated-update <install> <base>` through
//!    the [`Elevator`] (PowerShell `Start-Process -Verb RunAs -Wait`), then waits for its exit code;
//! 2. the elevated copy ([`elevated_main`], no window) checks the host again, runs the same `run_update` as the normal path (so the install rule, the signed
//!    manifest, the staged all-or-nothing swap and the install record are the same code), and, when the launcher's own file changed, starts the self-update
//!    helper (elevated as well, with `--deelevate`: it starts the new launcher through Explorer, so the game does not run as administrator);
//! 3. exit code 0 = installed, 10 = installed and the helper is waiting for this launcher to close, anything else = failed (the reason is in
//!    `elevated-update-error.txt` in the data folder, which the normal user can read and delete).
//!
//! An install the user can write to (LocalAppData, a drive root) never goes through this: it is the INST-3 path, without a prompt.

use crate::suite_ctl;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

pub const FLAG: &str = "--elevated-update";
pub const EXIT_OK: i32 = 0;
pub const EXIT_FAILED: i32 = 1;
pub const EXIT_LAUNCHER_STAGED: i32 = 10;
/// PowerShell's exit code for a declined UAC prompt (ERROR_CANCELLED).
pub const EXIT_DECLINED: i32 = 1223;
pub const ERROR_FILE: &str = "elevated-update-error.txt";

/// Whether the current user cannot write into `install` (tested by making and deleting a file there).
pub fn needs_admin(install: &Path) -> bool {
    let probe = install.join(format!(".mcrs-write-test-{}", std::process::id()));
    match std::fs::File::create(&probe) {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            false
        }
        Err(_) => true,
    }
}

/// Where the failure text of the elevated step is left: the data folder of a setup install (the user can write there), else the install folder.
pub fn error_file(install: &Path) -> PathBuf {
    mc_update::suite::installed_data_dir(install).unwrap_or_else(|| install.to_path_buf()).join(ERROR_FILE)
}

#[derive(Debug, PartialEq, Eq)]
pub enum ElevateError {
    /// The user said No to the UAC prompt.
    Declined,
    Failed(String),
}

/// Runs a program elevated and waits for it (the Windows part; replaced by a fake in the tests).
pub trait Elevator {
    /// The exit code of `exe args` run as administrator.
    fn run_elevated_and_wait(&self, exe: &Path, args: &[String]) -> Result<i32, ElevateError>;
}

/// The real thing: PowerShell's `Start-Process -Verb RunAs` (the UAC prompt).
pub struct WinElevator;

impl Elevator for WinElevator {
    fn run_elevated_and_wait(&self, exe: &Path, args: &[String]) -> Result<i32, ElevateError> {
        let mut c = std::process::Command::new("powershell");
        c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &elevate_script(exe, args)]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        match c.status() {
            Ok(s) => match s.code() {
                Some(EXIT_DECLINED) => Err(ElevateError::Declined),
                Some(code) => Ok(code),
                None => Err(ElevateError::Failed("the administrator step was ended".into())),
            },
            Err(e) => Err(ElevateError::Failed(format!("could not start PowerShell: {e}"))),
        }
    }
}

/// Doubles the characters PowerShell reads as a single quote, for use inside a '...' string.
pub fn ps_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        out.push(c);
        if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}') {
            out.push(c);
        }
    }
    out
}

/// One argument of a Windows command line (quoted when it needs it).
pub fn quote_arg(a: &str) -> String {
    if !a.is_empty() && !a.contains([' ', '\t', '"']) {
        return a.to_string();
    }
    // (a backslash run before a quote, or before the closing quote, has to be doubled)
    let mut out = String::from("\"");
    let mut slashes = 0usize;
    for c in a.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                out.push_str(&"\\".repeat(slashes * 2 + 1));
                out.push('"');
                slashes = 0;
            }
            _ => {
                out.push_str(&"\\".repeat(slashes));
                out.push(c);
                slashes = 0;
            }
        }
    }
    out.push_str(&"\\".repeat(slashes * 2));
    out.push('"');
    out
}

/// The PowerShell command that runs `exe args` elevated, waits, and exits with its exit code (1223 when the prompt is declined).
pub fn elevate_script(exe: &Path, args: &[String]) -> String {
    let list = args.iter().map(|a| quote_arg(a)).collect::<Vec<_>>().join(" ");
    format!(
        "try {{ $p = Start-Process -FilePath '{}' -ArgumentList '{}' -Verb RunAs -PassThru -Wait; exit $p.ExitCode }} catch {{ exit {EXIT_DECLINED} }}",
        ps_quote(&exe.to_string_lossy()),
        ps_quote(&list),
    )
}

/// The command line of the elevated step.
pub fn elevated_args(install: &Path, base: &str) -> Vec<String> {
    vec![FLAG.to_string(), install.to_string_lossy().into_owned(), base.to_string()]
}

/// What the elevated step did.
#[derive(Debug, PartialEq, Eq)]
pub struct Elevated {
    /// The launcher's own file changed: the (elevated) helper waits for this launcher to close and starts the new one.
    pub launcher_staged: bool,
}

/// The normal launcher's side: runs the elevated step and reads its result.
pub fn run_elevated_update(elev: &dyn Elevator, exe: &Path, install: &Path, base: &str) -> Result<Elevated, String> {
    let _ = std::fs::remove_file(error_file(install));
    match elev.run_elevated_and_wait(exe, &elevated_args(install, base)) {
        Ok(EXIT_OK) => Ok(Elevated { launcher_staged: false }),
        Ok(EXIT_LAUNCHER_STAGED) => Ok(Elevated { launcher_staged: true }),
        Ok(code) => {
            let why = std::fs::read_to_string(error_file(install)).ok().map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
            Err(why.unwrap_or_else(|| format!("the update step with administrator rights failed (code {code})")))
        }
        Err(ElevateError::Declined) => Err("Administrator permission was declined, so nothing was installed. An install in Program Files asks for it at each update; press Update to try again.".into()),
        Err(ElevateError::Failed(e)) => Err(format!("could not ask for administrator permission: {e}")),
    }
}

/// `mc-launcher --elevated-update <install> <base>`: the elevated step (no window). The exit code is one of the `EXIT_*` above.
pub fn elevated_main(install: &Path, base: &str) -> i32 {
    let key = mc_update::embedded_pubkey();
    let own = suite_ctl::own_manifest_path(install);
    let mut helper = |rel: &str, sha: &str| crate::self_update::start_helper(install, rel, sha, true);
    match elevated_inner(install, base, key.as_ref(), own.as_deref(), &mut helper) {
        Ok(false) => EXIT_OK,
        Ok(true) => EXIT_LAUNCHER_STAGED,
        Err(e) => {
            let _ = std::fs::write(error_file(install), format!("{e}\n"));
            EXIT_FAILED
        }
    }
}

/// The elevated step's work. Ok(launcher_staged). `start_helper(rel, sha256)` starts the self-update helper.
pub(crate) fn elevated_inner(
    install: &Path,
    base: &str,
    key: Option<&[u8; 32]>,
    own: Option<&str>,
    start_helper: &mut dyn FnMut(&str, &str) -> Result<(), String>,
) -> Result<bool, String> {
    if key.is_none() {
        return Err("this build has no update key, so it cannot take updates".into());
    }
    let a = match suite_ctl::check(install, base, key, true)? {
        suite_ctl::Check::UpToDate { .. } => return Ok(false),
        suite_ctl::Check::Available(a) => a,
    };
    let out = suite_ctl::run_update(install, &suite_ctl::exe_in_use, base, &a, key, own, &AtomicBool::new(false), &mut |_| {})?;
    if !out.launcher_staged {
        return Ok(false);
    }
    let rel = own.ok_or("the launcher's file is not in the install folder")?;
    let sha = a
        .verified
        .manifest
        .files
        .iter()
        .find(|f| f.path.eq_ignore_ascii_case(rel))
        .map(|f| f.sha256.clone())
        .ok_or("Installed, but the launcher's file is not in the update; run Check now, then Update, to finish.")?;
    start_helper(rel, &sha).map_err(|e| format!("Installed, but the launcher could not replace itself ({e}). Press Check now, then Update, to finish."))?;
    Ok(true)
}

#[cfg(test)]
#[path = "elevated_update_tests.rs"]
mod tests;
