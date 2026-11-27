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
use std::sync::{Mutex, OnceLock};
use std::time::{Instant, SystemTime};

use mc_settings::{Apply, Setting, Side, SETTINGS};

pub use mc_settings::file::{is_format2, opt_var, parse_bool, parse_file, FILE_NAME, GAME_MARKER, LEGACY_GRAPHICS_FILE};
#[cfg(test)]
pub use mc_settings::file::FORMAT_HEADER;
use mc_settings::file::{modified, old_name, write_atomic};

/// Whether `value` is the default of the registry row `setting` for a start with the Vulkan renderer (or not) in this build.
pub fn is_default(setting: &Setting, value: &str, vulkan: bool) -> bool {
    mc_settings::file::is_default(setting, value, vulkan, cfg!(feature = "perf-layer"))
}

/// Whether the file names the Vulkan renderer, and whether this build runs it (a build without the Vulkan renderer starts `gl`).
#[cfg(test)]
fn renderers(file: &HashMap<String, String>) -> (bool, bool) {
    mc_settings::file::renderers(file, cfg!(feature = "vulkan"))
}

// ---- the registry's lists -------------------------------------------------------------------------------------------------------------

/// The client keys that apply when the registry says `apply` (`Live`: at once; `NextWorld`: when the next world or server opens; `Restart`: after
/// the next start), in registry order.
pub fn keys_applying(apply: Apply) -> Vec<&'static str> {
    SETTINGS.iter().filter(|s| s.side != Side::Dedicated && s.apply == apply).map(|s| s.key).collect()
}

// ---- environment --------------------------------------------------------------------------------------------------------------------

/// The registry key an old environment variable name belongs to.
fn alias_key(name: &str) -> Option<&'static str> {
    static ALIASES: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    ALIASES
        .get_or_init(|| SETTINGS.iter().filter(|s| s.side != Side::Dedicated).flat_map(|s| s.env_aliases.iter().map(move |a| (*a, s.key))).collect())
        .get(name)
        .copied()
}

// ---- the store ----------------------------------------------------------------------------------------------------------------------

/// CLI-CPU-SMALL: counts every change of a store's words (an edit, the file read again, a store opened or installed). A reader that keeps a value
/// derived from the words (`lod_cfg::params`) takes it again only when this moved; read it BEFORE reading the words.
static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// The edit generation (see [`GENERATION`]).
pub fn generation() -> u64 {
    GENERATION.load(std::sync::atomic::Ordering::Acquire)
}

fn bump_generation() {
    GENERATION.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
}

/// The settings file as the game edits it: the `key=value` map of the file (so a key this build does not know survives), whether it changed since
/// it was written, and where it is. No path (a test, a library user): the edits last for the session only.
#[derive(Clone)]
pub struct Store {
    file: HashMap<String, String>,
    /// The map this store was made with (the file as the game opened it): what a row waiting for the next world or a restart is measured against.
    start: HashMap<String, String>,
    path: Option<PathBuf>,
    dirty: bool,
    /// The keys an edit touched: the environment variables of such a key no longer win over the file (the edit is newer).
    edited: HashSet<String>,
    /// The modification time of the file as this store read or wrote it last.
    stamp: Option<SystemTime>,
    /// The keys changed here and not written yet (LIVE-APPLY: a save over a file that changed on disk writes these over the disk's words).
    unsaved: HashSet<String>,
    /// The keys a save took over from a file that changed on disk meanwhile: the next [`Store::reload_if_changed`] reports them (the typed
    /// views follow them), as it would have had the file been re-read before the save.
    carried: Vec<String>,
}

impl Store {
    pub fn new(file: HashMap<String, String>, path: Option<PathBuf>) -> Store {
        Store { start: file.clone(), file, path, dirty: false, edited: HashSet::new(), stamp: None, unsaved: HashSet::new(), carried: Vec::new() }
    }

    /// The `key=value` map (lower-case keys, the words of the file).
    pub fn map(&self) -> &HashMap<String, String> {
        &self.file
    }

    /// The `key=value` map the store started with (the edits of this run left out).
    pub fn start_map(&self) -> &HashMap<String, String> {
        &self.start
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
        let key_copy = key.clone();
        let changed = match value {
            Some(v) => self.file.insert(key, v.to_string()).as_deref() != Some(v),
            None => self.file.remove(&key).is_some(),
        };
        self.dirty |= changed;
        if changed {
            self.unsaved.insert(key_copy);
        }
        bump_generation();
        changed || first
    }

    /// The word of `key` as the options read it: `MC_OPT_<KEY>` of `real` (silent for a key an edit touched), then the file (`None`: the default).
    pub fn effective(&self, key: &str, real: &dyn Fn(&str) -> Option<String>) -> Option<String> {
        if !self.edited.contains(key) {
            if let Some(v) = real(&opt_var(key)) {
                return Some(v);
            }
        }
        self.file.get(key).cloned()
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
        mc_settings::file::text_of(&self.file, cfg!(feature = "vulkan"), is_default)
    }

    /// Writes the file when the map changed and there is a path (a temporary file, then a rename, so the launcher never reads half a file).
    /// Ok(true): written.
    pub fn save(&mut self) -> std::io::Result<bool> {
        let Some(path) = self.path.clone() else { return Ok(false) };
        if !self.dirty {
            return Ok(false);
        }
        // (a file that changed on disk since this store read or wrote it, a launcher edit while an edit here was unsaved: the other keys keep
        // the disk's words, only the keys changed here are written over them)
        if modified(&path) != self.stamp {
            self.merge_disk(&path);
        }
        write_atomic(&path, &self.text())?;
        self.stamp = modified(&path);
        self.dirty = false;
        self.unsaved.clear();
        Ok(true)
    }

    /// Takes the words of the file on disk for every key not changed here since the last save (see [`Store::save`]); those keys are reported by the
    /// next [`Store::reload_if_changed`]. A file that is not format 2 or does not read changes nothing.
    fn merge_disk(&mut self, path: &Path) {
        let Ok(text) = std::fs::read_to_string(path) else { return };
        if !is_format2(&text) {
            return;
        }
        let mut new = parse_file(&text, &mut Vec::new());
        let mut taken: Vec<String> = self.file.keys().chain(new.keys()).filter(|k| !self.unsaved.contains(*k) && self.file.get(*k) != new.get(*k)).cloned().collect::<HashSet<_>>().into_iter().collect();
        taken.sort();
        for k in &self.unsaved {
            match self.file.get(k) {
                Some(v) => new.insert(k.clone(), v.clone()),
                None => new.remove(k),
            };
        }
        self.edited.extend(taken.iter().cloned());
        self.carried.extend(taken);
        self.file = new;
        bump_generation();
    }

    /// Takes the file over when its modification time is not the one this store wrote or read (a launcher edit during play). Returns the keys whose
    /// word changed (an absent key is the default); they count as edited. Nothing while the store holds an edit that is not written yet.
    pub fn reload_if_changed(&mut self) -> Vec<String> {
        let Some(path) = self.path.clone() else { return Vec::new() };
        let stamp = modified(&path);
        if stamp == self.stamp || self.dirty {
            return std::mem::take(&mut self.carried);
        }
        self.stamp = stamp;
        let Ok(text) = std::fs::read_to_string(&path) else { return Vec::new() };
        if !is_format2(&text) {
            return Vec::new();
        }
        let new = parse_file(&text, &mut Vec::new());
        let mut changed: Vec<String> = self.file.keys().chain(new.keys()).filter(|k| self.file.get(*k) != new.get(*k)).cloned().collect::<HashSet<_>>().into_iter().collect();
        changed.extend(std::mem::take(&mut self.carried));
        changed.sort();
        changed.dedup();
        self.edited.extend(changed.iter().cloned());
        self.file = new;
        bump_generation();
        changed
    }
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

/// The one-time value migrations ([`mc_settings::file::migrate`]: Early-Z Terrain back to `auto`) on the store, written at once when they ran.
/// Called once per start after [`open`]; a file that already carries the marker is left alone, so a later choice sticks.
pub fn migrate_once(store: &mut Store) -> bool {
    if !mc_settings::file::migrate(&mut store.file) {
        return false;
    }
    store.dirty = true;
    store.unsaved.insert("vk_solid_split".to_string());
    store.unsaved.insert(mc_settings::file::MIGRATION_KEY.to_string());
    if let Err(e) = store.save() {
        eprintln!("[client] settings: cannot write {FILE_NAME}: {e}");
    }
    true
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

#[cfg(not(test))]
static STORE: Mutex<Option<Store>> = Mutex::new(None);
// Test builds: the store of each test thread. The tests run in one process on parallel threads; a store shared by the process let one test's
// `install` (or its lazy open) replace the store another test was writing to, so its edits went to a store with no file.
#[cfg(test)]
thread_local! {
    static STORE: std::cell::RefCell<Option<Store>> = const { std::cell::RefCell::new(None) };
}

/// Runs `f` on the store slot of this process (a test: of this thread).
fn slot<R>(f: impl FnOnce(&mut Option<Store>) -> R) -> R {
    #[cfg(not(test))]
    {
        let mut g = STORE.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut g)
    }
    #[cfg(test)]
    STORE.with(|s| f(&mut s.borrow_mut()))
}

/// Opens the store of this start (once; the later calls change nothing): the file of [`path_from`], with today's files migrated.
pub fn init(game_dir: &Path, args: &[String]) {
    slot(|g| {
        if g.is_some() {
            return;
        }
        let (mut store, opened) = open(&path_from(game_dir, args), &legacy_graphics_paths(game_dir, args, std::env::var("MC_GRAPHICS").ok().as_deref()));
        migrate_once(&mut store);
        if let Opened::Migrated(kept) = opened {
            eprintln!("[client] settings: today's files read once and {FILE_NAME} (format 2) written; kept: {kept:?}");
        }
        *g = Some(store);
        bump_generation();
    });
}

/// The store; a run that never called [`init`] (a test, a tool) gets one with no file: the environment only, nothing written. `MC_GRAPHICS` still
/// names a graphics file of format 1 there, read and never written.
pub fn with<R>(f: impl FnOnce(&mut Store) -> R) -> R {
    slot(|g| {
        let store = g.get_or_insert_with(|| {
            let mut file = HashMap::new();
            if let Some(text) = std::env::var("MC_GRAPHICS").ok().filter(|p| !p.is_empty()).and_then(|p| std::fs::read_to_string(p).ok()) {
                file = parse_file(&text, &mut Vec::new());
            }
            bump_generation();
            Store::new(file, None)
        });
        f(store)
    })
}

/// Replaces the store (a test).
#[cfg(test)]
pub fn install(store: Store) {
    slot(|g| *g = Some(store));
    bump_generation();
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
#[cfg(test)]
pub fn value(key: &str) -> Option<String> {
    with(|s| s.get(key).map(str::to_string))
}

/// The F3 day counter (`f3_day_counter`, on by default; no typed view): the modern debug screen's day is the days played (time with a player online).
pub fn f3_day_counter() -> bool {
    with(|s| s.effective("f3_day_counter", &|name| std::env::var(name).ok())).and_then(|v| parse_bool(&v)).unwrap_or(true)
}

/// TAB-PING: the player list's ping numbers (`tab_ping_number`, on by default; no typed view, like `option_hints`).
pub fn tab_ping_number() -> bool {
    with(|s| s.effective("tab_ping_number", &|name| std::env::var(name).ok())).and_then(|v| parse_bool(&v)).unwrap_or(true)
}

/// SRV-UPDATE: joining a server that needs a newer build offers its update (`update_from_servers`, on by default; no typed view, like `option_hints`).
pub fn update_from_servers() -> bool {
    with(|s| s.effective("update_from_servers", &|name| std::env::var(name).ok())).and_then(|v| parse_bool(&v)).unwrap_or(true)
}

/// RENDER-FIX-BD (F1): a lost graphics device relaunches the game into the same world or server (`relaunch_after_gpu_reset`, on by default; no typed view).
pub fn relaunch_after_gpu_reset() -> bool {
    with(|s| s.effective("relaunch_after_gpu_reset", &|name| std::env::var(name).ok())).and_then(|v| parse_bool(&v)).unwrap_or(true)
}

/// SRV-UPDATE-2: a join that finds an update starts the download at once, without the prompt (`update_auto`, off by default; no typed view).
pub fn update_auto() -> bool {
    with(|s| s.effective("update_auto", &|name| std::env::var(name).ok())).and_then(|v| parse_bool(&v)).unwrap_or(false)
}

/// Option Hints (the screens of `settings_screens.rs` read it; off by default): the registry key `option_hints` has no typed view. `MC_OPT_OPTION_HINTS` wins
/// over the file until the key is edited in the game.
pub fn option_hints() -> bool {
    with(|s| s.effective("option_hints", &|name| std::env::var(name).ok())).and_then(|v| parse_bool(&v)).unwrap_or(false)
}

/// A boolean key as the file (or `MC_OPT_<KEY>`) says it; `None`: the key is not set (it has its default) or is no boolean. The Backports switches
/// have no typed view, so the game reads them here.
pub fn bool_value(key: &str) -> Option<bool> {
    with(|s| s.effective(key, &|name| std::env::var(name).ok())).and_then(|v| parse_bool(&v))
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
