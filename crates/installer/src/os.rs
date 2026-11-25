//! Every action on the machine outside the install folder goes through [`Os`]: the drives, the Start menu and desktop folders, shortcuts, the
//! Windows uninstall entry, the UAC relaunch, starting a program. [`WinOs`] does them with `powershell`, `reg`, `icacls` and `fltmc` (the
//! project's way, like the Server Manager's firewall rule); its command lines are built by plain functions so the tests read them on any
//! system. The tests of everything else run on [`FakeOs`], which touches nothing.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The name of the product (Start menu, desktop, uninstall entry, window titles).
pub const NAME: &str = "Minecraft 1.6.4 RS";
/// The uninstall entry's key name (below `...\CurrentVersion\Uninstall`).
pub const UNINSTALL_KEY_NAME: &str = "Minecraft 1.6.4 RS";
const UNINSTALL_KEY_PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";

/// Whose Start menu, desktop and uninstall list: the user's (a folder the user can write) or everybody's (Program Files, needs admin).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Scope {
    User,
    Machine,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Folder {
    /// The Start menu's "Programs" folder.
    StartMenuPrograms,
    Desktop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnvDir {
    LocalAppData,
    ProgramFiles,
    /// `C:\Program Files (x86)`: admin-only as well.
    ProgramFilesX86,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drive {
    /// `C:\`
    pub root: PathBuf,
    pub free: u64,
    pub total: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub lnk: PathBuf,
    pub target: PathBuf,
    pub workdir: PathBuf,
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UninstallEntry {
    pub display_name: String,
    pub version: String,
    pub install_dir: PathBuf,
    pub uninstall_exe: PathBuf,
    pub icon: PathBuf,
    pub size_kb: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Elevate {
    /// The user said no in the UAC prompt.
    Declined,
    Failed(String),
}

pub trait Os {
    /// Fixed (local hard) drives with their free space.
    fn fixed_drives(&self) -> Vec<Drive>;
    fn env_dir(&self, which: EnvDir) -> Option<PathBuf>;
    fn folder(&self, folder: Folder, scope: Scope) -> Option<PathBuf>;
    fn is_elevated(&self) -> bool;
    /// Starts this program again with `args`, elevated (the UAC prompt); returns when it has started, not when it ends.
    fn relaunch_elevated(&self, args: &[String]) -> Result<(), Elevate>;
    fn create_shortcut(&self, s: &Shortcut) -> Result<(), String>;
    fn write_uninstall_entry(&self, scope: Scope, e: &UninstallEntry) -> Result<(), String>;
    fn remove_uninstall_entry(&self, scope: Scope) -> Result<(), String>;
    /// Lets every user of the PC write below `dir` (the data folder inside Program Files).
    fn allow_users_to_write(&self, dir: &Path) -> Result<(), String>;
    fn start(&self, exe: &Path, args: &[String], cwd: &Path) -> Result<(), String>;
    /// Deletes `file` a few seconds from now, after this process has exited (an uninstaller deleting itself).
    fn delete_file_later(&self, file: &Path);
}

// ---- command lines (pure) ----

/// Doubles every character PowerShell reads as a single quote, for use inside a '...' string.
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

/// `-EncodedCommand` payload: UTF-16LE, base64 (no quoting problems whatever the paths hold).
pub fn ps_encode(script: &str) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut out = String::with_capacity(bytes.len() / 3 * 4 + 4);
    for c in bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

pub fn shortcut_script(s: &Shortcut) -> String {
    format!(
        "$ErrorActionPreference='Stop'; $w=New-Object -ComObject WScript.Shell; $s=$w.CreateShortcut('{}'); $s.TargetPath='{}'; \
         $s.WorkingDirectory='{}'; $s.Description='{}'; $s.IconLocation='{},0'; $s.Save()",
        ps_quote(&s.lnk.to_string_lossy()),
        ps_quote(&s.target.to_string_lossy()),
        ps_quote(&s.workdir.to_string_lossy()),
        ps_quote(&s.description),
        ps_quote(&s.target.to_string_lossy()),
    )
}

pub const DRIVES_SCRIPT: &str =
    "Get-CimInstance Win32_LogicalDisk -Filter 'DriveType=3' | ForEach-Object { '{0}|{1}|{2}' -f $_.DeviceID,$_.FreeSpace,$_.Size }";

/// `C:|123|456` lines (device id, free bytes, total bytes).
pub fn parse_drives(out: &str) -> Vec<Drive> {
    let mut v: Vec<Drive> = out
        .lines()
        .filter_map(|l| {
            let mut p = l.trim().split('|');
            let id = p.next()?;
            let free: u64 = p.next()?.trim().parse().ok()?;
            let total: u64 = p.next()?.trim().parse().ok()?;
            let b = id.as_bytes();
            (b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':').then(|| Drive { root: PathBuf::from(format!("{}\\", id.to_ascii_uppercase())), free, total })
        })
        .collect();
    v.sort_by(|a, b| a.root.cmp(&b.root));
    v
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

pub fn join_args(args: &[String]) -> String {
    args.iter().map(|a| quote_arg(a)).collect::<Vec<_>>().join(" ")
}

pub fn elevate_script(exe: &Path, args: &[String]) -> String {
    format!(
        "try {{ Start-Process -FilePath '{}' -ArgumentList '{}' -Verb RunAs; exit 0 }} catch {{ exit 1223 }}",
        ps_quote(&exe.to_string_lossy()),
        ps_quote(&join_args(args)),
    )
}

pub fn uninstall_key(scope: Scope) -> String {
    let hive = match scope {
        Scope::User => "HKCU",
        Scope::Machine => "HKLM",
    };
    format!(r"{hive}\{UNINSTALL_KEY_PATH}\{UNINSTALL_KEY_NAME}")
}

/// The `reg add` argument lists that make the uninstall entry.
pub fn uninstall_reg_commands(scope: Scope, e: &UninstallEntry) -> Vec<Vec<String>> {
    let key = uninstall_key(scope);
    let s = |name: &str, kind: &str, value: String| vec!["add".to_string(), key.clone(), "/v".into(), name.into(), "/t".into(), kind.into(), "/d".into(), value, "/f".into()];
    vec![
        s("DisplayName", "REG_SZ", e.display_name.clone()),
        s("DisplayVersion", "REG_SZ", e.version.clone()),
        s("Publisher", "REG_SZ", NAME.into()),
        s("InstallLocation", "REG_SZ", e.install_dir.to_string_lossy().into_owned()),
        s("DisplayIcon", "REG_SZ", e.icon.to_string_lossy().into_owned()),
        s("UninstallString", "REG_SZ", format!("\"{}\"", e.uninstall_exe.to_string_lossy())),
        s("NoModify", "REG_DWORD", "1".into()),
        s("NoRepair", "REG_DWORD", "1".into()),
        s("EstimatedSize", "REG_DWORD", e.size_kb.to_string()),
    ]
}

// ---- the real thing ----

fn hide(c: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console flash from a GUI program
    }
    let _ = c;
}

fn run(mut c: Command) -> Result<String, String> {
    hide(&mut c);
    let o = c.output().map_err(|e| format!("could not run {:?}: {e}", c.get_program()))?;
    if o.status.success() {
        Ok(String::from_utf8_lossy(&o.stdout).into_owned())
    } else {
        Err(format!("{:?} failed ({}): {}", c.get_program(), o.status, String::from_utf8_lossy(&o.stderr).trim()))
    }
}

fn powershell(script: &str) -> Command {
    let mut c = Command::new(mc_update::sysutil::powershell_exe());
    c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand", &ps_encode(script)]);
    c
}

/// The script that prints a special folder's path. A redirected PowerShell 5.1 prints in the console's OEM code page, which the reader (UTF-8) would
/// mangle for a profile named José or a Desktop called "Área de Trabalho", Cyrillic, CJK: the script switches its output to UTF-8 first
/// (installer audit 2026-11-22, finding 4).
fn folder_path_script(kind: &str) -> String {
    format!("[Console]::OutputEncoding=New-Object System.Text.UTF8Encoding $false; [Environment]::GetFolderPath('{kind}')")
}

/// The path a [`folder_path_script`] printed (a BOM, a line break and spaces around it are not part of the path).
fn parse_path_output(out: &str) -> Option<PathBuf> {
    let p = out.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    (!p.is_empty()).then(|| PathBuf::from(p))
}

pub struct WinOs;

impl Os for WinOs {
    fn fixed_drives(&self) -> Vec<Drive> {
        run(powershell(DRIVES_SCRIPT)).map(|o| parse_drives(&o)).unwrap_or_default()
    }

    fn env_dir(&self, which: EnvDir) -> Option<PathBuf> {
        let var = match which {
            EnvDir::LocalAppData => "LOCALAPPDATA",
            EnvDir::ProgramFiles => "ProgramFiles",
            EnvDir::ProgramFilesX86 => "ProgramFiles(x86)",
        };
        std::env::var_os(var).map(PathBuf::from).filter(|p| !p.as_os_str().is_empty())
    }

    fn folder(&self, folder: Folder, scope: Scope) -> Option<PathBuf> {
        let tail = |base: Option<std::ffi::OsString>| base.map(|b| PathBuf::from(b).join("Microsoft").join("Windows").join("Start Menu").join("Programs"));
        match (folder, scope) {
            (Folder::StartMenuPrograms, Scope::User) => tail(std::env::var_os("APPDATA")),
            (Folder::StartMenuPrograms, Scope::Machine) => tail(std::env::var_os("ProgramData")),
            (Folder::Desktop, scope) => {
                // (it can be redirected, e.g. into OneDrive: ask the shell)
                let kind = if scope == Scope::User { "Desktop" } else { "CommonDesktopDirectory" };
                let out = run(powershell(&folder_path_script(kind))).ok()?;
                parse_path_output(&out)
            }
        }
    }

    fn is_elevated(&self) -> bool {
        // (`fltmc` lists the filter drivers and needs an administrator)
        let mut c = Command::new(mc_update::sysutil::system_tool("fltmc.exe"));
        hide(&mut c);
        c.output().map(|o| o.status.success()).unwrap_or(false)
    }

    fn relaunch_elevated(&self, args: &[String]) -> Result<(), Elevate> {
        let exe = std::env::current_exe().map_err(|e| Elevate::Failed(e.to_string()))?;
        let mut c = powershell(&elevate_script(&exe, args));
        hide(&mut c);
        match c.status() {
            Ok(s) if s.success() => Ok(()),
            Ok(s) if s.code() == Some(1223) => Err(Elevate::Declined),
            Ok(s) => Err(Elevate::Failed(format!("powershell exited with {s}"))),
            Err(e) => Err(Elevate::Failed(e.to_string())),
        }
    }

    fn create_shortcut(&self, s: &Shortcut) -> Result<(), String> {
        if let Some(dir) = s.lnk.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        run(powershell(&shortcut_script(s))).map(|_| ())
    }

    fn write_uninstall_entry(&self, scope: Scope, e: &UninstallEntry) -> Result<(), String> {
        for args in uninstall_reg_commands(scope, e) {
            let mut c = Command::new(mc_update::sysutil::system_tool("reg.exe"));
            c.args(args);
            run(c)?;
        }
        Ok(())
    }

    fn remove_uninstall_entry(&self, scope: Scope) -> Result<(), String> {
        let mut c = Command::new(mc_update::sysutil::system_tool("reg.exe"));
        c.args(["delete", &uninstall_key(scope), "/f"]);
        match run(c) {
            Ok(_) => Ok(()),
            // (nothing to delete is fine)
            Err(e) if e.contains("unable to find") || e.contains("cannot find") => Ok(()),
            Err(e) => Err(e),
        }
    }

    fn allow_users_to_write(&self, dir: &Path) -> Result<(), String> {
        let mut c = Command::new(mc_update::sysutil::system_tool("icacls.exe"));
        c.arg(dir).args(["/grant", "*S-1-5-32-545:(OI)(CI)M"]);
        run(c).map(|_| ())
    }

    fn start(&self, exe: &Path, args: &[String], cwd: &Path) -> Result<(), String> {
        Command::new(exe).args(args).current_dir(cwd).spawn().map(|_| ()).map_err(|e| format!("could not start {}: {e}", exe.display()))
    }

    fn delete_file_later(&self, file: &Path) {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let mut c = Command::new(mc_update::sysutil::system_tool("cmd.exe"));
            c.arg("/C").raw_arg(crate::uninstall_copy::delete_command(file));
            c.creation_flags(0x0800_0000);
            let _ = c.spawn();
        }
        #[cfg(not(windows))]
        let _ = file;
    }
}

// ---- the fake (tests) ----

#[cfg(test)]
pub use fake::FakeOs;

#[cfg(test)]
mod fake {
    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    /// Touches nothing outside `base` (a temp dir): its Start menu, desktop and "registry" live in memory / below `base`.
    pub struct FakeOs {
        pub base: PathBuf,
        pub drives: Vec<Drive>,
        pub elevated: bool,
        /// What the user answers a UAC prompt.
        pub uac_accepts: bool,
        pub log: RefCell<Vec<String>>,
        pub registry: RefCell<BTreeMap<String, UninstallEntry>>,
        pub fail_shortcuts: bool,
        pub local_app_data: PathBuf,
        pub program_files: PathBuf,
        pub program_files_x86: PathBuf,
    }

    impl FakeOs {
        pub fn new(base: &Path) -> Self {
            Self {
                base: base.to_path_buf(),
                drives: vec![
                    Drive { root: "C:\\".into(), free: 50 << 30, total: 200 << 30 },
                    Drive { root: "D:\\".into(), free: 400 << 30, total: 1000 << 30 },
                ],
                elevated: false,
                uac_accepts: true,
                log: RefCell::new(Vec::new()),
                registry: RefCell::new(BTreeMap::new()),
                fail_shortcuts: false,
                local_app_data: base.join("LocalAppData"),
                program_files: base.join("Program Files"),
                program_files_x86: base.join("Program Files (x86)"),
            }
        }

        pub fn logged(&self) -> Vec<String> {
            self.log.borrow().clone()
        }
    }

    impl Os for FakeOs {
        fn fixed_drives(&self) -> Vec<Drive> {
            self.drives.clone()
        }

        fn env_dir(&self, which: EnvDir) -> Option<PathBuf> {
            Some(match which {
                EnvDir::LocalAppData => self.local_app_data.clone(),
                EnvDir::ProgramFiles => self.program_files.clone(),
                EnvDir::ProgramFilesX86 => self.program_files_x86.clone(),
            })
        }

        fn folder(&self, folder: Folder, scope: Scope) -> Option<PathBuf> {
            let who = if scope == Scope::User { "user" } else { "all" };
            Some(self.base.join(who).join(if folder == Folder::Desktop { "Desktop" } else { "Programs" }))
        }

        fn is_elevated(&self) -> bool {
            self.elevated
        }

        fn relaunch_elevated(&self, args: &[String]) -> Result<(), Elevate> {
            self.log.borrow_mut().push(format!("elevate {}", args.join(" ")));
            if self.uac_accepts {
                Ok(())
            } else {
                Err(Elevate::Declined)
            }
        }

        fn create_shortcut(&self, s: &Shortcut) -> Result<(), String> {
            if self.fail_shortcuts {
                return Err("no shell".into());
            }
            std::fs::create_dir_all(s.lnk.parent().unwrap()).map_err(|e| e.to_string())?;
            std::fs::write(&s.lnk, format!("{}|{}", s.target.display(), s.workdir.display())).map_err(|e| e.to_string())
        }

        fn write_uninstall_entry(&self, scope: Scope, e: &UninstallEntry) -> Result<(), String> {
            self.registry.borrow_mut().insert(uninstall_key(scope), e.clone());
            Ok(())
        }

        fn remove_uninstall_entry(&self, scope: Scope) -> Result<(), String> {
            self.registry.borrow_mut().remove(&uninstall_key(scope));
            Ok(())
        }

        fn allow_users_to_write(&self, dir: &Path) -> Result<(), String> {
            self.log.borrow_mut().push(format!("allow-write {}", dir.display()));
            Ok(())
        }

        fn start(&self, exe: &Path, args: &[String], _cwd: &Path) -> Result<(), String> {
            self.log.borrow_mut().push(format!("start {} {}", exe.display(), args.join(" ")));
            Ok(())
        }

        fn delete_file_later(&self, file: &Path) {
            self.log.borrow_mut().push(format!("delete-later {}", file.display()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_path_survives_a_non_ascii_profile() {
        // installer audit 2026-11-22, finding 4: the script asks for UTF-8 output, and the reader takes the bytes as UTF-8 and drops a BOM / line break
        let script = folder_path_script("Desktop");
        assert!(script.starts_with("[Console]::OutputEncoding=New-Object System.Text.UTF8Encoding $false;"), "{script}");
        assert!(script.contains("GetFolderPath('Desktop')"));
        for p in ["C:\\Users\\José\\Desktop", "C:\\Users\\Ольга\\Área de Trabalho", "D:\\桌面\\游戏"] {
            let printed = format!("\u{feff}{p}\r\n");
            let bytes = printed.as_bytes().to_vec();
            assert_eq!(parse_path_output(&String::from_utf8_lossy(&bytes)), Some(PathBuf::from(p)));
        }
        assert_eq!(parse_path_output(" \r\n"), None);
    }

    #[test]
    fn powershell_text_is_quoted_and_encoded() {
        assert_eq!(ps_quote("it's"), "it''s");
        assert_eq!(ps_quote("a\u{2019}b"), "a\u{2019}\u{2019}b");
        // "a" in UTF-16LE is 61 00 -> YQA=
        assert_eq!(ps_encode("a"), "YQA=");
        assert_eq!(ps_encode("ab"), "YQBiAA==");
        assert_eq!(ps_encode("abc"), "YQBiAGMA");
        let s = Shortcut { lnk: r"C:\Users\x\Desktop\Minecraft 1.6.4 RS.lnk".into(), target: r"D:\Mine'craft\mc-launcher.exe".into(), workdir: r"D:\Mine'craft".into(), description: "d".into() };
        let script = shortcut_script(&s);
        assert!(script.contains(r"CreateShortcut('C:\Users\x\Desktop\Minecraft 1.6.4 RS.lnk')"), "{script}");
        assert!(script.contains(r"TargetPath='D:\Mine''craft\mc-launcher.exe'"), "{script}");
    }

    #[test]
    fn drives_are_read_from_the_shell_output() {
        let v = parse_drives("D:|400|1000\r\nC:|50|200\r\ngarbage\r\nE:||5\r\n7:|1|2\r\n");
        assert_eq!(v.iter().map(|d| (d.root.to_string_lossy().into_owned(), d.free, d.total)).collect::<Vec<_>>(), vec![("C:\\".into(), 50, 200), ("D:\\".into(), 400, 1000)]);
        assert!(parse_drives("").is_empty());
    }

    #[test]
    fn the_elevation_command_quotes_every_argument() {
        assert_eq!(join_args(&["--dir".into(), r"C:\Program Files\Minecraft 1.6.4 RS".into(), "".into()]), r#"--dir "C:\Program Files\Minecraft 1.6.4 RS" """#);
        let s = elevate_script(Path::new(r"C:\Temp\Setup.exe"), &["--dir".into(), r"C:\Program Files\X".into()]);
        assert!(s.contains("-Verb RunAs") && s.contains("exit 1223") && s.contains(r#"'--dir "C:\Program Files\X"'"#), "{s}");
    }

    #[test]
    fn the_uninstall_entry_goes_to_the_right_hive_and_names_the_uninstaller() {
        assert_eq!(uninstall_key(Scope::User), r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Minecraft 1.6.4 RS");
        assert!(uninstall_key(Scope::Machine).starts_with(r"HKLM\Software"));
        let e = UninstallEntry {
            display_name: NAME.into(),
            version: "0.6.27".into(),
            install_dir: r"D:\Minecraft 1.6.4 RS".into(),
            uninstall_exe: r"D:\Minecraft 1.6.4 RS\uninstall.exe".into(),
            icon: r"D:\Minecraft 1.6.4 RS\mc-launcher.exe".into(),
            size_kb: 123,
        };
        let cmds = uninstall_reg_commands(Scope::User, &e);
        let find = |name: &str| cmds.iter().find(|c| c[3] == name).unwrap_or_else(|| panic!("{name}"));
        assert_eq!(find("UninstallString")[7], r#""D:\Minecraft 1.6.4 RS\uninstall.exe""#);
        assert_eq!(find("EstimatedSize")[5], "REG_DWORD");
        assert!(cmds.iter().all(|c| c[0] == "add" && c.last().unwrap() == "/f"));
    }
}

#[cfg(test)]
mod hardening_tests {
    /// Update audit 2026-11-11 (findings 1-2): no tool of the setup (it runs elevated from Downloads / a temp copy) is started by a bare name, which
    /// the exe's own folder would shadow.
    #[test]
    fn no_tool_is_started_by_a_bare_name() {
        let src = include_str!("os.rs");
        let prod = &src[..src.find("#[cfg(test)]").unwrap()];
        for (i, l) in prod.lines().enumerate() {
            assert!(!l.contains("Command::new(\""), "os.rs:{}: a bare tool name: {l}", i + 1);
        }
        assert!(prod.contains("sysutil::powershell_exe()") && prod.contains("sysutil::system_tool(\"reg.exe\")"));
    }

    #[test]
    fn main_hardens_the_dll_search_before_anything_else() {
        let main = include_str!("main.rs");
        let body = &main[main.find("fn main()").unwrap()..];
        let first = body.lines().find(|l| !l.trim().is_empty() && !l.trim_start().starts_with("//") && !l.contains("fn main")).unwrap();
        assert!(first.contains("harden_dll_search"), "{first}");
    }
}
