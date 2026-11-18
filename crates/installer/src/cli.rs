//! The command line of the setup program (it is also the uninstaller: `uninstall.exe` is a copy of it).
//!
//! - none: the setup wizard
//! - `--addr host:port`: the update host a web setup starts with
//! - `--auto --dir <folder> [--desktop 0|1] [--older-ok]`: the elevated second start after the UAC prompt: installs right away into `<folder>`
//! - `--uninstall`: from the installed `uninstall.exe`; copies itself to the temp folder and runs the copy (a program cannot delete itself)
//! - `--uninstall-run <folder>`: the uninstall window for the install in `<folder>`
//! - `--import`: from the installed `uninstall.exe`: the import window for the install it sits in

use std::path::PathBuf;

pub const DEFAULT_ADDR: &str = "minecraft.boak.website:25580";

#[derive(Debug, PartialEq, Eq)]
pub enum Mode {
    Setup(SetupArgs),
    Uninstall,
    UninstallRun(PathBuf),
    Import,
}

#[derive(Debug, PartialEq, Eq, Default)]
pub struct SetupArgs {
    pub addr: Option<String>,
    /// `--auto`: the folder to install into at once.
    pub auto_dir: Option<PathBuf>,
    pub desktop: Option<bool>,
    /// `--older-ok`: the user already agreed to an older version over a newer install (the elevated second start must not ask again).
    pub older_ok: bool,
}

pub fn parse(args: &[String]) -> Mode {
    let mut s = SetupArgs::default();
    let mut auto = false;
    let mut i = 0;
    let value = |i: &mut usize| {
        *i += 1;
        args.get(*i).cloned()
    };
    while i < args.len() {
        match args[i].as_str() {
            "--uninstall" => return Mode::Uninstall,
            "--import" => return Mode::Import,
            "--uninstall-run" => {
                if let Some(d) = value(&mut i) {
                    return Mode::UninstallRun(PathBuf::from(d));
                }
            }
            "--addr" => s.addr = value(&mut i).filter(|a| !a.trim().is_empty()),
            "--auto" => auto = true,
            "--dir" => s.auto_dir = value(&mut i).map(PathBuf::from),
            "--older-ok" => s.older_ok = true,
            "--desktop" => s.desktop = value(&mut i).map(|v| v == "1"),
            _ => {}
        }
        i += 1;
    }
    if !auto {
        s.auto_dir = None;
    }
    Mode::Setup(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(a: &[&str]) -> Mode {
        parse(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn the_modes() {
        assert_eq!(p(&[]), Mode::Setup(SetupArgs::default()));
        assert_eq!(p(&["--uninstall"]), Mode::Uninstall);
        assert_eq!(p(&["--import"]), Mode::Import);
        assert_eq!(p(&["--uninstall-run", r"D:\Minecraft 1.6.4 RS"]), Mode::UninstallRun(r"D:\Minecraft 1.6.4 RS".into()));
        assert_eq!(
            p(&["--auto", "--dir", r"C:\Program Files\X", "--desktop", "0", "--addr", "host:1"]),
            Mode::Setup(SetupArgs { addr: Some("host:1".into()), auto_dir: Some(r"C:\Program Files\X".into()), desktop: Some(false), older_ok: false })
        );
        // a folder without --auto is not an order to install
        assert_eq!(p(&["--dir", "D:\\x"]), Mode::Setup(SetupArgs::default()));
        // a flag with nothing after it
        assert_eq!(p(&["--uninstall-run"]), Mode::Setup(SetupArgs::default()));
        assert_eq!(p(&["--addr", "  "]), Mode::Setup(SetupArgs::default()));
    }
}
