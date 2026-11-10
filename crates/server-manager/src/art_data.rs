//! ART-MANAGE M4: the Manager's side of the Custom Art store (`docs/extensions/custom-art/MANAGE-PLAN.md` sections 2 and 5): reads a world's
//! `custom_art/` files (`index.json` v2 with v1 migrated in memory, `players.json`, `fallbacks.json`), applies an operator's actions to them
//! while the server is stopped (same rules as the server's own `ArtStore`: blobs move to `trash/`, every file is written to a temporary name
//! and renamed) and turns the same actions into the `art ...` console commands while it runs. Also parses the `[art] key=value ...` lines the
//! server prints (`art list`, `art info` and the acknowledgements). No window code here.

use crate::props::PropsFile;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// `removed_by` of an operator's removal.
pub const BY_OPERATOR: &str = "#server";
/// `removed_by` of a file `art prune` moved to the trash (its owners may restore it).
pub const BY_PRUNE: &str = "#prune";
/// Days a file must be older than to be pruned unless another number is asked for (at least one), and how old the scan it stands on may be (seconds).
pub const PRUNE_GRACE_DAYS: u32 = 7;
pub const SCAN_MAX_AGE_SECS: u64 = DAY_SECS;
pub const DAY_SECS: u64 = 86_400;
/// The newest index version this build reads and writes.
pub const INDEX_VERSION: u64 = 2;
/// The vanilla records of the disc fallback (the order of `mc_net::art_channel::RECORDS`).
pub const RECORDS: [&str; 12] = ["13", "cat", "blocks", "chirp", "far", "mall", "mellohi", "stal", "strad", "ward", "11", "wait"];

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Kind {
    Painting,
    Disc,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Painting => "painting",
            Kind::Disc => "disc",
        }
    }
    /// The word of the `art limit` command.
    pub fn plural(self) -> &'static str {
        match self {
            Kind::Painting => "paintings",
            Kind::Disc => "discs",
        }
    }
    fn ext(self) -> &'static str {
        match self {
            Kind::Painting => "png",
            Kind::Disc => "ogg",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Live,
    Pending,
    Removed,
}

impl State {
    fn from_name(s: &str) -> Option<State> {
        Some(match s {
            "live" => State::Live,
            "pending" => State::Pending,
            "removed" => State::Removed,
            _ => return None,
        })
    }
    pub fn name(self) -> &'static str {
        match self {
            State::Live => "live",
            State::Pending => "pending",
            State::Removed => "removed",
        }
    }
}

/// One stored file (a row of `index.json`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub hash: String,
    pub kind: Kind,
    /// Painting size in blocks and pixels per block (0 for a disc).
    pub w: u32,
    pub h: u32,
    pub px: u32,
    /// Disc length in seconds and comparator signal (0 for a painting).
    pub seconds: u32,
    pub signal: u32,
    pub owners: Vec<String>,
    pub created: u64,
    pub bytes: u64,
    pub title: String,
    pub state: State,
    pub removed_at: Option<u64>,
    pub removed_by: Option<String>,
    pub instead: Option<String>,
}

impl File {
    pub fn owned_by(&self, name: &str) -> bool {
        self.owners.iter().any(|o| o.eq_ignore_ascii_case(name))
    }

    /// `2x1 blocks` or `95 s`.
    pub fn size_text(&self) -> String {
        match self.kind {
            Kind::Painting => format!("{}x{} blocks", self.w, self.h),
            Kind::Disc => format!("{} s", self.seconds),
        }
    }

    fn to_json(&self) -> Value {
        let mut v = json!({
            "hash": self.hash, "uploader": self.owners.first().map(String::as_str).unwrap_or(""), "owners": self.owners, "created": self.created,
            "bytes": self.bytes, "title": self.title, "state": self.state.name(), "kind": self.kind.name(),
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
        match self.kind {
            Kind::Painting => {
                v["w"] = self.w.into();
                v["h"] = self.h.into();
                v["px"] = self.px.into();
            }
            Kind::Disc => {
                v["seconds"] = self.seconds.into();
                v["signal"] = self.signal.into();
            }
        }
        v
    }

    fn from_json(v: &Value) -> Option<File> {
        let hash = v.get("hash")?.as_str()?.to_string();
        if !valid_hash(&hash) {
            return None;
        }
        let num = |k: &str| v.get(k).and_then(Value::as_u64);
        let text = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        let kind = match v.get("kind")?.as_str()? {
            "painting" => Kind::Painting,
            "disc" => Kind::Disc,
            _ => return None,
        };
        let small = |k: &str| -> Option<u32> { num(k).and_then(|n| n.try_into().ok()) };
        let (w, h, px, seconds, signal) = match kind {
            Kind::Painting => (small("w")?, small("h")?, small("px")?, 0, 0),
            Kind::Disc => (0, 0, 0, small("seconds")?, small("signal")?),
        };
        let uploader = v.get("uploader")?.as_str()?.to_string();
        let mut owners: Vec<String> = v.get("owners").and_then(Value::as_array).map(|a| a.iter().filter_map(|o| o.as_str().map(str::to_string)).collect()).unwrap_or_default();
        if owners.is_empty() {
            owners.push(uploader);
        }
        Some(File {
            hash,
            kind,
            w,
            h,
            px,
            seconds,
            signal,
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

/// 64 lowercase hex digits (the only thing ever joined to a path).
pub fn valid_hash(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A limit on one kind of art; `None` is unlimited.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Limit {
    pub count: Option<u32>,
    pub bytes: Option<u64>,
}

impl Limit {
    pub const UNLIMITED: Limit = Limit { count: None, bytes: None };
}

/// What the operator set for one player (`players.json`); `None` for a kind = the server default.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlayerEntry {
    pub paintings: Option<Limit>,
    pub discs: Option<Limit>,
    pub uploads_off: bool,
    pub note: String,
}

impl PlayerEntry {
    fn is_default(&self) -> bool {
        self.paintings.is_none() && self.discs.is_none() && !self.uploads_off && self.note.is_empty()
    }
    pub fn limit(&self, kind: Kind) -> Option<Limit> {
        match kind {
            Kind::Painting => self.paintings,
            Kind::Disc => self.discs,
        }
    }
    fn slot(&mut self, kind: Kind) -> &mut Option<Limit> {
        match kind {
            Kind::Painting => &mut self.paintings,
            Kind::Disc => &mut self.discs,
        }
    }
}

fn limit_to_json(l: &Limit) -> Value {
    json!({ "count": l.count, "mb": l.bytes.map(|b| b >> 20) })
}

fn limit_from_json(v: &Value) -> Option<Limit> {
    let field = |k: &str| -> Option<Option<u64>> {
        match v.get(k) {
            None | Some(Value::Null) => Some(None),
            Some(n) => n.as_u64().map(Some),
        }
    };
    Some(Limit { count: field("count")?.map(|c| c.min(u32::MAX as u64) as u32), bytes: field("mb")?.map(|m| m.saturating_mul(1 << 20)) })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaintingFb {
    Canvas,
    Placeholder,
    Vanilla,
    /// A stored painting (hash).
    Image(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiscFb {
    Silent,
    /// A vanilla record name.
    Record(String),
    /// A stored disc (hash).
    Sound(String),
}

/// `fallbacks.json`: what the world's art shows when its file is gone (`None` = the `ca-fallback-*` setting).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fallbacks {
    pub painting: Option<PaintingFb>,
    pub disc: Option<DiscFb>,
}

fn painting_fb_json(f: &PaintingFb) -> Value {
    match f {
        PaintingFb::Canvas => json!({ "mode": "canvas" }),
        PaintingFb::Placeholder => json!({ "mode": "placeholder" }),
        PaintingFb::Vanilla => json!({ "mode": "vanilla" }),
        PaintingFb::Image(h) => json!({ "mode": "image", "hash": h }),
    }
}

fn disc_fb_json(f: &DiscFb) -> Value {
    match f {
        DiscFb::Silent => json!({ "mode": "silent" }),
        DiscFb::Record(r) => json!({ "mode": "record", "record": r }),
        DiscFb::Sound(h) => json!({ "mode": "sound", "hash": h }),
    }
}

fn painting_fb_from(v: &Value) -> Option<PaintingFb> {
    let hash = || v.get("hash").and_then(Value::as_str).filter(|h| valid_hash(h)).map(str::to_string);
    Some(match v.get("mode")?.as_str()? {
        "canvas" => PaintingFb::Canvas,
        "placeholder" => PaintingFb::Placeholder,
        "vanilla" => PaintingFb::Vanilla,
        "image" => PaintingFb::Image(hash()?),
        _ => return None,
    })
}

fn disc_fb_from(v: &Value) -> Option<DiscFb> {
    let hash = || v.get("hash").and_then(Value::as_str).filter(|h| valid_hash(h)).map(str::to_string);
    Some(match v.get("mode")?.as_str()? {
        "silent" => DiscFb::Silent,
        "record" => DiscFb::Record(record_name(v.get("record")?.as_str()?)?.to_string()),
        "sound" => DiscFb::Sound(hash()?),
        _ => return None,
    })
}

/// The canonical name of a vanilla record (`CAT` -> `cat`).
pub fn record_name(s: &str) -> Option<&'static str> {
    RECORDS.iter().copied().find(|r| r.eq_ignore_ascii_case(s.trim()))
}

/// What one player has stored (live and pending files; trashed ones are free again).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub paintings: u32,
    pub discs: u32,
    pub painting_bytes: u64,
    pub disc_bytes: u64,
}

/// The server defaults of `server.properties` (`ca-*`), with the server's own clamps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Defaults {
    pub max_paintings: u32,
    pub painting_bytes: u64,
    pub max_discs: u32,
    pub disc_bytes: u64,
    pub total_bytes: u64,
    pub ops_unlimited: bool,
    pub trash_days: u32,
}

impl Default for Defaults {
    fn default() -> Self {
        Defaults { max_paintings: 100, painting_bytes: 32 << 20, max_discs: 20, disc_bytes: 128 << 20, total_bytes: 2048 << 20, ops_unlimited: true, trash_days: 30 }
    }
}

impl Defaults {
    pub fn from_props(p: &PropsFile) -> Defaults {
        let mut d = Defaults::default();
        let int = |k: &str, lo: i64, hi: i64| p.get(k).and_then(|v| v.trim().parse::<i64>().ok()).map(|v| v.clamp(lo, hi) as u64);
        if let Some(v) = int("ca-quota-mb", 8, 1024) {
            // (the old key feeds both MB keys when they are absent)
            d.painting_bytes = v << 20;
            d.disc_bytes = v << 20;
        }
        if let Some(v) = int("ca-max-paintings", 10, 1000) {
            d.max_paintings = v as u32;
        }
        if let Some(v) = int("ca-paintings-mb", 8, 1024) {
            d.painting_bytes = v << 20;
        }
        if let Some(v) = int("ca-max-discs", 1, 100) {
            d.max_discs = v as u32;
        }
        if let Some(v) = int("ca-discs-mb", 8, 2048) {
            d.disc_bytes = v << 20;
        }
        if let Some(v) = int("ca-total-mb", 256, 102_400) {
            d.total_bytes = v << 20;
        }
        if let Some(v) = p.get("ca-ops-unlimited") {
            d.ops_unlimited = !v.trim().eq_ignore_ascii_case("false");
        }
        if let Some(v) = int("ca-trash-days", 0, 365) {
            d.trash_days = v as u32;
        }
        d
    }

    /// The limits that apply to a player `(paintings, discs)`: none for an operator when `ca-ops-unlimited`, else the override or the default.
    pub fn limits(&self, entry: Option<&PlayerEntry>, op: bool) -> (Limit, Limit) {
        if op && self.ops_unlimited {
            return (Limit::UNLIMITED, Limit::UNLIMITED);
        }
        let p = entry.and_then(|e| e.paintings).unwrap_or(Limit { count: Some(self.max_paintings), bytes: Some(self.painting_bytes) });
        let d = entry.and_then(|e| e.discs).unwrap_or(Limit { count: Some(self.max_discs), bytes: Some(self.disc_bytes) });
        (p, d)
    }
}

/// An operator's action on the store. [`Op::command`] is what a running server is sent, [`Op::apply`] what the Manager does itself while the server is stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    /// An operator's removal: the file goes to the trash for everybody.
    Delete { hash: String },
    /// The player stops owning the file; with no owner left it goes to the trash.
    TakeAway { hash: String, player: String },
    Restore { hash: String },
    /// Deletes one trashed file for good.
    Purge { hash: String },
    /// Empties the trash.
    PurgeAll,
    /// What the file shows when it is removed (`None`: the fallback).
    Instead { hash: String, other: Option<String> },
    /// A per-player limit override (`None`: the server default).
    SetLimit { player: String, kind: Kind, limit: Option<Limit> },
    /// `off` = the player may not upload.
    Ban { player: String, off: bool },
    SetPaintingFallback(Option<PaintingFb>),
    SetDiscFallback(Option<DiscFb>),
    /// ART-MANAGE M5: moves the files no place uses (by the last scan) to the trash.
    Prune { days: u32 },
}

fn lim_word(v: Option<u64>) -> String {
    v.map_or("unlimited".to_string(), |v| v.to_string())
}

impl Op {
    /// The console command of the action.
    pub fn command(&self) -> String {
        match self {
            Op::Delete { hash } => format!("art delete {hash}"),
            Op::TakeAway { hash, player } => format!("art delete {hash} {player}"),
            Op::Restore { hash } => format!("art restore {hash}"),
            Op::Purge { hash } => format!("art purge {hash}"),
            Op::PurgeAll => "art purge all".to_string(),
            Op::Instead { hash, other } => format!("art instead {hash} {}", other.as_deref().unwrap_or("none")),
            Op::SetLimit { player, kind, limit: None } => format!("art limit {player} {} default", kind.plural()),
            Op::SetLimit { player, kind, limit: Some(l) } => format!("art limit {player} {} {} {}", kind.plural(), lim_word(l.count.map(u64::from)), lim_word(l.bytes.map(|b| b >> 20))),
            Op::Ban { player, off } => format!("art {} {player}", if *off { "ban" } else { "unban" }),
            Op::SetPaintingFallback(f) => match f {
                None => "art fallback painting default".to_string(),
                Some(PaintingFb::Canvas) => "art fallback painting canvas".to_string(),
                Some(PaintingFb::Placeholder) => "art fallback painting placeholder".to_string(),
                Some(PaintingFb::Vanilla) => "art fallback painting vanilla".to_string(),
                Some(PaintingFb::Image(h)) => format!("art fallback painting image {h}"),
            },
            Op::Prune { days } => format!("art prune {days} confirm"),
            Op::SetDiscFallback(f) => match f {
                None => "art fallback disc default".to_string(),
                Some(DiscFb::Silent) => "art fallback disc silent".to_string(),
                Some(DiscFb::Record(r)) => format!("art fallback disc record {r}"),
                Some(DiscFb::Sound(h)) => format!("art fallback disc sound {h}"),
            },
        }
    }

    /// Does the action to the files (the server is stopped). `now` is unix seconds. Returns a line for the status bar.
    pub fn apply(&self, store: &mut Store, now: u64) -> Result<String, String> {
        match self {
            Op::Delete { hash } => {
                if !store.trash(hash, BY_OPERATOR, now)? {
                    return Err("That file is already in the trash.".into());
                }
                Ok("Deleted: the file is in the trash.".into())
            }
            Op::TakeAway { hash, player } => {
                let f = store.file(hash).ok_or("No such file.")?;
                if f.state == State::Removed || !f.owned_by(player) {
                    return Err(format!("{player} does not own that file (or it is in the trash already)."));
                }
                if f.owners.len() > 1 {
                    let f = store.files.get_mut(hash).expect("the file");
                    f.owners.retain(|o| !o.eq_ignore_ascii_case(player));
                    store.save_index()?;
                    Ok(format!("{player} no longer owns the file; it stays for the others."))
                } else {
                    // (the last owner stays in the row: it is who may restore it)
                    let by = f.owners[0].clone();
                    store.trash(hash, &by, now)?;
                    Ok("Deleted: the file is in the trash.".into())
                }
            }
            Op::Restore { hash } => {
                store.restore(hash)?;
                Ok("Restored.".into())
            }
            Op::Purge { hash } => {
                if !store.purge(hash)? {
                    return Err("That file is not in the trash.".into());
                }
                store.save_index()?;
                Ok("Purged.".into())
            }
            Op::PurgeAll => {
                let due: Vec<String> = store.files.values().filter(|f| f.state == State::Removed).map(|f| f.hash.clone()).collect();
                for h in &due {
                    store.purge(h)?;
                }
                if !due.is_empty() {
                    store.save_index()?;
                }
                Ok(format!("Purged {} file(s).", due.len()))
            }
            Op::Instead { hash, other } => {
                let f = store.file(hash).ok_or("No such file.")?.clone();
                if let Some(o) = other {
                    let of = store.file(o).ok_or("The stand-in is not stored.")?;
                    if of.hash == f.hash || of.kind != f.kind || of.state != State::Live || (f.kind == Kind::Painting && (of.w, of.h) != (f.w, f.h)) {
                        return Err("That file cannot stand in: it must be a live file of the same kind (and size for a painting).".into());
                    }
                }
                store.files.get_mut(hash).expect("the file").instead = other.clone();
                store.save_index()?;
                Ok("Saved.".into())
            }
            Op::SetLimit { player, kind, limit } => {
                store.edit_player(player, |e| *e.slot(*kind) = *limit)?;
                Ok(format!("Limit saved for {player}."))
            }
            Op::Ban { player, off } => {
                store.edit_player(player, |e| e.uploads_off = *off)?;
                Ok(if *off { format!("{player} may no longer upload.") } else { format!("{player} may upload again.") })
            }
            Op::Prune { days } => {
                let plan = store.prune_plan(*days, now)?;
                for h in &plan.candidates {
                    store.trash(h, BY_PRUNE, now)?;
                }
                Ok(format!("Moved {} unused file(s) to the trash.", plan.candidates.len()))
            }
            Op::SetPaintingFallback(f) => {
                if let Some(PaintingFb::Image(h)) = f {
                    store.require_live(h, Kind::Painting)?;
                }
                store.fallbacks.painting = f.clone();
                store.save_fallbacks()?;
                Ok("Fallback saved.".into())
            }
            Op::SetDiscFallback(f) => {
                match f {
                    Some(DiscFb::Sound(h)) => store.require_live(h, Kind::Disc)?,
                    Some(DiscFb::Record(r)) if record_name(r).is_none() => return Err(format!("'{r}' is not a vanilla record.")),
                    _ => {}
                }
                store.fallbacks.disc = f.clone();
                store.save_fallbacks()?;
                Ok("Fallback saved.".into())
            }
        }
    }
}

/// The places of one file that the last scan found (`uses.json`, written by the server's `art scan` / `mc_serve --art-scan`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileUses {
    pub total: u32,
    pub paintings: u32,
    pub containers: u32,
    pub entities: u32,
    pub players: u32,
    pub enders: u32,
    pub examples: Vec<String>,
}

impl FileUses {
    /// `1 painting, 2 in containers ...` for a hover text.
    pub fn breakdown(&self) -> String {
        let mut parts = Vec::new();
        for (n, what) in [(self.paintings, "hanging"), (self.containers, "in containers"), (self.entities, "in item frames / dropped / minecarts"), (self.players, "in inventories"), (self.enders, "in ender chests")] {
            if n > 0 {
                parts.push(format!("{n} {what}"));
            }
        }
        parts.join(", ")
    }
}

/// The last scan of a world.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Uses {
    pub scanned_at: u64,
    pub duration_ms: u64,
    pub chunks: u64,
    pub unreadable: u64,
    pub players: u64,
    pub files: BTreeMap<String, FileUses>,
}

impl Uses {
    /// The places that use `hash` (0 for a file the scan did not meet).
    pub fn count(&self, hash: &str) -> u32 {
        self.files.get(hash).map_or(0, |f| f.total)
    }

    pub fn total_uses(&self) -> u64 {
        self.files.values().map(|f| f.total as u64).sum()
    }

    /// Reads `<dir>/uses.json`; `None` when there is none, it is damaged or from a newer version (it is only ever shown, never written by the Manager).
    pub fn load(dir: &Path) -> Option<Uses> {
        let v: Value = serde_json::from_slice(&std::fs::read(dir.join("uses.json")).ok()?).ok()?;
        if v.get("version")?.as_u64()? > 1 {
            return None;
        }
        let num = |v: &Value, k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
        let mut u = Uses { scanned_at: v.get("scanned_at")?.as_u64()?, duration_ms: num(&v, "duration_ms"), chunks: num(&v, "chunks"), unreadable: num(&v, "unreadable"), players: num(&v, "players"), files: BTreeMap::new() };
        for (h, f) in v.get("files")?.as_object()? {
            if !valid_hash(h) {
                continue;
            }
            u.files.insert(
                h.clone(),
                FileUses {
                    total: num(f, "total").min(u32::MAX as u64) as u32,
                    paintings: num(f, "paintings") as u32,
                    containers: num(f, "containers") as u32,
                    entities: num(f, "entities") as u32,
                    players: num(f, "players") as u32,
                    enders: num(f, "enders") as u32,
                    examples: f.get("examples").and_then(Value::as_array).map(|a| a.iter().filter_map(|e| e.as_str().map(str::to_string)).collect()).unwrap_or_default(),
                },
            );
        }
        Some(u)
    }
}

/// What "Prune unreferenced" would move to the trash now (the same rules as the server's `art prune`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrunePlan {
    pub grace_days: u32,
    /// Hashes, oldest file first.
    pub candidates: Vec<String>,
    pub bytes: u64,
    pub used: usize,
    pub recent: usize,
    pub protected: usize,
}

/// The three files of a world's `custom_art` folder, read into memory (and the scan result, when there is one).
#[derive(Debug, Default)]
pub struct Store {
    pub dir: PathBuf,
    pub files: BTreeMap<String, File>,
    pub uses: Option<Uses>,
    /// Lower case name -> entry.
    pub players: BTreeMap<String, PlayerEntry>,
    pub fallbacks: Fallbacks,
}

fn io(e: std::io::Error) -> String {
    e.to_string()
}

/// Writes a file through a temporary name and renames it over the target.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

fn move_file(from: &Path, to: &Path) -> std::io::Result<bool> {
    if !from.exists() {
        return Ok(false);
    }
    if let Some(p) = to.parent() {
        std::fs::create_dir_all(p)?;
    }
    std::fs::rename(from, to)?;
    Ok(true)
}

impl Store {
    /// Reads `dir` (`<world>/custom_art`). A missing file is empty; a file that does not parse (or an index of a newer version) is an error and is never overwritten.
    pub fn load(dir: &Path) -> Result<Store, String> {
        let bad = |f: &str, what: String| format!("custom_art/{f}: {what}");
        let mut s = Store { dir: dir.to_path_buf(), ..Store::default() };
        match std::fs::read(dir.join("index.json")) {
            Ok(bytes) => {
                let v: Value = serde_json::from_slice(&bytes).map_err(|e| bad("index.json", e.to_string()))?;
                if v.get("version").and_then(Value::as_u64).unwrap_or(1) > INDEX_VERSION {
                    return Err(bad("index.json", "written by a newer version of the game".into()));
                }
                for r in v.get("files").and_then(Value::as_array).ok_or_else(|| bad("index.json", "no files list".into()))? {
                    let f = File::from_json(r).ok_or_else(|| bad("index.json", "a row is malformed".into()))?;
                    s.files.insert(f.hash.clone(), f);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(bad("index.json", e.to_string())),
        }
        match std::fs::read(dir.join("players.json")) {
            Ok(bytes) => {
                let v: Value = serde_json::from_slice(&bytes).map_err(|e| bad("players.json", e.to_string()))?;
                for (name, e) in v.get("players").and_then(Value::as_object).ok_or_else(|| bad("players.json", "no players object".into()))? {
                    let kind = |k: &str| -> Result<Option<Limit>, String> {
                        match e.get(k) {
                            None | Some(Value::Null) => Ok(None),
                            Some(l) => limit_from_json(l).map(Some).ok_or_else(|| bad("players.json", "a limit is malformed".into())),
                        }
                    };
                    let entry = PlayerEntry {
                        paintings: kind("paintings")?,
                        discs: kind("discs")?,
                        uploads_off: e.get("uploads_off").and_then(Value::as_bool).unwrap_or(false),
                        note: e.get("note").and_then(Value::as_str).unwrap_or("").to_string(),
                    };
                    if !entry.is_default() {
                        s.players.insert(name.to_ascii_lowercase(), entry);
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(bad("players.json", e.to_string())),
        }
        match std::fs::read(dir.join("fallbacks.json")) {
            Ok(bytes) => {
                let v: Value = serde_json::from_slice(&bytes).map_err(|e| bad("fallbacks.json", e.to_string()))?;
                s.fallbacks.painting = match v.get("painting") {
                    None | Some(Value::Null) => None,
                    Some(p) => Some(painting_fb_from(p).ok_or_else(|| bad("fallbacks.json", "the painting fallback is malformed".into()))?),
                };
                s.fallbacks.disc = match v.get("disc") {
                    None | Some(Value::Null) => None,
                    Some(d) => Some(disc_fb_from(d).ok_or_else(|| bad("fallbacks.json", "the disc fallback is malformed".into()))?),
                };
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(bad("fallbacks.json", e.to_string())),
        }
        s.uses = Uses::load(dir);
        Ok(s)
    }

    /// A cheap fingerprint of the three files (modified time and length), to notice that the server rewrote one.
    pub fn signature(dir: &Path) -> Vec<(u128, u64)> {
        ["index.json", "players.json", "fallbacks.json", "uses.json"]
            .iter()
            .map(|f| {
                std::fs::metadata(dir.join(f))
                    .map(|m| (m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos()), m.len()))
                    .unwrap_or((0, 0))
            })
            .collect()
    }

    pub fn file(&self, hash: &str) -> Option<&File> {
        self.files.get(hash)
    }

    /// Every name with an upload, an override or a ban, once: lower case -> the display spelling.
    pub fn names(&self) -> BTreeMap<String, String> {
        let mut m = BTreeMap::new();
        for f in self.files.values() {
            for o in &f.owners {
                m.entry(o.to_ascii_lowercase()).or_insert_with(|| o.clone());
            }
        }
        for n in self.players.keys() {
            m.entry(n.clone()).or_insert_with(|| n.clone());
        }
        m
    }

    pub fn player(&self, name: &str) -> Option<&PlayerEntry> {
        self.players.get(&name.to_ascii_lowercase())
    }

    pub fn usage(&self, name: &str) -> Usage {
        let mut u = Usage::default();
        for f in self.files.values().filter(|f| f.state != State::Removed && f.owned_by(name)) {
            match f.kind {
                Kind::Painting => {
                    u.paintings += 1;
                    u.painting_bytes += f.bytes;
                }
                Kind::Disc => {
                    u.discs += 1;
                    u.disc_bytes += f.bytes;
                }
            }
        }
        u
    }

    /// The files a player owns (trash included), newest first.
    pub fn files_of(&self, name: &str) -> Vec<&File> {
        let mut v: Vec<&File> = self.files.values().filter(|f| f.owned_by(name)).collect();
        v.sort_by(|a, b| b.created.cmp(&a.created).then_with(|| a.hash.cmp(&b.hash)));
        v
    }

    /// Bytes of the live and pending files, each once (what the global cap counts).
    pub fn total_bytes(&self) -> u64 {
        self.files.values().filter(|f| f.state != State::Removed).map(|f| f.bytes).sum()
    }

    pub fn live_count(&self) -> usize {
        self.files.values().filter(|f| f.state != State::Removed).count()
    }

    pub fn trash_stats(&self) -> (usize, u64) {
        self.files.values().filter(|f| f.state == State::Removed).fold((0, 0), |(n, b), f| (n + 1, b + f.bytes))
    }

    /// Where the file's bytes are now (the trash folder for a removed one; a v1 removal's blob never left `blobs/`).
    pub fn blob_path(&self, f: &File) -> PathBuf {
        let live = self.dir.join("blobs").join(&f.hash[..2]).join(format!("{}.{}", f.hash, f.kind.ext()));
        if f.state == State::Removed {
            let t = self.dir.join("trash").join(&f.hash[..2]).join(format!("{}.{}", f.hash, f.kind.ext()));
            if t.exists() || !live.exists() {
                return t;
            }
        }
        live
    }

    /// The files `art prune` would move to the trash at `now` (unix seconds): live, no use in the last scan, uploaded at least `grace_days` days ago (one day at least) and before
    /// the scan began, not what a fallback or a "show instead" names. `Err` when there is no safe answer: no scan, a scan over a day old, a scan that could not read everything.
    pub fn prune_plan(&self, grace_days: u32, now: u64) -> Result<PrunePlan, String> {
        let uses = self.uses.as_ref().ok_or("There is no scan yet: scan for uses first.")?;
        let age = now.saturating_sub(uses.scanned_at);
        if age > SCAN_MAX_AGE_SECS {
            return Err(format!("The last scan is {} hours old: scan again (pruning needs one from the last day).", age / 3600));
        }
        if uses.unreadable > 0 {
            return Err(format!("The last scan could not read {} chunk(s) or player file(s), so its counts may miss uses: scan again.", uses.unreadable));
        }
        let grace = grace_days.max(1);
        let mut keep: std::collections::HashSet<&str> = self.files.values().filter_map(|f| f.instead.as_deref()).collect();
        if let Some(PaintingFb::Image(h)) = &self.fallbacks.painting {
            keep.insert(h);
        }
        if let Some(DiscFb::Sound(h)) = &self.fallbacks.disc {
            keep.insert(h);
        }
        let mut plan = PrunePlan { grace_days: grace, ..PrunePlan::default() };
        let mut found: Vec<&File> = Vec::new();
        for f in self.files.values().filter(|f| f.state == State::Live) {
            if uses.count(&f.hash) > 0 {
                plan.used += 1;
            } else if keep.contains(f.hash.as_str()) {
                plan.protected += 1;
            } else if f.created.saturating_add(grace as u64 * DAY_SECS) > now || f.created >= uses.scanned_at {
                plan.recent += 1;
            } else {
                found.push(f);
            }
        }
        found.sort_by(|a, b| a.created.cmp(&b.created).then_with(|| a.hash.cmp(&b.hash)));
        plan.bytes = found.iter().map(|f| f.bytes).sum();
        plan.candidates = found.into_iter().map(|f| f.hash.clone()).collect();
        Ok(plan)
    }

    /// Live files of `kind` that can stand in for `f` ("Show instead"): the same size for a painting.
    pub fn stand_ins(&self, f: &File) -> Vec<&File> {
        let mut v: Vec<&File> = self
            .files
            .values()
            .filter(|o| o.hash != f.hash && o.kind == f.kind && o.state == State::Live && (f.kind == Kind::Disc || (o.w, o.h) == (f.w, f.h)))
            .collect();
        v.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()).then_with(|| a.hash.cmp(&b.hash)));
        v
    }

    fn require_live(&self, hash: &str, kind: Kind) -> Result<(), String> {
        match self.file(hash) {
            Some(f) if f.kind == kind && f.state == State::Live => Ok(()),
            _ => Err(format!("{hash} is not a stored, live {}.", kind.name())),
        }
    }

    pub fn save_index(&self) -> Result<(), String> {
        let v = json!({ "version": INDEX_VERSION, "files": self.files.values().map(File::to_json).collect::<Vec<_>>() });
        write_atomic(&self.dir.join("index.json"), &serde_json::to_vec_pretty(&v).expect("the index serialises")).map_err(io)
    }

    fn save_players(&self) -> Result<(), String> {
        let players: serde_json::Map<String, Value> = self
            .players
            .iter()
            .map(|(n, e)| {
                let mut v = json!({ "uploads_off": e.uploads_off, "note": e.note });
                if let Some(l) = &e.paintings {
                    v["paintings"] = limit_to_json(l);
                }
                if let Some(l) = &e.discs {
                    v["discs"] = limit_to_json(l);
                }
                (n.clone(), v)
            })
            .collect();
        write_atomic(&self.dir.join("players.json"), &serde_json::to_vec_pretty(&json!({ "version": 1, "players": players })).expect("the table serialises")).map_err(io)
    }

    /// Saves the file; an empty set removes it (as the server does).
    fn save_fallbacks(&self) -> Result<(), String> {
        let path = self.dir.join("fallbacks.json");
        if self.fallbacks == Fallbacks::default() {
            return match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(io(e)),
                _ => Ok(()),
            };
        }
        let mut v = json!({ "version": 1 });
        if let Some(p) = &self.fallbacks.painting {
            v["painting"] = painting_fb_json(p);
        }
        if let Some(d) = &self.fallbacks.disc {
            v["disc"] = disc_fb_json(d);
        }
        write_atomic(&path, &serde_json::to_vec_pretty(&v).expect("the fallbacks serialise")).map_err(io)
    }

    fn edit_player(&mut self, name: &str, f: impl FnOnce(&mut PlayerEntry)) -> Result<(), String> {
        if !valid_name(name) {
            return Err(format!("'{name}' is not a valid username."));
        }
        let key = name.to_ascii_lowercase();
        let mut e = self.players.get(&key).cloned().unwrap_or_default();
        f(&mut e);
        if e.is_default() {
            self.players.remove(&key);
        } else {
            self.players.insert(key, e);
        }
        self.save_players()
    }

    /// Moves the blob to the trash and flips the row; false when the file is unknown or already trashed.
    fn trash(&mut self, hash: &str, by: &str, now: u64) -> Result<bool, String> {
        let Some(f) = self.files.get(hash) else { return Ok(false) };
        if f.state == State::Removed {
            return Ok(false);
        }
        let (from, to) = (self.dir.join("blobs").join(&hash[..2]).join(format!("{hash}.{}", f.kind.ext())), self.dir.join("trash").join(&hash[..2]).join(format!("{hash}.{}", f.kind.ext())));
        move_file(&from, &to).map_err(io)?;
        let f = self.files.get_mut(hash).expect("the file");
        f.state = State::Removed;
        f.removed_at = Some(now);
        f.removed_by = Some(by.to_string());
        self.save_index()?;
        Ok(true)
    }

    fn restore(&mut self, hash: &str) -> Result<(), String> {
        let Some(f) = self.files.get(hash) else { return Err("No such file.".into()) };
        if f.state != State::Removed {
            return Err("That file is not in the trash.".into());
        }
        let (blob, trash) = (self.dir.join("blobs").join(&hash[..2]).join(format!("{hash}.{}", f.kind.ext())), self.dir.join("trash").join(&hash[..2]).join(format!("{hash}.{}", f.kind.ext())));
        if !move_file(&trash, &blob).map_err(io)? && !blob.exists() {
            return Err("The file is no longer in the trash.".into());
        }
        let f = self.files.get_mut(hash).expect("the file");
        f.state = State::Live;
        f.removed_at = None;
        f.removed_by = None;
        self.save_index()
    }

    /// Deletes blob and row of a trashed file (the caller saves the index).
    fn purge(&mut self, hash: &str) -> Result<bool, String> {
        let Some(f) = self.files.get(hash) else { return Ok(false) };
        if f.state != State::Removed {
            return Ok(false);
        }
        for p in [self.dir.join("trash").join(&hash[..2]).join(format!("{hash}.{}", f.kind.ext())), self.dir.join("blobs").join(&hash[..2]).join(format!("{hash}.{}", f.kind.ext()))] {
            match std::fs::remove_file(&p) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(io(e)),
            }
        }
        self.files.remove(hash);
        Ok(true)
    }
}

/// A player name the server accepts.
pub fn valid_name(name: &str) -> bool {
    (1..=16).contains(&name.len()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Days left in the trash at `now`, or `None` for a file that never expires (a v1 removal has no time).
pub fn trash_days_left(f: &File, days: u32, now: u64) -> Option<u64> {
    let at = f.removed_at?;
    let end = at.saturating_add(days as u64 * DAY_SECS);
    Some(end.saturating_sub(now).div_ceil(DAY_SECS))
}

/// `2026-11-09` from unix seconds (UTC).
pub fn date_text(secs: u64) -> String {
    let z = (secs / DAY_SECS) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{:02}-{:02}", y + (m <= 2) as i64, m, d)
}

// ------------------------------------------------------------------------------------------------ the server's `[art]` lines

/// `used/limit` of an `art list` line (`unlimited` = no limit).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Used<T> {
    pub used: T,
    pub limit: Option<T>,
}

/// One line of the server's `art` output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArtLine {
    /// `[art] player name=alice paintings=3/100 painting_bytes=5000/33554432 discs=1/20 disc_bytes=900/134217728 uploads=on`
    Player { name: String, paintings: Used<u32>, painting_bytes: Used<u64>, discs: Used<u32>, disc_bytes: Used<u64>, uploads_on: bool },
    /// `[art] total files=12 bytes=123456/2147483648 trash_files=2 trash_bytes=1234 players=3` (the last line of `art list`)
    Total { files: u32, bytes: u64, cap: Option<u64>, trash_files: u32, trash_bytes: u64, players: u32 },
    /// `[art] file hash=.. kind=painting size=2x1 ...` (`art info`, `art list <player>`); `px` and `signal` are not in the line.
    File(File),
    /// `[art] fallback painting=canvas disc=silent [painting_hash=..] [disc_record=..] [disc_hash=..]`
    Fallback { painting: String, disc: String, painting_hash: Option<String>, disc_record: Option<String>, disc_hash: Option<String> },
    /// `deleted`, `restored`, `purged`, `limit`, `ban`, `instead`, `fallback kind=..`: the answer to an action, in plain words.
    Done(String),
    /// `[art] scan started|progress|done|failed ...` (ART-MANAGE M5): the phase and a line in plain words.
    Scan { phase: String, note: String },
    /// `[art] saved`: a change reached the files.
    Saved,
    /// `[art] reloaded`
    Reloaded,
}

/// Splits `key=value key=value ... title=the rest` (a title comes last and may hold spaces).
fn pairs(s: &str) -> BTreeMap<&str, &str> {
    let mut m = BTreeMap::new();
    let mut rest = s.trim_start();
    while !rest.is_empty() {
        if let Some(t) = rest.strip_prefix("title=") {
            m.insert("title", t);
            break;
        }
        let (word, tail) = rest.split_once(' ').unwrap_or((rest, ""));
        if let Some((k, v)) = word.split_once('=') {
            m.insert(k, v);
        }
        rest = tail.trim_start();
    }
    m
}

fn used<T: std::str::FromStr>(s: &str) -> Option<Used<T>> {
    let (a, b) = s.split_once('/')?;
    Some(Used { used: a.parse().ok()?, limit: if b == "unlimited" { None } else { Some(b.parse().ok()?) } })
}

fn short(h: &str) -> &str {
    &h[..h.len().min(8)]
}

/// Reads one console line of the server. `None` for anything that is not a structured `[art]` line (an error message, other output). A leading log prefix is ignored.
pub fn parse_line(text: &str) -> Option<ArtLine> {
    let at = text.find("[art] ")?;
    let body = text[at + 6..].trim_end();
    let (word, rest) = body.split_once(' ').unwrap_or((body, ""));
    let p = pairs(rest);
    let get = |k: &str| p.get(k).copied();
    Some(match word {
        "saved" => ArtLine::Saved,
        "reloaded" => ArtLine::Reloaded,
        "scan" => {
            let (phase, tail) = rest.split_once(' ').unwrap_or((rest, ""));
            let p = pairs(tail);
            let g = |k: &str| p.get(k).copied().unwrap_or("?");
            let note = match phase {
                "started" => format!("Scan started: {} region files, {} loaded chunks.", g("regions"), g("loaded_chunks")),
                "progress" => format!("Scanning: {} region files, {} chunks read ({} loaded chunks from memory).", g("regions"), g("chunks"), g("memory")),
                "done" => format!("Scan done: {} files used in {} places, {} chunks, {} s{}.", g("files"), g("uses"), g("chunks"), g("seconds"), if g("unreadable") == "0" { String::new() } else { format!(", {} could not be read", g("unreadable")) }),
                "failed" => format!("The scan failed: {}", tail.trim()),
                _ => return None,
            };
            ArtLine::Scan { phase: phase.to_string(), note }
        }
        "player" => {
            let used_n = |k: &str| used::<u32>(get(k)?);
            let used_b = |k: &str| used::<u64>(get(k)?);
            ArtLine::Player {
                name: get("name")?.to_string(),
                paintings: used_n("paintings")?,
                painting_bytes: used_b("painting_bytes")?,
                discs: used_n("discs")?,
                disc_bytes: used_b("disc_bytes")?,
                uploads_on: get("uploads")? == "on",
            }
        }
        "total" => {
            let bytes = used::<u64>(get("bytes")?)?;
            ArtLine::Total {
                files: get("files")?.parse().ok()?,
                bytes: bytes.used,
                cap: bytes.limit,
                trash_files: get("trash_files")?.parse().ok()?,
                trash_bytes: get("trash_bytes")?.parse().ok()?,
                players: get("players")?.parse().ok()?,
            }
        }
        "file" => {
            let hash = get("hash")?.to_string();
            if !valid_hash(&hash) {
                return None;
            }
            let kind = match get("kind")? {
                "painting" => Kind::Painting,
                "disc" => Kind::Disc,
                _ => return None,
            };
            let size = get("size")?;
            let (w, h, seconds) = match kind {
                Kind::Painting => {
                    let (w, h) = size.split_once('x')?;
                    (w.parse().ok()?, h.parse().ok()?, 0)
                }
                Kind::Disc => (0, 0, size.strip_suffix('s')?.parse().ok()?),
            };
            ArtLine::File(File {
                hash,
                kind,
                w,
                h,
                px: 0,
                seconds,
                signal: 0,
                owners: get("owners")?.split(',').filter(|o| !o.is_empty()).map(str::to_string).collect(),
                created: get("created")?.parse().ok()?,
                bytes: get("bytes")?.parse().ok()?,
                title: get("title").unwrap_or("").to_string(),
                state: State::from_name(get("state")?)?,
                removed_at: get("removed_at").and_then(|v| v.parse().ok()),
                removed_by: get("removed_by").map(str::to_string),
                instead: None,
            })
        }
        "fallback" if get("painting").is_some() => ArtLine::Fallback {
            painting: get("painting")?.to_string(),
            disc: get("disc")?.to_string(),
            painting_hash: get("painting_hash").map(str::to_string),
            disc_record: get("disc_record").map(str::to_string),
            disc_hash: get("disc_hash").map(str::to_string),
        },
        "fallback" => ArtLine::Done(format!("Fallback set: {} {}.", get("kind").unwrap_or(""), get("mode").unwrap_or(""))),
        "deleted" => {
            let h = short(get("hash")?);
            ArtLine::Done(if get("trashed") == Some("1") { format!("Deleted {h}: the file is in the trash.") } else { format!("{} no longer owns {h}.", get("owner").unwrap_or("The player")) })
        }
        "restored" => ArtLine::Done(format!("Restored {}.", short(get("hash")?))),
        "purged" => ArtLine::Done(format!("Purged {} file(s), {} bytes.", get("count")?, get("bytes")?)),
        "pruned" => ArtLine::Done(format!("Moved {} unused file(s) to the trash.", get("files")?)),
        "limit" => ArtLine::Done(format!("Limit saved for {}.", get("name")?)),
        "ban" => ArtLine::Done(if get("uploads")? == "off" { format!("{} may no longer upload.", get("name")?) } else { format!("{} may upload again.", get("name")?) }),
        "instead" => ArtLine::Done(format!("Saved: {} shows instead of {}.", get("other").filter(|o| *o != "none").map(short).unwrap_or("the fallback"), short(get("hash")?))),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const H1: &str = "1111111111111111111111111111111111111111111111111111111111111111";
    const H2: &str = "2222222222222222222222222222222222222222222222222222222222222222";
    const H3: &str = "3333333333333333333333333333333333333333333333333333333333333333";

    fn file(hash: &str, kind: Kind, owners: &[&str], created: u64) -> File {
        File {
            hash: hash.into(),
            kind,
            w: if kind == Kind::Painting { 2 } else { 0 },
            h: if kind == Kind::Painting { 1 } else { 0 },
            px: if kind == Kind::Painting { 32 } else { 0 },
            seconds: if kind == Kind::Disc { 95 } else { 0 },
            signal: if kind == Kind::Disc { 7 } else { 0 },
            owners: owners.iter().map(|s| s.to_string()).collect(),
            created,
            bytes: 1000,
            title: "Sunset over the sea".into(),
            state: State::Live,
            removed_at: None,
            removed_by: None,
            instead: None,
        }
    }

    /// A store with three files on disk (blobs written), saved as the Manager would.
    fn fixture() -> (tempfile::TempDir, Store) {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("custom_art");
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Store { dir: dir.clone(), ..Store::default() };
        for f in [file(H1, Kind::Painting, &["Alice", "Bob"], 100), file(H2, Kind::Painting, &["Alice"], 200), file(H3, Kind::Disc, &["Bob"], 300)] {
            let p = dir.join("blobs").join(&f.hash[..2]).join(format!("{}.{}", f.hash, f.kind.ext()));
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, b"bytes").unwrap();
            s.files.insert(f.hash.clone(), f);
        }
        s.save_index().unwrap();
        (tmp, s)
    }

    #[test]
    fn the_player_and_total_lines_parse() {
        let l = parse_line("[art] player name=alice paintings=3/100 painting_bytes=5000/33554432 discs=1/unlimited disc_bytes=900/unlimited uploads=off").unwrap();
        assert_eq!(
            l,
            ArtLine::Player {
                name: "alice".into(),
                paintings: Used { used: 3, limit: Some(100) },
                painting_bytes: Used { used: 5000, limit: Some(33_554_432) },
                discs: Used { used: 1, limit: None },
                disc_bytes: Used { used: 900, limit: None },
                uploads_on: false,
            }
        );
        assert_eq!(
            parse_line("[INFO] [art] total files=12 bytes=123456/2147483648 trash_files=2 trash_bytes=1234 players=3"),
            Some(ArtLine::Total { files: 12, bytes: 123_456, cap: Some(2_147_483_648), trash_files: 2, trash_bytes: 1234, players: 3 })
        );
        assert_eq!(parse_line("[art] saved"), Some(ArtLine::Saved));
        assert_eq!(parse_line("[art] reloaded\r"), Some(ArtLine::Reloaded));
        for junk in ["", "Done. Listening on 0.0.0.0:25565", "[art] player name=x", "[art] unknown a=b", "Usage: art <list ...", "[art] player name=a paintings=x/1 painting_bytes=1/1 discs=1/1 disc_bytes=1/1 uploads=on"] {
            assert_eq!(parse_line(junk), None, "{junk}");
        }
    }

    #[test]
    fn a_file_line_keeps_a_title_with_spaces_and_the_trash_fields() {
        let line = format!("[art] file hash={H1} kind=painting size=2x1 bytes=1234 state=removed created=1700000000 owners=alice,bob removed_at=1700000500 removed_by=#server title=Sunset over the sea");
        let Some(ArtLine::File(f)) = parse_line(&line) else { panic!("a file line") };
        assert_eq!((f.kind, f.w, f.h, f.bytes, f.state), (Kind::Painting, 2, 1, 1234, State::Removed));
        assert_eq!((f.owners.as_slice(), f.removed_at, f.removed_by.as_deref(), f.title.as_str()), (["alice".to_string(), "bob".to_string()].as_slice(), Some(1_700_000_500), Some("#server"), "Sunset over the sea"));
        let Some(ArtLine::File(d)) = parse_line(&format!("[art] file hash={H3} kind=disc size=95s bytes=9 state=live created=5 owners=bob title=")) else { panic!("a disc line") };
        assert_eq!((d.kind, d.seconds, d.title.as_str()), (Kind::Disc, 95, ""));
        assert_eq!(parse_line("[art] file hash=nothash kind=disc size=95s bytes=9 state=live created=5 owners=bob title=x"), None);
    }

    #[test]
    fn the_answers_and_the_fallback_line_parse() {
        assert_eq!(
            parse_line(&format!("[art] fallback painting=image disc=sound painting_hash={H1} disc_hash={H3}")),
            Some(ArtLine::Fallback { painting: "image".into(), disc: "sound".into(), painting_hash: Some(H1.into()), disc_record: None, disc_hash: Some(H3.into()) })
        );
        assert_eq!(
            parse_line("[art] fallback painting=canvas disc=record disc_record=cat"),
            Some(ArtLine::Fallback { painting: "canvas".into(), disc: "record".into(), painting_hash: None, disc_record: Some("cat".into()), disc_hash: None })
        );
        assert!(matches!(parse_line(&format!("[art] deleted hash={H1} by=#server trashed=1")), Some(ArtLine::Done(t)) if t.contains("in the trash")));
        assert!(matches!(parse_line(&format!("[art] deleted hash={H1} owner=alice remaining=1 trashed=0")), Some(ArtLine::Done(t)) if t.starts_with("alice no longer owns")));
        assert!(matches!(parse_line("[art] purged count=2 bytes=3000"), Some(ArtLine::Done(t)) if t.contains("2 file")));
        assert!(matches!(parse_line("[art] ban name=alice uploads=off"), Some(ArtLine::Done(t)) if t.contains("no longer")));
        assert!(matches!(parse_line(&format!("[art] instead hash={H1} other=none")), Some(ArtLine::Done(t)) if t.contains("the fallback")));
        assert!(matches!(parse_line("[art] fallback kind=disc mode=record record=cat"), Some(ArtLine::Done(_))));
    }

    #[test]
    fn every_action_maps_to_its_console_command() {
        let c = |op: Op| op.command();
        assert_eq!(c(Op::Delete { hash: H1.into() }), format!("art delete {H1}"));
        assert_eq!(c(Op::TakeAway { hash: H1.into(), player: "Bob".into() }), format!("art delete {H1} Bob"));
        assert_eq!(c(Op::Restore { hash: H1.into() }), format!("art restore {H1}"));
        assert_eq!(c(Op::Purge { hash: H1.into() }), format!("art purge {H1}"));
        assert_eq!(c(Op::PurgeAll), "art purge all");
        assert_eq!(c(Op::Instead { hash: H1.into(), other: Some(H2.into()) }), format!("art instead {H1} {H2}"));
        assert_eq!(c(Op::Instead { hash: H1.into(), other: None }), format!("art instead {H1} none"));
        assert_eq!(c(Op::SetLimit { player: "bob".into(), kind: Kind::Disc, limit: None }), "art limit bob discs default");
        assert_eq!(c(Op::SetLimit { player: "bob".into(), kind: Kind::Painting, limit: Some(Limit { count: Some(200), bytes: Some(64 << 20) }) }), "art limit bob paintings 200 64");
        assert_eq!(c(Op::SetLimit { player: "bob".into(), kind: Kind::Disc, limit: Some(Limit::UNLIMITED) }), "art limit bob discs unlimited unlimited");
        assert_eq!(c(Op::Ban { player: "bob".into(), off: true }), "art ban bob");
        assert_eq!(c(Op::Ban { player: "bob".into(), off: false }), "art unban bob");
        assert_eq!(c(Op::SetPaintingFallback(None)), "art fallback painting default");
        assert_eq!(c(Op::SetPaintingFallback(Some(PaintingFb::Placeholder))), "art fallback painting placeholder");
        assert_eq!(c(Op::SetPaintingFallback(Some(PaintingFb::Image(H2.into())))), format!("art fallback painting image {H2}"));
        assert_eq!(c(Op::SetDiscFallback(Some(DiscFb::Silent))), "art fallback disc silent");
        assert_eq!(c(Op::SetDiscFallback(Some(DiscFb::Record("cat".into())))), "art fallback disc record cat");
        assert_eq!(c(Op::SetDiscFallback(Some(DiscFb::Sound(H3.into())))), format!("art fallback disc sound {H3}"));
    }

    #[test]
    fn a_file_edit_round_trips_with_the_servers_own_reader() {
        let (_t, mut s) = fixture();
        let dir = s.dir.clone();
        // the server's reader opens what the Manager wrote
        let server = mc_server::art_store::ArtStore::open(&dir).unwrap();
        assert_eq!(server.len(), 3);
        let r = server.row(H1).unwrap();
        assert_eq!((r.owners.clone(), r.created, r.bytes, r.title.as_str()), (vec!["Alice".to_string(), "Bob".to_string()], 100, 1000, "Sunset over the sea"));
        drop(server);

        // delete (the blob moves to the trash), take away an owner, ban, a limit, a fallback: the server reads each back
        Op::Delete { hash: H2.into() }.apply(&mut s, 5000).unwrap();
        Op::TakeAway { hash: H1.into(), player: "Bob".into() }.apply(&mut s, 5000).unwrap();
        Op::Ban { player: "Eve".into(), off: true }.apply(&mut s, 5000).unwrap();
        Op::SetLimit { player: "Alice".into(), kind: Kind::Painting, limit: Some(Limit { count: Some(7), bytes: None }) }.apply(&mut s, 5000).unwrap();
        Op::SetPaintingFallback(Some(PaintingFb::Image(H1.into()))).apply(&mut s, 5000).unwrap();
        Op::SetDiscFallback(Some(DiscFb::Record("CAT".into()))).apply(&mut s, 5000).unwrap();
        Op::Instead { hash: H2.into(), other: Some(H1.into()) }.apply(&mut s, 5000).unwrap();
        assert!(dir.join("trash").join("22").join(format!("{H2}.png")).exists() && !dir.join("blobs").join("22").join(format!("{H2}.png")).exists());

        let server = mc_server::art_store::ArtStore::open(&dir).unwrap();
        let r2 = server.row(H2).unwrap();
        assert_eq!((r2.state, r2.removed_at, r2.removed_by.as_deref(), r2.instead.as_deref()), (mc_server::art_store::State::Removed, Some(5000), Some("#server"), Some(H1)));
        assert_eq!(server.row(H1).unwrap().owners, vec!["Alice".to_string()]);
        assert!(server.players().uploads_off("eve"));
        let alice = server.players().get("alice").unwrap();
        assert_eq!((alice.paintings.unwrap().count, alice.paintings.unwrap().bytes), (Some(7), None));
        let fb = mc_server::art_fallback::Fallbacks::load(&dir).unwrap();
        assert_eq!(fb.painting, Some(mc_net::art_channel::PaintingFallback::Image(mc_net::art_channel::unhex(H1).unwrap())));
        assert_eq!(fb.disc, Some(mc_net::art_channel::DiscFallback::Record(1)));
        drop(server);

        // and the Manager reads what it wrote, and what the server writes
        let mut again = Store::load(&dir).unwrap();
        assert_eq!(again.files.len(), 3);
        assert_eq!(again.file(H2).unwrap().state, State::Removed);
        assert!(again.player("EVE").unwrap().uploads_off);
        assert_eq!(again.fallbacks.disc, Some(DiscFb::Record("cat".into())));
        Op::Restore { hash: H2.into() }.apply(&mut again, 6000).unwrap();
        Op::PurgeAll.apply(&mut again, 6000).unwrap();
        let mut srv = mc_server::art_store::ArtStore::open(&dir).unwrap();
        assert_eq!(srv.row(H2).unwrap().state, mc_server::art_store::State::Live);
        assert!(srv.trash(H3, "#server", 7000).unwrap());
        drop(srv);
        let after = Store::load(&dir).unwrap();
        assert_eq!((after.file(H3).unwrap().state, after.file(H3).unwrap().removed_at, after.file(H3).unwrap().removed_by.as_deref()), (State::Removed, Some(7000), Some("#server")));
        assert!(after.blob_path(after.file(H3).unwrap()).exists(), "the server's trashed blob is found in trash/");
    }

    #[test]
    fn the_offline_actions_do_what_the_servers_commands_do() {
        // the same action list through the server's store and through the Manager: the same index
        let (_t1, mut mine) = fixture();
        let (_t2, theirs) = fixture();
        let mut server = mc_server::art_store::ArtStore::open(&theirs.dir).unwrap();
        Op::Delete { hash: H1.into() }.apply(&mut mine, 900).unwrap();
        assert!(server.trash(H1, mc_server::art_store::BY_OPERATOR, 900).unwrap());
        Op::TakeAway { hash: H3.into(), player: "bob".into() }.apply(&mut mine, 901).unwrap();
        assert_eq!(server.remove_owner(H3, "bob", 901).unwrap(), mc_server::art_store::OwnerRemoved::Trashed);
        Op::Restore { hash: H1.into() }.apply(&mut mine, 902).unwrap();
        assert!(server.restore(H1).unwrap());
        Op::TakeAway { hash: H2.into(), player: "Alice".into() }.apply(&mut mine, 903).unwrap();
        assert_eq!(server.remove_owner(H2, "Alice", 903).unwrap(), mc_server::art_store::OwnerRemoved::Trashed);
        Op::Purge { hash: H2.into() }.apply(&mut mine, 904).unwrap();
        assert!(server.purge(H2).unwrap());
        drop(server);
        let read = |d: &Path| serde_json::from_slice::<Value>(&std::fs::read(d.join("index.json")).unwrap()).unwrap();
        assert_eq!(read(&mine.dir), read(&theirs.dir));
        let tree = |d: &Path| {
            let mut v: Vec<String> = ["blobs", "trash"]
                .iter()
                .flat_map(|sub| {
                    std::fs::read_dir(d.join(sub)).into_iter().flatten().flatten().flat_map(move |h| std::fs::read_dir(h.path()).unwrap().flatten().map(|f| format!("{sub}/{}", f.file_name().to_string_lossy())).collect::<Vec<_>>())
                })
                .collect();
            v.sort();
            v
        };
        assert_eq!(tree(&mine.dir), tree(&theirs.dir));
    }

    #[test]
    fn refused_actions_change_nothing_and_a_bad_file_is_never_overwritten() {
        let (_t, mut s) = fixture();
        assert!(Op::Restore { hash: H1.into() }.apply(&mut s, 1).is_err(), "not in the trash");
        assert!(Op::Purge { hash: H1.into() }.apply(&mut s, 1).is_err(), "a live file is not purged");
        assert!(Op::TakeAway { hash: H1.into(), player: "Carl".into() }.apply(&mut s, 1).is_err());
        assert!(Op::Instead { hash: H1.into(), other: Some(H3.into()) }.apply(&mut s, 1).is_err(), "another kind");
        assert!(Op::Instead { hash: H1.into(), other: Some(H1.into()) }.apply(&mut s, 1).is_err(), "itself");
        assert!(Op::SetPaintingFallback(Some(PaintingFb::Image(H3.into()))).apply(&mut s, 1).is_err(), "a disc is no picture");
        assert!(Op::SetDiscFallback(Some(DiscFb::Record("nope".into()))).apply(&mut s, 1).is_err());
        assert!(Op::Ban { player: "bad name".into(), off: true }.apply(&mut s, 1).is_err());
        assert!(!s.dir.join("players.json").exists() && !s.dir.join("fallbacks.json").exists());
        // a limit set back to the default drops the entry, and the file keeps no empty rows
        Op::SetLimit { player: "bob".into(), kind: Kind::Disc, limit: Some(Limit::UNLIMITED) }.apply(&mut s, 1).unwrap();
        Op::SetLimit { player: "bob".into(), kind: Kind::Disc, limit: None }.apply(&mut s, 1).unwrap();
        assert!(Store::load(&s.dir).unwrap().players.is_empty());
        Op::SetPaintingFallback(Some(PaintingFb::Vanilla)).apply(&mut s, 1).unwrap();
        Op::SetPaintingFallback(None).apply(&mut s, 1).unwrap();
        assert!(!s.dir.join("fallbacks.json").exists(), "an empty set deletes the file");
        for (f, bad) in [("index.json", "not json"), ("players.json", "{{{"), ("fallbacks.json", r#"{"disc":{"mode":"loud"}}"#)] {
            let (_t, s) = fixture();
            std::fs::write(s.dir.join(f), bad).unwrap();
            assert!(Store::load(&s.dir).unwrap_err().contains(f), "{f}");
        }
        let (_t, s) = fixture();
        std::fs::write(s.dir.join("index.json"), r#"{"version":3,"files":[]}"#).unwrap();
        assert!(Store::load(&s.dir).unwrap_err().contains("newer"));
        // an empty folder is an empty store
        let e = tempfile::tempdir().unwrap();
        let empty = Store::load(e.path()).unwrap();
        assert!(empty.files.is_empty() && empty.names().is_empty() && empty.total_bytes() == 0);
    }

    #[test]
    fn a_v1_index_is_read_with_the_uploader_as_owner() {
        let tmp = tempfile::tempdir().unwrap();
        let row = |h: &str| json!({ "hash": h, "kind": "painting", "w": 1, "h": 1, "px": 16, "uploader": "Alice", "created": 5, "bytes": 10, "title": "t", "state": "removed" });
        std::fs::write(tmp.path().join("index.json"), serde_json::to_vec(&json!({ "files": [row(H1)] })).unwrap()).unwrap();
        let s = Store::load(tmp.path()).unwrap();
        let f = s.file(H1).unwrap();
        assert_eq!((f.owners.as_slice(), f.removed_at, f.state), (["Alice".to_string()].as_slice(), None, State::Removed));
        assert_eq!(trash_days_left(f, 30, 99_999_999), None, "a v1 removal never expires");
    }

    #[test]
    fn usage_limits_names_and_dates() {
        let (_t, mut s) = fixture();
        Op::Delete { hash: H2.into() }.apply(&mut s, 1_700_000_000).unwrap();
        let u = s.usage("alice");
        assert_eq!((u.paintings, u.painting_bytes, u.discs), (1, 1000, 0), "a trashed file is free again");
        assert_eq!(s.usage("BOB").discs, 1);
        assert_eq!(s.names().keys().cloned().collect::<Vec<_>>(), ["alice", "bob"]);
        assert_eq!(s.files_of("alice").iter().map(|f| f.hash.as_str()).collect::<Vec<_>>(), [H2, H1], "newest first, trash included");
        assert_eq!((s.live_count(), s.total_bytes(), s.trash_stats()), (2, 2000, (1, 1000)));
        assert_eq!(s.stand_ins(s.file(H1).unwrap()).len(), 0, "the only other painting is trashed");
        let f = s.file(H2).unwrap();
        assert_eq!(trash_days_left(f, 30, 1_700_000_000 + 2 * DAY_SECS + 5), Some(28));
        assert_eq!(trash_days_left(f, 0, 1_700_000_000), Some(0));
        assert_eq!(date_text(0), "1970-01-01");
        assert_eq!(date_text(1_700_000_000), "2023-11-14");
        assert_eq!(date_text(1_794_182_400), "2026-11-09");

        // the defaults of server.properties, clamped like the server's, and the limit rule
        let p = PropsFile::parse(b"ca-max-paintings=5000\nca-discs-mb=64\nca-ops-unlimited=false\nca-total-mb=1\n");
        let d = Defaults::from_props(&p);
        assert_eq!((d.max_paintings, d.disc_bytes, d.painting_bytes, d.total_bytes, d.ops_unlimited), (1000, 64 << 20, 32 << 20, 256 << 20, false));
        assert_eq!(Defaults::default().limits(None, true), (Limit::UNLIMITED, Limit::UNLIMITED), "operators are unlimited by default");
        let entry = PlayerEntry { discs: Some(Limit { count: Some(3), bytes: None }), ..PlayerEntry::default() };
        let (lp, ld) = d.limits(Some(&entry), true);
        assert_eq!((lp.count, ld.count), (Some(1000), Some(3)), "with ca-ops-unlimited off an operator has the normal limits");
        assert_eq!(PropsFile::parse(b"ca-quota-mb=16\n").get("ca-quota-mb"), Some("16"));
        assert_eq!(Defaults::from_props(&PropsFile::parse(b"ca-quota-mb=16\nca-discs-mb=64\n")).painting_bytes, 16 << 20);
    }

    const NOW: u64 = 1_800_000_000;

    /// The server's own `uses.json` writer: H1 is used in 2 places, the others nowhere.
    fn write_uses(dir: &Path, scanned_at: u64, unreadable: u64) {
        let mut u = mc_server::art_scan::Uses { scanned_at, unreadable, chunks: 12, players: 2, ..Default::default() };
        u.record(H1, mc_server::art_scan::UseKind::Painting, || "overworld 1,2,3".into());
        u.record(H1, mc_server::art_scan::UseKind::Player, || "player alice".into());
        u.save(dir).unwrap();
    }

    #[test]
    fn the_scan_lines_parse_into_plain_words() {
        let Some(ArtLine::Scan { phase, note }) = parse_line("[art] scan started regions=3 loaded_chunks=121 players=1") else { panic!("a scan line") };
        assert_eq!((phase.as_str(), note.as_str()), ("started", "Scan started: 3 region files, 121 loaded chunks."));
        let Some(ArtLine::Scan { phase, note }) = parse_line("[art] scan progress regions=1/3 chunks=900 memory=32/121") else { panic!("a scan line") };
        assert_eq!(phase, "progress");
        assert!(note.contains("1/3 region files") && note.contains("900 chunks") && note.contains("32/121"), "{note}");
        let Some(ArtLine::Scan { phase, note }) = parse_line("[art] scan done files=4 uses=11 chunks=5000 memory=121 players=2 unreadable=0 seconds=4.2") else { panic!("a scan line") };
        assert_eq!(phase, "done");
        assert_eq!(note, "Scan done: 4 files used in 11 places, 5000 chunks, 4.2 s.");
        let Some(ArtLine::Scan { note, .. }) = parse_line("[art] scan done files=4 uses=11 chunks=5000 memory=0 players=2 unreadable=3 seconds=1.0") else { panic!("a scan line") };
        assert!(note.ends_with(", 3 could not be read."), "{note}");
        let Some(ArtLine::Scan { phase, note }) = parse_line("[art] scan failed could not write uses.json: disk full") else { panic!("a scan line") };
        assert_eq!((phase.as_str(), note.as_str()), ("failed", "The scan failed: could not write uses.json: disk full"));
        assert_eq!(parse_line("[art] scan whatever"), None);
        assert!(matches!(parse_line("[art] pruned files=2 bytes=3000"), Some(ArtLine::Done(t)) if t.contains("2 unused")));
        // the file line may carry the use count before the title
        let Some(ArtLine::File(f)) = parse_line(&format!("[art] file hash={H1} kind=painting size=2x1 bytes=1 state=live created=1 owners=a uses=3 title=Big sunset")) else { panic!("a file line") };
        assert_eq!(f.title, "Big sunset");
    }

    #[test]
    fn the_scan_result_is_read_from_the_servers_file() {
        let (_t, s) = fixture();
        assert!(Store::load(&s.dir).unwrap().uses.is_none(), "no scan yet");
        let before = Store::signature(&s.dir);
        write_uses(&s.dir, NOW - 5, 0);
        assert_ne!(Store::signature(&s.dir), before, "a new scan is noticed");
        let u = Store::load(&s.dir).unwrap().uses.expect("the scan");
        assert_eq!((u.scanned_at, u.chunks, u.players, u.unreadable), (NOW - 5, 12, 2, 0));
        assert_eq!((u.count(H1), u.count(H2), u.total_uses()), (2, 0, 2));
        let f = &u.files[H1];
        assert_eq!((f.paintings, f.players, f.containers), (1, 1, 0));
        assert_eq!(f.breakdown(), "1 hanging, 1 in inventories");
        assert!(f.examples.contains(&"player alice".to_string()));
        // damaged or newer: no scan, not an error
        std::fs::write(s.dir.join("uses.json"), b"junk").unwrap();
        assert!(Store::load(&s.dir).unwrap().uses.is_none());
    }

    #[test]
    fn the_prune_plan_and_the_offline_prune_follow_the_servers_rules() {
        use mc_server::art_net::{ArtConfig, ArtState};
        let (_t1, mut mine) = fixture();
        let (_t2, theirs) = fixture();
        for d in [&mine.dir, &theirs.dir] {
            write_uses(d, NOW - 5, 0);
        }
        mine.uses = Uses::load(&mine.dir);
        // H1 is used; H2 and H3 are old and unused
        let plan = mine.prune_plan(7, NOW).unwrap();
        assert_eq!((plan.candidates.as_slice(), plan.bytes, plan.used, plan.recent, plan.protected, plan.grace_days), ([H2.to_string(), H3.to_string()].as_slice(), 2000, 1, 0, 0, 7));
        // the server plans the same
        let mut srv = ArtState::open(&theirs.dir, ArtConfig::default()).unwrap();
        srv.clock = Some(NOW);
        let sp = srv.prune_plan(7).unwrap();
        assert_eq!(sp.candidates.iter().map(|c| c.hash.as_str()).collect::<Vec<_>>(), plan.candidates.iter().map(String::as_str).collect::<Vec<_>>());
        assert_eq!((sp.used, sp.recent, sp.protected, sp.bytes()), (plan.used, plan.recent, plan.protected, plan.bytes));
        // the same action on both: the same index and the same files
        assert_eq!(Op::Prune { days: 7 }.apply(&mut mine, NOW).unwrap(), "Moved 2 unused file(s) to the trash.");
        assert_eq!(srv.prune(&sp).unwrap(), 2);
        drop(srv);
        let read = |d: &Path| serde_json::from_slice::<Value>(&std::fs::read(d.join("index.json")).unwrap()).unwrap();
        assert_eq!(read(&mine.dir), read(&theirs.dir));
        assert_eq!(mine.file(H2).unwrap().removed_by.as_deref(), Some(BY_PRUNE));
        assert_eq!(mine.file(H1).unwrap().state, State::Live);
        assert!(mine.dir.join("trash").join("22").join(format!("{H2}.png")).exists());
        // the server reads the Manager's prune: its owners may restore
        let again = mc_server::art_store::ArtStore::open(&mine.dir).unwrap();
        assert_eq!(again.row(H3).unwrap().removed_by.as_deref(), Some(mc_server::art_store::BY_PRUNE));
        assert_eq!(Op::Prune { days: 7 }.command(), "art prune 7 confirm");
    }

    #[test]
    fn prune_refuses_without_a_fresh_complete_scan_and_keeps_what_is_named() {
        let (_t, mut s) = fixture();
        assert!(s.prune_plan(7, NOW).unwrap_err().contains("no scan"));
        write_uses(&s.dir, NOW - DAY_SECS - 1, 0);
        s.uses = Uses::load(&s.dir);
        assert!(s.prune_plan(7, NOW).unwrap_err().contains("hours old"));
        write_uses(&s.dir, NOW - 5, 4);
        s.uses = Uses::load(&s.dir);
        assert!(s.prune_plan(7, NOW).unwrap_err().contains("could not read 4"));
        write_uses(&s.dir, NOW - 5, 0);
        s.uses = Uses::load(&s.dir);
        // a file uploaded in the last day is never pruned, whatever the grace
        s.files.get_mut(H3).unwrap().created = NOW - 3600;
        let plan = s.prune_plan(0, NOW).unwrap();
        assert_eq!((plan.candidates.as_slice(), plan.recent, plan.grace_days), ([H2.to_string()].as_slice(), 1, 1));
        // what a fallback or a "show instead" names stays
        s.fallbacks.painting = Some(PaintingFb::Image(H2.into()));
        let plan = s.prune_plan(7, NOW).unwrap();
        assert_eq!((plan.candidates.len(), plan.protected), (0, 1));
        assert!(Op::Prune { days: 7 }.apply(&mut s, NOW).unwrap().starts_with("Moved 0"));
        assert!(matches!(s.file(H2).unwrap().state, State::Live));
    }
}
