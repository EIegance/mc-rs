//! The launcher's end of the one settings file (SET-5): the game folder's `rust-extensions.txt`, format 2 (`mc_settings::file`), which the game edits
//! too. The launcher reads it and writes it (at once, on every edit: a temporary file, then a rename), and reads it again when its modification time
//! changes, so a value changed in the game shows here and the other way round. Only the values that differ from the defaults are written; the keys
//! this build of the launcher does not know are kept. Nothing else carries an option to the game (`--extensions <path>` is the only thing the launch
//! command says about them).
//!
//! **Migration** (`open`): the first start that finds no format-2 header reads what the launcher kept before (`legacy.rs`), writes format 2 and keeps
//! the old files as `.old`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use mc_settings::file::{self, is_format2, modified, old_name, parse_bool, parse_file, write_atomic, FILE_NAME, LEGACY_GRAPHICS_FILE};
use mc_settings::Setting;

use crate::build_features::BuildFeatures;
use crate::legacy;

/// What opening the file found.
#[derive(Debug, PartialEq, Eq)]
pub enum Opened {
    /// A format-2 file, or nothing to migrate.
    Plain,
    /// Today's files were read and format 2 written; these old files were kept as `.old`. `launcher.json` may drop its copy now.
    Migrated(Vec<PathBuf>),
}

pub struct ExtStore {
    path: PathBuf,
    /// The `key=value` words of the file.
    map: HashMap<String, String>,
    /// The modification time of the file as this store read or wrote it last.
    stamp: Option<SystemTime>,
    /// What the client of the build list was built with.
    pub build: BuildFeatures,
    /// The last thing that could not be read or written.
    pub error: Option<String>,
}

impl ExtStore {
    /// An empty store of `path` (a test).
    pub fn new(path: PathBuf, map: HashMap<String, String>, build: BuildFeatures) -> ExtStore {
        ExtStore { path, map, stamp: None, build, error: None }
    }

    /// Opens `<game dir>/rust-extensions.txt`. `launcher_json` is the parsed `run/launcher.json` (its copy of the options is a migration source).
    pub fn open(game_dir: &Path, launcher_json: Option<&serde_json::Value>, build: BuildFeatures) -> (ExtStore, Opened) {
        let path = game_dir.join(FILE_NAME);
        let graphics = game_dir.join(LEGACY_GRAPHICS_FILE);
        let mut store = ExtStore::new(path.clone(), HashMap::new(), build);
        let text = read(&path, &mut store.error);
        if text.as_deref().is_some_and(is_format2) {
            store.map = parse_file(text.as_deref().unwrap_or_default(), &mut Vec::new());
            store.stamp = modified(&path);
            return (store, Opened::Plain);
        }
        // the files of format 1, the launcher's first, then (below) the launcher.json copy, then the files the game wrote over them: the newest win
        let mut files: Vec<(PathBuf, String)> = Vec::new();
        if let Some(t) = read(&graphics, &mut store.error) {
            files.push((graphics, t));
        }
        if let Some(t) = &text {
            files.push((path.clone(), t.clone()));
        }
        if files.is_empty() && launcher_json.is_none() {
            return (store, Opened::Plain);
        }
        let mut map: HashMap<String, String> = HashMap::new();
        for (_, t) in files.iter().filter(|(_, t)| !legacy::is_game_written(t)) {
            map.extend(parse_file(t, &mut Vec::new()));
        }
        if let Some(json) = launcher_json {
            map.extend(legacy::launcher_json_values(json));
        }
        for (_, t) in files.iter().filter(|(_, t)| legacy::is_game_written(t)) {
            map.extend(parse_file(t, &mut Vec::new()));
        }
        store.map = map;
        store.normalize();
        // (never delete: the format-1 text of `rust-extensions.txt` is kept next to it before format 2 goes over it)
        let mut kept = Vec::new();
        if let Some(t) = &text {
            let old = old_name(&path);
            match std::fs::write(&old, t) {
                Ok(()) => kept.push(old),
                Err(e) => store.error = Some(format!("{}: {e}", old.display())),
            }
        }
        if store.error.is_none() && store.save() {
            for (p, _) in files.iter().filter(|(p, _)| *p != path) {
                let old = old_name(p);
                let _ = std::fs::remove_file(&old);
                match std::fs::rename(p, &old) {
                    Ok(()) => kept.push(old),
                    Err(e) => store.error = Some(format!("{}: {e}", p.display())),
                }
            }
        }
        // (a migration that could not be written leaves launcher.json as it is: the next start tries again)
        let opened = if store.error.is_none() { Opened::Migrated(kept) } else { Opened::Plain };
        (store, opened)
    }

    /// The one-time value migrations (`mc_settings::file::migrate`: Early-Z Terrain back to `auto`), written at once when they ran. True: ran.
    pub fn migrate_once(&mut self) -> bool {
        if !file::migrate(&mut self.map) {
            return false;
        }
        self.normalize();
        self.save();
        true
    }

    /// What the client of the build list was built with arrived: the defaults that follow the build are known now, so the file lists no more than it must.
    pub fn set_build(&mut self, build: BuildFeatures) {
        self.build = build;
        let before = self.map.clone();
        self.normalize();
        if self.map != before {
            self.save();
        }
    }

    /// The word of a key in the file (`None`: the key has its default).
    #[cfg(test)]
    pub fn get(&self, key: &str) -> Option<&str> {
        self.map.get(key).map(String::as_str)
    }

    /// The rule for what is a default: one for the renderer the file names, and for every build the client may be (the performance layer on and
    /// off while the build is unknown).
    fn is_default(&self) -> impl Fn(&Setting, &str, bool) -> bool {
        let builds: Vec<bool> = if self.build.found { vec![self.build.perf_layer] } else { vec![true, false] };
        move |s, v, vulkan| builds.iter().all(|&perf| file::is_default(s, v, vulkan, perf))
    }

    /// The text of the file.
    pub fn text(&self) -> String {
        file::text_of(&self.map, self.build.vulkan, &self.is_default())
    }

    /// Drops the values that equal their default (the file lists only the others).
    fn normalize(&mut self) {
        self.map = parse_file(&self.text(), &mut Vec::new());
    }

    /// Whether the renderer is Vulkan: the file names it and the client has it.
    pub fn vulkan(&self) -> bool {
        file::renderers(&self.map, self.build.vulkan).1
    }

    /// The value a row shows: the file's word, else the default (for the file's renderer; the performance layer on when the build is unknown).
    /// `None`: the key is absent and has no default (Render Distance, Max FPS: the game's own option decides).
    pub fn effective(&self, s: &Setting) -> Option<String> {
        if let Some(v) = self.map.get(s.key) {
            return Some(v.clone());
        }
        // (VULKAN-DEFAULT: a file that names no renderer has Vulkan; a client found without it starts OpenGL, so the defaults and the Renderer row say gl)
        let vulkan_client = self.build.vulkan || !self.build.found;
        let runs_vulkan = file::renderers(&self.map, vulkan_client).1;
        if s.key == "renderer" {
            return Some(if runs_vulkan { "vulkan" } else { "gl" }.to_string());
        }
        s.default_value(runs_vulkan, if self.build.found { self.build.perf_layer } else { true }).map(str::to_string)
    }

    /// Whether a toggle key is on (its word, else its default).
    pub fn is_on(&self, key: &str) -> bool {
        mc_settings::setting(key).and_then(|s| self.effective(s)).and_then(|v| parse_bool(&v)).unwrap_or(false)
    }

    /// Option Hints: the hover texts.
    pub fn option_hints(&self) -> bool {
        self.map.get("option_hints").and_then(|v| parse_bool(v)).unwrap_or(false)
    }

    /// Sets a key (`None`: removes it, back to the default) and writes the file. True when that changed anything.
    pub fn set(&mut self, key: &str, value: Option<&str>) -> bool {
        self.reload_if_changed();
        let before = self.map.clone();
        match value {
            Some(v) => {
                self.map.insert(key.to_string(), v.to_string());
            }
            None => {
                self.map.remove(key);
            }
        }
        self.normalize();
        if self.map == before {
            return false;
        }
        self.save();
        true
    }

    /// Removes these keys (a page's Defaults) and writes the file.
    pub fn reset(&mut self, keys: &[&str]) -> bool {
        self.reload_if_changed();
        let before = self.map.clone();
        for k in keys {
            self.map.remove(*k);
        }
        self.normalize();
        if self.map == before {
            return false;
        }
        self.save();
        true
    }

    /// Writes the file (a temporary file, then a rename, so the game never reads half of it). True when it is written.
    fn save(&mut self) -> bool {
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        match write_atomic(&self.path, &self.text()) {
            Ok(()) => {
                self.stamp = modified(&self.path);
                self.error = None;
                true
            }
            Err(e) => {
                self.error = Some(format!("cannot write {}: {e}", self.path.display()));
                false
            }
        }
    }

    /// Takes the file over when its modification time is not the one this store wrote or read (an edit in the game). True when a value changed.
    pub fn reload_if_changed(&mut self) -> bool {
        let stamp = modified(&self.path);
        if stamp == self.stamp {
            return false;
        }
        self.stamp = stamp;
        let new = match std::fs::read_to_string(&self.path) {
            Ok(t) if is_format2(&t) => parse_file(&t, &mut Vec::new()),
            Ok(_) => return false,
            // (the file is gone: every key has its default)
            Err(_) if stamp.is_none() => HashMap::new(),
            Err(_) => return false,
        };
        let changed = new != self.map;
        self.map = new;
        changed
    }
}

/// The text of a file, or none (an unreadable file that exists is reported in `error`).
fn read(path: &Path, error: &mut Option<String>) -> Option<String> {
    match std::fs::read_to_string(path) {
        Ok(t) => Some(t),
        Err(e) => {
            if path.exists() {
                *error = Some(format!("{}: {e}", path.display()));
            }
            None
        }
    }
}
