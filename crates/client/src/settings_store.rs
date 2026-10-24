//! SET-2: the one store of the non-vanilla client settings (`docs/decisions/pending/settings-organization.md`, 3a/3c/3d).
//!
//! **One file**: `<game dir>/rust-extensions.txt`, format 2: the header [`FORMAT_HEADER`], `# [Page]` comment lines, the keys of the `mc-settings`
//! registry in registry order, **only the keys whose value differs from the default** (so a default that changes later reaches a player who never
//! touched the key), and the keys this build does not know at the end. The typed views [`crate::gfx_options::GfxOptions`] and
//! [`crate::ext_options::ExtOptions`] are built from the store's map (`gfx_options::resolve`, `ext_options::resolve`), so the ~40 modules that
//! read them are unchanged.
//!
//! Where a value comes from at start, highest first: `MC_OPT_<KEY>` (a test / bench override, never written back), the key's old environment
//! variable (the registry's `env_aliases`: `MC_GFX_<KEY>`, `MC_CTRL_SPRINT`, ...) and, for the extension keys, the launcher's flags, then the file,
//! then the default. A key the player edits in the game leaves the environment's rule: the edit is newer.
//!
//! **Migration (3d, the game's side)**: the first start that finds no format-2 header reads today's files - `rust-graphics.txt` (the launcher's
//! `--graphics <path>` / `MC_GRAPHICS` name it too) and the old `rust-extensions.txt` - with the files the game wrote winning over the launcher's,
//! drops every value equal to its default and writes format 2. The old `rust-extensions.txt` is copied to `rust-extensions.txt.old`, each
//! `rust-graphics.txt` is renamed `.old`; nothing is deleted. The zoom key binding stays in `options.txt` (decision 5b.3: it stays in Controls, the
//! registry has only the `zoom_key` switch), so step 3 of the design has nothing to move.
//!
//! The file is re-read when its modification time changes (`poll`, once a second); the keys that differ are applied as the in-game edits are.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Instant, SystemTime};

use mc_settings::{Apply, Control, Setting, Side, SETTINGS};

/// The file in the game folder.
pub const FILE_NAME: &str = "rust-extensions.txt";
/// The graphics file of format 1 (the launcher's and the game's).
pub const LEGACY_GRAPHICS_FILE: &str = "rust-graphics.txt";
/// The first line of a format-2 file.
pub const FORMAT_HEADER: &str = "# Rust client extensions (format 2)";
/// The first line of a format-1 file the game wrote (`launcher::game::GAME_MARKER` is the same text): such a file holds the newest values.
pub const GAME_MARKER: &str = "# written by the game";

// ---- text ---------------------------------------------------------------------------------------------------------------------------

/// A boolean value: `on` / `off`, `true` / `false`, `1` / `0`, `yes` / `no`, any case.
pub fn parse_bool(v: &str) -> Option<bool> {
    match v.trim().to_ascii_lowercase().as_str() {
        "on" | "true" | "1" | "yes" => Some(true),
        "off" | "false" | "0" | "no" => Some(false),
        _ => None,
    }
}

/// The `key=value` lines of a file: keys lower-cased, values trimmed, blank lines and `#` comments skipped, the last duplicate wins. A line
/// without `=` is reported (as a warning).
pub fn parse_file(text: &str, warnings: &mut Vec<String>) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        match line.split_once('=') {
            Some((k, v)) => {
                map.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
            }
            None => warnings.push(format!("the line '{line}' is not key=value")),
        }
    }
    map
}

/// Whether `text` is a format-2 file (its first non-blank line is the header).
pub fn is_format2(text: &str) -> bool {
    text.lines().map(str::trim).find(|l| !l.is_empty()).is_some_and(|l| l.starts_with(FORMAT_HEADER))
}

/// The number a slider value stands for (`50`, `50%`, `4x`, `1.50`).
fn number(v: &str) -> Option<f64> {
    v.trim().trim_end_matches(['%', 'x']).trim().parse().ok()
}

/// Whether two words of `setting`'s file are the same value (`on` and `true`, `1.0` and `1`).
fn same_value(setting: &Setting, a: &str, b: &str) -> bool {
    let words = a.trim().eq_ignore_ascii_case(b.trim());
    match setting.control {
        Control::Toggle => matches!((parse_bool(a), parse_bool(b)), (Some(x), Some(y)) if x == y) || words,
        Control::Slider { .. } => matches!((number(a), number(b)), (Some(x), Some(y)) if x == y) || words,
        Control::Choice(_) | Control::FogCurve => words,
    }
}

/// Whether `value` is the default of the registry row `setting` for a start with the Vulkan renderer (or not) in this build.
pub fn is_default(setting: &Setting, value: &str, vulkan: bool) -> bool {
    setting.default_value(vulkan, cfg!(feature = "perf-layer")).is_some_and(|d| same_value(setting, value, d))
}

/// Whether the file names the Vulkan renderer (the defaults of `rod_fix` and `lazy_animation` follow the renderer), and whether this build runs it
/// (what `gfx_options::resolve` makes of the word: a build without the Vulkan renderer starts `gl`).
fn renderers(file: &HashMap<String, String>) -> (bool, bool) {
    let named = file.get("renderer").is_some_and(|v| v.trim().eq_ignore_ascii_case("vulkan"));
    (named, named && cfg!(feature = "vulkan"))
}

// ---- the registry's lists -------------------------------------------------------------------------------------------------------------

/// The client keys that apply when the registry says `apply` (`Live`: at once; `NextWorld`: when the next world or server opens; `Restart`: after
/// the next start), in registry order.
pub fn keys_applying(apply: Apply) -> Vec<&'static str> {
    SETTINGS.iter().filter(|s| s.side != Side::Dedicated && s.apply == apply).map(|s| s.key).collect()
}

// ---- environment --------------------------------------------------------------------------------------------------------------------

/// The name of the override variable of a key: `MC_OPT_CTRL_SPRINT`.
pub fn opt_var(key: &str) -> String {
    format!("MC_OPT_{}", key.to_ascii_uppercase())
}

/// The registry key an old environment variable name belongs to.
fn alias_key(name: &str) -> Option<&'static str> {
    static ALIASES: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    ALIASES
        .get_or_init(|| SETTINGS.iter().filter(|s| s.side != Side::Dedicated).flat_map(|s| s.env_aliases.iter().map(move |a| (*a, s.key))).collect())
        .get(name)
        .copied()
}

// ---- the store ----------------------------------------------------------------------------------------------------------------------

/// The settings file as the game edits it: the `key=value` map of the file (so a key this build does not know survives), whether it changed since
/// it was written, and where it is. No path (a test, a library user): the edits last for the session only.
#[derive(Clone)]
pub struct Store {
    file: HashMap<String, String>,
    path: Option<PathBuf>,
    dirty: bool,
    /// The keys an edit touched: the environment variables of such a key no longer win over the file (the edit is newer).
    edited: HashSet<String>,
    /// The modification time of the file as this store read or wrote it last.
    stamp: Option<SystemTime>,
}

impl Store {
    pub fn new(file: HashMap<String, String>, path: Option<PathBuf>) -> Store {
        Store { file, path, dirty: false, edited: HashSet::new(), stamp: None }
    }

    /// The `key=value` map (lower-case keys, the words of the file).
    pub fn map(&self) -> &HashMap<String, String> {
        &self.file
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.file.get(key).map(String::as_str)
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Whether the map differs from the file on disk.
    #[cfg(test)]
    pub fn dirty(&self) -> bool {
        self.dirty
    }

    /// Sets a key (`None`: removes it). True when that changed the options: the map, or an environment variable that no longer wins.
    pub fn set(&mut self, key: &str, value: Option<&str>) -> bool {
        let key = key.trim().to_ascii_lowercase();
        let first = self.edited.insert(key.clone());
        let changed = match value {
            Some(v) => self.file.insert(key, v.to_string()).as_deref() != Some(v),
            None => self.file.remove(&key).is_some(),
        };
        self.dirty |= changed;
        changed || first
    }

    /// The environment `real` as the typed views read it: the names they ask for are the old variables of the registry; `MC_OPT_<KEY>` of the key
    /// answers first; both are silent for a key an edit touched.
    pub fn env<'a>(&'a self, real: &'a dyn Fn(&str) -> Option<String>) -> impl Fn(&str) -> Option<String> + 'a {
        move |name: &str| match alias_key(name) {
            Some(key) if self.edited.contains(key) => None,
            Some(key) => real(&opt_var(key)).or_else(|| real(name)),
            None => real(name),
        }
    }

    /// The text of the file: the header, the keys of the registry that differ from their default in registry order (a `# [Page]` line where the
    /// page changes), then the keys the registry does not know, sorted.
    pub fn text(&self) -> String {
        self.text_with(&|s, v, vulkan| is_default(s, v, vulkan))
    }

    /// [`Store::text`] with another rule for what is a default (a test of a changed default).
    pub fn text_with(&self, is_default: &dyn Fn(&Setting, &str, bool) -> bool) -> String {
        // (a value is a default only if it is one for the renderer the file names and for the one this build runs: a file that names Vulkan keeps
        // its `rod_fix=on` in a build without Vulkan, where the same word is not the default)
        let (named, runs) = renderers(&self.file);
        let mut out = format!("{FORMAT_HEADER}\n# only the values that differ from the defaults are listed; a key left out has its default\n");
        let mut page = None;
        let mut known: HashSet<&str> = HashSet::new();
        for s in SETTINGS.iter().filter(|s| s.side != Side::Dedicated) {
            known.insert(s.key);
            let Some(v) = self.file.get(s.key) else { continue };
            if is_default(s, v, named) && (named == runs || is_default(s, v, runs)) {
                continue;
            }
            if page != Some(s.page) {
                page = Some(s.page);
                out.push_str(&format!("# [{}]\n", mc_settings::page(s.page).title));
            }
            out.push_str(&format!("{}={v}\n", s.key));
        }
        let mut rest: Vec<&String> = self.file.keys().filter(|k| !known.contains(k.as_str())).collect();
        rest.sort();
        for k in rest {
            out.push_str(&format!("{k}={}\n", self.file[k]));
        }
        out
    }

    /// Writes the file when the map changed and there is a path (a temporary file, then a rename, so the launcher never reads half a file).
    /// Ok(true): written.
    pub fn save(&mut self) -> std::io::Result<bool> {
        let Some(path) = self.path.clone() else { return Ok(false) };
        if !self.dirty {
            return Ok(false);
        }
        write_atomic(&path, &self.text())?;
        self.stamp = modified(&path);
        self.dirty = false;
        Ok(true)
    }

    /// Takes the file over when its modification time is not the one this store wrote or read (a launcher edit during play). Returns the keys whose
    /// word changed (an absent key is the default); they count as edited. Nothing while the store holds an edit that is not written yet.
    pub fn reload_if_changed(&mut self) -> Vec<String> {
        let Some(path) = self.path.clone() else { return Vec::new() };
        let stamp = modified(&path);
        if stamp == self.stamp || self.dirty {
            return Vec::new();
        }
        self.stamp = stamp;
        let Ok(text) = std::fs::read_to_string(&path) else { return Vec::new() };
        if !is_format2(&text) {
            return Vec::new();
        }
        let new = parse_file(&text, &mut Vec::new());
        let mut changed: Vec<String> = self.file.keys().chain(new.keys()).filter(|k| self.file.get(*k) != new.get(*k)).cloned().collect::<HashSet<_>>().into_iter().collect();
        changed.sort();
        self.edited.extend(changed.iter().cloned());
        self.file = new;
        changed
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("txt.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

// ---- opening and migrating -----------------------------------------------------------------------------------------------------------

/// What opening the files found.
#[derive(Debug, PartialEq, Eq)]
pub enum Opened {
    /// A format-2 file, or no file at all.
    Plain,
    /// Today's files were read and format 2 written; these old files were kept as `.old`.
    Migrated(Vec<PathBuf>),
}

/// `<path>.old`
fn old_name(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(".old");
    PathBuf::from(s)
}

/// Opens the store of `path` (`rust-extensions.txt`), migrating today's files when it has no format-2 header: `legacy_graphics` are the places a
/// `rust-graphics.txt` can be (the existing ones are read; each is renamed `.old` afterwards). Warnings go to stderr.
pub fn open(path: &Path, legacy_graphics: &[PathBuf]) -> (Store, Opened) {
    let mut warnings = Vec::new();
    let text = match std::fs::read_to_string(path) {
        Ok(t) => Some(t),
        Err(e) => {
            if path.exists() {
                warnings.push(format!("{}: {e}", path.display()));
            }
            None
        }
    };
    let mut store;
    let opened;
    if text.as_deref().is_some_and(is_format2) {
        store = Store::new(parse_file(text.as_deref().unwrap_or_default(), &mut warnings), Some(path.to_path_buf()));
        store.stamp = modified(path);
        opened = Opened::Plain;
    } else {
        // (the launcher's files first, then the files the game wrote over them: the newest values win)
        let mut sources: Vec<(PathBuf, String)> = Vec::new();
        let mut seen: Vec<PathBuf> = Vec::new();
        for g in legacy_graphics {
            let key = std::fs::canonicalize(g).unwrap_or_else(|_| g.clone());
            if seen.contains(&key) {
                continue;
            }
            seen.push(key);
            match std::fs::read_to_string(g) {
                Ok(t) => sources.push((g.clone(), t)),
                Err(e) => {
                    if g.exists() {
                        warnings.push(format!("{}: {e}", g.display()));
                    }
                }
            }
        }
        let had_extensions = text.is_some();
        if let Some(t) = &text {
            sources.push((path.to_path_buf(), t.clone()));
        }
        sources.sort_by_key(|(_, t)| t.starts_with(GAME_MARKER));
        let mut file = HashMap::new();
        for (_, t) in &sources {
            file.extend(parse_file(t, &mut warnings));
        }
        store = Store::new(file, Some(path.to_path_buf()));
        if sources.is_empty() {
            opened = Opened::Plain;
        } else {
            // (never delete: format 2 goes over `rust-extensions.txt` only after its format-1 text is kept next to it)
            let mut kept = Vec::new();
            if had_extensions {
                let old = old_name(path);
                match std::fs::write(&old, text.as_deref().unwrap_or_default()) {
                    Ok(()) => kept.push(old),
                    Err(e) => warnings.push(format!("{}: {e}", old.display())),
                }
            }
            store.dirty = true;
            match store.save() {
                Ok(_) => {
                    for (p, _) in sources.iter().filter(|(p, _)| p != path) {
                        let old = old_name(p);
                        let _ = std::fs::remove_file(&old);
                        match std::fs::rename(p, &old) {
                            Ok(()) => kept.push(old),
                            Err(e) => warnings.push(format!("{}: {e}", p.display())),
                        }
                    }
                }
                Err(e) => warnings.push(format!("cannot write {}: {e}", path.display())),
            }
            opened = Opened::Migrated(kept);
        }
    }
    for w in warnings {
        eprintln!("[client] settings: {w}");
    }
    (store, opened)
}

/// The places of a graphics file of format 1: `--graphics <path>`, `MC_GRAPHICS`, `<game dir>/rust-graphics.txt`.
pub fn legacy_graphics_paths(game_dir: &Path, args: &[String], env: Option<&str>) -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(p) = args.iter().position(|a| a == "--graphics").and_then(|i| args.get(i + 1)) {
        v.push(PathBuf::from(p));
    }
    if let Some(p) = env.filter(|p| !p.is_empty()) {
        v.push(PathBuf::from(p));
    }
    v.push(game_dir.join(LEGACY_GRAPHICS_FILE));
    v
}

/// The file the store is: `--extensions <path>` or `<game dir>/rust-extensions.txt`.
pub fn path_from(game_dir: &Path, args: &[String]) -> PathBuf {
    args.iter().position(|a| a == "--extensions").and_then(|i| args.get(i + 1)).map(PathBuf::from).unwrap_or_else(|| game_dir.join(FILE_NAME))
}

// ---- the process-wide store -------------------------------------------------------------------------------------------------------

static STORE: Mutex<Option<Store>> = Mutex::new(None);

fn lock() -> MutexGuard<'static, Option<Store>> {
    STORE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Opens the store of this start (once; the later calls change nothing): the file of [`path_from`], with today's files migrated.
pub fn init(game_dir: &Path, args: &[String]) {
    let mut g = lock();
    if g.is_some() {
        return;
    }
    let (store, opened) = open(&path_from(game_dir, args), &legacy_graphics_paths(game_dir, args, std::env::var("MC_GRAPHICS").ok().as_deref()));
    if let Opened::Migrated(kept) = opened {
        eprintln!("[client] settings: today's files read once and {FILE_NAME} (format 2) written; kept: {kept:?}");
    }
    *g = Some(store);
}

/// The store; a run that never called [`init`] (a test, a tool) gets one with no file: the environment only, nothing written. `MC_GRAPHICS` still
/// names a graphics file of format 1 there, read and never written.
pub fn with<R>(f: impl FnOnce(&mut Store) -> R) -> R {
    let mut g = lock();
    let store = g.get_or_insert_with(|| {
        let mut file = HashMap::new();
        if let Some(text) = std::env::var("MC_GRAPHICS").ok().filter(|p| !p.is_empty()).and_then(|p| std::fs::read_to_string(p).ok()) {
            file = parse_file(&text, &mut Vec::new());
        }
        Store::new(file, None)
    });
    f(store)
}

/// Replaces the store (a test).
#[cfg(test)]
pub fn install(store: Store) {
    *lock() = Some(store);
}

/// Whether there is a file the edits are written to.
pub fn has_file() -> bool {
    with(|s| s.path().is_some())
}

/// Writes the file if an edit changed it.
pub fn save_if_dirty() {
    if let Err(e) = with(|s| s.save()) {
        eprintln!("[client] settings: cannot write {FILE_NAME}: {e}");
    }
}

/// The word of a key in the file (`None`: the key has its default).
#[cfg_attr(not(test), allow(dead_code))] // (SET-3's screens read it)
pub fn value(key: &str) -> Option<String> {
    with(|s| s.get(key).map(str::to_string))
}

/// Option Hints (SET-3 reads it; off by default): the registry key `option_hints` has no typed view.
#[cfg_attr(not(test), allow(dead_code))] // (SET-3's screens read it)
pub fn option_hints() -> bool {
    value("option_hints").and_then(|v| parse_bool(&v)).unwrap_or(false)
}

/// Looks at the file's modification time (at most once a second) and applies what a launcher edit changed: the keys that differ go through the
/// typed views as the in-game edits do (the live ones take effect at once; the ones for the next world or a restart wait as they do for an edit).
pub fn poll() {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|t| t.elapsed().as_secs_f32() < 1.0) {
            return;
        }
        *last = Some(Instant::now());
    }
    if !has_file() {
        return;
    }
    let changed = with(|s| s.reload_if_changed());
    if changed.is_empty() {
        return;
    }
    eprintln!("[client] settings: {FILE_NAME} changed on disk: {}", changed.join(", "));
    crate::gfx_options::reapply();
    crate::ext_options::reapply(&changed);
}

#[cfg(test)]
#[path = "settings_store_tests.rs"]
mod tests;
