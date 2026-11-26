//! Server profiles: one folder per profile under `servers/`, each a full 1.6.4-style server folder (`server.properties`,
//! `ops.txt`, `white-list.txt`, `banned-players.txt`, `banned-ips.txt`, the world folder with `DIM-1` / `DIM1`, logs), plus the
//! manager's own `manager.json`. Importing copies an existing server (or just a world) into a new profile.

use crate::props::PropsFile;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const SETTINGS_FILE: &str = "manager.json";
/// The files of a 1.6.4 server folder next to the world.
pub const SERVER_FILES: [&str; 5] = ["server.properties", "ops.txt", "white-list.txt", "banned-players.txt", "banned-ips.txt"];

/// What the manager remembers about a profile (`manager.json` in the profile folder).
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
#[serde(default)]
pub struct ProfileSettings {
    /// `--host` of `mc_serve`: `0.0.0.0` lets other computers join, `127.0.0.1` only this one.
    pub host: String,
    /// The performance layer (multithreaded, same game behaviour); off sets `MC_PERF_LAYER=0`.
    pub perf_layer: bool,
    /// More arguments for `mc_serve`, split at spaces (`--op Name`, `--view 12`).
    pub extra_args: String,
    /// The category of the Properties tab's tree that is shown (`prop_tree` ids; empty: the first).
    pub props_category: String,
    /// The tree's parent categories the user collapsed.
    pub props_collapsed: Vec<String>,
    /// The Extensions tab's open groups (`ext_groups` ids; `None`: never changed, the defaults).
    pub ext_open: Option<Vec<String>>,
}

impl Default for ProfileSettings {
    fn default() -> Self {
        Self { host: "0.0.0.0".into(), perf_layer: true, extra_args: String::new(), props_category: String::new(), props_collapsed: Vec::new(), ext_open: None }
    }
}

impl ProfileSettings {
    pub fn load(profile_dir: &Path) -> Self {
        std::fs::read_to_string(profile_dir.join(SETTINGS_FILE)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn save(&self, profile_dir: &Path) -> Result<(), String> {
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        mc_settings::file::write_atomic_bytes(&profile_dir.join(SETTINGS_FILE), json.as_bytes()).map_err(|e| format!("{SETTINGS_FILE}: {e}"))
    }
}

/// A profile name is a folder name: letters, digits, space, `-`, `_`, `.`; not empty, not starting with a dot or space.
pub fn valid_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.chars().count() > 48 {
        return Err("The name must be 1 to 48 characters.".into());
    }
    if name.starts_with(['.', ' ']) || name.ends_with(['.', ' ']) {
        return Err("The name must not start or end with a dot or a space.".into());
    }
    if let Some(c) = name.chars().find(|c| !(c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'))) {
        return Err(format!("The name must not contain '{c}'."));
    }
    if reserved_windows_name(name) {
        return Err("Windows does not allow this folder name.".into());
    }
    Ok(())
}

fn reserved_windows_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    let stem = upper.split('.').next().unwrap_or("");
    matches!(stem, "CON" | "PRN" | "AUX" | "NUL") || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.ends_with(|c: char| c.is_ascii_digit()))
}

/// A world folder name: any single, safe path component. Wider than [`valid_name`] (a profile name): the folders the manager itself makes
/// (`world copy (2)`, `<world>.before-restore-<stamp>`) and the ones a user brought in (`Bob's World`) must be backed up AND restored.
pub fn valid_world_folder(name: &str) -> Result<(), String> {
    if name.is_empty() || name.chars().count() > 200 {
        return Err("The name must be 1 to 200 characters.".into());
    }
    if name.starts_with('.') || name.ends_with(['.', ' ']) {
        return Err("The name must not start with a dot or end with a dot or a space.".into());
    }
    if let Some(c) = name.chars().find(|c| c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')) {
        return Err(format!("The name must not contain '{}'.", c.escape_default()));
    }
    if reserved_windows_name(name) {
        return Err("Windows does not allow this folder name.".into());
    }
    Ok(())
}

/// A folder name made into a profile name: bad characters become `_`.
pub fn sanitize(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.') { c } else { '_' }).collect();
    let s = s.trim_matches(['.', ' ']).chars().take(48).collect::<String>();
    let s = s.trim_end_matches(['.', ' ']).to_string();
    if valid_name(&s).is_ok() {
        s
    } else {
        "server".into()
    }
}

/// `base`, or `base (2)`, `base (3)` ... the first that is free.
pub fn unique_name(servers_dir: &Path, base: &str) -> String {
    let base = sanitize(base);
    if !servers_dir.join(&base).exists() {
        return base;
    }
    (2..).map(|n| format!("{base} ({n})")).find(|c| !servers_dir.join(c).exists()).unwrap_or(base)
}

/// The profile names, sorted (a folder under `servers/`).
pub fn list(servers_dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(servers_dir)
        .map(|d| d.flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| !n.starts_with(crate::worlds::TMP_PREFIX)).collect())
        .unwrap_or_default();
    v.sort_by_key(|n| n.to_lowercase());
    v
}

/// Removes the half-done imports a closed or crashed program left (`servers/.mgr-tmp-*`). Called at the program's start.
pub fn sweep_tmp(servers_dir: &Path) {
    if let Ok(rd) = std::fs::read_dir(servers_dir) {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().starts_with(crate::worlds::TMP_PREFIX) && e.file_type().is_ok_and(|t| t.is_dir()) {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
}

/// The temporary folder an import is built in (renamed to the profile's name when it is complete).
fn import_tmp(servers_dir: &Path, profile: &str) -> PathBuf {
    servers_dir.join(format!("{}{profile}", crate::worlds::TMP_PREFIX))
}

/// Moves the finished import into place; the half-done folder is removed on any failure.
fn finish_import(tmp: &Path, dest: &Path, result: Result<(), String>) -> Result<(), String> {
    let result = result.and_then(|()| {
        if dest.exists() {
            return Err(format!("A profile named '{}' exists already.", dest.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()));
        }
        std::fs::rename(tmp, dest).map_err(|e| format!("{}: {e}", dest.display()))
    });
    if result.is_err() {
        let _ = std::fs::remove_dir_all(tmp);
    }
    result
}

/// A new, empty profile: a folder with a `server.properties` that names the world and keeps the server offline.
pub fn create_empty(servers_dir: &Path, name: &str) -> Result<PathBuf, String> {
    valid_name(name)?;
    let dir = servers_dir.join(name);
    if dir.exists() {
        return Err(format!("A profile named '{name}' exists already."));
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut p = PropsFile::default();
    p.set("level-name", "world");
    p.set("online-mode", "false");
    // (VOICE: on for a NEW profile; a server.properties without the key means off, so existing servers open no UDP socket)
    p.set("voice-enabled", "true");
    p.save(&dir.join("server.properties")).map_err(|e| e.to_string())?;
    ProfileSettings::default().save(&dir)?;
    Ok(dir)
}

pub fn delete(servers_dir: &Path, name: &str) -> Result<(), String> {
    valid_name(name)?;
    let dir = servers_dir.join(name);
    std::fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))
}

// ------------------------------------------------------------------------------------------------ import

#[derive(Debug, Default, Clone)]
pub struct ImportReport {
    pub profile: String,
    pub copied: Vec<String>,
    pub skipped: Vec<String>,
    pub warnings: Vec<String>,
}

/// A folder with `level.dat` (or the `.dat_old` the game keeps) is a world.
pub fn has_level(dir: &Path) -> bool {
    dir.join("level.dat").is_file() || dir.join("level.dat_old").is_file()
}

/// Copies a folder tree; returns the file count and the bytes. `skip` names (anywhere in the tree) are left out.
pub fn copy_tree(src: &Path, dst: &Path, skip: &[&str]) -> Result<(u64, u64), String> {
    std::fs::create_dir_all(dst).map_err(|e| format!("{}: {e}", dst.display()))?;
    let (mut files, mut bytes) = (0, 0);
    for entry in std::fs::read_dir(src).map_err(|e| format!("{}: {e}", src.display()))?.flatten() {
        let name = entry.file_name();
        if skip.iter().any(|s| name.to_string_lossy() == *s) {
            continue;
        }
        let (from, to) = (entry.path(), dst.join(&name));
        // a link or junction is not followed (a looped one never ends, one to another drive copies that drive): skipped, with a line in the log
        if entry.file_type().is_ok_and(|t| t.is_symlink()) {
            eprintln!("copy: skipped the link {}", from.display());
            continue;
        }
        if from.is_dir() {
            let (f, b) = copy_tree(&from, &to, skip)?;
            files += f;
            bytes += b;
        } else {
            bytes += std::fs::copy(&from, &to).map_err(|e| format!("{}: {e}", from.display()))?;
            files += 1;
        }
    }
    Ok((files, bytes))
}

pub fn human(bytes: u64) -> String {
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

fn dims(world: &Path) -> String {
    let d: Vec<&str> = ["DIM-1", "DIM1"].into_iter().filter(|n| world.join(n).is_dir()).collect();
    if d.is_empty() {
        "overworld only".to_string()
    } else {
        format!("overworld, {}", d.join(", "))
    }
}

/// Imports a whole existing 1.6.4 server folder (`server.properties` and / or a `level.dat` world) into a new profile.
/// `name` is the profile name (default: the folder's name). The source is never changed. A failed copy removes the new profile.
pub fn import_server(servers_dir: &Path, src: &Path, name: Option<&str>) -> Result<ImportReport, String> {
    if !src.is_dir() {
        return Err(format!("{} is not a folder.", src.display()));
    }
    let props_path = src.join("server.properties");
    let has_props = props_path.is_file();
    let src_props = if has_props { Some(PropsFile::load(&props_path).map_err(|e| format!("server.properties: {e}"))?) } else { None };
    let mut report = ImportReport::default();

    // which folder is the world: `level-name` (default "world"), else the one folder holding a level.dat
    let level_name = src_props.as_ref().and_then(|p| p.get("level-name")).map(str::to_string).filter(|n| !n.is_empty()).unwrap_or_else(|| "world".to_string());
    let mut world_dirs: Vec<String> = std::fs::read_dir(src)
        .map(|d| d.flatten().filter(|e| e.path().is_dir() && has_level(&e.path())).map(|e| e.file_name().to_string_lossy().to_string()).collect())
        .unwrap_or_default();
    world_dirs.sort();
    let world: Option<String> = if has_level(&src.join(&level_name)) {
        Some(level_name.clone())
    } else if let Some(w) = world_dirs.iter().find(|w| w.as_str() == "world").or(world_dirs.first()) {
        report.warnings.push(format!("level-name is '{level_name}' but there is no such world; using the world folder '{w}' (level-name in the copy says so)."));
        Some(w.clone())
    } else {
        None
    };
    if !has_props && world.is_none() {
        return Err(if has_level(src) {
            "This folder is a world (it holds level.dat), not a server: use \"Import a world folder\".".to_string()
        } else {
            "This does not look like a 1.6.4 server folder: it has no server.properties and no world folder (a folder with level.dat).".to_string()
        });
    }

    let default_name = src.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "server".into());
    let profile = match name {
        Some(n) => {
            valid_name(n)?;
            if servers_dir.join(n).exists() {
                return Err(format!("A profile named '{n}' exists already."));
            }
            n.to_string()
        }
        None => unique_name(servers_dir, &default_name),
    };
    let final_dest = servers_dir.join(&profile);
    let dest = import_tmp(servers_dir, &profile);
    let _ = std::fs::remove_dir_all(&dest);
    report.profile = profile;
    let result = (|| -> Result<(), String> {
        std::fs::create_dir_all(&dest).map_err(|e| format!("{}: {e}", dest.display()))?;
        // the server files
        for f in SERVER_FILES {
            let from = src.join(f);
            if from.is_file() {
                std::fs::copy(&from, dest.join(f)).map_err(|e| format!("{f}: {e}"))?;
                report.copied.push(f.to_string());
            } else if f != "server.properties" {
                report.skipped.push(format!("{f}: not in the source folder"));
            }
        }
        // the world
        match &world {
            Some(w) => {
                let (files, bytes) = copy_tree(&src.join(w), &dest.join(w), &["session.lock"])?;
                report.copied.push(format!("{w}/ - the world: {files} files, {}; {}", human(bytes), dims(&src.join(w))));
                // (the copy is another world to the clients' far-terrain caches: no shared identity)
                crate::worlds::drop_identity(&dest.join(w))?;
            }
            None => report.warnings.push("No world folder in the source: the server generates a new one at its first start.".to_string()),
        }
        // logs
        for entry in std::fs::read_dir(src).map_err(|e| e.to_string())?.flatten() {
            let (fname, path) = (entry.file_name().to_string_lossy().to_string(), entry.path());
            let lower = fname.to_lowercase();
            if SERVER_FILES.contains(&fname.as_str()) || world.as_deref() == Some(fname.as_str()) {
                continue;
            }
            if path.is_file() && (lower == "server.log" || lower.starts_with("server.log.")) && !lower.ends_with(".lck") {
                std::fs::copy(&path, dest.join(&fname)).map_err(|e| format!("{fname}: {e}"))?;
                report.copied.push(fname);
            } else if path.is_dir() && lower == "logs" {
                let (files, bytes) = copy_tree(&path, &dest.join(&fname), &[])?;
                report.copied.push(format!("{fname}/ - logs: {files} files, {}", human(bytes)));
            } else if path.is_dir() && has_level(&path) {
                report.skipped.push(format!("{fname}/: another world folder (a profile runs the world named by level-name; import it as its own world to keep it)"));
            } else if path.is_dir() {
                report.skipped.push(format!("{fname}/: not part of a 1.6.4 server"));
            } else if lower.ends_with(".jar") {
                report.skipped.push(format!("{fname}: a server program (the manager runs mc_serve)"));
            } else if lower.ends_with(".lck") {
                report.skipped.push(format!("{fname}: a lock file"));
            } else {
                report.skipped.push(format!("{fname}: not a 1.6.4 server file"));
            }
        }
        // server.properties of the copy: names the world, stays offline
        let mut props = src_props.clone().unwrap_or_default();
        let mut changed = !has_props;
        if let Some(w) = &world {
            if props.get("level-name") != Some(w.as_str()) {
                props.set("level-name", w);
                changed = true;
            }
        }
        if props.get("online-mode").is_some_and(|v| v.eq_ignore_ascii_case("true")) {
            props.set("online-mode", "false");
            changed = true;
            report.warnings.push("online-mode=true was set to false in the copy: mc_serve has offline accounts only and refuses to start otherwise.".to_string());
        } else if !props.contains("online-mode") {
            props.set("online-mode", "false");
            changed = true;
        }
        if changed {
            props.save(&dest.join("server.properties")).map_err(|e| format!("server.properties: {e}"))?;
            if !has_props {
                report.copied.push("server.properties: written new (the source had none)".to_string());
            }
        }
        ProfileSettings::default().save(&dest)?;
        Ok(())
    })();
    finish_import(&dest, &final_dest, result)?;
    Ok(report)
}

/// Creates a profile around a world folder (a folder with `level.dat`, e.g. a save from the game): the folder is copied into the
/// profile and `level-name` names it.
pub fn import_world(servers_dir: &Path, world: &Path, name: Option<&str>) -> Result<ImportReport, String> {
    if !has_level(world) {
        return Err("This folder has no level.dat: it is not a world.".to_string());
    }
    let folder = world.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "world".into());
    let profile = match name {
        Some(n) => {
            valid_name(n)?;
            if servers_dir.join(n).exists() {
                return Err(format!("A profile named '{n}' exists already."));
            }
            n.to_string()
        }
        None => unique_name(servers_dir, &folder),
    };
    let final_dest = servers_dir.join(&profile);
    let dest = import_tmp(servers_dir, &profile);
    let _ = std::fs::remove_dir_all(&dest);
    let mut report = ImportReport { profile, ..Default::default() };
    let result = (|| -> Result<(), String> {
        std::fs::create_dir_all(&dest).map_err(|e| format!("{}: {e}", dest.display()))?;
        let (files, bytes) = copy_tree(world, &dest.join(&folder), &["session.lock"])?;
        report.copied.push(format!("{folder}/ - the world: {files} files, {}; {}", human(bytes), dims(world)));
        crate::worlds::drop_identity(&dest.join(&folder))?;
        let mut props = PropsFile::default();
        props.set("level-name", &folder);
        props.set("online-mode", "false");
        props.set("voice-enabled", "true");
        props.save(&dest.join("server.properties")).map_err(|e| e.to_string())?;
        report.copied.push("server.properties: written new (level-name names the world)".to_string());
        ProfileSettings::default().save(&dest)?;
        Ok(())
    })();
    finish_import(&dest, &final_dest, result)?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_profile_writes_voice_on_and_an_imported_server_keeps_its_file_without_the_key() {
        let tmp = tempfile::tempdir().unwrap();
        let world = tmp.path().join("MyWorld");
        write(&world.join("level.dat"), "x");
        let servers = tmp.path().join("servers");
        std::fs::create_dir_all(&servers).unwrap();
        let r = import_world(&servers, &world, Some("FromWorld")).unwrap();
        assert_eq!(PropsFile::load(&servers.join(&r.profile).join("server.properties")).unwrap().get("voice-enabled"), Some("true"));
        let src = tmp.path().join("old");
        write(&src.join("server.properties"), "level-name=world\n");
        let r = import_server(&servers, &src, Some("Old")).unwrap();
        let props = PropsFile::load(&servers.join(&r.profile).join("server.properties")).unwrap();
        assert_eq!(props.get("voice-enabled"), None, "an existing server's file is not given the key");
    }

    fn write(p: &Path, text: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    /// A fake 1.6.4 server folder: the five files, a world with both other dimensions and a lock, logs and junk.
    fn fake_server(root: &Path) -> PathBuf {
        let s = root.join("My Old Server");
        write(&s.join("server.properties"), "#Minecraft server properties\nlevel-name=Survival\nonline-mode=true\nmotd=Hi\\: there\nfancy-key=1\n");
        write(&s.join("ops.txt"), "alice\nbob\n");
        write(&s.join("white-list.txt"), "alice\n");
        write(&s.join("banned-players.txt"), "# Updated\n\ngriefer|Oct 1, 2026 1:00:00 AM|(Unknown)|Forever|Banned by an operator.\n");
        write(&s.join("banned-ips.txt"), "");
        write(&s.join("Survival").join("level.dat"), "LEVEL");
        write(&s.join("Survival").join("session.lock"), "lock");
        write(&s.join("Survival").join("region").join("r.0.0.mca"), "REGION");
        write(&s.join("Survival").join("DIM-1").join("region").join("r.0.0.mca"), "NETHER");
        write(&s.join("Survival").join("DIM1").join("region").join("r.0.0.mca"), "END");
        write(&s.join("Survival").join("players").join("alice.dat"), "P");
        write(&s.join("server.log"), "log\n");
        write(&s.join("minecraft_server.jar"), "JAR");
        write(&s.join("start.bat"), "java -jar minecraft_server.jar");
        write(&s.join("world_nether").join("level.dat"), "OTHER");
        write(&s.join("plugins").join("x.jar"), "X");
        s
    }

    #[test]
    fn a_fake_server_folder_becomes_a_profile() {
        let tmp = tempfile::tempdir().unwrap();
        let src = fake_server(tmp.path());
        let servers = tmp.path().join("servers");
        let r = import_server(&servers, &src, None).unwrap();
        assert_eq!(r.profile, "My Old Server");
        let p = servers.join(&r.profile);
        for f in ["ops.txt", "white-list.txt", "banned-players.txt", "banned-ips.txt", "server.properties", "server.log", "manager.json"] {
            assert!(p.join(f).is_file(), "{f}");
        }
        assert_eq!(std::fs::read_to_string(p.join("ops.txt")).unwrap(), "alice\nbob\n");
        assert_eq!(std::fs::read_to_string(p.join("Survival/DIM-1/region/r.0.0.mca")).unwrap(), "NETHER");
        assert_eq!(std::fs::read_to_string(p.join("Survival/DIM1/region/r.0.0.mca")).unwrap(), "END");
        assert!(p.join("Survival/players/alice.dat").is_file());
        assert!(!p.join("Survival/session.lock").exists(), "the lock is not copied");
        for junk in ["minecraft_server.jar", "start.bat", "plugins", "world_nether"] {
            assert!(!p.join(junk).exists(), "{junk}");
        }
        // the properties keep their unknown key and escapes; online-mode is forced off, and the report says so
        let props = PropsFile::load(&p.join("server.properties")).unwrap();
        assert_eq!(props.get("level-name"), Some("Survival"));
        assert_eq!(props.get("online-mode"), Some("false"));
        assert_eq!(props.get("motd"), Some("Hi: there"));
        assert_eq!(props.get("fancy-key"), Some("1"));
        assert!(r.warnings.iter().any(|w| w.contains("online-mode")));
        assert!(r.copied.iter().any(|c| c.starts_with("Survival/") && c.contains("DIM-1, DIM1")), "{:?}", r.copied);
        assert!(r.skipped.iter().any(|s| s.starts_with("minecraft_server.jar")));
        assert!(r.skipped.iter().any(|s| s.starts_with("world_nether/") && s.contains("another world")));
        // the source is untouched
        assert!(src.join("Survival/session.lock").is_file());
        assert_eq!(std::fs::read_to_string(src.join("server.properties")).unwrap().matches("online-mode=true").count(), 1);
        // a second import of the same folder gets another name
        assert_eq!(import_server(&servers, &src, None).unwrap().profile, "My Old Server (2)");
        assert_eq!(list(&servers), vec!["My Old Server".to_string(), "My Old Server (2)".to_string()]);
    }

    #[test]
    fn a_folder_that_is_not_a_server_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let servers = tmp.path().join("servers");
        let empty = tmp.path().join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        write(&empty.join("readme.txt"), "x");
        assert!(import_server(&servers, &empty, None).unwrap_err().contains("does not look like"));
        let world = tmp.path().join("w");
        write(&world.join("level.dat"), "L");
        assert!(import_server(&servers, &world, None).unwrap_err().contains("Import a world folder"));
        assert!(!servers.exists() || list(&servers).is_empty(), "nothing was created");
    }

    #[test]
    fn a_properties_only_folder_and_a_wrongly_named_world_import() {
        let tmp = tempfile::tempdir().unwrap();
        let servers = tmp.path().join("servers");
        let a = tmp.path().join("a");
        write(&a.join("server.properties"), "level-name=world\n");
        let r = import_server(&servers, &a, Some("Fresh")).unwrap();
        assert!(r.warnings.iter().any(|w| w.contains("No world folder")));
        // level-name says 'world' but only 'Other' exists
        let b = tmp.path().join("b");
        write(&b.join("server.properties"), "level-name=world\n");
        write(&b.join("Other/level.dat_old"), "L");
        let r = import_server(&servers, &b, Some("Second")).unwrap();
        assert!(r.warnings.iter().any(|w| w.contains("'Other'")), "{:?}", r.warnings);
        assert_eq!(PropsFile::load(&servers.join("Second/server.properties")).unwrap().get("level-name"), Some("Other"));
        assert!(import_server(&servers, &b, Some("Second")).unwrap_err().contains("exists already"));
    }

    #[test]
    fn an_import_drops_the_cache_identity_and_leaves_no_half_profile() {
        let tmp = tempfile::tempdir().unwrap();
        let src = fake_server(tmp.path());
        write(&src.join("Survival/mcrs-world-id.txt"), "00000000000000ab\n");
        write(&src.join("Survival/lod/uid.txt"), "00000000000000cd\n");
        write(&src.join("Survival/lod/version.txt"), "5\n");
        let servers = tmp.path().join("servers");
        let report = import_server(&servers, &src, Some("copy")).unwrap();
        let w = servers.join(&report.profile).join("Survival");
        assert!(w.join("level.dat").is_file() && w.join("lod/version.txt").is_file());
        assert!(!w.join("mcrs-world-id.txt").exists() && !w.join("lod/uid.txt").exists(), "an imported world is another world to the clients' caches");
        assert!(src.join("Survival/mcrs-world-id.txt").is_file(), "the source keeps its own");
        // the same world folder imported on its own
        let r2 = import_world(&servers, &src.join("Survival"), Some("copy2")).unwrap();
        assert!(!servers.join(&r2.profile).join("Survival/mcrs-world-id.txt").exists());
        // no temporary folder, and one that a closed program left is neither listed nor kept
        write(&servers.join(format!("{}half/server.properties", crate::worlds::TMP_PREFIX)), "x");
        assert_eq!(list(&servers), ["copy", "copy2"]);
        sweep_tmp(&servers);
        assert_eq!(std::fs::read_dir(&servers).unwrap().count(), 2);
    }

    #[test]
    fn a_failed_import_removes_its_temporary_folder_only() {
        let tmp = tempfile::tempdir().unwrap();
        let servers = tmp.path().join("servers");
        write(&servers.join("keep/server.properties"), "x");
        let src = tmp.path().join("nothing");
        assert!(import_server(&servers, &src, None).is_err());
        let src2 = tmp.path().join("notaworld");
        write(&src2.join("a.txt"), "x");
        assert!(import_world(&servers, &src2, None).is_err());
        assert_eq!(list(&servers), ["keep"]);
        assert_eq!(std::fs::read_dir(&servers).unwrap().count(), 1);
    }

    #[test]
    fn a_world_folder_becomes_a_profile() {
        let tmp = tempfile::tempdir().unwrap();
        let servers = tmp.path().join("servers");
        let w = tmp.path().join("Creative World");
        write(&w.join("level.dat"), "L");
        write(&w.join("region/r.0.0.mca"), "R");
        write(&w.join("DIM1/region/r.0.0.mca"), "E");
        let r = import_world(&servers, &w, None).unwrap();
        assert_eq!(r.profile, "Creative World");
        let p = servers.join("Creative World");
        assert!(p.join("Creative World/region/r.0.0.mca").is_file() && p.join("Creative World/DIM1/region/r.0.0.mca").is_file());
        assert_eq!(PropsFile::load(&p.join("server.properties")).unwrap().get("level-name"), Some("Creative World"));
        assert!(import_world(&servers, tmp.path(), None).is_err());
    }

    #[test]
    fn names_are_checked() {
        assert!(valid_name("Friends 1.0_a-b").is_ok());
        for bad in ["", ".x", "a/b", "a\\b", "x:", "CON", "com1", "end.", "a*b"] {
            assert!(valid_name(bad).is_err(), "{bad:?}");
        }
        assert_eq!(sanitize("a/b:c"), "a_b_c");
        assert_eq!(sanitize("..."), "server");
        let tmp = tempfile::tempdir().unwrap();
        let d = create_empty(tmp.path(), "Test").unwrap();
        assert_eq!(PropsFile::load(&d.join("server.properties")).unwrap().get("online-mode"), Some("false"));
        // (VOICE: a new profile starts with voice on; the server treats a file without the key as off)
        assert_eq!(PropsFile::load(&d.join("server.properties")).unwrap().get("voice-enabled"), Some("true"));
        assert!(create_empty(tmp.path(), "Test").is_err());
        assert_eq!(ProfileSettings::load(&d), ProfileSettings::default());
        delete(tmp.path(), "Test").unwrap();
        assert!(list(tmp.path()).is_empty());
    }
}
