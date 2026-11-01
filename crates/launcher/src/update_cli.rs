//! SRV-UPDATE in the launcher: `mc-launcher --apply-update <staging> [--then-connect host:port]` is the updater the client starts after it has
//! downloaded and staged a server's update (no window): it checks the staged files again against the owner's signature, swaps them into the
//! folder this launcher is in (with rollback) and starts the new client joining the server. The launcher's own start also installs an update that
//! is waiting (the client leaves a pointer, `update-pending`, when it cannot start the updater), then starts itself again so the new code runs.

use mc_update::swap;
use std::path::{Path, PathBuf};

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
pub enum Cli {
    Apply { staging: PathBuf, connect: Option<String> },
    /// INST-3: `--apply-self-update <install> <exe> <sha256>`, the helper copy that swaps the staged launcher in after the old one exited.
    SelfUpdate { install: PathBuf, rel: String, sha256: String },
    /// A normal start.
    Normal,
}

/// Reads the arguments after the program name. `--apply-update` without a folder is a normal start (nothing is installed from a guess).
pub fn parse(args: &[String]) -> Cli {
    if let Some(i) = args.iter().position(|a| a == "--apply-self-update") {
        // (all three values or a normal start: nothing is replaced from a guess)
        if let [install, rel, sha256] = &args[i + 1..].iter().take(3).collect::<Vec<_>>()[..] {
            return Cli::SelfUpdate { install: PathBuf::from(install), rel: (*rel).clone(), sha256: (*sha256).clone() };
        }
        return Cli::Normal;
    }
    let mut it = args.iter();
    let mut staging = None;
    let mut connect = None;
    while let Some(a) = it.next() {
        match a.as_str() {
            "--apply-update" => staging = it.next().map(PathBuf::from),
            "--then-connect" => connect = it.next().cloned(),
            _ => {}
        }
    }
    match staging {
        Some(staging) => Cli::Apply { staging, connect },
        None => Cli::Normal,
    }
}

fn install_dir() -> Option<PathBuf> {
    std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf))
}

/// Runs before the window: `Some(code)` when this process is done (an update was applied by `--apply-update`, or applied at the start and the
/// launcher restarted itself), None for a normal start.
pub fn startup() -> Option<i32> {
    let install = install_dir()?;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let key = mc_update::embedded_pubkey();
    match parse(&args) {
        Cli::Apply { staging, connect } => Some(swap::updater_main(&install, &staging, connect.as_deref(), key.as_ref(), true)),
        Cli::SelfUpdate { install: target, rel, sha256 } => Some(crate::self_update::helper_main(&target, &rel, &sha256)),
        Cli::Normal => {
            swap::cleanup_old(&install);
            crate::self_update::cleanup(&install);
            let staging = swap::pending_at(&install)?;
            // (an update the client could not start the updater for: installed now; the new launcher is started and this one ends)
            if swap::updater_main(&install, &staging, None, key.as_ref(), false) == 0 {
                let me = install.join(if cfg!(windows) { "mc-launcher.exe" } else { "mc-launcher" });
                if std::process::Command::new(me).current_dir(&install).spawn().is_ok() {
                    return Some(0);
                }
            }
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn apply_update_reads_the_folder_and_the_target() {
        assert_eq!(
            parse(&args(&["--apply-update", "C:/g/update-staging", "--then-connect", "play.example.com:25565"])),
            Cli::Apply { staging: PathBuf::from("C:/g/update-staging"), connect: Some("play.example.com:25565".into()) }
        );
        assert_eq!(parse(&args(&["--apply-update", "/x/update-staging"])), Cli::Apply { staging: PathBuf::from("/x/update-staging"), connect: None });
    }

    #[test]
    fn the_self_update_helper_needs_all_three_values() {
        assert_eq!(
            parse(&args(&["--apply-self-update", "C:/i", "mc-launcher.exe", "abc123"])),
            Cli::SelfUpdate { install: PathBuf::from("C:/i"), rel: "mc-launcher.exe".into(), sha256: "abc123".into() }
        );
        assert_eq!(parse(&args(&["--apply-self-update", "C:/i", "mc-launcher.exe"])), Cli::Normal);
        assert_eq!(parse(&args(&["--apply-self-update"])), Cli::Normal);
    }

    #[test]
    fn anything_else_is_a_normal_start() {
        assert_eq!(parse(&[]), Cli::Normal);
        assert_eq!(parse(&args(&["--apply-update"])), Cli::Normal, "no folder, nothing to install");
        assert_eq!(parse(&args(&["--then-connect", "a:1"])), Cli::Normal);
        assert_eq!(parse(&args(&["--something-else"])), Cli::Normal);
    }
}
