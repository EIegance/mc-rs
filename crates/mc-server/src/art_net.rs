//! CUSTOM-ART A2: the server's side of `MCRS|Art` (see `mc_net::art_channel`; extension `ca-enabled`, default on; not vanilla). A Rust client lists the channel in its
//! `REGISTER`; the server answers with a `Hello` (the limits, this player's rights and quota, and whether Custom Art is on at all). Uploads arrive in chunks over the
//! game connection, are hashed, checked on a worker thread (never on the tick thread) and stored by hash in the world folder ([`crate::art_store`]); downloads are
//! `Want`s answered a few chunks a tick behind the game packets, at most `ca-rate-kbps` per client.
//!
//! **Off** (`ca-enabled=false`, or a process that never opened a store): [`ArtState::enabled`] is false, a registering client is told so by its `Hello` and every other
//! message is ignored. Nothing here runs for a client that did not register the channel.

use crate::art_fallback::Fallbacks;
use crate::art_limits::KindLimit;
use crate::art_store::{self, key, ArtStore, Row, State, BY_OPERATOR};
use crate::art_validate;
use crate::Net;
use mc_core::custom_art::{size_allowed, tag::clean_text};
use mc_net::art_channel::{self as ch, ArtUsage, Begin, Code, DiscFallback, Hash, Hello, Kind, KindUsage, Meta, MyRow, PaintingFallback, ToClient, ToServer};
use mc_net::packets::CustomPayload;
use mc_net::JString;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::Mutex;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Who may upload (`ca-uploads`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Uploads {
    Everyone,
    Ops,
    Nobody,
}

impl Uploads {
    pub fn parse(s: &str) -> Option<Uploads> {
        match s.trim().to_ascii_lowercase().as_str() {
            "everyone" => Some(Uploads::Everyone),
            "ops" => Some(Uploads::Ops),
            "nobody" => Some(Uploads::Nobody),
            _ => None,
        }
    }
}

/// The server's art settings (`ca-*` in `server.properties`, read by [`crate::settings::art_config`]; `art reload` applies a changed file while the server runs). The limits
/// are the defaults of a player without an entry in `players.json` ([`crate::art_limits`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtConfig {
    pub uploads: Uploads,
    /// Paintings a player may keep (`ca-max-paintings`).
    pub max_paintings: u32,
    /// Discs a player may keep (`ca-max-discs`).
    pub max_discs: u32,
    /// Bytes of paintings a player may keep (`ca-paintings-mb`).
    pub painting_quota_bytes: u64,
    /// Bytes of discs a player may keep (`ca-discs-mb`).
    pub disc_quota_bytes: u64,
    /// The cap of the whole store, every file counted once (`ca-total-mb`); applies to everybody, operators too.
    pub total_bytes: u64,
    /// Operators have no per-player limit (`ca-ops-unlimited`; single player: everyone is an operator).
    pub ops_unlimited: bool,
    /// Days a deleted file stays restorable in the trash (`ca-trash-days`; 0: deleted for good at once).
    pub trash_days: u32,
    /// Download speed per client in kB/s.
    pub rate_kbps: u32,
    pub max_px: u8,
    pub max_disc_secs: u32,
    pub max_painting_bytes: u32,
    pub max_disc_bytes: u32,
    /// Seconds a client waits for a download before it shows the fallback (`ca-fetch-timeout`; 0: never).
    pub fetch_timeout_secs: u8,
    /// What a removed, missing or slow painting shows (`ca-fallback-painting`; `fallbacks.json` may override it, also with an image).
    pub fallback_painting: PaintingFallback,
    /// What a removed, missing or slow disc plays (`ca-fallback-disc`; `fallbacks.json` may override it, also with a sound).
    pub fallback_disc: DiscFallback,
}

impl Default for ArtConfig {
    fn default() -> Self {
        ArtConfig {
            uploads: Uploads::Everyone,
            max_paintings: 100,
            max_discs: 20,
            painting_quota_bytes: 32 << 20,
            disc_quota_bytes: 128 << 20,
            total_bytes: 2048 << 20,
            ops_unlimited: true,
            trash_days: 30,
            rate_kbps: 512,
            max_px: 64,
            max_disc_secs: 360,
            max_painting_bytes: 1 << 20,
            max_disc_bytes: 12 << 20,
            fetch_timeout_secs: ch::DEFAULT_FETCH_TIMEOUT,
            fallback_painting: PaintingFallback::Canvas,
            fallback_disc: DiscFallback::Silent,
        }
    }
}

static CONFIG: Mutex<Option<ArtConfig>> = Mutex::new(None);

/// Sets the config the next opened world uses (the dedicated server from `server.properties`; the integrated server keeps the defaults).
pub fn set_config(c: ArtConfig) {
    *CONFIG.lock().unwrap_or_else(|e| e.into_inner()) = Some(c);
}

/// The config set by [`set_config`], or the defaults.
pub fn config() -> ArtConfig {
    CONFIG.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

/// An upload that arrived in part is kept this long (ticks) for the client to continue, also over a reconnect.
pub const PARTIAL_TTL_TICKS: i32 = 6000;
/// Partial uploads the server holds at once.
pub const MAX_PARTIALS: usize = 32;
/// Upload checks (hash, decode, write) that run at the same time; further finished uploads wait in line (audit 1124 S1: a thread per upload starved the tick).
pub const MAX_CHECKS: usize = 3;
/// The most bytes the partial uploads may declare in all (audit 1124 S5: 32 partials of 12 MB held 384 MB of RAM for five minutes).
pub const MAX_PARTIAL_BYTES: u64 = 128 << 20;
/// Files queued for download per client.
pub const MAX_QUEUE: usize = 64;
/// Chunks sent to one client in one tick, at most.
pub const CHUNKS_PER_TICK: usize = 4;
/// A client whose outbox holds more than this many bytes is sent no art this tick.
pub const OUTBOX_LIMIT: usize = 256 * 1024;
/// The most files `MyList` names for one player.
pub const MAX_MINE: usize = 1000;
/// The most removed files a joining client is told about.
pub const MAX_REVOKED_AT_JOIN: usize = 4096;
/// Ticks between the purges of the trash (an hour).
pub const PURGE_EVERY_TICKS: i32 = 72_000;
/// A validation that has not answered after this long is dropped.
const VALIDATION_TIMEOUT_SECS: u64 = 60;

/// Whether the player may bring this trashed file back: they deleted it themselves, or `art prune` did (it removes unused files of every owner, and they stay theirs to restore).
fn removed_by_player(r: &Row, name: &str) -> bool {
    r.removed_by.as_deref().is_some_and(|b| b.eq_ignore_ascii_case(name) || b == art_store::BY_PRUNE)
}

/// Who sent a message.
pub struct Who<'a> {
    pub conn: u32,
    pub name: &'a str,
    pub op: bool,
}

struct Partial {
    begin: Begin,
    buf: Vec<u8>,
    last_tick: i32,
    /// The address the upload began from (hardening only).
    ip: Option<String>,
}

/// What the check thread found out about a finished upload.
enum Checked {
    /// The hash is right, the file is valid and written to the store.
    Stored,
    /// The hash is right and the server has the file by now: the uploader co-owns it (decided on the tick thread).
    Claim,
    /// The bytes are not the file the upload said they were.
    Mismatch,
}

struct Validation {
    conn: u32,
    hash: Hash,
    name_key: String,
    row: Row,
    /// The uploader is an operator (the quota rules of a claim).
    op: bool,
    /// `None` while the check waits for a free worker (see [`MAX_CHECKS`]).
    rx: Option<mpsc::Receiver<Result<Checked, String>>>,
    /// When the check thread started (the timeout counts from here, not from the wait in the queue).
    started: Instant,
    /// What the check works on while it is queued.
    job: Option<Job>,
    /// The bytes the file adds to the store once it is stored (0 for a claim of a stored file): kept free from the cap while the check runs.
    reserved: u64,
}

/// A queued check: everything the thread needs.
struct Job {
    dir: PathBuf,
    meta: Meta,
    max_secs: u32,
    hex: String,
    bytes: Vec<u8>,
    claim: bool,
}

struct Download {
    hash: Hash,
    offset: u32,
}

#[derive(Default)]
struct Link {
    queue: VecDeque<Download>,
    /// Bytes the client may be sent now (the rate accrues per tick; a chunk takes it below zero).
    credit: i64,
}

/// What an upload ended with, for the uploader.
pub struct Finished {
    pub conn: u32,
    pub hash: Hash,
    pub code: Code,
    pub name: String,
}

/// The server's `MCRS|Art` state: the store (None: Custom Art is off), the settings, the registered clients and the uploads in flight.
pub struct ArtState {
    store: Option<ArtStore>,
    pub cfg: ArtConfig,
    links: HashMap<u32, Link>,
    partial: HashMap<String, Partial>,
    validating: Vec<Validation>,
    /// A fixed "now" in unix seconds (tests); the system clock when `None`.
    pub clock: Option<u64>,
    /// `custom_art/fallbacks.json`: what the owner chose, over the settings' defaults.
    fallbacks: Fallbacks,
    /// Messages for every registered client, sent by the next tick: a removed file is revoked, a restored one is back (ART-MANAGE M2).
    pushes: Vec<ToClient>,
    /// The `Hello` every registered client holds is out of date (a changed fallback): sent again by the next tick.
    hello_dirty: bool,
    /// `custom_art/uses.json`: where each file is used, as of the last scan (ART-MANAGE M5); `None` before the first scan.
    uses: Option<crate::art_scan::Uses>,
    /// `server-hardening` (set by the server before each message): a file is co-owned only by a player who uploaded its bytes, and a file its owners trashed
    /// comes back only for an owner (audit 1115 #6).
    pub hardening: bool,
    /// The address of the player whose message is handled (set with `hardening`; `None`: unknown, the integrated server's): with `hardening` a partial upload is held
    /// for at most [`crate::hardening::ART_PARTIALS_PER_IP`] per address.
    pub caller_ip: Option<String>,
}

impl Default for ArtState {
    fn default() -> Self {
        ArtState::disabled()
    }
}

impl ArtState {
    /// Custom Art off.
    pub fn disabled() -> ArtState {
        ArtState {
            store: None,
            cfg: ArtConfig::default(),
            links: HashMap::new(),
            partial: HashMap::new(),
            validating: Vec::new(),
            clock: None,
            fallbacks: Fallbacks::default(),
            pushes: Vec::new(),
            hello_dirty: false,
            uses: None,
            hardening: false,
            caller_ip: None,
        }
    }

    /// Custom Art on, with the store in `dir` (`<world>/custom_art`).
    pub fn open(dir: impl Into<PathBuf>, cfg: ArtConfig) -> std::io::Result<ArtState> {
        let mut a = ArtState { store: Some(ArtStore::open(dir)?), cfg, ..ArtState::disabled() };
        if let Some(store) = &a.store {
            // (a broken file is reported and the settings' defaults are used; the file is never overwritten by a load)
            match Fallbacks::load(store.dir()) {
                Ok(f) => a.fallbacks = f,
                Err(e) => crate::slog!("[art] {e}: using the settings' fallbacks"),
            }
            a.uses = crate::art_scan::Uses::load(store.dir());
        }
        a.purge_expired();
        Ok(a)
    }

    /// The last uses scan (`None` before the first).
    pub fn uses(&self) -> Option<&crate::art_scan::Uses> {
        self.uses.as_ref()
    }

    /// How many places of the world use `hash` according to the last scan; `None` when there was no scan (the count is unknown, not zero).
    pub fn uses_of(&self, hash_hex: &str) -> Option<u32> {
        self.uses.as_ref().map(|u| u.count(hash_hex))
    }

    /// Keeps a finished scan and writes `uses.json`.
    pub fn set_uses(&mut self, uses: crate::art_scan::Uses) -> std::io::Result<()> {
        if let Some(store) = &self.store {
            uses.save(store.dir())?;
        }
        self.uses = Some(uses);
        Ok(())
    }

    /// Unix seconds (the fake clock of a test, else the system clock).
    pub fn now(&self) -> u64 {
        self.clock.unwrap_or_else(|| SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0))
    }

    /// Purges the trashed files older than `ca-trash-days`; true when the index changed. A failure is logged and tried again at the next purge.
    pub fn purge_expired(&mut self) -> bool {
        let (now, days) = (self.now(), self.cfg.trash_days);
        let Some(store) = self.store.as_mut() else { return false };
        match store.purge_trash(now, Some(days)) {
            Ok(done) => !done.is_empty(),
            Err(e) => {
                crate::slog!("[art] could not purge the trash: {e}");
                false
            }
        }
    }

    /// Applies a changed `server.properties` / `players.json` (`art reload`): the table is re-read from disk (a broken file is an error and changes nothing), then the
    /// settings are replaced.
    pub fn reload(&mut self, cfg: ArtConfig) -> std::io::Result<()> {
        if let Some(store) = self.store.as_mut() {
            store.players_mut().reload()?;
            self.fallbacks = Fallbacks::load(store.dir())?;
        }
        self.cfg = cfg;
        self.hello_dirty = true;
        Ok(())
    }

    /// What painting fallback the clients are told (the world's `fallbacks.json`, else the setting).
    pub fn painting_fallback(&self) -> PaintingFallback {
        self.fallbacks.painting.unwrap_or(self.cfg.fallback_painting)
    }

    /// What disc fallback the clients are told.
    pub fn disc_fallback(&self) -> DiscFallback {
        self.fallbacks.disc.unwrap_or(self.cfg.fallback_disc)
    }

    /// The owner's overrides (`art fallback`): `None` leaves a kind as it is, `Some(None)` drops its override, `Some(Some(f))` sets it. Saved; every client is told.
    pub fn set_fallbacks(&mut self, painting: Option<Option<PaintingFallback>>, disc: Option<Option<DiscFallback>>) -> std::io::Result<()> {
        let Some(store) = &self.store else { return Ok(()) };
        let mut f = self.fallbacks.clone();
        if let Some(p) = painting {
            f.painting = p;
        }
        if let Some(d) = disc {
            f.disc = d;
        }
        f.save(store.dir())?;
        self.fallbacks = f;
        self.hello_dirty = true;
        Ok(())
    }

    /// The file `hash_hex` was removed (to the trash): every registered client is told to drop it, with the file to show instead when the row names one.
    pub fn push_revoked(&mut self, hash_hex: &str) {
        let Some(row) = self.store.as_ref().and_then(|s| s.row(hash_hex)) else { return };
        let (Some(hash), instead) = (ch::unhex(hash_hex), row.instead.as_deref().and_then(ch::unhex)) else { return };
        self.pushes.push(ToClient::Revoked(vec![(hash, instead)]));
    }

    /// The file `hash_hex` is back: every registered client asks for it again.
    pub fn push_restored(&mut self, hash_hex: &str) {
        if let Some(hash) = ch::unhex(hash_hex) {
            self.pushes.push(ToClient::Restored(hash));
        }
    }

    /// The pushes of the registered clients since the last call.
    pub fn take_pushes(&mut self) -> Vec<ToClient> {
        std::mem::take(&mut self.pushes)
    }

    /// Whether a changed `Hello` is to go to everybody (cleared by the call).
    pub fn take_hello_dirty(&mut self) -> bool {
        std::mem::take(&mut self.hello_dirty)
    }

    /// The files that are removed now, newest removal first, at most [`MAX_REVOKED_AT_JOIN`], paged for the wire: what a joining client is told, so a copy it cached
    /// earlier (from this server or another one) is dropped.
    pub fn revoked_pages(&self) -> Vec<ToClient> {
        let Some(store) = &self.store else { return Vec::new() };
        let mut rows: Vec<&Row> = store.rows().filter(|r| r.state == State::Removed).collect();
        rows.sort_by(|a, b| b.removed_at.cmp(&a.removed_at).then_with(|| a.hash.cmp(&b.hash)));
        let list: Vec<(Hash, Option<Hash>)> =
            rows.into_iter().take(MAX_REVOKED_AT_JOIN).filter_map(|r| Some((ch::unhex(&r.hash)?, r.instead.as_deref().and_then(ch::unhex)))).collect();
        list.chunks(ch::MAX_REVOKED).map(|c| ToClient::Revoked(c.to_vec())).collect()
    }

    /// The connections that registered the channel.
    pub fn registered(&self) -> Vec<u32> {
        let mut v: Vec<u32> = self.links.keys().copied().collect();
        v.sort_unstable();
        v
    }

    /// The limits that apply to a player, `(paintings, discs)`: none for an operator when `ca-ops-unlimited`, else the player's override or the server default.
    pub fn limits(&self, name: &str, op: bool) -> (KindLimit, KindLimit) {
        if op && self.cfg.ops_unlimited {
            return (KindLimit::UNLIMITED, KindLimit::UNLIMITED);
        }
        let entry = self.store.as_ref().and_then(|s| s.players().get(name));
        let paintings = entry.and_then(|e| e.paintings).unwrap_or(KindLimit { count: Some(self.cfg.max_paintings), bytes: Some(self.cfg.painting_quota_bytes) });
        let discs = entry.and_then(|e| e.discs).unwrap_or(KindLimit { count: Some(self.cfg.max_discs), bytes: Some(self.cfg.disc_quota_bytes) });
        (paintings, discs)
    }

    /// Whether the player may use the stored file in an Easel / Disc Lathe: an owner or co-owner of it, or an operator.
    pub fn may_write(&self, hash_hex: &str, name: &str, op: bool) -> bool {
        op || self.store.as_ref().and_then(|s| s.row(hash_hex)).is_some_and(|r| r.owned_by(name))
    }

    pub fn enabled(&self) -> bool {
        self.store.is_some()
    }

    pub fn store(&self) -> Option<&ArtStore> {
        self.store.as_ref()
    }

    pub fn store_mut(&mut self) -> Option<&mut ArtStore> {
        self.store.as_mut()
    }

    /// Whether `conn` registered the channel.
    pub fn is_registered(&self, conn: u32) -> bool {
        self.links.contains_key(&conn)
    }

    /// The uploads waiting for their check.
    pub fn validating(&self) -> usize {
        self.validating.len()
    }

    /// The checks that run on a thread right now (the others wait for a free worker, see [`MAX_CHECKS`]).
    pub fn checks_running(&self) -> usize {
        self.validating.iter().filter(|v| v.rx.is_some()).count()
    }

    /// The partial uploads held.
    pub fn partials(&self) -> usize {
        self.partial.len()
    }

    /// The bytes held of a player's partial upload (names compare without case).
    pub fn partial_len(&self, name: &str) -> Option<usize> {
        self.partial.get(&name.to_ascii_lowercase()).map(|p| p.buf.len())
    }

    /// `ca-uploads`, and no upload ban (`art ban`) for the player.
    fn may_upload(&self, who: &Who) -> bool {
        if self.store.as_ref().is_some_and(|s| s.players().uploads_off(who.name)) {
            return false;
        }
        match self.cfg.uploads {
            Uploads::Everyone => true,
            Uploads::Ops => who.op,
            Uploads::Nobody => false,
        }
    }

    /// The `Hello` for a player.
    pub fn hello(&self, who: &Who) -> Hello {
        let Some(store) = &self.store else { return Hello::disabled() };
        Hello {
            enabled: true,
            may_upload: self.may_upload(who),
            max_px: self.cfg.max_px,
            max_disc_secs: self.cfg.max_disc_secs.min(u16::MAX as u32) as u16,
            max_painting_bytes: self.cfg.max_painting_bytes,
            max_disc_bytes: self.cfg.max_disc_bytes,
            quota_bytes: {
                let (p, d) = self.limits(who.name, who.op);
                match (p.bytes, d.bytes) {
                    (Some(p), Some(d)) => p.saturating_add(d),
                    _ => u64::MAX,
                }
            },
            used_bytes: store.usage(who.name).bytes,
            rate_kbps: self.cfg.rate_kbps.min(u16::MAX as u32) as u16,
            fetch_timeout_secs: self.cfg.fetch_timeout_secs,
            usage: self.usage(who),
            painting_fallback: self.painting_fallback(),
            disc_fallback: self.disc_fallback(),
        }
    }

    /// What the player keeps against their limits, and the store against its cap (the "My Art" bars; ART-MANAGE M3).
    pub fn usage(&self, who: &Who) -> ArtUsage {
        let Some(store) = &self.store else { return ArtUsage::default() };
        let u = store.usage(who.name);
        let (lp, ld) = self.limits(who.name, who.op);
        let kind = |count: u32, bytes: u64, l: KindLimit| KindUsage { count, count_limit: l.count.unwrap_or(u32::MAX), bytes, bytes_limit: l.bytes.unwrap_or(u64::MAX) };
        ArtUsage {
            paintings: kind(u.paintings, u.painting_bytes, lp),
            discs: kind(u.discs, u.disc_bytes, ld),
            store_bytes: store.total_bytes(),
            store_cap: self.cfg.total_bytes,
            trash_days: self.cfg.trash_days.min(u16::MAX as u32) as u16,
        }
    }

    /// The player's own files, newest first, then what they deleted that is still in the trash (and theirs to restore), paged for the wire. An operator's removal is not
    /// listed: the player cannot bring it back. At most [`MAX_MINE`] files.
    pub fn my_list(&self, who: &Who) -> Vec<ToClient> {
        let Some(store) = &self.store else { return vec![ToClient::MyList { more: false, rows: Vec::new() }] };
        let mut mine: Vec<&Row> = store
            .rows()
            .filter(|r| r.owned_by(who.name) && (r.state != State::Removed || removed_by_player(r, who.name)))
            .collect();
        mine.sort_by(|a, b| {
            (a.state == State::Removed).cmp(&(b.state == State::Removed)).then_with(|| {
                if a.state == State::Removed {
                    b.removed_at.cmp(&a.removed_at)
                } else {
                    b.created.cmp(&a.created)
                }
            }).then_with(|| a.hash.cmp(&b.hash))
        });
        let (now, days) = (self.now(), self.cfg.trash_days as u64);
        let rows: Vec<MyRow> = mine
            .into_iter()
            .take(MAX_MINE)
            .filter_map(|r| {
                let trashed = r.state == State::Removed;
                let days_left = match (trashed, r.removed_at) {
                    (true, Some(t)) => (t.saturating_add(days * art_store::DAY_SECS).saturating_sub(now)).div_ceil(art_store::DAY_SECS).min(u16::MAX as u64) as u16,
                    _ => 0,
                };
                Some(MyRow {
                    hash: ch::unhex(&r.hash)?,
                    meta: r.meta,
                    bytes: r.bytes.min(u32::MAX as u64) as u32,
                    created: r.created,
                    shared: !trashed && r.owners.len() > 1,
                    trashed,
                    days_left,
                    uses: self.uses_of(&r.hash).unwrap_or(ch::USES_UNKNOWN),
                    title: r.title.clone(),
                })
            })
            .collect();
        if rows.is_empty() {
            return vec![ToClient::MyList { more: false, rows }];
        }
        let pages: Vec<&[MyRow]> = rows.chunks(ch::MAX_MY_ROWS).collect();
        let last = pages.len() - 1;
        pages.into_iter().enumerate().map(|(i, p)| ToClient::MyList { more: i < last, rows: p.to_vec() }).collect()
    }

    /// The player deletes a file of theirs (`DeleteMine`): they stop owning it, and with no owner left it goes to the trash (every client is told to drop it). Deleting a
    /// file that is in the trash already, and theirs, is `Ok` again. Returns the answer and whether the store changed.
    pub fn delete_mine(&mut self, who: &Who, hash: &Hash) -> (Code, bool) {
        let now = self.now();
        let hex = ch::hex(hash);
        let Some(store) = self.store.as_mut() else { return (Code::Disabled, false) };
        let Some(row) = store.row(&hex) else { return (Code::Invalid, false) };
        if !row.owned_by(who.name) {
            return (Code::NotAllowed, false);
        }
        if row.state == State::Removed {
            return (Code::Ok, false);
        }
        match store.remove_owner(&hex, who.name, now) {
            Ok(art_store::OwnerRemoved::Trashed) => {
                self.push_revoked(&hex);
                (Code::Ok, true)
            }
            Ok(art_store::OwnerRemoved::Shared { .. }) => (Code::Ok, true),
            Ok(art_store::OwnerRemoved::NotOwner) => (Code::NotAllowed, false),
            Err(e) => {
                crate::slog!("[art] could not delete {hex}: {e}");
                (Code::Invalid, false)
            }
        }
    }

    /// The player brings a file of theirs back out of the trash (`RestoreMine`): only what they deleted themselves (an operator's removal stays), within their limits and the
    /// server's cap, and only while they may upload. Returns the answer and whether the store changed.
    pub fn restore_mine(&mut self, who: &Who, hash: &Hash) -> (Code, bool) {
        let hex = ch::hex(hash);
        let Some(store) = &self.store else { return (Code::Disabled, false) };
        let Some(row) = store.row(&hex) else { return (Code::Invalid, false) };
        if !row.owned_by(who.name) {
            return (Code::NotAllowed, false);
        }
        match row.state {
            // (restored already: a double click)
            State::Live | State::Pending => return (Code::Ok, false),
            State::Removed => {}
        }
        if !removed_by_player(row, who.name) || !self.may_upload(who) {
            return (Code::NotAllowed, false);
        }
        let kind = row.kind();
        let code = self.claim_existing(who, &hex, kind);
        (code, matches!(code, Code::Ok | Code::Pending))
    }

    /// A client registered the channel: true the first time for this connection.
    pub fn register(&mut self, conn: u32) -> bool {
        self.links.insert(conn, Link::default()).is_none()
    }

    /// Whether the declared upload is within the limits: `Err` is the code to answer.
    fn check_begin(&self, b: &Begin) -> Result<(), Code> {
        if b.total == 0 {
            return Err(Code::Invalid);
        }
        match b.meta {
            Meta::Painting { w, h, px } => {
                if !size_allowed(w as i32, h as i32) || !matches!(px, 16 | 32 | 64) || px > self.cfg.max_px {
                    return Err(Code::Invalid);
                }
                if b.total > self.cfg.max_painting_bytes {
                    return Err(Code::TooBig);
                }
            }
            Meta::Disc { seconds, signal } => {
                if seconds == 0 || seconds as u32 > self.cfg.max_disc_secs || !(1..=15).contains(&signal) {
                    return Err(Code::Invalid);
                }
                if b.total > self.cfg.max_disc_bytes {
                    return Err(Code::TooBig);
                }
            }
        }
        Ok(())
    }

    /// Whether a file of `total` bytes of `kind` may be charged to the player: their count and bytes of that kind within their limits, and (`new_bytes`: the file is not
    /// stored live yet) the whole store within `ca-total-mb`. `Err` is the code to answer: `Quota` for the player's limits, `ServerFull` for the cap.
    fn check_quota(&self, who: &Who, kind: Kind, total: u64, new_bytes: bool) -> Result<(), Code> {
        let Some(store) = &self.store else { return Err(Code::Disabled) };
        let u = store.usage(who.name);
        let (lp, ld) = self.limits(who.name, who.op);
        let (lim, count, bytes) = match kind {
            Kind::Painting => (lp, u.paintings, u.painting_bytes),
            Kind::Disc => (ld, u.discs, u.disc_bytes),
        };
        if lim.count.is_some_and(|max| count >= max) || lim.bytes.is_some_and(|max| bytes.saturating_add(total) > max) {
            return Err(Code::Quota);
        }
        if new_bytes && store.total_bytes().saturating_add(total) > self.cfg.total_bytes {
            return Err(Code::ServerFull);
        }
        Ok(())
    }

    /// The player uploads a file the server has: they become an owner (charged to their limits) and nothing is sent. `Ok` (or `Pending`); `NotAllowed` for a file an operator
    /// removed; a file that its own owners deleted comes back from the trash.
    fn claim_existing(&mut self, who: &Who, hex: &str, kind: Kind) -> Code {
        let Some(row) = self.store.as_ref().and_then(|s| s.row(hex)) else { return Code::Invalid };
        if row.kind() != kind {
            return Code::Invalid;
        }
        let (state, bytes) = (row.state, row.bytes);
        let reply = if state == State::Pending { Code::Pending } else { Code::Ok };
        if state == State::Removed {
            // (a v1 removal has no `removed_by`: it was an operator's)
            if row.removed_by.as_deref().is_none_or(|b| b == BY_OPERATOR) {
                return Code::NotAllowed;
            }
            // (hardening: only an owner takes a trashed file out of the trash; anyone else un-deleted other players' art)
            if self.hardening && !row.owned_by(who.name) && !who.op {
                return Code::NotAllowed;
            }
        } else if row.owned_by(who.name) {
            return reply;
        }
        if let Err(code) = self.check_quota(who, kind, bytes, state == State::Removed) {
            return code;
        }
        let store = self.store.as_mut().expect("the store");
        if state == State::Removed {
            if !matches!(store.restore(hex), Ok(true)) {
                return Code::Invalid;
            }
            self.push_restored(hex);
        }
        let store = self.store.as_mut().expect("the store");
        match store.add_owner(hex, who.name) {
            Ok(true) => reply,
            _ => Code::Invalid,
        }
    }

    /// `Begin`: the answers for the sender (a `Result`: `Ok` for a file the server has, `Continue` with the offset to send from, or a refusal).
    pub fn begin(&mut self, who: &Who, b: Begin, tick: i32) -> Vec<ToClient> {
        let bh = b.hash;
        let reply = |code: Code, offset: u32| vec![ToClient::Result { hash: bh, code, offset }];
        let Some(store) = &self.store else { return reply(Code::Disabled, 0) };
        if !self.may_upload(who) {
            return reply(Code::NotAllowed, 0);
        }
        // a file the server has: nothing to send (dedup); the uploader co-owns it and is charged - unless an operator removed it
        // (hardening: only the owners of it, an operator, or a file the sender sends - the bytes prove they have it - else the hash alone made anyone a co-owner)
        if let Some(row) = store.row(&key(&b.hash)) {
            if !self.hardening || row.owned_by(who.name) || who.op || row.state == State::Removed {
                let code = self.claim_existing(who, &key(&b.hash), b.meta.kind());
                return reply(code, 0);
            }
        }
        if let Err(code) = self.check_begin(&b) {
            return reply(code, 0);
        }
        let name_key = who.name.to_ascii_lowercase();
        if self.validating.iter().any(|v| v.name_key == name_key) {
            return reply(Code::Busy, 0);
        }
        if let Err(code) = self.check_quota(who, b.meta.kind(), b.total as u64, true) {
            return reply(code, 0);
        }
        if let Some(p) = self.partial.get_mut(&name_key) {
            if p.begin.hash == b.hash && p.begin.total == b.total {
                // the same upload again (after a lost connection): continue where the server is
                p.last_tick = tick;
                p.begin = Begin { title: clean_text(&b.title), ..b };
                let offset = p.buf.len() as u32;
                return vec![ToClient::Result { hash: p.begin.hash, code: Code::Continue, offset }];
            }
        } else if self.partial.len() >= MAX_PARTIALS {
            return reply(Code::Busy, 0);
        } else if self.hardening {
            // (audit 1122 #4: 32 offline names from one address held every slot: an operator keeps a few, one address holds a few)
            if !who.op && self.partial.len() + crate::hardening::ART_PARTIALS_OP_RESERVE >= MAX_PARTIALS {
                return reply(Code::Busy, 0);
            }
            if let Some(ip) = &self.caller_ip {
                if self.partial.values().filter(|p| p.ip.as_ref() == Some(ip)).count() >= crate::hardening::ART_PARTIALS_PER_IP {
                    return reply(Code::Busy, 0);
                }
            }
        }
        if self.partial_bytes_declared(&name_key).saturating_add(b.total as u64) > MAX_PARTIAL_BYTES {
            return reply(Code::Busy, 0);
        }
        // (a new file replaces an older partial upload of the same player)
        let hash = b.hash;
        let ip = if self.hardening { self.caller_ip.clone() } else { None };
        self.partial.insert(name_key, Partial { begin: Begin { title: clean_text(&b.title), ..b }, buf: Vec::new(), last_tick: tick, ip });
        vec![ToClient::Result { hash, code: Code::Continue, offset: 0 }]
    }

    /// The bytes the partial uploads of everybody but `except` declare.
    fn partial_bytes_declared(&self, except: &str) -> u64 {
        self.partial.iter().filter(|(k, _)| k.as_str() != except).map(|(_, p)| p.begin.total as u64).sum()
    }

    /// `UploadChunk`: nothing to answer while the file is going well; the final chunk starts the check (the answer comes from [`ArtState::poll_validations`]).
    pub fn upload_chunk(&mut self, who: &Who, hash: Hash, offset: u32, data: &[u8], tick: i32) -> Vec<ToClient> {
        let name_key = who.name.to_ascii_lowercase();
        let Some(p) = self.partial.get_mut(&name_key).filter(|p| p.begin.hash == hash) else {
            return vec![ToClient::Result { hash, code: Code::Invalid, offset: 0 }];
        };
        if data.is_empty() {
            return Vec::new();
        }
        if offset as usize != p.buf.len() {
            // out of order (a chunk was lost or repeated): say where the server is
            return vec![ToClient::Result { hash, code: Code::Continue, offset: p.buf.len() as u32 }];
        }
        if p.buf.len() as u64 + data.len() as u64 > p.begin.total as u64 {
            self.partial.remove(&name_key);
            return vec![ToClient::Result { hash, code: Code::TooBig, offset: 0 }];
        }
        p.buf.extend_from_slice(data);
        p.last_tick = tick;
        if p.buf.len() < p.begin.total as usize {
            return Vec::new();
        }
        let p = self.partial.remove(&name_key).expect("the partial upload");
        let fail = |code: Code| vec![ToClient::Result { hash, code, offset: 0 }];
        // (MEDIA audit 1115 #6: the SHA-256 of up to 16 MB is computed by the check thread, not here on the tick; a file the server has already is
        // claimed only after the thread has seen that the bytes really are that file)
        let claim = self.store.as_ref().is_some_and(|s| s.row(&key(&hash)).is_some());
        if !claim {
            if let Err(code) = self.check_quota(who, p.begin.meta.kind(), p.begin.total as u64, true) {
                return fail(code);
            }
            // (audit 1124 M1: the cap counts the trash and what the running checks will add; the oldest trash is purged to make room, live files never)
            let need = p.begin.total as u64 + self.validating.iter().map(|v| v.reserved).sum::<u64>();
            let cap = self.cfg.total_bytes;
            let Some(store) = self.store.as_mut() else { return fail(Code::Disabled) };
            match store.make_room(need, cap) {
                Ok(true) => {}
                Ok(false) => return fail(Code::ServerFull),
                Err(e) => {
                    crate::slog!("[art] could not purge the trash to make room: {e}");
                    return fail(Code::ServerFull);
                }
            }
        }
        let Some(store) = &self.store else { return fail(Code::Disabled) };
        let dir = store.dir().to_path_buf();
        let row = Row::new(key(&hash), p.begin.meta, who.name, self.now(), p.begin.total as u64, p.begin.title.clone());
        let job = Job { dir, meta: p.begin.meta, max_secs: self.cfg.max_disc_secs, hex: row.hash.clone(), bytes: p.buf, claim };
        let reserved = if claim { 0 } else { p.begin.total as u64 };
        self.validating.push(Validation { conn: who.conn, hash, name_key, row, op: who.op, rx: None, started: Instant::now(), job: Some(job), reserved });
        self.start_checks();
        Vec::new()
    }

    /// Starts the queued checks while fewer than [`MAX_CHECKS`] run.
    fn start_checks(&mut self) {
        let mut running = self.checks_running();
        for v in self.validating.iter_mut() {
            if running >= MAX_CHECKS {
                break;
            }
            let Some(job) = v.job.take() else { continue };
            let hash = v.hash;
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                let Job { dir, meta, max_secs, hex, bytes, claim } = job;
                let r = if ch::sha256(&bytes) != hash {
                    Ok(Checked::Mismatch)
                } else if claim {
                    Ok(Checked::Claim)
                } else {
                    art_validate::validate(&meta, &bytes, max_secs).and_then(|_| art_store::write_blob(&dir, &hex, meta.kind(), &bytes).map_err(|e| e.to_string())).map(|_| Checked::Stored)
                };
                let _ = tx.send(r);
            });
            v.rx = Some(rx);
            v.started = Instant::now();
            running += 1;
        }
    }

    /// `Want`: queues the files for download (the chunks go out in [`ArtState::poll_downloads`]).
    pub fn want(&mut self, conn: u32, list: &[(Hash, u32)]) {
        let Some(link) = self.links.get_mut(&conn) else { return };
        for &(hash, offset) in list {
            if link.queue.len() >= MAX_QUEUE {
                break;
            }
            if !link.queue.iter().any(|d| d.hash == hash) {
                link.queue.push_back(Download { hash, offset });
            }
        }
    }

    /// Drops what is too old (partial uploads) and what belongs to connections that are gone.
    pub fn housekeeping(&mut self, tick: i32, live: &HashSet<u32>) {
        self.partial.retain(|_, p| tick - p.last_tick < PARTIAL_TTL_TICKS);
        self.links.retain(|c, _| live.contains(c));
    }

    /// The checks that finished: the file is stored (a `Result Ok`) or refused (`Invalid`). Called every tick.
    pub fn poll_validations(&mut self) -> Vec<Finished> {
        let mut done = Vec::new();
        self.start_checks();
        let mut i = 0;
        while i < self.validating.len() {
            let v = &self.validating[i];
            let Some(rx) = &v.rx else {
                i += 1;
                continue;
            };
            let outcome = match rx.try_recv() {
                Ok(r) => Some(r),
                Err(mpsc::TryRecvError::Disconnected) => Some(Err("the check crashed".to_string())),
                Err(mpsc::TryRecvError::Empty) if v.started.elapsed().as_secs() > VALIDATION_TIMEOUT_SECS => Some(Err("the check timed out".to_string())),
                Err(mpsc::TryRecvError::Empty) => None,
            };
            let Some(outcome) = outcome else {
                i += 1;
                continue;
            };
            let v = self.validating.remove(i);
            let code = match outcome {
                Ok(Checked::Stored) => match self.store.as_mut().map(|s| s.add(v.row.clone())) {
                    Some(Ok(())) => Code::Ok,
                    _ => Code::Invalid,
                },
                Ok(Checked::Claim) => {
                    // (another player stored the same file while this one was coming: this one co-owns it)
                    let name = v.row.uploader().to_string();
                    self.claim_existing(&Who { conn: v.conn, name: &name, op: v.op }, &key(&v.hash), v.row.kind())
                }
                Ok(Checked::Mismatch) => Code::Mismatch,
                Err(_) => Code::Invalid,
            };
            done.push(Finished { conn: v.conn, hash: v.hash, code, name: v.row.uploader().to_string() });
        }
        self.start_checks();
        done
    }

    /// The chunks to send this tick: `(conn, message)`. `can_send` says whether a connection's outbox has room.
    pub fn poll_downloads(&mut self, can_send: impl Fn(u32) -> bool) -> Vec<(u32, ToClient)> {
        let Some(store) = &self.store else { return Vec::new() };
        let per_tick = (self.cfg.rate_kbps.max(1) as i64 * 1024) / 20;
        let mut out = Vec::new();
        let mut conns: Vec<u32> = self.links.iter().filter(|(_, l)| !l.queue.is_empty()).map(|(c, _)| *c).collect();
        conns.sort_unstable();
        for conn in conns {
            let Some(link) = self.links.get_mut(&conn) else { continue };
            link.credit = (link.credit + per_tick).min(2 * ch::CHUNK as i64);
            if !can_send(conn) {
                continue;
            }
            let mut sent = 0;
            while sent < CHUNKS_PER_TICK && link.credit > 0 {
                let Some(d) = link.queue.front_mut() else { break };
                let hash = d.hash;
                let Some(row) = store.row(&key(&hash)) else {
                    out.push((conn, ToClient::Missing(hash)));
                    link.queue.pop_front();
                    // (packets audit 1125 S3: an answer of a miss counts against the tick's budget too)
                    sent += 1;
                    continue;
                };
                if row.state == State::Removed {
                    out.push((conn, ToClient::Removed(hash)));
                    link.queue.pop_front();
                    sent += 1;
                    continue;
                }
                let total = row.bytes.min(u32::MAX as u64) as u32;
                // (an offset past the end is a client that is confused about the file: start over)
                let offset = if d.offset >= total { 0 } else { d.offset };
                let len = (total - offset).min(ch::CHUNK as u32) as usize;
                match store.read_range(row, offset as u64, len) {
                    Ok(data) if data.len() == len => {
                        link.credit -= len as i64;
                        d.offset = offset + len as u32;
                        let finished = d.offset >= total;
                        out.push((conn, ToClient::Chunk { hash, total, offset, data }));
                        sent += 1;
                        if finished {
                            link.queue.pop_front();
                        }
                    }
                    _ => {
                        out.push((conn, ToClient::Missing(hash)));
                        link.queue.pop_front();
                    }
                }
            }
            if link.queue.is_empty() {
                link.credit = link.credit.min(ch::CHUNK as i64);
            }
        }
        out
    }
}

impl Net {
    fn art_send(&mut self, idx: usize, msg: &ToClient) {
        let data = msg.encode().expect("a server art message encodes");
        let tick = self.ticks;
        self.send(idx, tick, &CustomPayload { channel: JString::from(ch::CHANNEL), size: data.len() as i32, data: Some(data) });
    }

    /// `/art mine`: the player's client opens its "My Art" screen.
    pub(crate) fn art_send_open(&mut self, idx: usize) {
        self.art_send(idx, &ToClient::OpenMine);
    }

    fn art_hello(&mut self, idx: usize) {
        let name = self.players[idx].name.clone();
        let op = self.is_op(&name);
        let conn = self.players[idx].conn;
        let hello = self.art.hello(&Who { conn, name: &name, op });
        self.art_send(idx, &ToClient::Hello(hello));
    }

    /// The removed files, told to a client that just registered (a copy of one in its cache is dropped, a painting of one shows the fallback).
    fn art_revoked(&mut self, idx: usize) {
        for page in self.art.revoked_pages() {
            self.art_send(idx, &page);
        }
    }

    /// `REGISTER` from player `idx`: when it lists `MCRS|Art` it gets the `Hello` (once per connection; a server with Custom Art off says so in it).
    pub(crate) fn art_register(&mut self, idx: usize, data: Option<&[u8]>) {
        if !data.is_some_and(ch::registers) {
            return;
        }
        let conn = self.players[idx].conn;
        if self.art.register(conn) {
            self.art_hello(idx);
            if self.art.enabled() {
                self.art_revoked(idx);
            }
        }
    }

    /// `MCRS|Art` from player `idx`. Ignored when the player did not register the channel or the message is malformed.
    pub(crate) fn art_message(&mut self, idx: usize, data: Option<&[u8]>) {
        let conn = self.players[idx].conn;
        if !self.art.is_registered(conn) {
            return;
        }
        let Some(Ok(msg)) = data.map(ToServer::decode) else { return };
        let name = self.players[idx].name.clone();
        let op = self.is_op(&name);
        let who = Who { conn, name: &name, op };
        let tick = self.ticks;
        self.art.hardening = self.hardening;
        self.art.caller_ip = self.players[idx].ip.clone();
        let out = match msg {
            ToServer::Begin(b) => {
                // (audit 1122 #3: every start checks the quota (a pass over the index) and a new one takes a slot: one per player per `ART_START_GAP` ticks, the refused
                // one is told the server is busy)
                // (packets audit 1125 S1: a short gap without the switch too)
                if self.ticks.wrapping_sub(self.players[idx].art_begin_tick) < crate::hardening::gap(self.hardening, crate::hardening::ART_START_GAP) {
                    vec![ToClient::Result { hash: b.hash, code: Code::Busy, offset: 0 }]
                } else {
                    self.players[idx].art_begin_tick = self.ticks;
                    self.art.begin(&who, b, tick)
                }
            }
            ToServer::Chunk { hash, offset, data } => {
                if !self.art.enabled() {
                    return;
                }
                self.art.upload_chunk(&who, hash, offset, &data, tick)
            }
            ToServer::Want(list) => {
                self.art.want(conn, &list);
                return;
            }
            // (the handler gives it to `disc_lathe_write`, which needs the world)
            ToServer::WriteDisc { .. } | ToServer::WritePainting { .. } => return,
            ToServer::ListMine => {
                // (audit 1122 #3: a scan, a sort and up to a thousand rows each; dropped like the other My Art actions)
                if self.ticks.wrapping_sub(self.players[idx].art_list_tick) < crate::hardening::gap(self.hardening, crate::hardening::ART_START_GAP) {
                    return;
                }
                self.players[idx].art_list_tick = self.ticks;
                self.art.my_list(&who)
            }
            ToServer::DeleteMine(hash) => {
                self.art_mine_action(idx, &who, hash, false);
                return;
            }
            ToServer::RestoreMine(hash) => {
                self.art_mine_action(idx, &who, hash, true);
                return;
            }
        };
        for m in out {
            self.art_send(idx, &m);
        }
    }

    /// `DeleteMine` / `RestoreMine` from player `idx`: the answer, then the bars (`Hello`) and the list as they are now (whatever the answer was).
    fn art_mine_action(&mut self, idx: usize, who: &Who, hash: Hash, restore: bool) {
        if !self.art.enabled() {
            return;
        }
        // (hardening, audit 1115 / 11-13 row 10: each answers with the list and the bars and saves a file)
        if self.ticks.wrapping_sub(self.players[idx].art_action_tick) < crate::hardening::gap(self.hardening, crate::hardening::ART_ACTION_GAP) {
            return;
        }
        self.players[idx].art_action_tick = self.ticks;
        let (code, changed) = if restore { self.art.restore_mine(who, &hash) } else { self.art.delete_mine(who, &hash) };
        if changed {
            println!("[art] saved");
        }
        let mut out = vec![ToClient::MineResult { hash, restore, code }];
        out.extend(self.art.my_list(who));
        for m in out {
            self.art_send(idx, &m);
        }
        self.art_hello(idx);
    }

    /// Once a tick: expires old partial uploads, answers the uploads whose check finished and sends the queued download chunks.
    pub(crate) fn art_tick(&mut self) {
        if !self.art.enabled() {
            return;
        }
        let live: HashSet<u32> = self.players.iter().filter(|p| !p.disconnected).map(|p| p.conn).collect();
        let tick = self.ticks;
        self.art.housekeeping(tick, &live);
        // (a removal or restore of the operator or another player, and a changed fallback, reach every registered client)
        let pushes = self.art.take_pushes();
        let hello_again = self.art.take_hello_dirty();
        if !pushes.is_empty() || hello_again {
            for conn in self.art.registered() {
                let Some(idx) = self.players.iter().position(|p| p.conn == conn && !p.disconnected) else { continue };
                if hello_again {
                    self.art_hello(idx);
                }
                for m in &pushes {
                    self.art_send(idx, m);
                }
            }
        }
        if tick % PURGE_EVERY_TICKS == 0 && self.art.purge_expired() {
            println!("[art] saved");
        }
        for f in self.art.poll_validations() {
            if let Some(idx) = self.players.iter().position(|p| p.conn == f.conn && !p.disconnected) {
                self.art_send(idx, &ToClient::Result { hash: f.hash, code: f.code, offset: 0 });
                if f.code == Code::Ok {
                    println!("[art] saved");
                    self.art_hello(idx);
                }
            }
        }
        let players = &self.players;
        let room = |conn: u32| players.iter().find(|p| p.conn == conn && !p.disconnected).is_some_and(|p| p.outbox.len() < OUTBOX_LIMIT);
        for (conn, msg) in self.art.poll_downloads(room) {
            if let Some(idx) = self.players.iter().position(|p| p.conn == conn && !p.disconnected) {
                self.art_send(idx, &msg);
            }
        }
    }
}

#[cfg(test)]
mod tests;
