//! The `mc_serve` command line of a profile.

use crate::layout::Layout;
use crate::profiles::ProfileSettings;
use std::path::Path;
use std::process::Command;

/// Splits at spaces; a double-quoted part stays together (`--motd "Hello there"`).
pub fn split_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut any = false;
    for c in s.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// `mc_serve` run inside the profile folder: `server.properties` and the lists are read from `.`, the world is `level-name` there.
/// The profile's listen address is `--host`; the English console text comes from the game jar when there is one.
pub fn server_command(layout: &Layout, profile_dir: &Path, settings: &ProfileSettings) -> Result<Command, String> {
    let exe = layout
        .mc_serve
        .as_ref()
        .ok_or("mc_serve was not found: it belongs in the same folder as the manager (mc_serve.exe).")?;
    let mut cmd = Command::new(exe);
    // `--managed`: the server stops (and saves) when the manager's pipe closes, so a crashed manager leaves no invisible server behind
    cmd.current_dir(profile_dir).arg("--managed");
    let host = settings.host.trim();
    if !host.is_empty() {
        cmd.args(["--host", host]);
    }
    if let Some(jar) = &layout.jar {
        cmd.arg("--jar").arg(jar);
    }
    cmd.args(split_args(&settings.extra_args));
    // the same switch as the launcher's: off sets MC_PERF_LAYER=0, on removes any inherited value
    if settings.perf_layer {
        cmd.env_remove("MC_PERF_LAYER");
    } else {
        cmd.env("MC_PERF_LAYER", "0");
    }
    Ok(cmd)
}

/// `mc_serve --upgrade-world <world folder> --preset <id>` (WG-UPG): upgrades a stopped world to the deep & tall range, backup first, and exits.
pub fn upgrade_command(layout: &Layout, profile_dir: &Path, world: &str, preset: &str) -> Result<Command, String> {
    let exe = layout
        .mc_serve
        .as_ref()
        .ok_or("mc_serve was not found: it belongs in the same folder as the manager (mc_serve.exe).")?;
    let mut cmd = Command::new(exe);
    cmd.current_dir(profile_dir).arg("--upgrade-world").arg(profile_dir.join(world)).arg("--preset").arg(if preset.is_empty() { "vanilla" } else { preset });
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    Ok(cmd)
}

/// `mc_serve --art-scan <world folder>` (ART-MANAGE M5): counts where each Custom Art file is used in a stopped world and writes `custom_art/uses.json`.
pub fn art_scan_command(layout: &Layout, profile_dir: &Path, world: &str) -> Result<Command, String> {
    let exe = layout
        .mc_serve
        .as_ref()
        .ok_or("mc_serve was not found: it belongs in the same folder as the manager (mc_serve.exe).")?;
    let mut cmd = Command::new(exe);
    cmd.current_dir(profile_dir).arg("--art-scan").arg(profile_dir.join(world));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    Ok(cmd)
}

/// `mc-world-studio --server <profile folder>`: the World Studio app, connected to the running server of the profile (its
/// `worldgen/admin.json` is in the profile folder, next to server.properties).
pub fn studio_command(layout: &Layout, profile_dir: &Path) -> Result<Command, String> {
    let exe = layout.world_studio.as_ref().ok_or("mc-world-studio was not found: it belongs in the same folder as the manager (mc-world-studio.exe).")?;
    let mut cmd = Command::new(exe);
    cmd.arg("--server").arg(profile_dir);
    Ok(cmd)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn arguments_split_at_spaces_and_keep_quotes_together() {
        assert_eq!(split_args("  --op Bob   --motd \"Hello  there\" "), ["--op", "Bob", "--motd", "Hello  there"]);
        assert_eq!(split_args(""), Vec::<String>::new());
        assert_eq!(split_args("\"\""), [""]);
    }

    /// The 0.6.10 report (an imported server cannot be joined): an imported profile never brings its own server program. Whatever `mc_serve`
    /// the source folder holds (an older build's) stays behind, and the profile runs the manager's own `mc_serve`.
    #[test]
    fn an_imported_profile_runs_the_managers_server_program_not_one_of_the_source() {
        let tmp = tempfile::tempdir().unwrap();
        let app = tmp.path().join("app");
        std::fs::create_dir_all(&app).unwrap();
        let current = app.join(if cfg!(windows) { "mc_serve.exe" } else { "mc_serve" });
        std::fs::write(&current, "current").unwrap();
        let src = tmp.path().join("old server");
        std::fs::create_dir_all(src.join("world")).unwrap();
        std::fs::write(src.join("server.properties"), "level-name=world\n").unwrap();
        std::fs::write(src.join("world").join("level.dat"), "L").unwrap();
        for old in ["mc_serve.exe", "mc_serve", "mc-server-manager.exe", "server.jar"] {
            std::fs::write(src.join(old), "an older build").unwrap();
        }
        let servers = app.join("servers");
        let report = crate::profiles::import_server(&servers, &src, None).unwrap();
        let profile = servers.join(&report.profile);
        for old in ["mc_serve.exe", "mc_serve", "mc-server-manager.exe", "server.jar"] {
            assert!(!profile.join(old).exists(), "{old} was copied into the profile");
        }
        let layout = Layout::at(app.clone());
        assert_eq!(layout.mc_serve.as_deref(), Some(current.as_path()));
        let cmd = server_command(&layout, &profile, &ProfileSettings::default()).unwrap();
        assert_eq!(cmd.get_program(), current.as_os_str());
        assert_eq!(cmd.get_current_dir(), Some(profile.as_path()));
    }

    #[test]
    fn the_studio_is_started_connected_to_the_profile_folder() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join(format!("mc-world-studio{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(&exe, "").unwrap();
        let mut layout = Layout::at(dir.path().to_path_buf());
        assert_eq!(layout.world_studio.as_deref(), Some(exe.as_path()), "found next to the manager");
        let profile = dir.path().join("servers").join("A");
        let cmd = studio_command(&layout, &profile).unwrap();
        assert_eq!(cmd.get_program(), exe.as_os_str());
        let args: Vec<&OsStr> = cmd.get_args().collect();
        assert_eq!(args, [OsStr::new("--server"), profile.as_os_str()]);
        layout.world_studio = None;
        assert!(studio_command(&layout, &profile).unwrap_err().contains("mc-world-studio was not found"));
    }

    #[test]
    fn the_art_scan_runs_mc_serve_on_the_world_folder() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("mc_serve.exe");
        std::fs::write(&exe, "").unwrap();
        let mut layout = Layout::at(dir.path().to_path_buf());
        layout.mc_serve = Some(exe.clone());
        let profile = dir.path().join("servers").join("A");
        let cmd = art_scan_command(&layout, &profile, "world").unwrap();
        assert_eq!(cmd.get_program(), exe.as_os_str());
        assert_eq!(cmd.get_current_dir(), Some(profile.as_path()));
        let args: Vec<&OsStr> = cmd.get_args().collect();
        assert_eq!(args, [OsStr::new("--art-scan"), profile.join("world").as_os_str()]);
        layout.mc_serve = None;
        assert!(art_scan_command(&layout, &profile, "world").unwrap_err().contains("mc_serve was not found"));
    }

    #[test]
    fn the_upgrade_runs_mc_serve_on_the_world_folder_with_the_preset() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("mc_serve.exe");
        std::fs::write(&exe, "").unwrap();
        let mut layout = Layout::at(dir.path().to_path_buf());
        layout.mc_serve = Some(exe.clone());
        let profile = dir.path().join("servers").join("A");
        let cmd = upgrade_command(&layout, &profile, "world", "").unwrap();
        assert_eq!(cmd.get_program(), exe.as_os_str());
        assert_eq!(cmd.get_current_dir(), Some(profile.as_path()));
        let args: Vec<&OsStr> = cmd.get_args().collect();
        assert_eq!(args, [OsStr::new("--upgrade-world"), profile.join("world").as_os_str(), OsStr::new("--preset"), OsStr::new("vanilla")]);
        layout.mc_serve = None;
        assert!(upgrade_command(&layout, &profile, "world", "x").unwrap_err().contains("mc_serve was not found"));
    }

    #[test]
    fn the_command_runs_in_the_profile_folder_with_its_settings() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("mc_serve.exe");
        std::fs::write(&exe, "").unwrap();
        let mut layout = Layout::at(dir.path().to_path_buf());
        layout.mc_serve = Some(exe.clone());
        layout.jar = Some(dir.path().join("client.jar"));
        let profile = dir.path().join("servers").join("A");
        let s = ProfileSettings { host: "0.0.0.0".into(), perf_layer: false, extra_args: "--op Bob".into(), ..ProfileSettings::default() };
        let cmd = server_command(&layout, &profile, &s).unwrap();
        assert_eq!(cmd.get_program(), exe.as_os_str());
        assert_eq!(cmd.get_current_dir(), Some(profile.as_path()));
        let args: Vec<&OsStr> = cmd.get_args().collect();
        assert_eq!(args[..3], [OsStr::new("--managed"), OsStr::new("--host"), OsStr::new("0.0.0.0")]);
        assert_eq!(args[3], OsStr::new("--jar"));
        assert_eq!(args[5..], [OsStr::new("--op"), OsStr::new("Bob")]);
        let env: Vec<_> = cmd.get_envs().filter(|(k, _)| *k == "MC_PERF_LAYER").map(|(_, v)| v.map(|v| v.to_owned())).collect();
        assert_eq!(env, vec![Some(std::ffi::OsString::from("0"))]);
        layout.mc_serve = None;
        assert!(server_command(&layout, &profile, &s).unwrap_err().contains("mc_serve was not found"));
    }
}
