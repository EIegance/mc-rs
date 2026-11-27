//! A world's content folder (ST-3):
//!
//! ```text
//! <world>/content/
//!   packs/10-villages-plus.mcsp     the packs this world uses, applied in file name order (a later pack wins on the same id)
//!   packs/20-deep-mobs.mcsp
//!   lock.json                       per pack: name, id, sha256, version, enabled; the ids this world gave the content ([`crate::lock`])
//!   backups/0001-<reason>/          the lock and packs as they were before a change (undo = [`restore_latest`])
//! ```
//!
//! A world without the folder has no content: [`open`] gives `None` and nothing else in the game looks at packs (the vanilla code path).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use mc_worldgen_config::canonical::sha256_hex;
use mc_worldgen_config::pack::{self as wg, ImportPlan};
use mc_worldgen_config::BiomeRegistry;

use crate::lock::{Lock, PackRecord};
use crate::pack::{self, ContentPack, PackError, Summary};

/// The folder inside a world.
pub const FOLDER: &str = "content";
/// The most backups kept.
pub const MAX_BACKUPS: usize = 10;
/// The most packs a world uses.
pub const MAX_PACKS: usize = 64;

pub fn folder(world: &Path) -> PathBuf {
    world.join(FOLDER)
}

pub fn packs_dir(world: &Path) -> PathBuf {
    folder(world).join("packs")
}

pub fn lock_path(world: &Path) -> PathBuf {
    folder(world).join("lock.json")
}

pub fn backups_dir(world: &Path) -> PathBuf {
    folder(world).join("backups")
}

/// A pack of the world, read.
#[derive(Clone, Debug)]
pub struct LoadedPack {
    /// The file name in `content/packs/`.
    pub file: String,
    /// The file's bytes (what the sync sends).
    pub bytes: Arc<Vec<u8>>,
    pub sha256: String,
    pub pack: ContentPack,
    pub enabled: bool,
    /// The ids of the packs it needs that this world does not have (enabled and readable). Not empty: the pack is not used.
    pub unmet: Vec<String>,
    pub pending_restart: bool,
}

impl LoadedPack {
    /// Used by the world: enabled and its needs are there.
    pub fn active(&self) -> bool {
        self.enabled && self.unmet.is_empty()
    }

    /// The world gen part's identity for the lock's `applied_worldgen`: the full hash of its config, not of the pack file (AUDIT-1115 #4: a
    /// pack updated in loot or entities only keeps its world gen, which must not be taken over again).
    pub fn worldgen_key(&self) -> Option<String> {
        self.pack.worldgen.as_ref().map(|w| w.config.content_hash_full())
    }
}

/// An open content folder.
#[derive(Clone, Debug)]
pub struct WorldContent {
    pub world: PathBuf,
    pub lock: Lock,
    /// In order.
    pub packs: Vec<LoadedPack>,
    /// Files that were skipped and other things worth telling (a pack that does not read, the same id twice, a need that is missing).
    pub warnings: Vec<String>,
    /// Pack files that did not read (named, with the reason) and that the world would still use (enabled or never recorded): while any
    /// exists, an older pack's world gen must not become the active one by the gap ([`worldgen_pending`](Self::worldgen_pending), STUDIO-P13).
    pub unreadable: Vec<(String, String)>,
    /// `lock` differs from the file on disk ([`save`](Self::save) writes it).
    dirty: bool,
}

fn io<T>(path: &Path, r: std::io::Result<T>) -> Result<T, String> {
    r.map_err(|e| format!("{}: {e}", path.display()))
}

/// A move of packs that was cut short (a crash, a locked file) leaves `<pack>.moving` files, which no list sees: give each its name back (a
/// number bumped when the name is taken by another pack) so the world does not run without that content.
fn recover_moving(dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut moving: Vec<String> = rd.flatten().filter(|e| e.path().is_file()).filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(".moving")).map(str::to_string)).collect();
    moving.sort();
    for name in moving {
        let from = dir.join(format!("{name}.moving"));
        let mut target = name.clone();
        let mut n = name.chars().take_while(char::is_ascii_digit).collect::<String>().parse::<u32>().unwrap_or(10);
        while dir.join(&target).exists() && n < 99 {
            n += 1;
            target = format!("{n:02}-{}", rest_of(&name));
        }
        if !dir.join(&target).exists() {
            let _ = std::fs::rename(&from, dir.join(&target));
        }
    }
}

/// The pack files of a folder: `*.mcsp` and `*.mcwg`, by name.
fn pack_files(dir: &Path) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut names: Vec<String> = rd
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| {
            let l = n.to_ascii_lowercase();
            l.ends_with(".mcsp") || l.ends_with(".mcwg")
        })
        .collect();
    names.sort();
    names
}

/// Open the world's content folder and bring the lock in line with the files: `Ok(None)` when the world has none. Reads every pack (a pack that
/// does not read is skipped with a warning). Nothing is written; [`WorldContent::save`] writes the lock.
pub fn open(world: &Path) -> Result<Option<WorldContent>, String> {
    let root = folder(world);
    if !root.is_dir() {
        return Ok(None);
    }
    recover_moving(&packs_dir(world));
    let lock_file = lock_path(world);
    let old_lock = match std::fs::read_to_string(&lock_file) {
        Ok(text) => Some(Lock::parse(&text)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("{}: {e}", lock_file.display())),
    };
    let mut lock = old_lock.clone().unwrap_or_default();
    let mut warnings = Vec::new();
    let mut loaded: Vec<LoadedPack> = Vec::new();
    // files that did not read: (file, reason); their lock records stay (STUDIO-P13)
    let mut skipped: Vec<(String, String)> = Vec::new();
    for file in pack_files(&packs_dir(world)) {
        if loaded.len() >= MAX_PACKS {
            warnings.push(format!("{file}: skipped, a world uses at most {MAX_PACKS} packs"));
            continue;
        }
        let path = packs_dir(world).join(&file);
        let bytes = match std::fs::metadata(&path) {
            Ok(m) if m.len() > pack::MAX_PACK_BYTES => {
                let why = format!("it is {} bytes (the limit is {})", m.len(), pack::MAX_PACK_BYTES);
                warnings.push(format!("{file}: skipped, {why}"));
                skipped.push((file, why));
                continue;
            }
            Ok(_) => match std::fs::read(&path) {
                Ok(b) => b,
                Err(e) => {
                    warnings.push(format!("{file}: skipped, {e}"));
                    skipped.push((file, e.to_string()));
                    continue;
                }
            },
            Err(e) => {
                warnings.push(format!("{file}: skipped, {e}"));
                skipped.push((file, e.to_string()));
                continue;
            }
        };
        let pack = match pack::read(&bytes) {
            Ok(p) => p,
            Err(e) => {
                warnings.push(format!("{file}: skipped, {e}"));
                skipped.push((file, e.to_string()));
                continue;
            }
        };
        if let Some(first) = loaded.iter().find(|l| l.pack.manifest.id == pack.manifest.id) {
            warnings.push(format!("{file}: skipped, the pack id \"{}\" is already used by {}", pack.manifest.id, first.file));
            continue;
        }
        let sha256 = sha256_hex(&bytes);
        let record = lock.record(&file);
        let enabled = record.is_none_or(|r| r.enabled);
        let pending_restart = match record {
            Some(r) if r.sha256 == sha256 => r.pending_restart,
            _ => pack.client_facing(),
        };
        loaded.push(LoadedPack { file, bytes: Arc::new(bytes), sha256, pack, enabled, unmet: Vec::new(), pending_restart });
    }
    // needs
    let present: Vec<(String, bool)> = loaded.iter().map(|l| (l.pack.manifest.id.clone(), l.enabled)).collect();
    for l in &mut loaded {
        l.unmet = l.pack.manifest.needs.iter().filter(|n| !present.iter().any(|(id, en)| id == *n && *en)).cloned().collect();
        if l.enabled && !l.unmet.is_empty() {
            warnings.push(format!("{}: not used, it needs the pack{} {}", l.file, if l.unmet.len() == 1 { "" } else { "s" }, l.unmet.join(", ")));
        }
    }
    // the lock: records in order, ids allocated (ids of removed packs stay in the map)
    lock.packs = loaded
        .iter()
        .map(|l| PackRecord {
            file: l.file.clone(),
            id: l.pack.manifest.id.clone(),
            name: l.pack.manifest.name.clone(),
            version: l.pack.manifest.version.clone(),
            sha256: l.sha256.clone(),
            enabled: l.enabled,
            pending_restart: l.pending_restart,
            unreadable: None,
        })
        .collect();
    for l in &loaded {
        for (kind, name) in l.pack.provides() {
            lock.id_for(kind, &format!("{}:{name}", l.pack.manifest.id));
        }
    }
    // a pack that does not read keeps its record (enabled, id, sha of the last good read) with the reason, so a rollback or a damaged file does
    // not make the world forget it; a file the lock never knew only blocks the world gen switch
    let mut unreadable = Vec::new();
    for (file, why) in &skipped {
        match old_lock.as_ref().and_then(|l| l.record(file)) {
            Some(r) => {
                let mut r = r.clone();
                r.unreadable = Some(why.clone());
                if r.enabled {
                    unreadable.push((file.clone(), why.clone()));
                }
                lock.packs.push(r);
            }
            None => unreadable.push((file.clone(), why.clone())),
        }
    }
    lock.packs.sort_by(|a, b| a.file.cmp(&b.file));
    if !unreadable.is_empty() {
        warnings.push(format!(
            "the world gen of the packs is not switched while {} does not read (it would activate an older pack's config)",
            unreadable.iter().map(|(f, _)| f.as_str()).collect::<Vec<_>>().join(", ")
        ));
    }
    let dirty = old_lock.as_ref() != Some(&lock);
    Ok(Some(WorldContent { world: world.to_path_buf(), lock, packs: loaded, warnings, unreadable, dirty }))
}

impl WorldContent {
    /// Write `lock.json` when it changed.
    pub fn save(&mut self) -> Result<(), String> {
        if !self.dirty {
            return Ok(());
        }
        write_text(&lock_path(&self.world), &self.lock.to_text())?;
        self.dirty = false;
        Ok(())
    }

    /// The packs the world uses, in order.
    pub fn active(&self) -> impl Iterator<Item = &LoadedPack> {
        self.packs.iter().filter(|p| p.active())
    }

    /// The pack whose world gen part the world uses: the last active pack that has one (a later pack wins).
    pub fn worldgen_source(&self) -> Option<&LoadedPack> {
        self.active().filter(|p| p.pack.worldgen.is_some()).last()
    }

    /// A pack that would take part in the world gen choice cannot be read (the file, or its world gen part alone): the choice is not
    /// made, so the earlier pack's config does not take over by the gap.
    pub fn worldgen_blocked(&self) -> bool {
        !self.unreadable.is_empty() || self.active().any(|p| p.pack.worldgen.is_none() && p.pack.manifest.worldgen.is_some())
    }

    /// [`worldgen_source`](Self::worldgen_source) when the world's `worldgen/` folder has not taken it over yet.
    pub fn worldgen_pending(&self) -> Option<&LoadedPack> {
        if self.worldgen_blocked() {
            return None;
        }
        // (the lock holds the config hash; a lock of an older build holds the pack file's sha, still accepted)
        self.worldgen_source().filter(|p| {
            let applied = self.lock.applied_worldgen.as_deref();
            applied != Some(p.sha256.as_str()) && applied != p.worldgen_key().as_deref()
        })
    }

    /// The world's world gen is what it is: whichever pack is the source now (or none) is marked as taken over, so a pack that was REMOVED does not
    /// make an older pack's config the active one again at the next start (disabling a pack does: that is how the earlier pack comes back).
    /// Only when nothing was waiting to be applied.
    fn accept_worldgen_source(&mut self) {
        let key = self.worldgen_source().and_then(LoadedPack::worldgen_key);
        self.mark_worldgen_applied(key.as_deref());
    }

    /// The world's `worldgen/` folder took over the pack with this hash (or, `None`, there is no world gen part any more).
    pub fn mark_worldgen_applied(&mut self, sha256: Option<&str>) {
        let want = sha256.map(str::to_string);
        if self.lock.applied_worldgen != want {
            self.lock.applied_worldgen = want;
            self.dirty = true;
        }
    }

    /// A server start: a restart shows everything, so nothing is pending any more.
    pub fn clear_pending_restart(&mut self) {
        for p in &mut self.packs {
            p.pending_restart = false;
        }
        for r in &mut self.lock.packs {
            if r.pending_restart {
                r.pending_restart = false;
                self.dirty = true;
            }
        }
    }

    /// The numeric id this world gave `name` of pack `pack_id`.
    pub fn id_of(&self, kind: &str, pack_id: &str, name: &str) -> Option<u32> {
        self.lock.id_of(kind, &format!("{pack_id}:{name}"))
    }

    /// The sum of the file sizes of the active packs (what a join would send at most).
    pub fn active_bytes(&self) -> u64 {
        self.active().map(|p| p.bytes.len() as u64).sum()
    }

    /// What removing `file` does to a world that uses it (shown before; always allowed, PLAN section 7 answer 7).
    pub fn removal_notes(&self, file: &str) -> Vec<String> {
        let Some(p) = self.packs.iter().find(|p| p.file == file) else { return Vec::new() };
        let s = p.pack.summary();
        let mut out = vec!["Removing a pack is safe: packs only use 1.6.4 blocks and items, so what the world has built or filled stays.".to_string()];
        if s.worldgen {
            out.push("Its world gen settings stay in the world's worldgen folder as a version; removing the pack does not undo them (\"Activate previous\" in the World Studio does).".into());
        }
        if s.entities > 0 {
            out.push(format!("Its {} entity variant{} load as the plain base mob (the variant tag stays, inert; adding the pack back restores it).", s.entities, if s.entities == 1 { "" } else { "s" }));
        }
        if s.structures > 0 {
            out.push("Its structures already placed stay; saved starts that name a removed piece stop extending and no new ones generate.".into());
        }
        if s.loot > 0 {
            out.push("Chests already filled keep their items; new chests and mob drops are vanilla again.".into());
        }
        out
    }
}

fn write_text(path: &Path, text: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        io(parent, std::fs::create_dir_all(parent))?;
    }
    let tmp = path.with_extension("tmp");
    io(&tmp, mc_worldgen_config::pack::write_synced(&tmp, text.as_bytes()))?;
    io(path, std::fs::rename(&tmp, path))
}

/// [`open`], then save the lock; a failure to save is a warning, not an error.
pub fn open_and_sync(world: &Path) -> Result<Option<WorldContent>, String> {
    let Some(mut c) = open(world)? else { return Ok(None) };
    if let Err(e) = c.save() {
        c.warnings.push(format!("the lock could not be saved: {e}"));
    }
    Ok(Some(c))
}

// ------------------------------------------------------------------------------------------------------------------------------ changes

/// What [`add_pack`] did.
#[derive(Clone, Debug)]
pub struct AddReport {
    pub file: String,
    /// A pack with the same id was there: its file was replaced in place (same position).
    pub replaced: bool,
    pub id: String,
    pub name: String,
    pub sha256: String,
    pub summary: Summary,
    pub warnings: Vec<String>,
    pub backup: Option<PathBuf>,
    /// The text of `lock.json` before the add (`None`: there was none), for [`undo_add`].
    pub prior_lock: Option<String>,
    /// It changes something a client draws: that shows after a restart / rejoin.
    pub pending_restart: bool,
}

fn leading_number(name: &str) -> Option<u32> {
    let digits: String = name.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// The part of a file name after `NN-`.
fn rest_of(name: &str) -> &str {
    let t = name.trim_start_matches(|c: char| c.is_ascii_digit());
    t.strip_prefix('-').unwrap_or(t)
}

fn plain_file_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.contains(['/', '\\', ':']) || name.starts_with('.') || name.chars().any(char::is_control) {
        return Err(format!("\"{name}\" is not a pack file name"));
    }
    Ok(())
}

/// Put a pack (`.mcsp` or `.mcwg` bytes) into the world's content folder (made when needed) and update the lock. The previous state is backed up
/// first. A pack with an id the world has replaces that file in place; a new one goes last.
pub fn add_pack(world: &Path, bytes: &[u8]) -> Result<AddReport, String> {
    let pack = pack::read(bytes).map_err(|e| e.to_string())?;
    let stored: Vec<u8> = if pack.source_format == 1 { pack.to_bytes().map_err(|e| e.to_string())? } else { bytes.to_vec() };
    let existing = open(world)?;
    let prior_lock = std::fs::read_to_string(lock_path(world)).ok();
    let had_content = existing.as_ref().is_some_and(|c| !c.packs.is_empty());
    // (the file whose recorded id matches also counts when it does not read now: the new pack takes its place)
    let same_id = existing
        .as_ref()
        .and_then(|c| c.packs.iter().find(|p| p.pack.manifest.id == pack.manifest.id).map(|p| p.file.clone()).or_else(|| c.lock.packs.iter().find(|r| r.unreadable.is_some() && r.id == pack.manifest.id).map(|r| r.file.clone())));
    let (file, replaced) = match same_id {
        Some(f) => (f, true),
        None => {
            let next = existing.as_ref().map_or(0, |c| c.packs.iter().filter_map(|p| leading_number(&p.file)).max().unwrap_or(0)) + 10;
            if existing.as_ref().is_some_and(|c| c.packs.len() >= MAX_PACKS) {
                return Err(format!("a world uses at most {MAX_PACKS} packs"));
            }
            (format!("{next:02}-{}.{}", pack.manifest.id.replace('_', "-"), pack::EXTENSION), false)
        }
    };
    let backup = if had_content { Some(backup(world, "add")?) } else { None };
    let dir = packs_dir(world);
    io(&dir, std::fs::create_dir_all(&dir))?;
    // (a replaced .mcwg file keeps its name and is now an .mcsp inside: renamed to .mcsp)
    let file = if file.to_ascii_lowercase().ends_with(".mcwg") {
        let new = format!("{}.{}", &file[..file.len() - 5], pack::EXTENSION);
        let _ = std::fs::remove_file(dir.join(&file));
        new
    } else {
        file
    };
    pack::write_bytes_file(&dir.join(&file), &stored).map_err(|e| e.to_string())?;
    let mut content = open(world)?.ok_or("the content folder vanished")?;
    content.save()?;
    let rec = content.lock.record(&file).cloned().ok_or_else(|| format!("{file} was not read back (see the warnings: {})", content.warnings.join("; ")))?;
    Ok(AddReport {
        file,
        replaced,
        id: rec.id,
        name: rec.name,
        sha256: rec.sha256,
        summary: pack.summary(),
        warnings: pack.warnings.iter().chain(content.warnings.iter()).cloned().collect(),
        backup,
        prior_lock,
        pending_restart: rec.pending_restart,
    })
}

/// Take an [`add_pack`] back (STUDIO-P13: a publish whose world gen part did not fit must not leave the pack installed): the packs and the lock
/// are put back as they were before the add, byte for byte, and the add's backup folder goes (it is moot now). With no backup (the world had no
/// packs) the added file goes and the lock is written as it was.
pub fn undo_add(world: &Path, report: &AddReport) -> Result<(), String> {
    let dir = packs_dir(world);
    match &report.backup {
        Some(b) => {
            for f in pack_files(&dir) {
                io(&dir, std::fs::remove_file(dir.join(f)))?;
            }
            for f in pack_files(&b.join("packs")) {
                io(&dir, std::fs::copy(b.join("packs").join(&f), dir.join(&f)).map(|_| ()))?;
            }
            let _ = std::fs::remove_dir_all(b);
        }
        None => {
            let _ = std::fs::remove_file(dir.join(&report.file));
        }
    }
    match &report.prior_lock {
        Some(text) => write_text(&lock_path(world), text),
        None => {
            let _ = std::fs::remove_file(lock_path(world));
            Ok(())
        }
    }
}

/// [`add_pack`] for a pack that may be an update of one the world has: with the same id, the new pack is laid over the old one
/// ([`pack::merge_over`]) so nothing the new one does not define is lost; the sections in `replace` are the new pack's alone. A pack with a new id
/// is added as it is.
pub fn add_pack_merging(world: &Path, bytes: &[u8], replace: &[pack::Section]) -> Result<AddReport, String> {
    let new = pack::read(bytes).map_err(|e| e.to_string())?;
    let existing = open(world)?;
    let Some(old) = existing.as_ref().and_then(|c| c.packs.iter().find(|p| p.pack.manifest.id == new.manifest.id)) else { return add_pack(world, bytes) };
    let merged = pack::merge_over(&old.pack, &new, replace).map_err(|e| e.to_string())?;
    // the old world gen part carried over: when the world's `worldgen/` had taken it over, it has still taken it over (the merged pack must not
    // look like a new config to apply: a later live publish may have changed the active one since)
    let carried_applied = new.worldgen.is_none() && old.pack.worldgen.is_some() && existing.as_ref().and_then(|c| c.lock.applied_worldgen.as_deref()) == Some(old.sha256.as_str());
    let report = add_pack(world, &merged.to_bytes().map_err(|e| e.to_string())?)?;
    if carried_applied {
        let mut c = open(world)?.ok_or("the content folder vanished")?;
        c.mark_worldgen_applied(Some(&report.sha256));
        c.save()?;
    }
    Ok(report)
}

/// Remove a pack file from the world (backup first) and update the lock. The ids it had stay reserved.
pub fn remove_pack(world: &Path, file: &str) -> Result<Option<PathBuf>, String> {
    plain_file_name(file)?;
    let path = packs_dir(world).join(file);
    if !path.is_file() {
        return Err(format!("the world has no pack {file}"));
    }
    let was_pending = open(world)?.is_some_and(|c| c.worldgen_pending().is_some());
    let b = backup(world, "remove")?;
    io(&path, std::fs::remove_file(&path))?;
    if let Some(mut c) = open(world)? {
        if !was_pending {
            c.accept_worldgen_source();
        }
        c.save()?;
    }
    Ok(Some(b))
}

/// Enable or disable a pack in the lock (a disabled pack stays in the folder and is not used).
pub fn set_enabled(world: &Path, file: &str, enabled: bool) -> Result<(), String> {
    plain_file_name(file)?;
    let mut c = open(world)?.ok_or("the world has no content folder")?;
    let rec = c.lock.packs.iter_mut().find(|r| r.file == file).ok_or_else(|| format!("the world has no usable pack {file}"))?;
    if rec.enabled != enabled {
        rec.enabled = enabled;
        c.dirty = true;
    }
    c.save()
}

/// Move a pack `delta` places in the order (negative = earlier). Files are renumbered 10, 20, ...; the lock follows the new names.
pub fn move_pack(world: &Path, file: &str, delta: i32) -> Result<(), String> {
    plain_file_name(file)?;
    let c = open(world)?.ok_or("the world has no content folder")?;
    let mut order: Vec<String> = c.packs.iter().map(|p| p.file.clone()).collect();
    let from = order.iter().position(|f| f == file).ok_or_else(|| format!("the world has no usable pack {file}"))?;
    let to = (from as i64 + delta as i64).clamp(0, order.len() as i64 - 1) as usize;
    if to == from {
        return Ok(());
    }
    let item = order.remove(from);
    order.insert(to, item);
    backup(world, "order")?;
    let dir = packs_dir(world);
    let renamed: Vec<(String, String)> = order.iter().enumerate().map(|(i, f)| (f.clone(), format!("{:02}-{}", (i + 1) * 10, rest_of(f)))).collect();
    // via temporary names, so two files never meet on one name; a failure in between puts every file back (S4: a half-done move left packs
    // under `.moving`, which no list sees, and the world ran without them)
    let mut at_moving: Vec<&(String, String)> = Vec::new();
    let mut at_new: Vec<&(String, String)> = Vec::new();
    let result = (|| -> Result<(), String> {
        for p in &renamed {
            io(&dir, std::fs::rename(dir.join(&p.0), dir.join(format!("{}.moving", p.0))))?;
            at_moving.push(p);
        }
        for p in &renamed {
            io(&dir, std::fs::rename(dir.join(format!("{}.moving", p.0)), dir.join(&p.1)))?;
            at_moving.retain(|q| q.0 != p.0);
            at_new.push(p);
        }
        Ok(())
    })();
    if let Err(e) = result {
        for p in at_new.iter().rev() {
            let _ = std::fs::rename(dir.join(&p.1), dir.join(&p.0));
        }
        for p in at_moving.iter().rev() {
            let _ = std::fs::rename(dir.join(format!("{}.moving", p.0)), dir.join(&p.0));
        }
        return Err(format!("{e} (the packs were put back in their old order)"));
    }
    // the lock records follow the names
    let mut lock = c.lock.clone();
    for r in &mut lock.packs {
        if let Some((_, new)) = renamed.iter().find(|(o, _)| *o == r.file) {
            r.file = new.clone();
        }
    }
    write_text(&lock_path(world), &lock.to_text())?;
    if let Some(mut c) = open(world)? {
        c.save()?;
    }
    Ok(())
}

/// Copy the lock and the packs to `backups/NNNN-<reason>/`; keeps the newest [`MAX_BACKUPS`]. Returns the folder.
pub fn backup(world: &Path, reason: &str) -> Result<PathBuf, String> {
    let root = backups_dir(world);
    io(&root, std::fs::create_dir_all(&root))?;
    let n = backup_names(world).iter().filter_map(|b| leading_number(b)).max().unwrap_or(0) + 1;
    let reason: String = reason.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    let dir = root.join(format!("{n:04}-{reason}"));
    io(&dir, std::fs::create_dir_all(dir.join("packs")))?;
    if lock_path(world).is_file() {
        io(&dir, std::fs::copy(lock_path(world), dir.join("lock.json")).map(|_| ()))?;
    }
    for f in pack_files(&packs_dir(world)) {
        io(&dir, std::fs::copy(packs_dir(world).join(&f), dir.join("packs").join(&f)).map(|_| ()))?;
    }
    let mut names = backup_names(world);
    while names.len() > MAX_BACKUPS {
        let old = names.remove(0);
        let _ = std::fs::remove_dir_all(root.join(old));
    }
    Ok(dir)
}

/// The backup folder names, oldest first.
pub fn backup_names(world: &Path) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(backups_dir(world)) else { return Vec::new() };
    let mut v: Vec<String> = rd.filter_map(|e| e.ok()).filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

/// Put the newest backup back (the current state is backed up first, so this can be undone too). Returns the name restored.
pub fn restore_latest(world: &Path) -> Result<String, String> {
    let names = backup_names(world);
    let latest = names.last().ok_or("there is no backup to restore")?.clone();
    let src = backups_dir(world).join(&latest);
    backup(world, "before-restore")?;
    let dir = packs_dir(world);
    for f in pack_files(&dir) {
        io(&dir, std::fs::remove_file(dir.join(f)))?;
    }
    io(&dir, std::fs::create_dir_all(&dir))?;
    for f in pack_files(&src.join("packs")) {
        io(&dir, std::fs::copy(src.join("packs").join(&f), dir.join(&f)).map(|_| ()))?;
    }
    if src.join("lock.json").is_file() {
        io(&src, std::fs::copy(src.join("lock.json"), lock_path(world)).map(|_| ()))?;
    } else {
        let _ = std::fs::remove_file(lock_path(world));
    }
    if let Some(mut c) = open(world)? {
        c.save()?;
    }
    Ok(latest)
}

// ------------------------------------------------------------------------------------------------------------------------------ world gen

/// Whether chunk blending works in the world (the managers' status line): `None` for a world without a `worldgen/` folder (or one that does not
/// open). Reads files only; safe on a running server.
pub fn blend_status(world: &Path) -> Option<mc_worldgen_config::BlendStatus> {
    mc_worldgen_config::WorldGenStore::open(world).ok().flatten().map(|s| s.blend_status())
}

/// Take the blend frontier of the active config version again from the chunks on disk (the world must be closed). The text says what happened.
pub fn retake_frontier(world: &Path) -> Result<String, String> {
    let store = mc_worldgen_config::WorldGenStore::open(world).map_err(|e| e.to_string())?.ok_or("this world has no worldgen folder")?;
    let n = store.retake_frontier().map_err(|e| e.to_string())?;
    Ok(format!("{} ({})", store.blend_status().line(), if n == 0 { "the world has no chunks yet".to_string() } else { format!("{n} chunks taken") }))
}

/// A content pack's world gen part as a `.mcwg` pack value, for the world gen import code.
fn as_wg_pack(pack: &ContentPack) -> Option<wg::Pack> {
    let part = pack.worldgen.as_ref()?;
    let m = &pack.manifest;
    Some(wg::Pack {
        manifest: wg::Manifest {
            pack_format: 1,
            name: m.name.clone(),
            author: m.author.clone(),
            description: m.description.clone(),
            config_format: part.config.format(),
            engine: m.engine,
            config_hash: part.config.content_hash_full(),
            created_by: m.created_by.clone(),
        },
        config: part.config.clone(),
        biomes: part.biomes.clone(),
        preview: None,
        stamps: Vec::new(),
        warnings: Vec::new(),
        migrated: part.migrated,
    })
}

/// The pack's world gen config mapped onto a world's biome ids (by name; see `mc_worldgen_config::pack::plan_import`). `Ok(None)`: the pack has
/// no world gen part.
pub fn plan_worldgen(pack: &ContentPack, registry: &BiomeRegistry) -> Result<Option<ImportPlan>, PackError> {
    match as_wg_pack(pack) {
        None => Ok(None),
        Some(p) => Ok(Some(wg::plan_import(&p, registry)?)),
    }
}
