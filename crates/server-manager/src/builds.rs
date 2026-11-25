//! INST-2: the store of published suite builds (the "Builds" page; design: `docs/extensions/installer/PLAN.md`).
//!
//! ```text
//! <app dir>/published/blobs/<sha256>            content-addressed files, shared between versions
//! <app dir>/published/versions/<name>/manifest.json + manifest.sig     one folder per version, `<version>-<commit8>`
//! <app dir>/published/current.txt               the name of the version the host serves
//! <app dir>/published/setup.exe                 (INST-4) the web setup, when one was put there
//! ```
//!
//! A source is a suite folder as `package_personal.py` writes it (`dist/suite-<version>-<commit8>/`: `manifest.json`, `manifest.sig`,
//! `files/<sha256>`). Publishing checks the manifest's signature against the committed public key, then every blob (present, size, sha256)
//! and only then makes the version visible; the last [`KEEP`] versions stay, blobs no kept version lists are deleted.

use mc_update::sha::hex;
use mc_update::suite::{self, SuiteManifest, SuiteVerified};
use std::collections::BTreeSet;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Versions kept in the store (the current one is always among them).
pub const KEEP: usize = 3;
pub const STORE_DIR: &str = "published";
const CURRENT_FILE: &str = "current.txt";
/// The web setup of INST-4 (served at `/setup.exe` when present).
pub const SETUP_FILE: &str = "setup.exe";

/// One published version, as the page lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Folder name: `<version>-<commit8>`.
    pub name: String,
    pub version: String,
    pub commit: String,
    pub created: String,
    pub files: usize,
    pub bytes: u64,
    pub notes: String,
    pub current: bool,
}

/// What a publish did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Published {
    pub name: String,
    pub files: usize,
    /// Blobs copied (the others were already in the store).
    pub new_blobs: usize,
    pub new_bytes: u64,
    /// Versions removed to keep [`KEEP`].
    pub pruned: Vec<String>,
    /// What happened to the web setup (`setup.exe` in the suite folder): see [`SetupState`].
    pub setup: SetupState,
}

/// The web setup at a publish (update audit 2026-11-11, finding 3: `/setup.exe` was served without any check, and it is the root of trust of a new
/// install). It is published only when the SIGNED manifest names it (`setup_sha256`) and the file matches; the stored copy of an older version is
/// removed otherwise, so the host never serves a `setup.exe` the current signed manifest does not vouch for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetupState {
    /// The suite folder has no `setup.exe`; the stored one (if any) is kept only when it still matches the manifest.
    None,
    Published,
    /// `setup.exe` is there but the signed manifest names no setup or another one: not published, the stored copy was removed.
    Refused(String),
}

#[derive(Clone, Debug)]
pub struct Store {
    root: PathBuf,
    /// Set while a publish, a rollback or a clean-up changes the store (shared by the clones the UI and its worker thread hold): the others are refused
    /// meanwhile (suite publishing audit 2026-11-25 S5).
    busy: Arc<AtomicBool>,
}

/// Holds [`Store::busy`] until dropped.
struct BusyGuard(Arc<AtomicBool>);

impl Drop for BusyGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// A name that is safe as a folder: letters, digits, `.`, `-`, `_`.
fn clean(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')).take(40).collect()
}

/// Where the builds host keeps its files (`published/`, `builds-settings.json`, `firewall-builds.json`): the data folder of a folder the setup made
/// (`<install>\data`, writable also in Program Files), else the program's own folder (portable or source runs).
pub fn data_dir(app_dir: &Path) -> PathBuf {
    mc_update::suite::installed_data_dir(app_dir).unwrap_or_else(|| app_dir.to_path_buf())
}

/// The files of the host that used to sit next to the program.
pub const HOST_FILES: [&str; 3] = [STORE_DIR, "builds-settings.json", "firewall-builds.json"];

/// First start in a folder the setup made: moves what an older version left next to the program into `data`. Never overwrites (a name that already
/// exists in `data` leaves the old one where it is) and does nothing when `data` is the program folder. Returns what was moved.
pub fn migrate_to_data(app_dir: &Path, data: &Path) -> Vec<String> {
    let mut moved = Vec::new();
    if data == app_dir {
        return moved;
    }
    for name in HOST_FILES {
        let (from, to) = (app_dir.join(name), data.join(name));
        if !from.exists() || to.exists() || std::fs::create_dir_all(data).is_err() {
            continue;
        }
        let ok = std::fs::rename(&from, &to).is_ok() || (copy_all(&from, &to).is_ok() && remove_all(&from));
        if ok {
            moved.push(name.to_string());
        } else {
            // (a half copy must not look like a store)
            let _ = remove_all(&to);
        }
    }
    moved
}

fn remove_all(p: &Path) -> bool {
    if p.is_dir() {
        std::fs::remove_dir_all(p).is_ok()
    } else {
        std::fs::remove_file(p).is_ok()
    }
}

fn copy_all(from: &Path, to: &Path) -> std::io::Result<()> {
    if from.is_dir() {
        std::fs::create_dir_all(to)?;
        for e in std::fs::read_dir(from)?.flatten() {
            copy_all(&e.path(), &to.join(e.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(from, to).map(|_| ())
    }
}

pub fn version_name(m: &SuiteManifest) -> Option<String> {
    let (v, c) = (clean(&m.version), clean(&m.commit));
    if v.is_empty() || v.starts_with('.') {
        return None;
    }
    Some(if c.is_empty() { v } else { format!("{v}-{c}") })
}

/// A blob name: exactly 64 lowercase hex digits (nothing else can reach the file system).
pub fn is_blob_name(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The numbers of a version name in order, for "newest by version number": `0.7.10` is `[0, 7, 10]` (so newer than `0.7.2`, unlike the text).
pub fn version_key(v: &str) -> Vec<u64> {
    v.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty()).map(|s| s.parse::<u64>().unwrap_or(u64::MAX)).collect()
}

/// The size of a folder's files (its sub-folders included); 0 when it cannot be read.
fn dir_size(p: &Path) -> u64 {
    fs::read_dir(p).map(|rd| rd.flatten().map(|e| e.metadata().map(|m| if m.is_dir() { dir_size(&e.path()) } else { m.len() }).unwrap_or(0)).sum()).unwrap_or(0)
}

/// "Clear old updates" of the store: what it deletes. Made by [`Store::plan_clear_old`], shown to the user, then applied by [`Store::clear_old`]
/// only when a fresh plan still equals it. Empty (`kept` is empty) when there is at most one version: nothing is deleted then.
/// Suite publishing audit 2026-11-25 S2: what is kept is what is live (the current version) and the one before it, never "the newest number": after a
/// rollback the newest build is the broken one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StoreClear {
    /// The version kept: the current one (the live one stays live). When no listed version is current, the newest by version number, which then
    /// becomes the current one.
    pub kept: String,
    /// The version kept as the next rollback target: the newest published before `kept` (empty when there is none).
    pub previous: String,
    /// Version folders to delete, with their bytes (sorted).
    pub versions: Vec<(String, u64)>,
    /// Blob files no kept manifest lists (and half-copied `.part` files), with their bytes (sorted).
    pub blobs: Vec<(String, u64)>,
}

impl StoreClear {
    pub fn is_empty(&self) -> bool {
        self.versions.is_empty() && self.blobs.is_empty()
    }

    pub fn bytes(&self) -> u64 {
        self.versions.iter().chain(self.blobs.iter()).map(|(_, b)| b).sum()
    }
}

impl Store {
    pub fn new(app_dir: &Path) -> Self {
        Self { root: app_dir.join(STORE_DIR), busy: Arc::new(AtomicBool::new(false)) }
    }

    #[cfg(test)]
    pub fn root(&self) -> &Path {
        &self.root
    }

    fn blobs(&self) -> PathBuf {
        self.root.join("blobs")
    }

    fn versions(&self) -> PathBuf {
        self.root.join("versions")
    }

    /// The file of a blob, when `sha` is a valid name and the store has it.
    pub fn blob_path(&self, sha: &str) -> Option<PathBuf> {
        if !is_blob_name(sha) {
            return None;
        }
        let p = self.blobs().join(sha);
        p.is_file().then_some(p)
    }

    /// `setup.exe` of INST-4, when there is one.
    ///
    /// Served only when the CURRENT signed manifest names exactly this file (`setup_sha256`): a swapped or stale file in the store is never sent.
    pub fn setup_path(&self) -> Option<PathBuf> {
        let p = self.root.join(SETUP_FILE);
        if !p.is_file() {
            return None;
        }
        // (the store's own files: the signature was checked when the version was published)
        let (m, _) = self.current_manifest()?;
        let manifest: suite::SuiteManifest = serde_json::from_slice(&m).ok()?;
        suite::setup_file_matches(&manifest, &p).then_some(p)
    }

    pub fn current_name(&self) -> Option<String> {
        let t = fs::read_to_string(self.root.join(CURRENT_FILE)).ok()?;
        let n = t.trim();
        (!n.is_empty() && n == clean(n) && self.versions().join(n).join(suite::MANIFEST_FILE).is_file()).then(|| n.to_string())
    }

    /// The bytes of `manifest.json` and `manifest.sig` of the current version.
    pub fn current_manifest(&self) -> Option<(Vec<u8>, Vec<u8>)> {
        let d = self.versions().join(self.current_name()?);
        Some((fs::read(d.join(suite::MANIFEST_FILE)).ok()?, fs::read(d.join(suite::SIGNATURE_FILE)).ok()?))
    }

    /// Takes the store for a change; Err while a publish, a rollback or a clean-up is running.
    fn claim(&self) -> Result<BusyGuard, String> {
        if self.busy.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() {
            return Err("A publish or clean-up is running; try again when it is done.".into());
        }
        Ok(BusyGuard(self.busy.clone()))
    }

    pub fn set_current(&self, name: &str) -> Result<(), String> {
        let _busy = self.claim()?;
        self.set_current_claimed(name)
    }

    fn set_current_claimed(&self, name: &str) -> Result<(), String> {
        if name != clean(name) || name.starts_with('.') || !self.versions().join(name).join(suite::MANIFEST_FILE).is_file() {
            return Err(format!("There is no published version {name}."));
        }
        fs::create_dir_all(&self.root).map_err(|e| e.to_string())?;
        let tmp = self.root.join("current.tmp");
        fs::write(&tmp, name).map_err(|e| e.to_string())?;
        fs::rename(&tmp, self.root.join(CURRENT_FILE)).map_err(|e| e.to_string())
    }

    fn read_entry(&self, name: &str, current: Option<&str>) -> Option<Entry> {
        let bytes = fs::read(self.versions().join(name).join(suite::MANIFEST_FILE)).ok()?;
        let m: SuiteManifest = serde_json::from_slice(&bytes).ok()?;
        Some(Entry {
            name: name.to_string(),
            version: m.version,
            commit: m.commit,
            created: m.created,
            files: m.files.len(),
            bytes: m.files.iter().map(|f| f.size).sum(),
            notes: m.notes,
            current: current == Some(name),
        })
    }

    /// Published versions, newest first (by build time, then name).
    pub fn list(&self) -> Vec<Entry> {
        let current = self.current_name();
        let mut v: Vec<Entry> = fs::read_dir(self.versions())
            // (`.tmp-X` / `.old-X` are what a failed republish left: not versions, not rollback targets, not a KEEP slot; audit 2026-11-25 S4)
            .map(|rd| rd.flatten().filter(|e| e.path().is_dir() && !e.file_name().to_string_lossy().starts_with('.')).filter_map(|e| self.read_entry(&e.file_name().to_string_lossy(), current.as_deref())).collect())
            .unwrap_or_default();
        v.sort_by(|a, b| (b.created.as_str(), b.name.as_str()).cmp(&(a.created.as_str(), a.name.as_str())));
        v
    }

    /// Publishes the suite folder `src`: verifies, copies the blobs the store lacks, makes the version visible and current, prunes.
    /// `progress` gets (bytes done, bytes to copy) while blobs are copied.
    pub fn publish(&self, src: &Path, pubkey: Option<&[u8; 32]>, progress: &mut dyn FnMut(u64, u64)) -> Result<Published, String> {
        let _busy = self.claim()?;
        let v: SuiteVerified = suite::read_dir_verified(src, pubkey).map_err(|e| format!("{}: not published: {e}", src.display()))?;
        let m = &v.manifest;
        let name = version_name(m).ok_or_else(|| "The manifest has no usable version.".to_string())?;
        fs::create_dir_all(self.blobs()).map_err(|e| e.to_string())?;
        // every blob must be in the source with the signed size before anything is copied
        let mut wanted: Vec<(&str, u64)> = Vec::new();
        let mut seen = BTreeSet::new();
        for f in &m.files {
            if !seen.insert(f.sha256.as_str()) {
                continue;
            }
            let p = src.join("files").join(&f.sha256);
            if !self.blobs().join(&f.sha256).is_file() {
                let md = fs::metadata(&p).map_err(|_| format!("{}: the folder has no file for {} (files/{}).", src.display(), f.path, f.sha256))?;
                if md.len() != f.size {
                    return Err(format!("{}: files/{} is {} bytes, the manifest says {} ({}).", src.display(), f.sha256, md.len(), f.size, f.path));
                }
                wanted.push((f.sha256.as_str(), f.size));
            }
        }
        let total: u64 = wanted.iter().map(|(_, s)| s).sum();
        let mut done = 0u64;
        for (sha, _) in &wanted {
            copy_blob(&src.join("files").join(sha), &self.blobs().join(sha), sha, &mut |n| {
                done += n;
                progress(done, total);
            })?;
        }
        // the version becomes visible in one rename, after its blobs are all in place
        fs::create_dir_all(self.versions()).map_err(|e| e.to_string())?;
        let tmp = self.versions().join(format!(".tmp-{name}"));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
        fs::write(tmp.join(suite::MANIFEST_FILE), &v.manifest_bytes).map_err(|e| e.to_string())?;
        fs::write(tmp.join(suite::SIGNATURE_FILE), v.signature).map_err(|e| e.to_string())?;
        let dest = self.versions().join(&name);
        // (republishing the same version: the live folder is moved aside, the new one renamed in, then the old one deleted; if the rename fails the old
        // one is put back, so `current` never names a missing folder: installer audit 2026-11-22, finding 11)
        let aside = self.versions().join(format!(".old-{name}"));
        let _ = fs::remove_dir_all(&aside);
        let had_old = dest.exists();
        if had_old {
            fs::rename(&dest, &aside).map_err(|e| format!("the published version {name} is in use and could not be replaced: {e}"))?;
        }
        if let Err(e) = fs::rename(&tmp, &dest) {
            if had_old {
                let _ = fs::rename(&aside, &dest);
            }
            return Err(e.to_string());
        }
        let _ = fs::remove_dir_all(&aside);
        self.set_current_claimed(&name)?;
        // INST-4: the web setup package_personal.py leaves in the suite folder is what `/setup.exe` serves (best effort, via a .part + rename)
        // (verified against the SIGNED manifest first; a stored setup of an older version that this manifest does not name is removed)
        let setup = src.join(SETUP_FILE);
        let mut setup_state = SetupState::None;
        if setup.is_file() {
            if suite::setup_file_matches(m, &setup) {
                let part = self.root.join("setup.exe.part");
                if fs::copy(&setup, &part).is_ok() && suite::setup_file_matches(m, &part) {
                    let _ = fs::rename(&part, self.root.join(SETUP_FILE));
                    setup_state = SetupState::Published;
                } else {
                    setup_state = SetupState::Refused("setup.exe could not be copied intact".into());
                    let _ = fs::remove_file(self.root.join(SETUP_FILE));
                }
                let _ = fs::remove_file(&part);
            } else {
                let why = if m.setup_sha256.is_empty() { "the signed manifest names no setup" } else { "setup.exe is not the one the signed manifest names" };
                setup_state = SetupState::Refused(why.into());
                let _ = fs::remove_file(self.root.join(SETUP_FILE));
            }
        } else if !m.setup_sha256.is_empty() || self.root.join(SETUP_FILE).is_file() {
            // (no setup in this folder: a stored one stays only when it is the one this manifest names)
            if !suite::setup_file_matches(m, &self.root.join(SETUP_FILE)) {
                let _ = fs::remove_file(self.root.join(SETUP_FILE));
            }
        }
        let pruned = self.prune();
        Ok(Published { name, files: m.files.len(), new_blobs: wanted.len(), new_bytes: total, pruned, setup: setup_state })
    }

    /// Keeps the current version and the newest others up to [`KEEP`]; deletes the rest and every blob no kept version lists.
    /// (The caller holds the store's claim.)
    fn prune(&self) -> Vec<String> {
        let current = self.current_name();
        let list = self.list();
        let mut keep: Vec<&Entry> = list.iter().filter(|e| e.current).collect();
        for e in &list {
            if keep.len() >= KEEP {
                break;
            }
            if !e.current {
                keep.push(e);
            }
        }
        let keep_names: BTreeSet<&str> = keep.iter().map(|e| e.name.as_str()).collect();
        let mut pruned = Vec::new();
        for e in &list {
            if !keep_names.contains(e.name.as_str()) && Some(&e.name) != current.as_ref() {
                let _ = fs::remove_dir_all(self.versions().join(&e.name));
                pruned.push(e.name.clone());
            }
        }
        self.collect_garbage();
        pruned
    }

    /// The blob names a version's manifest lists; None when the manifest cannot be read.
    fn manifest_blobs(&self, name: &str) -> Option<BTreeSet<String>> {
        let b = fs::read(self.versions().join(name).join(suite::MANIFEST_FILE)).ok()?;
        let m: SuiteManifest = serde_json::from_slice(&b).ok()?;
        Some(m.files.into_iter().map(|f| f.sha256).collect())
    }

    /// "Clear old updates": keeps the current (live) version and the one published before it, deletes the other published versions and the blobs only
    /// they list. With no current version among the listed ones the newest by version number is kept (and becomes current). Nothing is planned with
    /// fewer than two listed versions, or when a kept manifest cannot be read.
    pub fn plan_clear_old(&self) -> StoreClear {
        let list = self.list();
        if list.len() < 2 {
            return StoreClear::default();
        }
        let kept = match list.iter().position(|e| e.current) {
            Some(i) => i,
            None => {
                let Some(i) = (0..list.len()).max_by_key(|&i| (version_key(&list[i].version), list[i].created.clone(), list[i].name.clone())) else {
                    return StoreClear::default();
                };
                i
            }
        };
        // (`list` is newest first by build time: the previous one is the next entry)
        let previous = list.get(kept + 1).map(|e| e.name.clone()).unwrap_or_default();
        let kept = list[kept].name.clone();
        let Some(mut kept_blobs) = self.manifest_blobs(&kept) else {
            return StoreClear::default();
        };
        if !previous.is_empty() {
            let Some(b) = self.manifest_blobs(&previous) else {
                return StoreClear::default();
            };
            kept_blobs.extend(b);
        }
        let mut versions: Vec<(String, u64)> = list.iter().filter(|e| e.name != kept && e.name != previous).map(|e| (e.name.clone(), dir_size(&self.versions().join(&e.name)))).collect();
        versions.sort();
        let mut blobs = Vec::new();
        if let Ok(rd) = fs::read_dir(self.blobs()) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().into_owned();
                let stem = n.strip_suffix(".part").unwrap_or(&n);
                if is_blob_name(stem) && !kept_blobs.contains(stem) && e.path().is_file() {
                    blobs.push((n, e.metadata().map(|m| m.len()).unwrap_or(0)));
                }
            }
        }
        blobs.sort();
        StoreClear { kept, previous, versions, blobs }
    }

    /// Applies a plan from [`Store::plan_clear_old`]. Refuses while a publish runs and when the store changed since the plan was made. The current version
    /// stays current (a plan made with none current makes its kept one current first), then the old folders and the unlisted blobs go. Returns the
    /// bytes freed.
    pub fn clear_old(&self, plan: &StoreClear) -> Result<u64, String> {
        if plan.is_empty() {
            return Ok(0);
        }
        let _busy = self.claim()?;
        if self.plan_clear_old() != *plan {
            return Err("The published versions changed since the list was made. Open Clear old updates again.".into());
        }
        let mut kept_blobs = self.manifest_blobs(&plan.kept).ok_or_else(|| format!("{} has no readable manifest; nothing was deleted.", plan.kept))?;
        if !plan.previous.is_empty() {
            kept_blobs.extend(self.manifest_blobs(&plan.previous).ok_or_else(|| format!("{} has no readable manifest; nothing was deleted.", plan.previous))?);
        }
        if self.current_name().as_deref() != Some(plan.kept.as_str()) {
            self.set_current_claimed(&plan.kept)?;
        }
        let (mut freed, mut failed) = (0u64, 0usize);
        for (name, size) in &plan.versions {
            if *name == plan.kept || *name == plan.previous || *name != clean(name) {
                continue;
            }
            match fs::remove_dir_all(self.versions().join(name)) {
                Ok(()) => freed += size,
                Err(_) => failed += 1,
            }
        }
        for (name, size) in &plan.blobs {
            let stem = name.strip_suffix(".part").unwrap_or(name);
            if kept_blobs.contains(stem) || !is_blob_name(stem) {
                continue;
            }
            match fs::remove_file(self.blobs().join(name)) {
                Ok(()) => freed += size,
                Err(_) => failed += 1,
            }
        }
        if failed > 0 {
            return Err(format!("{failed} published files could not be deleted (the rest was removed; the kept version is {})", plan.kept));
        }
        Ok(freed)
    }

    /// Deletes blobs (and half-copied `.part` files) that no version in the store lists. Does nothing when a version's manifest cannot be read for
    /// another reason than "it is not there" (a transient failure must not delete the blobs the live version needs; audit 2026-11-25 S6), and when the
    /// CURRENT version's manifest does not parse (its blobs cannot be known). A folder with no manifest at all, and the leftovers of a failed republish
    /// (`.tmp-` / `.old-`), are not versions and are skipped. Any other version whose manifest does not parse is quarantined (renamed to `.corrupt-<name>`,
    /// logged) and the clean-up goes on with the readable manifests: no blob one of them lists is ever deleted.
    fn collect_garbage(&self) {
        let mut used = BTreeSet::new();
        let current = self.current_name();
        let Ok(rd) = fs::read_dir(self.versions()) else { return };
        let mut corrupt = Vec::new();
        for e in rd {
            let Ok(e) = e else { return };
            if !e.path().is_dir() {
                continue;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            let leftover = name.starts_with('.');
            match fs::read(e.path().join(suite::MANIFEST_FILE)) {
                Ok(b) => match serde_json::from_slice::<SuiteManifest>(&b) {
                    Ok(m) => used.extend(m.files.into_iter().map(|f| f.sha256)),
                    Err(_) if leftover => {}
                    Err(_) if current.as_deref() == Some(name.as_str()) => return,
                    Err(_) => corrupt.push(name),
                },
                Err(err) if leftover || err.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => return,
            }
        }
        for name in corrupt {
            let from = self.versions().join(&name);
            let mut to = self.versions().join(format!(".corrupt-{name}"));
            for i in 2..100 {
                if !to.exists() {
                    break;
                }
                to = self.versions().join(format!(".corrupt-{name}-{i}"));
            }
            match fs::rename(&from, &to) {
                Ok(()) => eprintln!("[builds] version {name}: its manifest cannot be parsed; the folder was moved to {} and is skipped", to.display()),
                Err(e) => eprintln!("[builds] version {name}: its manifest cannot be parsed ({e}); the folder is skipped"),
            }
        }
        if let Ok(rd) = fs::read_dir(self.blobs()) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().into_owned();
                if !used.contains(&n) {
                    let _ = fs::remove_file(e.path());
                }
            }
        }
    }
}

/// Copies `src` to `dest` through `dest.part`, checking the sha256 on the way; a wrong file is never left in the store.
fn copy_blob(src: &Path, dest: &Path, sha: &str, on_bytes: &mut dyn FnMut(u64)) -> Result<(), String> {
    let part = dest.with_extension("part");
    let result = (|| -> std::io::Result<String> {
        let mut input = fs::File::open(src)?;
        let mut out = fs::File::create(&part)?;
        let mut h = mc_update::sha::Sha256::new();
        let mut buf = vec![0u8; 1 << 17];
        loop {
            let n = input.read(&mut buf)?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
            out.write_all(&buf[..n])?;
            on_bytes(n as u64);
        }
        out.flush()?;
        Ok(hex(&h.finish()))
    })();
    match result {
        Ok(got) if got == sha => fs::rename(&part, dest).map_err(|e| e.to_string()),
        Ok(_) => {
            let _ = fs::remove_file(&part);
            Err(format!("{}: its content does not match its name (damaged copy?). Nothing was published.", src.display()))
        }
        Err(e) => {
            let _ = fs::remove_file(&part);
            Err(format!("{}: {e}", src.display()))
        }
    }
}

// ---- finding a source ----

/// A suite folder: has `manifest.json` and `manifest.sig`.
pub fn is_suite_dir(p: &Path) -> bool {
    p.join(suite::MANIFEST_FILE).is_file() && p.join(suite::SIGNATURE_FILE).is_file()
}

/// The newest `suite-*` folder directly in `dir` (by the modified time of its manifest).
pub fn newest_suite_in(dir: &Path) -> Option<PathBuf> {
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("suite-") && is_suite_dir(&e.path()))
        .max_by_key(|e| fs::metadata(e.path().join(suite::MANIFEST_FILE)).and_then(|m| m.modified()).ok())
        .map(|e| e.path())
}

/// The default source: the newest `dist/suite-*` in the configured folder, else in `dist/` next to the manager or above it (or the working
/// directory's ancestors: a source checkout).
pub fn default_source(configured: &str, app_dir: &Path) -> Option<PathBuf> {
    let c = configured.trim();
    if !c.is_empty() {
        let p = PathBuf::from(c);
        return if is_suite_dir(&p) { Some(p) } else { newest_suite_in(&p).or_else(|| newest_suite_in(&p.join("dist"))) };
    }
    let mut starts = vec![app_dir.to_path_buf()];
    if let Ok(cwd) = std::env::current_dir() {
        starts.push(cwd);
    }
    starts.iter().flat_map(|s| s.ancestors().map(Path::to_path_buf).collect::<Vec<_>>()).find_map(|d| newest_suite_in(&d.join("dist")).or_else(|| newest_suite_in(&d)))
}

/// What the user picked, as a suite folder: a suite folder itself, a folder holding `suite-*` folders (`dist/`), or the `package_personal` zip
/// (`mc164-rust-personal-v<version>-<commit8>.zip`; the signed suite folder is written next to it, not inside it).
pub fn resolve_source(picked: &Path) -> Result<PathBuf, String> {
    if picked.is_dir() {
        if is_suite_dir(picked) {
            return Ok(picked.to_path_buf());
        }
        return newest_suite_in(picked).or_else(|| newest_suite_in(&picked.join("dist"))).ok_or_else(|| format!("{} is not a suite folder (no manifest.json + manifest.sig) and has no suite-* folder.", picked.display()));
    }
    let is_zip = picked.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip"));
    if !is_zip {
        return Err("Pick a suite folder (dist/suite-...) or the package_personal zip.".into());
    }
    let stem = picked.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let tail = stem.rsplit_once("-v").map(|(_, t)| t.to_string()).ok_or_else(|| "That zip is not a package_personal zip (mc164-rust-personal-v<version>-<commit>.zip).".to_string())?;
    let dir = picked.parent().unwrap_or(Path::new(".")).join(format!("suite-{tail}"));
    if is_suite_dir(&dir) {
        Ok(dir)
    } else {
        Err(format!("The zip's signed suite folder {} is not next to it. Build again with package_personal.py (it writes both), or pick the folder.", dir.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_update::suite::testing::{manifest_for, write_host_dir};
    use mc_update::ed25519;

    const SEED: [u8; 32] = [31; 32];

    fn key() -> [u8; 32] {
        ed25519::public_key(&SEED)
    }

    fn make_src(dir: &Path, name: &str, version: &str, created: &str, files: &[(&str, &[u8])]) -> PathBuf {
        let mut m = manifest_for(version, files);
        m.created = created.into();
        let d = dir.join(name);
        write_host_dir(&d, &SEED, &m, files);
        d
    }

    fn publish(s: &Store, src: &Path) -> Result<Published, String> {
        s.publish(src, Some(&key()), &mut |_, _| {})
    }

    #[test]
    fn publishing_verifies_copies_and_marks_current() {
        let t = tempfile::tempdir().unwrap();
        let src = make_src(t.path(), "suite-0.7.1-abcd1234", "0.7.1", "2026-10-31T10:00:00Z", &[("a.exe", b"aaa"), ("b/c.txt", b"ccc"), ("dup.txt", b"aaa")]);
        let s = Store::new(&t.path().join("app"));
        assert!(s.list().is_empty() && s.current_name().is_none() && s.current_manifest().is_none());
        let p = publish(&s, &src).unwrap();
        assert_eq!((p.name.as_str(), p.files, p.new_blobs, p.new_bytes), ("0.7.1-abcd1234", 3, 2, 6), "two distinct blobs");
        assert_eq!(s.current_name().as_deref(), Some("0.7.1-abcd1234"));
        let (m, sig) = s.current_manifest().unwrap();
        assert!(suite::verify(&m, &sig, Some(&key())).is_ok());
        let l = s.list();
        assert_eq!(l.len(), 1);
        assert!(l[0].current && l[0].files == 3 && l[0].version == "0.7.1");
        let sha = mc_update::sha::hex(&mc_update::sha::sha256(b"aaa"));
        assert_eq!(fs::read(s.blob_path(&sha).unwrap()).unwrap(), b"aaa");
        // publishing again copies nothing new
        assert_eq!(publish(&s, &src).unwrap().new_blobs, 0);
    }

    #[test]
    fn republishing_the_same_version_replaces_it_without_a_gap_and_leaves_nothing_aside() {
        // installer audit 2026-11-22, finding 11
        let t = tempfile::tempdir().unwrap();
        let src = make_src(t.path(), "suite-a", "0.7.1", "2026-10-31T10:00:00Z", &[("a.exe", b"aaa")]);
        let s = Store::new(&t.path().join("app"));
        publish(&s, &src).unwrap();
        // a stale aside folder of an earlier failed run is cleared, not published
        fs::create_dir_all(s.versions().join(".old-0.7.1-abcd1234")).unwrap();
        publish(&s, &src).unwrap();
        assert_eq!(s.current_name().as_deref(), Some("0.7.1-abcd1234"));
        assert!(s.current_manifest().is_some(), "the live version is there");
        assert_eq!(s.list().len(), 1);
        assert!(!s.versions().join(".old-0.7.1-abcd1234").exists() && !s.versions().join(".tmp-0.7.1-abcd1234").exists());
    }

    #[test]
    fn publishing_puts_the_web_setup_of_the_suite_folder_in_the_store() {
        let t = tempfile::tempdir().unwrap();
        let s = Store::new(&t.path().join("app"));
        let src = make_src(t.path(), "suite-1-x", "1", "2026-10-31T10:00:00Z", &[("a.exe", b"aaa")]);
        assert_eq!(publish(&s, &src).unwrap().setup, SetupState::None);
        assert!(s.setup_path().is_none(), "no setup.exe in the suite folder, none in the store");
        // the SIGNED manifest names the setup: it is published and served
        let src2 = make_src_with_setup(t.path(), "suite-2-x", "2", "2026-10-31T11:00:00Z", Some(b"MZ web setup"), b"MZ web setup");
        assert_eq!(publish(&s, &src2).unwrap().setup, SetupState::Published);
        assert_eq!(fs::read(s.setup_path().unwrap()).unwrap(), b"MZ web setup");
        assert!(!s.root.join("setup.exe.part").exists());
    }

    /// A suite folder of one file whose manifest names `named` as its setup and whose folder holds `file` as setup.exe.
    fn make_src_with_setup(dir: &Path, name: &str, version: &str, created: &str, named: Option<&[u8]>, file: &[u8]) -> PathBuf {
        let mut m = manifest_for(version, &[("a.exe", b"aaa")]);
        m.created = created.into();
        if let Some(n) = named {
            m.setup_sha256 = mc_update::sha::hex(&mc_update::sha::sha256(n));
        }
        let d = dir.join(name);
        write_host_dir(&d, &SEED, &m, &[("a.exe", b"aaa")]);
        fs::write(d.join("setup.exe"), file).unwrap();
        d
    }

    #[test]
    fn a_setup_the_signed_manifest_does_not_name_is_never_published_or_served() {
        let t = tempfile::tempdir().unwrap();
        let s = Store::new(&t.path().join("app"));
        // (update audit 2026-11-11, finding 3) a swapped setup.exe in the suite folder
        let swapped = make_src_with_setup(t.path(), "s1", "1", "2026-10-31T10:00:00Z", Some(b"MZ good setup"), b"MZ EVIL setup");
        let p = publish(&s, &swapped).unwrap();
        assert!(matches!(p.setup, SetupState::Refused(ref w) if w.contains("not the one")), "{:?}", p.setup);
        assert!(s.setup_path().is_none());
        // a manifest that names no setup at all
        let unnamed = make_src_with_setup(t.path(), "s2", "2", "2026-10-31T11:00:00Z", None, b"MZ some setup");
        assert!(matches!(publish(&s, &unnamed).unwrap().setup, SetupState::Refused(ref w) if w.contains("names no setup")));
        assert!(s.setup_path().is_none());
        // a good one is published; a later version whose setup is refused removes the stored (older) setup
        let good = make_src_with_setup(t.path(), "s3", "3", "2026-10-31T12:00:00Z", Some(b"MZ good setup"), b"MZ good setup");
        assert_eq!(publish(&s, &good).unwrap().setup, SetupState::Published);
        assert!(s.setup_path().is_some());
        let bad = make_src_with_setup(t.path(), "s4", "4", "2026-10-31T13:00:00Z", Some(b"MZ newer setup"), b"MZ EVIL");
        assert!(matches!(publish(&s, &bad).unwrap().setup, SetupState::Refused(_)));
        assert!(s.setup_path().is_none() && !s.root.join("setup.exe").exists(), "a stale setup is not served for the new version");
        // a good version without setup.exe in its folder: the stored one is kept only if it is the one the manifest names
        let good5 = make_src_with_setup(t.path(), "s5", "5", "2026-10-31T14:00:00Z", Some(b"MZ good setup"), b"MZ good setup");
        publish(&s, &good5).unwrap();
        assert!(s.setup_path().is_some());
        fs::remove_file(good5.join("setup.exe")).unwrap();
        let mut m6 = manifest_for("6", &[("a.exe", b"aaa")]);
        m6.created = "2026-10-31T15:00:00Z".into();
        m6.setup_sha256 = mc_update::sha::hex(&mc_update::sha::sha256(b"MZ other"));
        let d6 = t.path().join("s6");
        write_host_dir(&d6, &SEED, &m6, &[("a.exe", b"aaa")]);
        assert_eq!(publish(&s, &d6).unwrap().setup, SetupState::None);
        assert!(s.setup_path().is_none(), "the stored setup is not the one version 6 names");
    }

    #[test]
    fn a_wrong_key_a_tampered_manifest_and_damaged_blobs_publish_nothing() {
        let t = tempfile::tempdir().unwrap();
        let s = Store::new(&t.path().join("app"));
        let files: [(&str, &[u8]); 2] = [("a.exe", b"aaa"), ("b.txt", b"bbb")];
        let src = make_src(t.path(), "suite-1-x", "1", "2026-10-31T10:00:00Z", &files);
        assert!(s.publish(&src, Some(&ed25519::public_key(&[1; 32])), &mut |_, _| {}).unwrap_err().contains("not signed"), "another key");
        assert!(s.publish(&src, None, &mut |_, _| {}).is_err(), "a build without a key");
        // a blob replaced by other bytes of the same length
        let sha = mc_update::sha::hex(&mc_update::sha::sha256(b"bbb"));
        fs::write(src.join("files").join(&sha), b"BBB").unwrap();
        assert!(publish(&s, &src).unwrap_err().contains("does not match"));
        // a missing blob and a wrong size
        fs::write(src.join("files").join(&sha), b"bb").unwrap();
        assert!(publish(&s, &src).unwrap_err().contains("bytes"));
        fs::remove_file(src.join("files").join(&sha)).unwrap();
        assert!(publish(&s, &src).unwrap_err().contains("no file for"));
        // a manifest edited after signing
        let mf = src.join("manifest.json");
        let t2 = fs::read_to_string(&mf).unwrap().replace("test build", "evil build");
        fs::write(&mf, t2).unwrap();
        assert!(publish(&s, &src).is_err());
        assert!(s.list().is_empty() && s.current_name().is_none(), "nothing became visible");
        assert!(fs::read_dir(s.blobs()).unwrap().flatten().all(|e| e.path().extension().is_none()), "no .part files left");
    }

    #[test]
    fn the_last_three_versions_stay_and_blobs_are_shared_then_collected() {
        let t = tempfile::tempdir().unwrap();
        let s = Store::new(&t.path().join("app"));
        let common: &[u8] = b"shared asset";
        let mut names = Vec::new();
        for i in 1..=5 {
            let own = format!("own {i}");
            let files: Vec<(&str, &[u8])> = vec![("shared.bin", common), ("own.txt", own.as_bytes())];
            let src = make_src(t.path(), &format!("s{i}"), &format!("0.7.{i}"), &format!("2026-10-31T10:0{i}:00Z"), &files);
            let p = publish(&s, &src).unwrap();
            assert_eq!(p.new_blobs, if i == 1 { 2 } else { 1 }, "the shared blob is stored once");
            names.push(p.name);
        }
        let l = s.list();
        assert_eq!(l.iter().map(|e| e.version.as_str()).collect::<Vec<_>>(), ["0.7.5", "0.7.4", "0.7.3"], "newest first, 3 kept");
        assert_eq!(s.current_name().as_deref(), Some(names[4].as_str()));
        // blobs: shared + 3 own
        assert_eq!(fs::read_dir(s.blobs()).unwrap().count(), 4);
        let gone = mc_update::sha::hex(&mc_update::sha::sha256(b"own 1"));
        assert!(s.blob_path(&gone).is_none(), "a blob of a pruned version is deleted");
    }

    #[test]
    fn rolling_back_keeps_the_current_version_through_pruning() {
        let t = tempfile::tempdir().unwrap();
        let s = Store::new(&t.path().join("app"));
        for i in 1..=3 {
            let src = make_src(t.path(), &format!("s{i}"), &format!("0.7.{i}"), &format!("2026-10-31T10:0{i}:00Z"), &[("f", format!("v{i}").as_bytes())]);
            publish(&s, &src).unwrap();
        }
        s.set_current("0.7.1-abcd1234").unwrap();
        assert!(s.list().iter().any(|e| e.current && e.version == "0.7.1"));
        let src = make_src(t.path(), "s4", "0.7.4", "2026-10-31T10:04:00Z", &[("f", b"v4")]);
        publish(&s, &src).unwrap();
        assert_eq!(s.list().len(), 3);
        assert!(s.set_current("nope").is_err() && s.set_current("../x").is_err());
        // the old one the user marked is kept only while it is among the newest or current
        s.set_current("0.7.2-abcd1234").unwrap();
        assert_eq!(s.current_name().as_deref(), Some("0.7.2-abcd1234"));
    }

    #[test]
    fn blob_names_and_sources_are_strict() {
        let ok = "a".repeat(64);
        assert!(is_blob_name(&ok));
        for bad in ["", "../x", &"A".repeat(64), &"a".repeat(63), &"a".repeat(65), &format!("{}/", "a".repeat(63)), &"g".repeat(64)] {
            assert!(!is_blob_name(bad), "{bad:?}");
        }
        let t = tempfile::tempdir().unwrap();
        let s = Store::new(t.path());
        assert!(s.blob_path("../../etc/passwd").is_none());
        // sources: a suite folder, a dist folder, the zip beside its suite folder
        let dist = t.path().join("dist");
        let d = make_src(&dist, "suite-0.7.1-abcd1234", "0.7.1", "2026-10-31T10:00:00Z", &[("f", b"x")]);
        assert_eq!(resolve_source(&d).unwrap(), d);
        assert_eq!(resolve_source(&dist).unwrap(), d);
        assert_eq!(resolve_source(t.path()).unwrap(), d, "a folder above dist");
        let zip = dist.join("mc164-rust-personal-v0.7.1-abcd1234.zip");
        fs::write(&zip, b"zip").unwrap();
        assert_eq!(resolve_source(&zip).unwrap(), d);
        let other = dist.join("mc164-rust-personal-v0.9.9-ffffffff.zip");
        fs::write(&other, b"zip").unwrap();
        assert!(resolve_source(&other).unwrap_err().contains("not next to it"));
        assert!(resolve_source(&dist.join("x.txt")).is_err());
        assert!(resolve_source(&t.path().join("nothing")).is_err());
        assert_eq!(default_source(&dist.display().to_string(), t.path()).unwrap(), d);
    }

    #[test]
    fn the_host_files_live_in_data_for_a_setup_folder_and_an_old_store_moves_once() {
        let t = tempfile::tempdir().unwrap();
        let app = t.path();
        assert_eq!(data_dir(app), app, "portable / source run: next to the program");
        std::fs::write(app.join("install-info.json"), b"{}").unwrap();
        let data = data_dir(app);
        assert_eq!(data, app.join("data"));
        // an older version's store, settings and firewall answer next to the exe
        std::fs::create_dir_all(app.join("published/blobs")).unwrap();
        std::fs::write(app.join("published/blobs/x"), b"blob").unwrap();
        std::fs::write(app.join("published/current.txt"), b"1.0-abc").unwrap();
        std::fs::write(app.join("builds-settings.json"), b"{\"port\":25581}").unwrap();
        let mut moved = migrate_to_data(app, &data);
        moved.sort();
        assert_eq!(moved, vec!["builds-settings.json", "published"]);
        assert_eq!(std::fs::read(data.join("published/blobs/x")).unwrap(), b"blob");
        assert_eq!(std::fs::read(data.join("builds-settings.json")).unwrap(), b"{\"port\":25581}");
        assert!(!app.join("published").exists() && !app.join("builds-settings.json").exists());
        assert_eq!(Store::new(&data).root(), data.join("published"));
        // a second start moves nothing; a store that is already in data is never replaced by an old one
        assert!(migrate_to_data(app, &data).is_empty());
        std::fs::create_dir_all(app.join("published")).unwrap();
        std::fs::write(app.join("published/current.txt"), b"old").unwrap();
        assert!(migrate_to_data(app, &data).is_empty());
        assert_eq!(std::fs::read(data.join("published/current.txt")).unwrap(), b"1.0-abc");
        assert!(app.join("published/current.txt").is_file(), "the old copy stays where it was");
        // portable: data is the program folder, nothing to move
        assert!(migrate_to_data(app, app).is_empty());
    }

    #[test]
    fn a_published_store_survives_the_move() {
        let t = tempfile::tempdir().unwrap();
        let app = t.path().join("app");
        std::fs::create_dir_all(&app).unwrap();
        let src = make_src(t.path(), "suite-1.0-aaaaaaaa", "1.0", "2026-10-31T10:00:00Z", &[("a.exe", b"aaa")]);
        publish(&Store::new(&app), &src).unwrap();
        std::fs::write(app.join("install-info.json"), b"{}").unwrap();
        let data = data_dir(&app);
        assert!(migrate_to_data(&app, &data).contains(&"published".to_string()));
        let moved = Store::new(&data);
        assert_eq!(moved.current_name().as_deref(), Some("1.0-abcd1234"));
        assert_eq!(moved.list().len(), 1);
    }

    #[test]
    fn version_numbers_compare_as_numbers() {
        assert!(version_key("0.7.10") > version_key("0.7.2"));
        assert!(version_key("0.6.23") < version_key("0.7.0"));
        assert_eq!(version_key("1.2-rc3"), vec![1, 2, 3]);
        assert!(version_key("").is_empty());
    }

    #[test]
    fn clearing_keeps_the_current_and_the_previous_version_and_the_files_they_use() {
        let t = tempfile::tempdir().unwrap();
        let s = Store::new(&t.path().join("app"));
        let common: &[u8] = b"shared asset";
        // the highest number has the OLDEST file date; the last published (0.7.3) is current
        let plan_files: [(&str, &str, &[u8]); 3] = [("0.7.2", "2026-10-31T10:03:00Z", b"own two"), ("0.7.10", "2026-10-31T10:01:00Z", b"own ten"), ("0.7.3", "2026-10-31T10:02:00Z", b"own three")];
        for (v, created, own) in plan_files {
            let files: Vec<(&str, &[u8])> = vec![("shared.bin", common), ("own.txt", own)];
            publish(&s, &make_src(t.path(), &format!("s{v}"), v, created, &files)).unwrap();
        }
        let stray = "f".repeat(64);
        fs::write(s.blobs().join(&stray), b"stale").unwrap();
        let plan = s.plan_clear_old();
        assert_eq!((plan.kept.as_str(), plan.previous.as_str()), ("0.7.3-abcd1234", "0.7.10-abcd1234"), "the live version and the one built before it");
        assert_eq!(plan.versions, [("0.7.2-abcd1234".to_string(), plan.versions[0].1)]);
        assert_eq!(plan.blobs.len(), 2, "its own file and the stray one; the shared blob and the kept versions' own files stay");
        // a publish after the list was made (it keeps the store's 3 newest by date, so 0.7.10 goes): the clear refuses the old list
        let late = make_src(t.path(), "late", "0.7.11", "2026-10-31T10:09:00Z", &[("shared.bin", common), ("own.txt", b"late")]);
        publish(&s, &late).unwrap();
        let before = s.list();
        assert!(s.clear_old(&plan).unwrap_err().contains("changed since"));
        assert_eq!(s.list(), before, "the refused clear deleted nothing");
        // the fresh plan keeps the live 0.7.11 and the version built before it (0.7.2) and drops the rest
        let plan = s.plan_clear_old();
        assert_eq!((plan.kept.as_str(), plan.previous.as_str()), ("0.7.11-abcd1234", "0.7.2-abcd1234"));
        let freed = s.clear_old(&plan).unwrap();
        assert!(freed >= b"own three".len() as u64, "{freed}");
        let l = s.list();
        assert_eq!(l.iter().map(|e| e.version.as_str()).collect::<Vec<_>>(), ["0.7.11", "0.7.2"]);
        assert!(l[0].current);
        assert_eq!(s.current_name().as_deref(), Some("0.7.11-abcd1234"));
        // both kept versions' files are all still there
        for name in ["0.7.11-abcd1234", "0.7.2-abcd1234"] {
            for sha in s.manifest_blobs(name).unwrap() {
                assert!(s.blob_path(&sha).is_some(), "{name} {sha}");
            }
        }
        assert_eq!(fs::read_dir(s.blobs()).unwrap().count(), 3, "the shared blob and the two own files");
        assert!(s.blob_path(&stray).is_none());
        assert!(s.plan_clear_old().is_empty(), "nothing left to clear");
    }

    /// Suite publishing audit 2026-11-25 S2: "Make current" on an older build (the newest is broken), then "Clear old updates": the rollback stays live.
    #[test]
    fn clearing_after_a_rollback_keeps_the_live_build_not_the_newest_number() {
        let t = tempfile::tempdir().unwrap();
        let s = Store::new(&t.path().join("app"));
        for (v, created, own) in [("0.9", "2026-10-31T09:00:00Z", &b"nine"[..]), ("1.0", "2026-10-31T10:00:00Z", b"good"), ("1.1", "2026-10-31T11:00:00Z", b"broken")] {
            publish(&s, &make_src(t.path(), &format!("s{v}"), v, created, &[("own.txt", own)])).unwrap();
        }
        s.set_current("1.0-abcd1234").unwrap();
        let plan = s.plan_clear_old();
        assert_eq!((plan.kept.as_str(), plan.previous.as_str()), ("1.0-abcd1234", "0.9-abcd1234"));
        assert_eq!(plan.versions.iter().map(|v| v.0.as_str()).collect::<Vec<_>>(), ["1.1-abcd1234"], "the broken newest build is what goes");
        s.clear_old(&plan).unwrap();
        assert_eq!(s.current_name().as_deref(), Some("1.0-abcd1234"), "the rollback is still live");
        let (m, _) = s.current_manifest().unwrap();
        let m: SuiteManifest = serde_json::from_slice(&m).unwrap();
        for f in &m.files {
            assert!(s.blob_path(&f.sha256).is_some(), "the live build's file {}", f.path);
        }
        assert_eq!(s.list().iter().map(|e| e.version.as_str()).collect::<Vec<_>>(), ["1.0", "0.9"]);
        // rolled back to the oldest: nothing older to keep as previous
        s.set_current("0.9-abcd1234").unwrap();
        let plan = s.plan_clear_old();
        assert_eq!((plan.kept.as_str(), plan.previous.as_str()), ("0.9-abcd1234", ""));
        s.clear_old(&plan).unwrap();
        assert_eq!(s.current_name().as_deref(), Some("0.9-abcd1234"));
        assert_eq!(s.list().len(), 1);
    }

    /// Audit S4: what a failed republish leaves aside is not a published version.
    #[test]
    fn leftover_aside_and_temp_folders_are_not_versions() {
        let t = tempfile::tempdir().unwrap();
        let s = Store::new(&t.path().join("app"));
        publish(&s, &make_src(t.path(), "a", "1.0", "2026-10-31T10:00:00Z", &[("a", b"aaa")])).unwrap();
        for left in [".old-1.0-abcd1234", ".tmp-1.0-abcd1234"] {
            fs::create_dir_all(s.versions().join(left)).unwrap();
            fs::copy(s.versions().join("1.0-abcd1234").join(suite::MANIFEST_FILE), s.versions().join(left).join(suite::MANIFEST_FILE)).unwrap();
        }
        assert_eq!(s.list().len(), 1, "no rollback target is offered for them");
        assert!(s.set_current(".old-1.0-abcd1234").is_err());
        // they take no keep slot: three real versions after them all stay
        for (i, v) in ["1.1", "1.2"].iter().enumerate() {
            publish(&s, &make_src(t.path(), &format!("s{v}"), v, &format!("2026-10-31T1{}:00:00Z", i + 1), &[("a", v.as_bytes())])).unwrap();
        }
        assert_eq!(s.list().len(), 3);
    }

    /// Audit S5: a rollback or a clean-up cannot run while a publish copies (the plan check passes before the new blobs exist).
    #[test]
    fn a_clean_up_or_rollback_is_refused_while_a_publish_runs() {
        let t = tempfile::tempdir().unwrap();
        let s = Store::new(&t.path().join("app"));
        let common: &[u8] = b"shared with the old one";
        publish(&s, &make_src(t.path(), "a", "1.0", "2026-10-31T09:00:00Z", &[("c", common), ("o", b"old only")])).unwrap();
        publish(&s, &make_src(t.path(), "b", "1.1", "2026-10-31T10:00:00Z", &[("n", b"b only")])).unwrap();
        // a third version that shares a file with 1.0 only; while it copies its new blob, the clear and the rollback come in
        let third = make_src(t.path(), "c", "1.2", "2026-10-31T11:00:00Z", &[("c", common), ("x", b"brand new blob")]);
        let mut seen = Vec::new();
        s.publish(&third, Some(&key()), &mut |_, _| {
            seen.push((s.clear_old(&StoreClear { kept: "1.1-abcd1234".into(), versions: vec![("1.0-abcd1234".into(), 1)], ..StoreClear::default() }), s.set_current("1.0-abcd1234")));
        })
        .unwrap();
        assert!(!seen.is_empty());
        for (clear, cur) in seen {
            assert!(clear.unwrap_err().contains("running"));
            assert!(cur.unwrap_err().contains("running"));
        }
        assert_eq!(s.current_name().as_deref(), Some("1.2-abcd1234"));
        // afterwards the store is free again
        assert!(s.set_current("1.1-abcd1234").is_ok());
    }

    /// Audit S6: a manifest that cannot be read for a moment must not make the clean-up delete the blobs of that version.
    #[test]
    fn an_unreadable_manifest_stops_the_blob_clean_up() {
        let t = tempfile::tempdir().unwrap();
        let s = Store::new(&t.path().join("app"));
        publish(&s, &make_src(t.path(), "a", "1.0", "2026-10-31T09:00:00Z", &[("o", b"old only")])).unwrap();
        publish(&s, &make_src(t.path(), "b", "1.1", "2026-10-31T10:00:00Z", &[("n", b"live only")])).unwrap();
        let live = s.manifest_blobs("1.1-abcd1234").unwrap();
        let mf = s.versions().join("1.1-abcd1234").join(suite::MANIFEST_FILE);
        let good = fs::read(&mf).unwrap();
        fs::write(&mf, b"{ half written").unwrap();
        s.prune();
        for sha in &live {
            assert!(s.blobs().join(sha).is_file(), "the live version's blob {sha} survived");
        }
        // readable again: the clean-up works as before (a stray blob goes)
        fs::write(&mf, good).unwrap();
        let stray = "d".repeat(64);
        fs::write(s.blobs().join(&stray), b"stale").unwrap();
        s.prune();
        assert!(!s.blobs().join(&stray).exists());
        for sha in &live {
            assert!(s.blobs().join(sha).is_file());
        }
    }

    /// A version (not the live one) whose manifest does not parse is quarantined and logged; the blob clean-up goes on and keeps what the readable
    /// manifests list.
    #[test]
    fn a_corrupt_old_version_is_quarantined_and_the_blob_clean_up_goes_on() {
        let t = tempfile::tempdir().unwrap();
        let s = Store::new(&t.path().join("app"));
        publish(&s, &make_src(t.path(), "a", "1.0", "2026-10-31T09:00:00Z", &[("o", b"old only")])).unwrap();
        publish(&s, &make_src(t.path(), "b", "1.1", "2026-10-31T10:00:00Z", &[("m", b"middle only")])).unwrap();
        publish(&s, &make_src(t.path(), "c", "1.2", "2026-10-31T11:00:00Z", &[("n", b"live only")])).unwrap();
        let readable: BTreeSet<String> = s.manifest_blobs("1.1-abcd1234").unwrap().union(&s.manifest_blobs("1.2-abcd1234").unwrap()).cloned().collect();
        fs::write(s.versions().join("1.0-abcd1234").join(suite::MANIFEST_FILE), b"{ corrupt").unwrap();
        let stray = "d".repeat(64);
        fs::write(s.blobs().join(&stray), b"stale").unwrap();
        s.prune();
        assert!(!s.blobs().join(&stray).exists(), "the clean-up was not blocked by the corrupt folder");
        for sha in &readable {
            assert!(s.blobs().join(sha).is_file(), "blob {sha} of a readable version survived");
        }
        assert!(s.versions().join(".corrupt-1.0-abcd1234").is_dir(), "the corrupt folder is quarantined");
        assert!(!s.versions().join("1.0-abcd1234").exists());
        assert_eq!(s.list().iter().map(|e| e.version.as_str()).collect::<Vec<_>>(), ["1.2", "1.1"], "it no longer lists");
        assert_eq!(s.current_name().as_deref(), Some("1.2-abcd1234"));
    }

    #[test]
    fn one_published_version_clears_nothing() {
        let t = tempfile::tempdir().unwrap();
        let s = Store::new(&t.path().join("app"));
        publish(&s, &make_src(t.path(), "one", "0.7.1", "2026-10-31T10:00:00Z", &[("a", b"aaa")])).unwrap();
        let stray = "e".repeat(64);
        fs::write(s.blobs().join(&stray), b"stale").unwrap();
        let plan = s.plan_clear_old();
        assert!(plan.is_empty() && plan.kept.is_empty());
        assert_eq!(s.clear_old(&plan).unwrap(), 0);
        assert_eq!(s.list().len(), 1);
        assert!(s.blobs().join(&stray).is_file(), "not even a stray blob is deleted with one version");
        assert_eq!(s.current_name().as_deref(), Some("0.7.1-abcd1234"));
    }
}
