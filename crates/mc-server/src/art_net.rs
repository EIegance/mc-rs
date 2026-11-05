//! CUSTOM-ART A2: the server's side of `MCRS|Art` (see `mc_net::art_channel`; extension `ca-enabled`, default on; not vanilla). A Rust client lists the channel in its
//! `REGISTER`; the server answers with a `Hello` (the limits, this player's rights and quota, and whether Custom Art is on at all). Uploads arrive in chunks over the
//! game connection, are hashed, checked on a worker thread (never on the tick thread) and stored by hash in the world folder ([`crate::art_store`]); downloads are
//! `Want`s answered a few chunks a tick behind the game packets, at most `ca-rate-kbps` per client.
//!
//! **Off** (`ca-enabled=false`, or a process that never opened a store): [`ArtState::enabled`] is false, a registering client is told so by its `Hello` and every other
//! message is ignored. Nothing here runs for a client that did not register the channel.

use crate::art_store::{self, key, ArtStore, Row, State};
use crate::art_validate;
use crate::Net;
use mc_core::custom_art::{size_allowed, tag::clean_text};
use mc_net::art_channel::{self as ch, Begin, Code, Hash, Hello, Kind, Meta, ToClient, ToServer};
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

/// The server's art settings (`ca-uploads`, `ca-quota-mb`, `ca-rate-kbps` in `server.properties`; the rest are the plan's fixed limits for now).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtConfig {
    pub uploads: Uploads,
    /// Bytes a player may keep (an operator has no quota).
    pub quota_bytes: u64,
    pub max_paintings: u32,
    pub max_discs: u32,
    /// Download speed per client in kB/s.
    pub rate_kbps: u32,
    pub max_px: u8,
    pub max_disc_secs: u32,
    pub max_painting_bytes: u32,
    pub max_disc_bytes: u32,
}

impl Default for ArtConfig {
    fn default() -> Self {
        ArtConfig {
            uploads: Uploads::Everyone,
            quota_bytes: 64 << 20,
            max_paintings: 100,
            max_discs: 20,
            rate_kbps: 512,
            max_px: 64,
            max_disc_secs: 360,
            max_painting_bytes: 1 << 20,
            max_disc_bytes: 12 << 20,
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
/// Files queued for download per client.
pub const MAX_QUEUE: usize = 64;
/// Chunks sent to one client in one tick, at most.
pub const CHUNKS_PER_TICK: usize = 4;
/// A client whose outbox holds more than this many bytes is sent no art this tick.
pub const OUTBOX_LIMIT: usize = 256 * 1024;
/// A validation that has not answered after this long is dropped.
const VALIDATION_TIMEOUT_SECS: u64 = 60;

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
}

struct Validation {
    conn: u32,
    hash: Hash,
    name_key: String,
    row: Row,
    rx: mpsc::Receiver<Result<(), String>>,
    started: Instant,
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
}

impl Default for ArtState {
    fn default() -> Self {
        ArtState::disabled()
    }
}

impl ArtState {
    /// Custom Art off.
    pub fn disabled() -> ArtState {
        ArtState { store: None, cfg: ArtConfig::default(), links: HashMap::new(), partial: HashMap::new(), validating: Vec::new() }
    }

    /// Custom Art on, with the store in `dir` (`<world>/custom_art`).
    pub fn open(dir: impl Into<PathBuf>, cfg: ArtConfig) -> std::io::Result<ArtState> {
        Ok(ArtState { store: Some(ArtStore::open(dir)?), cfg, ..ArtState::disabled() })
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

    /// The partial uploads held.
    pub fn partials(&self) -> usize {
        self.partial.len()
    }

    /// The bytes held of a player's partial upload (names compare without case).
    pub fn partial_len(&self, name: &str) -> Option<usize> {
        self.partial.get(&name.to_ascii_lowercase()).map(|p| p.buf.len())
    }

    fn may_upload(&self, who: &Who) -> bool {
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
            quota_bytes: if who.op { u64::MAX } else { self.cfg.quota_bytes },
            used_bytes: store.usage(who.name).bytes,
            rate_kbps: self.cfg.rate_kbps.min(u16::MAX as u32) as u16,
        }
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

    /// Whether a new file of `total` bytes of `kind` fits in the uploader's quota.
    fn fits_quota(&self, who: &Who, kind: Kind, total: u64) -> bool {
        if who.op {
            return true;
        }
        let Some(store) = &self.store else { return false };
        let u = store.usage(who.name);
        let (count, max) = match kind {
            Kind::Painting => (u.paintings, self.cfg.max_paintings),
            Kind::Disc => (u.discs, self.cfg.max_discs),
        };
        u.bytes + total <= self.cfg.quota_bytes && count < max
    }

    /// `Begin`: the answers for the sender (a `Result`: `Ok` for a file the server has, `Continue` with the offset to send from, or a refusal).
    pub fn begin(&mut self, who: &Who, b: Begin, tick: i32) -> Vec<ToClient> {
        let bh = b.hash;
        let reply = |code: Code, offset: u32| vec![ToClient::Result { hash: bh, code, offset }];
        let Some(store) = &self.store else { return reply(Code::Disabled, 0) };
        if !self.may_upload(who) {
            return reply(Code::NotAllowed, 0);
        }
        // a file the server has: nothing to send (dedup) - unless an operator removed it
        if let Some(row) = store.row(&key(&b.hash)) {
            return match row.state {
                State::Removed => reply(Code::NotAllowed, 0),
                _ if row.kind() != b.meta.kind() => reply(Code::Invalid, 0),
                State::Pending => reply(Code::Pending, 0),
                State::Live => reply(Code::Ok, 0),
            };
        }
        if let Err(code) = self.check_begin(&b) {
            return reply(code, 0);
        }
        let name_key = who.name.to_ascii_lowercase();
        if self.validating.iter().any(|v| v.name_key == name_key) {
            return reply(Code::Busy, 0);
        }
        if !self.fits_quota(who, b.meta.kind(), b.total as u64) {
            return reply(Code::Quota, 0);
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
        }
        // (a new file replaces an older partial upload of the same player)
        let hash = b.hash;
        self.partial.insert(name_key, Partial { begin: Begin { title: clean_text(&b.title), ..b }, buf: Vec::new(), last_tick: tick });
        vec![ToClient::Result { hash, code: Code::Continue, offset: 0 }]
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
        if ch::sha256(&p.buf) != hash {
            return fail(Code::Mismatch);
        }
        if !self.fits_quota(who, p.begin.meta.kind(), p.begin.total as u64) {
            return fail(Code::Quota);
        }
        if self.store.as_ref().is_some_and(|s| s.row(&key(&hash)).is_some()) {
            // (another player stored the same file while this one was coming)
            return fail(Code::Ok);
        }
        let Some(store) = &self.store else { return fail(Code::Disabled) };
        let dir = store.dir().to_path_buf();
        let row = Row {
            hash: key(&hash),
            meta: p.begin.meta,
            uploader: who.name.to_string(),
            created: SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
            bytes: p.begin.total as u64,
            title: p.begin.title.clone(),
            state: State::Live,
        };
        let (tx, rx) = mpsc::channel();
        let (meta, max_secs, hex) = (p.begin.meta, self.cfg.max_disc_secs, row.hash.clone());
        let bytes = p.buf;
        std::thread::spawn(move || {
            let r = art_validate::validate(&meta, &bytes, max_secs).and_then(|_| art_store::write_blob(&dir, &hex, meta.kind(), &bytes).map_err(|e| e.to_string()));
            let _ = tx.send(r);
        });
        self.validating.push(Validation { conn: who.conn, hash, name_key, row, rx, started: Instant::now() });
        Vec::new()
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
        let mut i = 0;
        while i < self.validating.len() {
            let v = &self.validating[i];
            let outcome = match v.rx.try_recv() {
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
                Ok(()) => match self.store.as_mut().map(|s| s.add(v.row.clone())) {
                    Some(Ok(())) => Code::Ok,
                    _ => Code::Invalid,
                },
                Err(_) => Code::Invalid,
            };
            done.push(Finished { conn: v.conn, hash: v.hash, code, name: v.row.uploader });
        }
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
                    continue;
                };
                if row.state == State::Removed {
                    out.push((conn, ToClient::Removed(hash)));
                    link.queue.pop_front();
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

    fn art_hello(&mut self, idx: usize) {
        let name = self.players[idx].name.clone();
        let op = self.is_op(&name);
        let conn = self.players[idx].conn;
        let hello = self.art.hello(&Who { conn, name: &name, op });
        self.art_send(idx, &ToClient::Hello(hello));
    }

    /// `REGISTER` from player `idx`: when it lists `MCRS|Art` it gets the `Hello` (once per connection; a server with Custom Art off says so in it).
    pub(crate) fn art_register(&mut self, idx: usize, data: Option<&[u8]>) {
        if !data.is_some_and(ch::registers) {
            return;
        }
        let conn = self.players[idx].conn;
        if self.art.register(conn) {
            self.art_hello(idx);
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
        let out = match msg {
            ToServer::Begin(b) => self.art.begin(&who, b, tick),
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
        };
        for m in out {
            self.art_send(idx, &m);
        }
    }

    /// Once a tick: expires old partial uploads, answers the uploads whose check finished and sends the queued download chunks.
    pub(crate) fn art_tick(&mut self) {
        if !self.art.enabled() {
            return;
        }
        let live: HashSet<u32> = self.players.iter().filter(|p| !p.disconnected).map(|p| p.conn).collect();
        let tick = self.ticks;
        self.art.housekeeping(tick, &live);
        for f in self.art.poll_validations() {
            if let Some(idx) = self.players.iter().position(|p| p.conn == f.conn && !p.disconnected) {
                self.art_send(idx, &ToClient::Result { hash: f.hash, code: f.code, offset: 0 });
                if f.code == Code::Ok {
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
