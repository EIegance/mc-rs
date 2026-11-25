//! INST-5: bringing the data of an old portable install (the personal zip, unpacked somewhere) into the new install's `data\` folder.
//! [`find_portable_installs`] looks in the usual places (drive roots, Downloads, Desktop, the build folders of the project) or the user points at
//! one; [`describe`] lists what would be copied, with sizes, for the user to confirm; [`copy`] copies it. The old folder is only ever read, and a
//! file that already exists in the new data folder is never overwritten (the one exception is the setup's own first-start `launcher.json`); a world whose
//! name is taken is imported under a new name ("World (imported)"), never merged into the existing one.

use mc_update::suite::INSTALL_INFO;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// The launcher's first-start settings (the Rust build, the performance layer): without a file the launcher would start on a Java build that is not in the suite.
/// The setup writes it; an import lets the old install's `launcher.json` replace exactly this text.
pub const INITIAL_LAUNCHER_JSON: &str = "{\"build\": \"Rust\", \"perf_layer\": true}\n";

/// [`INITIAL_LAUNCHER_JSON`] with the update host the setup was run from (a web install from a host other than the default). `update_source` must be a
/// plain `host:port` (letters, digits, `.-:[]`: nothing to escape).
pub fn initial_launcher_json(update_source: Option<&str>) -> String {
    match update_source.filter(|s| plain_host(s)) {
        Some(src) => format!("{{\"build\": \"Rust\", \"perf_layer\": true, \"update_source\": \"{src}\"}}\n"),
        None => INITIAL_LAUNCHER_JSON.to_string(),
    }
}

fn plain_host(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b':' | b'[' | b']'))
}

/// Whether `text` is a `launcher.json` the setup wrote and nobody changed (with or without an update host): an import may replace it.
pub fn is_initial_launcher_json(text: &str) -> bool {
    const HEAD: &str = "{\"build\": \"Rust\", \"perf_layer\": true, \"update_source\": \"";
    text == INITIAL_LAUNCHER_JSON || text.strip_prefix(HEAD).and_then(|r| r.strip_suffix("\"}\n")).is_some_and(plain_host)
}

/// Size in bytes of a file or a folder tree (links count 0).
pub fn dir_size(p: &Path) -> u64 {
    let Ok(md) = std::fs::symlink_metadata(p) else { return 0 };
    if md.is_file() {
        return md.len();
    }
    if !md.is_dir() {
        return 0;
    }
    std::fs::read_dir(p).map(|rd| rd.flatten().map(|e| dir_size(&e.path())).sum()).unwrap_or(0)
}

/// Folders never searched (case-insensitive names).
const SKIP: [&str; 16] = [
    "windows",
    "program files",
    "program files (x86)",
    "programdata",
    "$recycle.bin",
    "system volume information",
    "node_modules",
    ".git",
    "target",
    ".claude",
    "appdata",
    "saves",
    "servers",
    "run",
    "game",
    "data",
];
/// A search never looks at more folders than this (a drive with millions of them).
const MAX_DIRS: usize = 20_000;

/// One thing the import copies: pairs of (source, destination below `data\`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub label: String,
    /// Where it is in the old install, for the list.
    pub from: String,
    pub pairs: Vec<(PathBuf, PathBuf)>,
    pub bytes: u64,
    pub selected: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub root: PathBuf,
    pub items: Vec<Item>,
}

/// A folder with `mc-launcher.exe` and a game data folder (`run\` of the launcher or `game\` of play.bat), and not made by the setup.
pub fn is_portable_install(dir: &Path) -> bool {
    dir.join("mc-launcher.exe").is_file() && (dir.join("run").is_dir() || dir.join("game").is_dir()) && !dir.join(INSTALL_INFO).exists()
}

/// Searches each `(root, depth)` (depth 0 = the folder itself) for portable installs, skipping `exclude` (the new install).
pub fn find_portable_installs(roots: &[(PathBuf, usize)], exclude: &[PathBuf]) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    let mut visited = 0usize;
    for (root, depth) in roots {
        scan(root, *depth, exclude, &mut found, &mut visited);
    }
    found.sort();
    found.dedup();
    found
}

fn scan(dir: &Path, depth: usize, exclude: &[PathBuf], found: &mut Vec<PathBuf>, visited: &mut usize) {
    *visited += 1;
    if *visited > MAX_DIRS || exclude.iter().any(|e| e == dir) {
        return;
    }
    if is_portable_install(dir) {
        found.push(dir.to_path_buf());
        return;
    }
    if depth == 0 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut subs: Vec<PathBuf> = rd
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .filter(|e| {
            let n = e.file_name().to_string_lossy().to_ascii_lowercase();
            !SKIP.contains(&n.as_str())
        })
        .map(|e| e.path())
        .collect();
    subs.sort();
    for s in subs {
        scan(&s, depth - 1, exclude, found, visited);
    }
}

/// `drive_roots` plus the `U:\` and `D:\` roots when they exist (drives the fixed-drive query may not list). Kept apart from [`default_search_roots`]
/// so a test with a fake machine never sees the real drives.
pub fn with_usual_drives(drive_roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut drives: Vec<PathBuf> = drive_roots.to_vec();
    for l in ["U:\\", "D:\\"] {
        let p = PathBuf::from(l);
        if !drives.contains(&p) && p.is_dir() {
            drives.push(p);
        }
    }
    drives
}

/// The usual places: every given drive root (two levels deep), Downloads and Desktop (three), and the `dist` build
/// folders of the project on each drive (four, where the zips get unpacked).
pub fn default_search_roots(drive_roots: &[PathBuf], home: Option<&Path>) -> Vec<(PathBuf, usize)> {
    let mut v: Vec<(PathBuf, usize)> = Vec::new();
    for d in drive_roots {
        v.push((d.clone(), 2));
        v.push((d.join("Minecraft Rewrite").join("dist"), 4));
    }
    if let Some(h) = home {
        v.push((h.join("Downloads"), 3));
        v.push((h.join("Desktop"), 3));
    }
    v.retain(|(p, _)| p.is_dir());
    v
}

fn item(label: &str, from: &str, pairs: Vec<(PathBuf, PathBuf)>, selected: bool) -> Option<Item> {
    let pairs: Vec<_> = pairs.into_iter().filter(|(s, _)| std::fs::symlink_metadata(s).is_ok()).collect();
    if pairs.is_empty() {
        return None;
    }
    let bytes = pairs.iter().map(|(s, _)| dir_size(s)).sum();
    Some(Item { label: label.into(), from: from.into(), pairs, bytes, selected })
}

/// What the install at `root` has that can be imported.
pub fn describe(root: &Path) -> Found {
    let mut items = Vec::new();
    // the game folders: the launcher's (run\client-rust) and play.bat's (game\)
    for (rel, from) in [(Path::new("run").join("client-rust"), "run\\client-rust"), (PathBuf::from("game"), "game")] {
        let g = root.join(&rel);
        let d = |name: &str| (g.join(name), Path::new("client-rust").join(name));
        items.extend(item("Worlds (singleplayer saves)", &format!("{from}\\saves"), vec![d("saves")], true));
        items.extend(item(
            "Options, extension settings and the multiplayer server list",
            from,
            ["options.txt", "rust-extensions.txt", "rust-graphics.txt", "servers.dat"].iter().map(|n| d(n)).collect(),
            true,
        ));
        items.extend(item("Screenshots", &format!("{from}\\screenshots"), vec![d("screenshots")], true));
        items.extend(item("Resource packs", &format!("{from}\\resourcepacks"), vec![d("resourcepacks")], true));
    }
    let run = root.join("run");
    let r = |name: &str| (run.join(name), PathBuf::from(name));
    items.extend(item("Launcher settings, profiles and texture packs", "run", ["launcher.json", "profiles.json", "profiles", "resourcepacks"].iter().map(|n| r(n)).collect(), true));
    items.extend(item("Local server (launcher)", "run\\server-rust", vec![(run.join("server-rust"), PathBuf::from("server-rust"))], true));
    // the Server Manager's servers and backups can be huge: offered, not ticked
    items.extend(item("Server Manager servers", "servers", vec![(root.join("servers"), PathBuf::from("servers"))], false));
    items.extend(item("Server Manager backups", "backups", vec![(root.join("backups"), PathBuf::from("backups"))], false));
    Found { root: root.to_path_buf(), items }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct CopyReport {
    pub files_copied: usize,
    pub bytes_copied: u64,
    /// Already in the new data folder (kept as they were).
    pub skipped_existing: usize,
    /// Links and other things that are not plain files or folders.
    pub skipped_other: usize,
    pub failed: Vec<String>,
    /// Worlds whose name was already taken in the new install: (name in the old install, name they were imported as). Never merged, never overwritten.
    pub renamed_worlds: Vec<(String, String)>,
}

fn safe_rel(rel: &Path) -> bool {
    rel.components().all(|c| matches!(c, Component::Normal(_)))
}

/// Copies the selected items into `data`. `on_progress` gets (bytes done, bytes total).
pub fn copy(items: &[Item], data: &Path, cancel: &AtomicBool, on_progress: &mut dyn FnMut(u64, u64)) -> CopyReport {
    let total: u64 = items.iter().filter(|i| i.selected).map(|i| i.bytes).sum();
    let mut rep = CopyReport::default();
    let mut done = 0u64;
    for it in items.iter().filter(|i| i.selected) {
        for (src, rel) in &it.pairs {
            if !safe_rel(rel) {
                rep.failed.push(format!("{}: unsafe destination", rel.display()));
                continue;
            }
            if rel.as_path() == Path::new("client-rust").join("saves") && std::fs::symlink_metadata(src).is_ok_and(|m| m.is_dir()) {
                copy_worlds(src, &data.join(rel), cancel, &mut rep, &mut done, total, on_progress);
            } else {
                copy_tree(src, &data.join(rel), rel, cancel, &mut rep, &mut done, total, on_progress);
            }
        }
    }
    rep
}

/// The first of `name`, `name (imported)`, `name (imported 2)`, ... that is not in `saves` yet.
fn free_world_name(saves: &Path, name: &str) -> String {
    let taken = |n: &str| std::fs::symlink_metadata(saves.join(n)).is_ok();
    if !taken(name) {
        return name.to_string();
    }
    let first = format!("{name} (imported)");
    if !taken(&first) {
        return first;
    }
    (2u32..).map(|i| format!("{name} (imported {i})")).find(|n| !taken(n)).unwrap_or(first)
}

/// Copies each world of an old `saves` folder as a unit: into a temporary folder first, renamed into place when complete, so a world is never a mix of
/// two worlds (files of one merged into the other) or a half copy. A name already taken in the new install gets "(imported)" added; nothing is overwritten.
fn copy_worlds(src: &Path, saves: &Path, cancel: &AtomicBool, rep: &mut CopyReport, done: &mut u64, total: u64, on_progress: &mut dyn FnMut(u64, u64)) {
    if let Err(e) = std::fs::create_dir_all(saves) {
        rep.failed.push(format!("{}: {e}", saves.display()));
        return;
    }
    let Ok(rd) = std::fs::read_dir(src) else {
        rep.failed.push(format!("{}: cannot be read", src.display()));
        return;
    };
    let mut names: Vec<_> = rd.flatten().map(|e| e.file_name()).collect();
    names.sort();
    for n in names {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        let from = src.join(&n);
        let Ok(md) = std::fs::symlink_metadata(&from) else { continue };
        let name = n.to_string_lossy().into_owned();
        if !md.is_dir() {
            // (a stray file in saves: copied if free, never overwritten)
            let rel = Path::new("client-rust").join("saves").join(&n);
            copy_tree(&from, &saves.join(&n), &rel, cancel, rep, done, total, on_progress);
            continue;
        }
        let target = free_world_name(saves, &name);
        let tmp = saves.join(format!("{target}.importing"));
        let _ = std::fs::remove_dir_all(&tmp);
        let (files_before, bytes_before, failed_before) = (rep.files_copied, rep.bytes_copied, rep.failed.len());
        copy_tree(&from, &tmp, &Path::new("client-rust").join("saves").join(&n), cancel, rep, done, total, on_progress);
        if cancel.load(Ordering::Relaxed) || rep.failed.len() > failed_before {
            // (an incomplete world is not left behind as a real one)
            let _ = std::fs::remove_dir_all(&tmp);
            rep.files_copied = files_before;
            rep.bytes_copied = bytes_before;
            continue;
        }
        match std::fs::rename(&tmp, saves.join(&target)) {
            Ok(()) => {
                if target != name {
                    rep.renamed_worlds.push((name, target));
                }
            }
            Err(e) => {
                let _ = std::fs::remove_dir_all(&tmp);
                rep.failed.push(format!("{}: {e}", from.display()));
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn copy_tree(src: &Path, dst: &Path, rel: &Path, cancel: &AtomicBool, rep: &mut CopyReport, done: &mut u64, total: u64, on_progress: &mut dyn FnMut(u64, u64)) {
    if cancel.load(Ordering::Relaxed) {
        return;
    }
    let Ok(md) = std::fs::symlink_metadata(src) else { return };
    if md.is_dir() {
        if let Err(e) = std::fs::create_dir_all(dst) {
            rep.failed.push(format!("{}: {e}", dst.display()));
            return;
        }
        let Ok(rd) = std::fs::read_dir(src) else {
            rep.failed.push(format!("{}: cannot be read", src.display()));
            return;
        };
        let mut names: Vec<_> = rd.flatten().map(|e| e.file_name()).collect();
        names.sort();
        for n in names {
            copy_tree(&src.join(&n), &dst.join(&n), &rel.join(&n), cancel, rep, done, total, on_progress);
        }
    } else if md.is_file() {
        if dst.exists() {
            // (the setup's own first-start settings give way to the user's old ones; nothing else is overwritten)
            let first_start = rel == Path::new("launcher.json") && std::fs::read_to_string(dst).map(|t| is_initial_launcher_json(&t)).unwrap_or(false);
            if !first_start {
                rep.skipped_existing += 1;
                *done += md.len();
                on_progress(*done, total);
                return;
            }
        }
        let mut part = dst.as_os_str().to_owned();
        part.push(".part");
        let part = PathBuf::from(part);
        match std::fs::copy(src, &part).and_then(|_| std::fs::rename(&part, dst)) {
            Ok(()) => {
                rep.files_copied += 1;
                rep.bytes_copied += md.len();
            }
            Err(e) => {
                let _ = std::fs::remove_file(&part);
                rep.failed.push(format!("{}: {e}", src.display()));
            }
        }
        *done += md.len();
        on_progress(*done, total);
    } else {
        rep.skipped_other += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(p: &Path, data: &[u8]) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, data).unwrap();
    }

    /// An unpacked personal zip with a launcher run folder, a play.bat game folder and a Server Manager profile.
    fn portable(root: &Path) {
        w(&root.join("mc-launcher.exe"), b"MZ");
        w(&root.join("run/launcher.json"), b"{\"build\":\"Rust\",\"username\":\"Old\"}");
        w(&root.join("run/profiles.json"), b"[]");
        w(&root.join("run/profiles/Old/skin.png"), b"png");
        w(&root.join("run/client-rust/saves/World1/level.dat"), b"level1");
        w(&root.join("run/client-rust/saves/World1/region/r.0.0.mca"), &[1u8; 100]);
        w(&root.join("run/client-rust/options.txt"), b"fov:90");
        w(&root.join("run/client-rust/servers.dat"), b"servers");
        w(&root.join("run/client-rust/screenshots/a.png"), b"shot");
        w(&root.join("run/client-rust/flight-recorder/x.txt"), b"not imported");
        w(&root.join("game/saves/PlayBat/level.dat"), b"level2");
        w(&root.join("servers/S1/world/level.dat"), b"srv");
    }

    #[test]
    fn portable_installs_are_found_in_the_usual_places_and_not_in_a_made_install() {
        let t = tempfile::tempdir().unwrap();
        portable(&t.path().join("U/MC-RS"));
        portable(&t.path().join("U/Minecraft Rewrite/dist/x/MC-RS"));
        portable(&t.path().join("home/Downloads/zip/MC-RS"));
        // an install made by the setup, the new install itself, a source checkout and a folder with only a launcher
        portable(&t.path().join("U/Installed"));
        w(&t.path().join("U/Installed/install-info.json"), b"{}");
        w(&t.path().join("U/Bare/mc-launcher.exe"), b"MZ");
        portable(&t.path().join("U/.claude/worktrees/a"));
        portable(&t.path().join("U/target/pkg"));
        let roots = default_search_roots(&[t.path().join("U")], Some(&t.path().join("home")));
        assert!(roots.iter().any(|(p, d)| p.ends_with("dist") && *d == 4) && roots.iter().any(|(p, _)| p.ends_with("Downloads")));
        let new_install = t.path().join("U/NewInstall");
        portable(&new_install);
        let got = find_portable_installs(&roots, &[new_install]);
        let rel: Vec<String> = got.iter().map(|p| p.strip_prefix(t.path()).unwrap().to_string_lossy().replace('\\', "/")).collect();
        assert_eq!(rel, vec!["U/MC-RS", "U/Minecraft Rewrite/dist/x/MC-RS", "home/Downloads/zip/MC-RS"], "{rel:?}");
        assert!(find_portable_installs(&[(t.path().join("missing"), 3)], &[]).is_empty());
    }

    #[test]
    fn the_description_lists_what_is_there_with_sizes_and_leaves_big_server_data_unticked() {
        let t = tempfile::tempdir().unwrap();
        portable(t.path());
        let f = describe(t.path());
        let by = |l: &str, from: &str| f.items.iter().find(|i| i.label.starts_with(l) && i.from.starts_with(from)).unwrap_or_else(|| panic!("{l} {from}"));
        assert_eq!(by("Worlds", "run").bytes, 6 + 100);
        assert_eq!(by("Worlds", "game").bytes, 6);
        assert!(by("Worlds", "run").selected && by("Screenshots", "run").selected && by("Launcher", "run").selected);
        assert!(!by("Server Manager servers", "servers").selected);
        assert!(f.items.iter().all(|i| i.bytes > 0), "empty things are not offered");
        assert!(!f.items.iter().any(|i| i.label.contains("Local server")), "this install has no local server folder");
    }

    #[test]
    fn copying_fills_the_data_folder_and_never_touches_the_old_one() {
        let t = tempfile::tempdir().unwrap();
        let old = t.path().join("old");
        portable(&old);
        let before = snapshot(&old);
        let data = t.path().join("new/data");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("launcher.json"), INITIAL_LAUNCHER_JSON).unwrap();
        let found = describe(&old);
        let mut last = (0, 0);
        let rep = copy(&found.items, &data, &AtomicBool::new(false), &mut |d, tot| last = (d, tot));
        assert!(rep.failed.is_empty(), "{:?}", rep.failed);
        assert_eq!(std::fs::read(data.join("client-rust/saves/World1/level.dat")).unwrap(), b"level1");
        assert_eq!(std::fs::read(data.join("client-rust/saves/World1/region/r.0.0.mca")).unwrap().len(), 100);
        assert_eq!(std::fs::read(data.join("client-rust/saves/PlayBat/level.dat")).unwrap(), b"level2", "play.bat's game folder merges in");
        assert_eq!(std::fs::read(data.join("client-rust/options.txt")).unwrap(), b"fov:90");
        assert_eq!(std::fs::read(data.join("client-rust/servers.dat")).unwrap(), b"servers");
        assert_eq!(std::fs::read(data.join("client-rust/screenshots/a.png")).unwrap(), b"shot");
        assert_eq!(std::fs::read(data.join("profiles/Old/skin.png")).unwrap(), b"png");
        assert_eq!(std::fs::read(data.join("launcher.json")).unwrap(), b"{\"build\":\"Rust\",\"username\":\"Old\"}", "the first-start file gives way");
        assert!(!data.join("client-rust/flight-recorder").exists() && !data.join("servers").exists(), "only what was listed and ticked");
        assert_eq!(last.0, last.1);
        assert_eq!(snapshot(&old), before, "the old folder is untouched");
    }

    fn snapshot(root: &Path) -> Vec<(String, Vec<u8>)> {
        fn walk(p: &Path, root: &Path, out: &mut Vec<(String, Vec<u8>)>) {
            for e in std::fs::read_dir(p).unwrap().flatten() {
                let q = e.path();
                if q.is_dir() {
                    walk(&q, root, out);
                } else {
                    out.push((q.strip_prefix(root).unwrap().to_string_lossy().into_owned(), std::fs::read(&q).unwrap()));
                }
            }
        }
        let mut v = Vec::new();
        walk(root, root, &mut v);
        v.sort();
        v
    }

    #[test]
    fn existing_files_in_the_new_data_folder_are_never_overwritten_and_a_clashing_world_is_imported_under_a_new_name() {
        let t = tempfile::tempdir().unwrap();
        let old = t.path().join("old");
        portable(&old);
        let data = t.path().join("data");
        w(&data.join("client-rust/saves/World1/level.dat"), b"NEWER");
        w(&data.join("launcher.json"), b"{\"build\":\"Rust\",\"mine\":true}");
        let rep = copy(&describe(&old).items, &data, &AtomicBool::new(false), &mut |_, _| {});
        assert!(rep.failed.is_empty(), "{:?}", rep.failed);
        let saves = data.join("client-rust/saves");
        assert_eq!(std::fs::read(saves.join("World1/level.dat")).unwrap(), b"NEWER");
        assert!(!saves.join("World1/region").exists(), "the existing world gets nothing from the old one");
        assert_eq!(std::fs::read(saves.join("World1 (imported)/level.dat")).unwrap(), b"level1");
        assert_eq!(std::fs::read(saves.join("World1 (imported)/region/r.0.0.mca")).unwrap().len(), 100);
        assert_eq!(rep.renamed_worlds, vec![("World1".to_string(), "World1 (imported)".to_string())]);
        assert_eq!(std::fs::read(data.join("launcher.json")).unwrap(), b"{\"build\":\"Rust\",\"mine\":true}");
        assert!(rep.skipped_existing >= 1);
        assert!(!std::fs::read_dir(&saves).unwrap().flatten().any(|e| e.file_name().to_string_lossy().ends_with(".importing")), "no temp folder is left");
    }

    #[test]
    fn two_old_folders_with_a_world_of_the_same_name_become_two_worlds_not_one_mixed_world() {
        let t = tempfile::tempdir().unwrap();
        let old = t.path().join("old");
        w(&old.join("mc-launcher.exe"), b"MZ");
        // the launcher's run folder and play.bat's game folder both have "New World", with different level.dat and different region files
        w(&old.join("run/client-rust/saves/New World/level.dat"), b"seedA");
        w(&old.join("run/client-rust/saves/New World/region/r.0.0.mca"), b"A00");
        w(&old.join("game/saves/New World/level.dat"), b"seedB");
        w(&old.join("game/saves/New World/region/r.0.0.mca"), b"B00");
        w(&old.join("game/saves/New World/region/r.1.0.mca"), b"B10");
        let data = t.path().join("data");
        let rep = copy(&describe(&old).items, &data, &AtomicBool::new(false), &mut |_, _| {});
        assert!(rep.failed.is_empty(), "{:?}", rep.failed);
        let saves = data.join("client-rust/saves");
        assert_eq!(std::fs::read(saves.join("New World/level.dat")).unwrap(), b"seedA");
        assert_eq!(std::fs::read(saves.join("New World/region/r.0.0.mca")).unwrap(), b"A00");
        assert!(!saves.join("New World/region/r.1.0.mca").exists(), "nothing of the other world is mixed in");
        assert_eq!(std::fs::read(saves.join("New World (imported)/level.dat")).unwrap(), b"seedB");
        assert_eq!(std::fs::read(saves.join("New World (imported)/region/r.0.0.mca")).unwrap(), b"B00");
        assert_eq!(std::fs::read(saves.join("New World (imported)/region/r.1.0.mca")).unwrap(), b"B10");
        // a third clash gets the next free name
        assert_eq!(free_world_name(&saves, "New World"), "New World (imported 2)");
    }

    #[test]
    fn unticked_items_are_not_copied_and_a_cancel_stops() {
        let t = tempfile::tempdir().unwrap();
        let old = t.path().join("old");
        portable(&old);
        let mut items = describe(&old).items;
        for i in &mut items {
            i.selected = i.label.starts_with("Server Manager servers");
        }
        let data = t.path().join("data");
        copy(&items, &data, &AtomicBool::new(false), &mut |_, _| {});
        assert!(data.join("servers/S1/world/level.dat").is_file() && !data.join("client-rust").exists());
        let data2 = t.path().join("data2");
        let rep = copy(&items, &data2, &AtomicBool::new(true), &mut |_, _| {});
        assert_eq!(rep.files_copied, 0);
        // nothing at all to import
        let empty = t.path().join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        assert!(describe(&empty).items.is_empty());
        assert!(!is_portable_install(&empty));
    }

    #[test]
    fn a_destination_that_climbs_out_of_data_is_refused() {
        let t = tempfile::tempdir().unwrap();
        w(&t.path().join("src/a.txt"), b"x");
        let it = Item { label: "x".into(), from: "x".into(), pairs: vec![(t.path().join("src"), PathBuf::from("../escaped"))], bytes: 1, selected: true };
        let rep = copy(&[it], &t.path().join("data"), &AtomicBool::new(false), &mut |_, _| {});
        assert_eq!(rep.failed.len(), 1);
        assert!(!t.path().join("escaped").exists());
    }

    #[test]
    fn the_setups_own_launcher_json_is_recognised_with_or_without_an_update_host() {
        assert!(is_initial_launcher_json(INITIAL_LAUNCHER_JSON));
        let with = initial_launcher_json(Some("192.168.1.5:25580"));
        assert!(is_initial_launcher_json(&with), "{with}");
        assert_eq!(initial_launcher_json(None), INITIAL_LAUNCHER_JSON);
        assert_eq!(initial_launcher_json(Some("bad\"host")), INITIAL_LAUNCHER_JSON, "nothing that needs escaping is written");
        assert!(!is_initial_launcher_json("{\"build\": \"Rust\", \"perf_layer\": true, \"fov\": 90}\n"));
        assert!(!is_initial_launcher_json("{\"build\": \"Rust\", \"perf_layer\": true, \"update_source\": \"\"}\n"));
    }
}
