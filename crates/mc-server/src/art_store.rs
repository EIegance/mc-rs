//! CUSTOM-ART A2 / ART-MANAGE M1: the server's store of uploaded art (`docs/extensions/custom-art/PLAN.md` section 4, `MANAGE-PLAN.md` section 5). Content addressed: a blob is
//! named by the sha256 of its bytes (64 lowercase hex digits; the name is the only thing ever taken from the network and it is never joined to a path unless it is exactly
//! that), kept in the world folder as `<world>/custom_art/blobs/<hh>/<sha256>.<png|ogg>` with an index `<world>/custom_art/index.json` (written to a temporary file and
//! renamed) and the per-player table `players.json` ([`crate::art_limits`]). The index is owned by the server thread; the blob files are written by the validation worker
//! before the index row exists, so a row always has its file.
//!
//! **Store v2** (index `"version": 2`): a file has **owners** (every player who uploaded the same bytes; each is charged for it, the file stays until the last owner
//! deletes it). A delete moves the blob to `trash/<hh>/` and flips the row to `removed` (`removed_at`, `removed_by`: a player's name, or [`BY_OPERATOR`]); a restore moves it
//! back; a purge (after `ca-trash-days`, or on command) deletes blob and row. `uploader` is still written (= the first owner) so an older build reads the file. A v1 index
//! (no `owners`) migrates on open: owners = [uploader]; it is written back as v2 at the next change.

use crate::art_limits::PlayerTable;
use mc_net::art_channel::{self as ch, Kind, Meta};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The `removed_by` of an operator's removal (console, `art delete <hash>`): the owners may not bring the file back by uploading it again.
pub const BY_OPERATOR: &str = "#server";
/// `removed_by` of a file `art prune` moved to the trash (ART-MANAGE M5): unlike an operator's removal its owners may restore it (My Art) or upload it again.
pub const BY_PRUNE: &str = "#prune";
/// Seconds in a day (the trash age is counted in days).
pub const DAY_SECS: u64 = 86_400;
/// The version `save` writes.
pub const INDEX_VERSION: u64 = 2;

/// The state of a stored file. A removed file's blob is in the trash (until purged): items in a chest or a far chunk still point at the hash, a removed hash serves a placeholder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Live,
    /// Waiting for an operator (`ca_approval`, a later slice); served like a live one for now.
    Pending,
    Removed,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            State::Live => "live",
            State::Pending => "pending",
            State::Removed => "removed",
        }
    }
    fn from_name(s: &str) -> Option<State> {
        Some(match s {
            "live" => State::Live,
            "pending" => State::Pending,
            "removed" => State::Removed,
            _ => return None,
        })
    }
}

/// One stored file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The 64 lowercase hex digits of the sha256 of the file.
    pub hash: String,
    pub meta: Meta,
    /// Everyone who uploaded these bytes, the first uploader first; never empty. A removed row keeps its owners (they may restore it).
    pub owners: Vec<String>,
    /// Unix seconds.
    pub created: u64,
    pub bytes: u64,
    pub title: String,
    pub state: State,
    /// Unix seconds of the removal (`None` for a live row, and for a v1 removal, which never expires).
    pub removed_at: Option<u64>,
    /// A player's name, or [`BY_OPERATOR`].
    pub removed_by: Option<String>,
    /// "Show instead" (a later slice): the hash of another stored file served in place of this one.
    pub instead: Option<String>,
}

impl Row {
    /// A new live row owned by `uploader`.
    pub fn new(hash: String, meta: Meta, uploader: &str, created: u64, bytes: u64, title: String) -> Row {
        Row { hash, meta, owners: vec![uploader.to_string()], created, bytes, title, state: State::Live, removed_at: None, removed_by: None, instead: None }
    }

    pub fn kind(&self) -> Kind {
        self.meta.kind()
    }

    /// The first owner.
    pub fn uploader(&self) -> &str {
        self.owners.first().map(String::as_str).unwrap_or("")
    }

    /// Whether `name` owns the file (names compare case-insensitively, as player names do).
    pub fn owned_by(&self, name: &str) -> bool {
        self.owners.iter().any(|o| o.eq_ignore_ascii_case(name))
    }

    fn to_json(&self) -> Value {
        let mut v = json!({
            "hash": self.hash, "uploader": self.uploader(), "owners": self.owners, "created": self.created, "bytes": self.bytes,
            "title": self.title, "state": self.state.name(),
        });
        if let Some(t) = self.removed_at {
            v["removed_at"] = t.into();
        }
        if let Some(b) = &self.removed_by {
            v["removed_by"] = b.as_str().into();
        }
        if let Some(i) = &self.instead {
            v["instead"] = i.as_str().into();
        }
        match self.meta {
            Meta::Painting { w, h, px } => {
                v["kind"] = "painting".into();
                v["w"] = w.into();
                v["h"] = h.into();
                v["px"] = px.into();
            }
            Meta::Disc { seconds, signal } => {
                v["kind"] = "disc".into();
                v["seconds"] = seconds.into();
                v["signal"] = signal.into();
            }
        }
        v
    }

    /// Reads a row of either version (v1 has no `owners`: the uploader owns it).
    fn from_json(v: &Value) -> Option<Row> {
        let hash = v.get("hash")?.as_str()?.to_string();
        if !mc_core::custom_art::tag::valid_hash(&hash) {
            return None;
        }
        let num = |k: &str| v.get(k).and_then(Value::as_u64);
        let text = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        let meta = match v.get("kind")?.as_str()? {
            "painting" => Meta::Painting { w: num("w")?.try_into().ok()?, h: num("h")?.try_into().ok()?, px: num("px")?.try_into().ok()? },
            "disc" => Meta::Disc { seconds: num("seconds")?.try_into().ok()?, signal: num("signal")?.try_into().ok()? },
            _ => return None,
        };
        let uploader = v.get("uploader")?.as_str()?.to_string();
        let mut owners: Vec<String> = v.get("owners").and_then(Value::as_array).map(|a| a.iter().filter_map(|o| o.as_str().map(str::to_string)).collect()).unwrap_or_default();
        if owners.is_empty() {
            owners.push(uploader);
        }
        Some(Row {
            hash,
            meta,
            owners,
            created: num("created")?,
            bytes: num("bytes")?,
            title: text("title").unwrap_or_default(),
            state: State::from_name(v.get("state")?.as_str()?)?,
            removed_at: num("removed_at"),
            removed_by: text("removed_by"),
            instead: text("instead"),
        })
    }
}

/// What a player has stored (live and pending files; removed ones are free again). Shared files count for every owner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub bytes: u64,
    pub paintings: u32,
    pub discs: u32,
    pub painting_bytes: u64,
    pub disc_bytes: u64,
}

/// What [`ArtStore::remove_owner`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnerRemoved {
    /// The player did not own the file (or it is unknown / already removed): nothing changed.
    NotOwner,
    /// Other owners remain: the file stays live for them.
    Shared { remaining: usize },
    /// That was the last owner: the file is in the trash.
    Trashed,
}

/// The running totals of the store (audit 1122 #3: a quota check or a Begin scanned every row, twice): the bytes held for the owners and what each owner has stored,
/// built by one pass over the rows the first time they are asked for after a change and kept until the next change.
#[derive(Default)]
struct Totals {
    total_bytes: u64,
    by_owner: HashMap<String, Usage>,
}

/// The index and the blobs of one world.
pub struct ArtStore {
    dir: PathBuf,
    rows: BTreeMap<String, Row>,
    players: PlayerTable,
    /// `None` after any change of the rows (see [`Totals`]); filled by `usage` / `total_bytes`.
    totals: Mutex<Option<Totals>>,
}

/// The path of a blob under `dir` (the world's `custom_art` folder): `blobs/<first two digits>/<hash>.<ext>`. `hash` must be 64 lowercase hex digits.
pub fn blob_path(dir: &Path, hash: &str, kind: Kind) -> Option<PathBuf> {
    mc_core::custom_art::tag::valid_hash(hash).then(|| dir.join("blobs").join(&hash[..2]).join(format!("{hash}.{}", kind.ext())))
}

/// The path of a trashed blob: `trash/<first two digits>/<hash>.<ext>`.
pub fn trash_path(dir: &Path, hash: &str, kind: Kind) -> Option<PathBuf> {
    mc_core::custom_art::tag::valid_hash(hash).then(|| dir.join("trash").join(&hash[..2]).join(format!("{hash}.{}", kind.ext())))
}

/// Writes a blob (temporary name, then rename). Called by the validation worker.
pub fn write_blob(dir: &Path, hash: &str, kind: Kind, bytes: &[u8]) -> std::io::Result<()> {
    let path = blob_path(dir, hash, kind).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a hash"))?;
    std::fs::create_dir_all(path.parent().expect("a blob folder"))?;
    let tmp = path.with_extension("tmp");
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, &path)
}

/// Moves a file, creating the target folder; a missing source is not an error (the row had lost its file) and says so with `false`.
fn move_file(from: &Path, to: &Path) -> std::io::Result<bool> {
    if !from.exists() {
        return Ok(false);
    }
    std::fs::create_dir_all(to.parent().expect("a folder"))?;
    std::fs::rename(from, to)?;
    Ok(true)
}

impl ArtStore {
    /// Opens (and creates) the store in `dir`. A missing index is an empty store; an index that does not parse (or has a newer version) is an error (nothing is
    /// overwritten). A v1 index is migrated in memory and written back as v2 with the next change.
    pub fn open(dir: impl Into<PathBuf>) -> std::io::Result<ArtStore> {
        let dir = dir.into();
        std::fs::create_dir_all(dir.join("blobs"))?;
        let mut rows = BTreeMap::new();
        match std::fs::read(dir.join("index.json")) {
            Ok(bytes) => {
                let bad = |what: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, format!("custom_art/index.json: {what}"));
                let v: Value = serde_json::from_slice(&bytes).map_err(|e| bad(&e.to_string()))?;
                if v.get("version").and_then(Value::as_u64).unwrap_or(1) > INDEX_VERSION {
                    return Err(bad("written by a newer version of the game"));
                }
                for r in v.get("files").and_then(Value::as_array).ok_or_else(|| bad("no files list"))? {
                    let row = Row::from_json(r).ok_or_else(|| bad("a row is malformed"))?;
                    rows.insert(row.hash.clone(), row);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        let players = PlayerTable::open(dir.join("players.json"))?;
        Ok(ArtStore { dir, rows, players, totals: Mutex::new(None) })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn row(&self, hash_hex: &str) -> Option<&Row> {
        self.rows.get(hash_hex)
    }

    pub fn rows(&self) -> impl Iterator<Item = &Row> {
        self.rows.values()
    }

    pub fn players(&self) -> &PlayerTable {
        &self.players
    }

    pub fn players_mut(&mut self) -> &mut PlayerTable {
        &mut self.players
    }

    /// What `owner` has stored (names compare case-insensitively, as player names do). A file owned by several players counts for each.
    pub fn usage(&self, owner: &str) -> Usage {
        self.with_totals(|t| t.by_owner.get(&owner.to_ascii_lowercase()).copied().unwrap_or_default())
    }

    /// The bytes of the files held for their owners (live and pending; each file once, whatever its owners). The global cap counts this.
    pub fn total_bytes(&self) -> u64 {
        self.with_totals(|t| t.total_bytes)
    }

    /// Runs `f` on the running totals, building them (one pass over the rows) when a change dropped them.
    fn with_totals<T>(&self, f: impl FnOnce(&Totals) -> T) -> T {
        let mut guard = self.totals.lock().unwrap_or_else(|e| e.into_inner());
        let t = guard.get_or_insert_with(|| {
            let mut t = Totals::default();
            for r in self.rows.values().filter(|r| r.state != State::Removed) {
                t.total_bytes += r.bytes;
                // (a name twice in `owners` counts once, as `owned_by` did)
                let mut seen: Vec<String> = Vec::with_capacity(r.owners.len());
                for o in &r.owners {
                    let k = o.to_ascii_lowercase();
                    if seen.contains(&k) {
                        continue;
                    }
                    let u = t.by_owner.entry(k.clone()).or_default();
                    u.bytes += r.bytes;
                    match r.kind() {
                        Kind::Painting => {
                            u.paintings += 1;
                            u.painting_bytes += r.bytes;
                        }
                        Kind::Disc => {
                            u.discs += 1;
                            u.disc_bytes += r.bytes;
                        }
                    }
                    seen.push(k);
                }
            }
            t
        });
        f(t)
    }

    /// The rows for a change: the running totals are dropped (rebuilt by the next `usage` / `total_bytes`).
    fn rows_mut(&mut self) -> &mut BTreeMap<String, Row> {
        *self.totals.get_mut().unwrap_or_else(|e| e.into_inner()) = None;
        &mut self.rows
    }

    /// The files in the trash and their bytes.
    pub fn trash_stats(&self) -> (usize, u64) {
        self.rows.values().filter(|r| r.state == State::Removed).fold((0, 0), |(n, b), r| (n + 1, b + r.bytes))
    }

    /// Makes room for `need` more bytes under `cap`, counting the trash as held bytes (audit 1124 M1: a player could upload, delete and upload again, each round
    /// leaving a blob in the trash that no cap counted): the oldest trashed files are purged until the live files, the trash and `need` fit. `Ok(false)` when the
    /// live files alone leave no room (nothing is purged then: live art is never lost for this). A removal of a v1 index (no `removed_at`) is purged last.
    pub fn make_room(&mut self, need: u64, cap: u64) -> std::io::Result<bool> {
        let live = self.total_bytes();
        if live.saturating_add(need) > cap {
            return Ok(false);
        }
        let (_, mut trash) = self.trash_stats();
        if live.saturating_add(trash).saturating_add(need) <= cap {
            return Ok(true);
        }
        let mut order: Vec<(u64, String, u64)> = self.rows.values().filter(|r| r.state == State::Removed).map(|r| (r.removed_at.unwrap_or(u64::MAX), r.hash.clone(), r.bytes)).collect();
        order.sort();
        let mut purged = false;
        let mut result = Ok(true);
        for (_, hash, bytes) in order {
            if live.saturating_add(trash).saturating_add(need) <= cap {
                break;
            }
            match self.purge_one(&hash) {
                Ok(true) => {
                    trash = trash.saturating_sub(bytes);
                    purged = true;
                }
                Ok(false) => {}
                Err(e) => {
                    result = Err(e);
                    break;
                }
            }
        }
        if purged {
            self.save()?;
        }
        result
    }

    /// Adds a row whose blob file already exists, and saves the index. A row for a hash that is already stored (two players uploading the same new file at once) joins
    /// the owners of the stored one instead.
    pub fn add(&mut self, row: Row) -> std::io::Result<()> {
        if let Some(old) = self.rows_mut().get_mut(&row.hash) {
            for o in row.owners {
                if !old.owned_by(&o) {
                    old.owners.push(o);
                }
            }
        } else {
            self.rows_mut().insert(row.hash.clone(), row);
        }
        self.save()
    }

    /// Makes `name` an owner of a stored file; false for an unknown hash. Already an owner: nothing changes.
    pub fn add_owner(&mut self, hash_hex: &str, name: &str) -> std::io::Result<bool> {
        let Some(r) = self.rows_mut().get_mut(hash_hex) else { return Ok(false) };
        if !r.owned_by(name) {
            r.owners.push(name.to_string());
            self.save()?;
        }
        Ok(true)
    }

    /// "Show instead" (ART-MANAGE M4): names another stored file shown in place of this one when it is removed (`None` clears it); false for an unknown hash.
    pub fn set_instead(&mut self, hash_hex: &str, instead: Option<String>) -> std::io::Result<bool> {
        let Some(r) = self.rows_mut().get_mut(hash_hex) else { return Ok(false) };
        r.instead = instead;
        self.save()?;
        Ok(true)
    }

    /// Changes a file's state (an operator's removal, a later slice's approval); false for an unknown hash. Does not move the blob: see [`ArtStore::trash`].
    pub fn set_state(&mut self, hash_hex: &str, state: State) -> std::io::Result<bool> {
        let Some(r) = self.rows_mut().get_mut(hash_hex) else { return Ok(false) };
        r.state = state;
        self.save()?;
        Ok(true)
    }

    /// A player deletes a file of theirs: they stop owning it; with no owner left the file goes to the trash (`by` = that player, so they may restore it).
    pub fn remove_owner(&mut self, hash_hex: &str, name: &str, now: u64) -> std::io::Result<OwnerRemoved> {
        let Some(r) = self.rows.get(hash_hex) else { return Ok(OwnerRemoved::NotOwner) };
        if r.state == State::Removed || !r.owned_by(name) {
            return Ok(OwnerRemoved::NotOwner);
        }
        if r.owners.len() > 1 {
            let r = self.rows_mut().get_mut(hash_hex).expect("the row");
            r.owners.retain(|o| !o.eq_ignore_ascii_case(name));
            let remaining = r.owners.len();
            self.save()?;
            return Ok(OwnerRemoved::Shared { remaining });
        }
        // (the last owner stays in the row: it is who may restore it)
        let by = r.owners[0].clone();
        self.trash(hash_hex, &by, now)?;
        Ok(OwnerRemoved::Trashed)
    }

    /// Moves a file to the trash for everybody (`by`: a player's name or [`BY_OPERATOR`]); false when there is no such live file.
    pub fn trash(&mut self, hash_hex: &str, by: &str, now: u64) -> std::io::Result<bool> {
        let Some(r) = self.rows.get(hash_hex) else { return Ok(false) };
        if r.state == State::Removed {
            return Ok(false);
        }
        let kind = r.kind();
        if let (Some(from), Some(to)) = (blob_path(&self.dir, hash_hex, kind), trash_path(&self.dir, hash_hex, kind)) {
            move_file(&from, &to)?;
        }
        let r = self.rows_mut().get_mut(hash_hex).expect("the row");
        r.state = State::Removed;
        r.removed_at = Some(now);
        r.removed_by = Some(by.to_string());
        self.save()?;
        Ok(true)
    }

    /// Brings a trashed file back (its blob moves out of the trash; a legacy removal's blob never left); `Ok(false)` when the file is not in the trash. An `Err` of kind
    /// `NotFound` says the blob is gone from both places.
    pub fn restore(&mut self, hash_hex: &str) -> std::io::Result<bool> {
        let Some(r) = self.rows.get(hash_hex) else { return Ok(false) };
        if r.state != State::Removed {
            return Ok(false);
        }
        let kind = r.kind();
        let (blob, trash) = (blob_path(&self.dir, hash_hex, kind), trash_path(&self.dir, hash_hex, kind));
        if let (Some(blob), Some(trash)) = (blob, trash) {
            if !move_file(&trash, &blob)? && !blob.exists() {
                return Err(std::io::Error::new(std::io::ErrorKind::NotFound, "the file is no longer in the trash"));
            }
        }
        let r = self.rows_mut().get_mut(hash_hex).expect("the row");
        r.state = State::Live;
        r.removed_at = None;
        r.removed_by = None;
        self.save()?;
        Ok(true)
    }

    /// Deletes the blob and the row of a trashed file for good; false when the file is not in the trash.
    pub fn purge(&mut self, hash_hex: &str) -> std::io::Result<bool> {
        if !self.purge_one(hash_hex)? {
            return Ok(false);
        }
        self.save()?;
        Ok(true)
    }

    fn purge_one(&mut self, hash_hex: &str) -> std::io::Result<bool> {
        let Some(r) = self.rows.get(hash_hex) else { return Ok(false) };
        if r.state != State::Removed {
            return Ok(false);
        }
        let kind = r.kind();
        for p in [trash_path(&self.dir, hash_hex, kind), blob_path(&self.dir, hash_hex, kind)].into_iter().flatten() {
            match std::fs::remove_file(&p) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        self.rows_mut().remove(hash_hex);
        Ok(true)
    }

    /// Purges the trashed files older than `days` days at `now` (0: every one), or every trashed file with `all`. Returns the hashes. A removal of a v1 index (no
    /// `removed_at`) never expires.
    pub fn purge_trash(&mut self, now: u64, days: Option<u32>) -> std::io::Result<Vec<String>> {
        let due: Vec<String> = self
            .rows
            .values()
            .filter(|r| r.state == State::Removed)
            .filter(|r| match days {
                None => true,
                Some(d) => r.removed_at.is_some_and(|t| t.saturating_add(d as u64 * DAY_SECS) <= now),
            })
            .map(|r| r.hash.clone())
            .collect();
        let mut done = Vec::new();
        for h in due {
            if self.purge_one(&h)? {
                done.push(h);
            }
        }
        if !done.is_empty() {
            self.save()?;
        }
        Ok(done)
    }

    fn save(&self) -> std::io::Result<()> {
        let v = json!({ "version": INDEX_VERSION, "files": self.rows.values().map(Row::to_json).collect::<Vec<_>>() });
        let tmp = self.dir.join("index.json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&v).expect("the index serialises"))?;
        std::fs::rename(&tmp, self.dir.join("index.json"))
    }

    /// Up to `len` bytes of the file from `offset` (fewer at its end).
    pub fn read_range(&self, row: &Row, offset: u64, len: usize) -> std::io::Result<Vec<u8>> {
        let path = blob_path(&self.dir, &row.hash, row.kind()).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a hash"))?;
        let mut f = std::fs::File::open(path)?;
        f.seek(SeekFrom::Start(offset))?;
        let mut buf = Vec::new();
        f.take(len as u64).read_to_end(&mut buf)?;
        Ok(buf)
    }
}

/// The hash of a file as a row key.
pub fn key(hash: &ch::Hash) -> String {
    ch::hex(hash)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Tmp(PathBuf);
    impl Tmp {
        fn new(tag: &str) -> Tmp {
            let p = std::env::temp_dir().join(format!("mc_art_store_{}_{tag}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            Tmp(p)
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn row(seed: u8, uploader: &str, meta: Meta, bytes: u64) -> Row {
        Row::new(key(&ch::sha256(&[seed])), meta, uploader, 1_700_000_000, bytes, format!("t{seed}"))
    }

    /// A row with a real blob file under `s`.
    fn stored(s: &mut ArtStore, seed: u8, uploader: &str, meta: Meta) -> String {
        let r = row(seed, uploader, meta, 10);
        write_blob(s.dir(), &r.hash, r.kind(), &[seed; 10]).unwrap();
        let h = r.hash.clone();
        s.add(r).unwrap();
        h
    }

    const PAINTING: Meta = Meta::Painting { w: 2, h: 1, px: 16 };
    const DISC: Meta = Meta::Disc { seconds: 30, signal: 7 };
    const NOW: u64 = 1_800_000_000;

    #[test]
    fn blob_names_are_only_ever_64_lowercase_hex_digits() {
        let d = Path::new("/w/custom_art");
        let h = ch::hex(&ch::sha256(b"x"));
        assert_eq!(blob_path(d, &h, Kind::Painting).unwrap(), d.join("blobs").join(&h[..2]).join(format!("{h}.png")));
        assert!(blob_path(d, &h, Kind::Disc).unwrap().to_string_lossy().ends_with(".ogg"));
        assert!(trash_path(d, &h, Kind::Disc).unwrap().to_string_lossy().contains("trash"));
        for bad in ["", "../../etc/passwd", &h[..63], &h.to_uppercase(), &format!("{h}0"), "..", &format!("{}/..", &h[..61])] {
            assert!(blob_path(d, bad, Kind::Painting).is_none(), "{bad:?}");
            assert!(trash_path(d, bad, Kind::Painting).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn rows_survive_a_restart_and_usage_counts_per_owner() {
        let t = Tmp::new("restart");
        let mut s = ArtStore::open(&t.0).unwrap();
        assert!(s.is_empty());
        s.add(row(1, "Alice", PAINTING, 1000)).unwrap();
        s.add(row(2, "alice", DISC, 5000)).unwrap();
        s.add(row(3, "Bob", PAINTING, 700)).unwrap();
        assert_eq!(s.usage("ALICE"), Usage { bytes: 6000, paintings: 1, discs: 1, painting_bytes: 1000, disc_bytes: 5000 });
        assert_eq!(s.usage("bob"), Usage { bytes: 700, paintings: 1, discs: 0, painting_bytes: 700, disc_bytes: 0 });
        assert_eq!(s.usage("nobody"), Usage::default());
        assert!(s.set_state(&key(&ch::sha256(&[2])), State::Removed).unwrap());
        assert!(!s.set_state(&key(&ch::sha256(&[99])), State::Removed).unwrap());
        assert_eq!(s.usage("alice"), Usage { bytes: 1000, paintings: 1, discs: 0, painting_bytes: 1000, disc_bytes: 0 }, "removing frees the quota");
        assert_eq!(s.total_bytes(), 1700);
        drop(s);
        let s = ArtStore::open(&t.0).unwrap();
        assert_eq!(s.len(), 3);
        let r = s.row(&key(&ch::sha256(&[1]))).unwrap();
        assert_eq!((r.meta, r.uploader(), r.bytes, r.title.as_str(), r.state, r.created), (PAINTING, "Alice", 1000, "t1", State::Live, 1_700_000_000));
        assert_eq!(s.row(&key(&ch::sha256(&[2]))).unwrap().state, State::Removed);
        assert_eq!(s.row(&key(&ch::sha256(&[2]))).unwrap().meta, DISC);
        assert!(!t.0.join("index.json.tmp").exists(), "written by rename");
    }

    #[test]
    fn a_broken_index_is_an_error_and_is_not_overwritten() {
        let t = Tmp::new("broken");
        std::fs::create_dir_all(&t.0).unwrap();
        for text in ["not json", "{}", r#"{"files":[{"hash":"../x"}]}"#, r#"{"files":[{"hash":"zz"}]}"#, r#"{"version":3,"files":[]}"#] {
            std::fs::write(t.0.join("index.json"), text).unwrap();
            assert!(ArtStore::open(&t.0).is_err(), "{text}");
            assert_eq!(std::fs::read_to_string(t.0.join("index.json")).unwrap(), text);
        }
    }

    #[test]
    fn blobs_are_written_whole_and_read_in_ranges() {
        let t = Tmp::new("blobs");
        let mut s = ArtStore::open(&t.0).unwrap();
        let bytes: Vec<u8> = (0..1000u32).map(|i| (i % 251) as u8).collect();
        let hash = key(&ch::sha256(&bytes));
        write_blob(s.dir(), &hash, Kind::Painting, &bytes).unwrap();
        s.add(Row::new(hash.clone(), PAINTING, "a", 1, 1000, String::new())).unwrap();
        let r = s.row(&hash).unwrap().clone();
        assert_eq!(s.read_range(&r, 0, 1000).unwrap(), bytes);
        assert_eq!(s.read_range(&r, 990, 100).unwrap(), bytes[990..]);
        assert_eq!(s.read_range(&r, 400, 10).unwrap(), bytes[400..410]);
        assert!(s.read_range(&r, 5000, 10).unwrap().is_empty());
        assert!(write_blob(s.dir(), "../evil", Kind::Disc, b"x").is_err());
    }

    #[test]
    fn a_shared_file_is_charged_to_every_owner_and_counted_once_in_the_total() {
        let t = Tmp::new("owners");
        let mut s = ArtStore::open(&t.0).unwrap();
        let h = stored(&mut s, 1, "Alice", PAINTING);
        assert!(s.add_owner(&h, "bob").unwrap());
        assert!(s.add_owner(&h, "BOB").unwrap(), "already an owner: no change");
        assert!(!s.add_owner(&key(&ch::sha256(&[99])), "bob").unwrap());
        assert_eq!(s.row(&h).unwrap().owners, ["Alice", "bob"]);
        assert_eq!(s.usage("alice").bytes, 10);
        assert_eq!(s.usage("Bob").bytes, 10, "charged too");
        assert_eq!(s.total_bytes(), 10, "one file on disk");
        // two players finishing the same new upload: the second row joins the first
        s.add(row(1, "Carol", PAINTING, 10)).unwrap();
        assert_eq!(s.row(&h).unwrap().owners, ["Alice", "bob", "Carol"]);
        assert_eq!(s.len(), 1);
    }

    #[test]
    fn deleting_keeps_a_shared_file_until_the_last_owner_then_trashes_and_restores_it() {
        let t = Tmp::new("trash");
        let mut s = ArtStore::open(&t.0).unwrap();
        let h = stored(&mut s, 1, "Alice", PAINTING);
        s.add_owner(&h, "Bob").unwrap();
        assert_eq!(s.remove_owner(&h, "carol", NOW).unwrap(), OwnerRemoved::NotOwner);
        assert_eq!(s.remove_owner(&h, "ALICE", NOW).unwrap(), OwnerRemoved::Shared { remaining: 1 });
        assert_eq!(s.row(&h).unwrap().state, State::Live);
        assert_eq!(s.usage("alice"), Usage::default(), "freed for the one who deleted");
        let blob = blob_path(s.dir(), &h, Kind::Painting).unwrap();
        let trash = trash_path(s.dir(), &h, Kind::Painting).unwrap();
        assert!(blob.exists());
        assert_eq!(s.remove_owner(&h, "bob", NOW).unwrap(), OwnerRemoved::Trashed);
        let r = s.row(&h).unwrap();
        assert_eq!((r.state, r.removed_at, r.removed_by.as_deref(), r.owners.as_slice()), (State::Removed, Some(NOW), Some("Bob"), ["Bob".to_string()].as_slice()));
        assert!(!blob.exists() && trash.exists(), "the blob moved to the trash");
        assert_eq!(s.usage("bob"), Usage::default());
        assert_eq!(s.total_bytes(), 0);
        assert_eq!(s.trash_stats(), (1, 10));
        assert_eq!(s.remove_owner(&h, "bob", NOW).unwrap(), OwnerRemoved::NotOwner, "already in the trash");
        // restore
        assert!(s.restore(&h).unwrap());
        assert!(blob.exists() && !trash.exists());
        let r = s.row(&h).unwrap();
        assert_eq!((r.state, r.removed_at, r.removed_by.clone()), (State::Live, None, None));
        assert_eq!(s.usage("bob").bytes, 10);
        assert!(!s.restore(&h).unwrap(), "not in the trash any more");
        // it all survives a restart, as v2
        drop(s);
        let s = ArtStore::open(&t.0).unwrap();
        assert_eq!(s.row(&h).unwrap().owners, ["Bob"]);
        let v: Value = serde_json::from_slice(&std::fs::read(t.0.join("index.json")).unwrap()).unwrap();
        assert_eq!(v["version"], 2);
        assert_eq!(v["files"][0]["uploader"], "Bob", "an older build still reads an uploader");
    }

    #[test]
    fn the_trash_is_purged_after_its_days_on_a_fake_clock_and_never_before() {
        let t = Tmp::new("purge");
        let mut s = ArtStore::open(&t.0).unwrap();
        let (a, b, c) = (stored(&mut s, 1, "A", PAINTING), stored(&mut s, 2, "A", DISC), stored(&mut s, 3, "A", PAINTING));
        assert!(s.trash(&a, BY_OPERATOR, NOW).unwrap());
        assert!(s.trash(&b, "A", NOW + 10 * DAY_SECS).unwrap());
        assert!(!s.trash(&a, BY_OPERATOR, NOW).unwrap(), "twice");
        assert!(s.purge_trash(NOW + 29 * DAY_SECS, Some(30)).unwrap().is_empty(), "29 days: nothing");
        assert_eq!(s.purge_trash(NOW + 30 * DAY_SECS, Some(30)).unwrap(), vec![a.clone()], "exactly 30 days");
        assert!(s.row(&a).is_none());
        assert!(!trash_path(s.dir(), &a, Kind::Painting).unwrap().exists());
        assert_eq!(s.row(&b).unwrap().state, State::Removed, "the later one waits");
        assert_eq!(s.row(&c).unwrap().state, State::Live, "a live file is never purged");
        assert_eq!(s.purge_trash(NOW + 40 * DAY_SECS, Some(30)).unwrap(), vec![b.clone()]);
        assert!(blob_path(s.dir(), &c, Kind::Painting).unwrap().exists());
        // 0 days purges at once; all = the whole trash; a single hash
        assert!(s.trash(&c, "A", NOW).unwrap());
        assert_eq!(s.purge_trash(NOW, Some(0)).unwrap(), vec![c.clone()]);
        let d = stored(&mut s, 4, "A", PAINTING);
        let e = stored(&mut s, 5, "A", PAINTING);
        s.trash(&d, "A", NOW).unwrap();
        s.trash(&e, "A", NOW).unwrap();
        assert!(!s.purge(&key(&ch::sha256(&[77]))).unwrap());
        assert!(s.purge(&d).unwrap());
        assert_eq!(s.purge_trash(NOW, None).unwrap(), [e]);
        assert!(s.is_empty());
        // a purged hash can be uploaded again (a new row)
        stored(&mut s, 4, "B", PAINTING);
        assert_eq!(s.row(&d).unwrap().owners, ["B"]);
    }

    #[test]
    fn restoring_a_file_whose_blob_is_gone_is_an_error_and_a_legacy_removal_never_expires() {
        let t = Tmp::new("legacy_removed");
        let mut s = ArtStore::open(&t.0).unwrap();
        let h = stored(&mut s, 1, "A", PAINTING);
        s.trash(&h, "A", NOW).unwrap();
        std::fs::remove_file(trash_path(s.dir(), &h, Kind::Painting).unwrap()).unwrap();
        assert_eq!(s.restore(&h).unwrap_err().kind(), std::io::ErrorKind::NotFound);
        assert_eq!(s.row(&h).unwrap().state, State::Removed, "unchanged");
        // a v1 removal (set_state): the blob never moved, no time: it restores and is not purged by age
        let g = stored(&mut s, 2, "A", PAINTING);
        s.set_state(&g, State::Removed).unwrap();
        assert_eq!(s.purge_trash(NOW + 1000 * DAY_SECS, Some(30)).unwrap(), vec![h.clone()], "only the timed removal expires");
        assert!(s.restore(&g).unwrap());
        assert_eq!(s.row(&g).unwrap().state, State::Live);
    }

    #[test]
    fn a_v1_index_migrates_to_v2_on_the_next_change_and_an_old_build_still_reads_v2() {
        let t = Tmp::new("migrate");
        std::fs::create_dir_all(&t.0).unwrap();
        let h = key(&ch::sha256(&[1]));
        let h2 = key(&ch::sha256(&[2]));
        let v1 = format!(
            r#"{{"version":1,"files":[{{"hash":"{h}","uploader":"Alice","created":5,"bytes":100,"title":"Sun","state":"live","kind":"painting","w":2,"h":1,"px":16}},
            {{"hash":"{h2}","uploader":"Bob","created":6,"bytes":200,"title":"","state":"removed","kind":"disc","seconds":30,"signal":3}}]}}"#
        );
        std::fs::write(t.0.join("index.json"), &v1).unwrap();
        let mut s = ArtStore::open(&t.0).unwrap();
        let r = s.row(&h).unwrap();
        assert_eq!((r.owners.as_slice(), r.removed_at, r.removed_by.clone(), r.instead.clone()), (["Alice".to_string()].as_slice(), None, None, None));
        assert_eq!(s.row(&h2).unwrap().owners, ["Bob"]);
        assert_eq!(s.usage("alice").bytes, 100);
        assert_eq!(s.usage("bob"), Usage::default(), "removed: free");
        assert_eq!(std::fs::read_to_string(t.0.join("index.json")).unwrap(), v1, "opening writes nothing");
        // the next change writes v2
        s.add_owner(&h, "Carol").unwrap();
        let v: Value = serde_json::from_slice(&std::fs::read(t.0.join("index.json")).unwrap()).unwrap();
        assert_eq!(v["version"], 2);
        let row0 = v["files"].as_array().unwrap().iter().find(|f| f["hash"] == h.as_str()).unwrap();
        assert_eq!((&row0["owners"], &row0["uploader"]), (&json!(["Alice", "Carol"]), &json!("Alice")));
        // an old build's reader (this row reader without the v2 fields) gets what it needs: hash, uploader, state, kind, numbers
        for f in v["files"].as_array().unwrap() {
            for k in ["hash", "uploader", "created", "bytes", "state", "kind"] {
                assert!(f.get(k).is_some(), "{k}");
            }
        }
        // and it reloads the same
        drop(s);
        let s = ArtStore::open(&t.0).unwrap();
        assert_eq!(s.row(&h).unwrap().owners, ["Alice", "Carol"]);
        assert_eq!(s.row(&h2).unwrap().state, State::Removed);
    }

    #[test]
    fn the_player_table_round_trips_and_a_broken_file_is_not_overwritten() {
        let t = Tmp::new("players");
        let mut s = ArtStore::open(&t.0).unwrap();
        assert!(!s.players().uploads_off("Eve"));
        s.players_mut().edit("Eve", |e| e.uploads_off = true).unwrap();
        s.players_mut()
            .edit("EVE", |e| {
                e.paintings = Some(crate::art_limits::KindLimit { count: Some(5), bytes: None });
                e.note = "spam".into();
            })
            .unwrap();
        drop(s);
        let s = ArtStore::open(&t.0).unwrap();
        let e = s.players().get("eve").unwrap();
        assert_eq!((e.uploads_off, e.paintings, e.discs, e.note.as_str()), (true, Some(crate::art_limits::KindLimit { count: Some(5), bytes: None }), None, "spam"));
        assert_eq!(s.players().names().collect::<Vec<_>>(), ["eve"]);
        drop(s);
        std::fs::write(t.0.join("players.json"), "garbage").unwrap();
        assert!(ArtStore::open(&t.0).is_err());
        assert_eq!(std::fs::read_to_string(t.0.join("players.json")).unwrap(), "garbage");
    }

    /// Audit 1122 #3: `usage` and `total_bytes` are running totals; whatever changes the rows, they equal a pass over the rows.
    #[test]
    fn the_running_totals_equal_a_pass_over_the_rows_after_every_kind_of_change() {
        let t = Tmp::new("totals");
        let mut s = ArtStore::open(&t.0).unwrap();
        let check = |s: &ArtStore, what: &str| {
            let live: Vec<&Row> = s.rows().filter(|r| r.state != State::Removed).collect();
            assert_eq!(s.total_bytes(), live.iter().map(|r| r.bytes).sum::<u64>(), "total after {what}");
            for who in ["A", "B", "nobody"] {
                let mut u = Usage::default();
                for r in live.iter().filter(|r| r.owned_by(who)) {
                    u.bytes += r.bytes;
                    if r.kind() == Kind::Painting {
                        u.paintings += 1;
                        u.painting_bytes += r.bytes;
                    } else {
                        u.discs += 1;
                        u.disc_bytes += r.bytes;
                    }
                }
                assert_eq!(s.usage(who), u, "{who} after {what}");
                assert_eq!(s.usage(&who.to_ascii_lowercase()), u, "{who} lower case after {what}");
            }
        };
        check(&s, "nothing");
        let a = stored(&mut s, 1, "A", PAINTING);
        check(&s, "add");
        let d = stored(&mut s, 2, "A", DISC);
        s.add_owner(&a, "b").unwrap();
        check(&s, "add_owner");
        s.trash(&a, "A", NOW).unwrap();
        check(&s, "trash");
        assert!(s.restore(&a).unwrap());
        check(&s, "restore");
        s.set_state(&d, State::Pending).unwrap();
        check(&s, "pending");
        s.set_state(&d, State::Removed).unwrap();
        check(&s, "set_state removed");
        s.remove_owner(&a, "A", NOW).unwrap();
        check(&s, "remove_owner");
        s.remove_owner(&a, "B", NOW).unwrap();
        check(&s, "remove_owner (last)");
        assert_eq!(s.purge_trash(NOW, None).unwrap().len(), 2);
        check(&s, "purge");
        assert_eq!((s.total_bytes(), s.usage("A")), (0, Usage::default()));
        // a reopened store builds the same totals
        let b = stored(&mut s, 3, "B", PAINTING);
        let s2 = ArtStore::open(&t.0).unwrap();
        assert_eq!((s2.total_bytes(), s2.usage("b").paintings), (10, 1));
        assert!(s2.row(&b).is_some());
    }
}
