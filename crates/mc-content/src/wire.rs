//! `MCRS|Content` (ST-3): the plugin channel (packet 250, extension, not a vanilla one) on which a Rust server gives a joining Rust client the
//! content packs of its world. Same convention as the other `MCRS|` channels: the client lists the channel in its `REGISTER` message; a server
//! whose world has no active packs sends nothing at all, and a vanilla client or server never sees the channel.
//!
//! Packet 250 holds at most 32 767 bytes, so a pack travels in chunks. Every message is `[VERSION][kind][body]`:
//!
//! | direction | kind | body |
//! |---|---|---|
//! | server -> client | 1 `Offer` | `[count u8]` then per pack `[sha256 32 bytes][size u32][name: u8 length + UTF-8]`, in the world's order. ATM-6 (live apply): sent again to a client in the game when the packs change (World Studio's publish); `[count 0]`: the last pack was removed, drop them |
//! | client -> server | 2 `Need` | `[count u8][index u8 ...]`: the packs of the offer the client's cache lacks |
//! | server -> client | 3 `Chunk` | `[index u8][offset u32][length u16][bytes]`, in order, at most [`CHUNK`] bytes |
//! | client -> server | 4 `Ready` | empty: the client holds every offered pack (from its cache or downloaded, each checked against its hash) |
//!
//! The client caches a pack by its hash under `<game dir>/cache/content/`, so the second join of the same world downloads nothing. The sum of
//! the offered packs is at most [`MAX_TOTAL`] (32 MiB); a larger set is not offered (the server says so in its log) and the client ignores a
//! larger offer. A payload of an unknown VERSION or kind, a truncated one, or one with a value out of range is ignored.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use mc_worldgen_config::canonical::sha256_hex;

use crate::pack::{self, ContentPack};
use crate::world::WorldContent;

/// The channel's name (at most 20 characters, the limit of packet 250's channel string).
pub const CHANNEL: &str = "MCRS|Content";
pub const REGISTER: &str = "REGISTER";
pub const VERSION: u8 = 1;
/// The most bytes of one chunk.
pub const CHUNK: usize = 30_000;
/// Any payload over this is refused before it is looked at.
pub const MAX_PAYLOAD: usize = 32_000;
/// The most bytes of packs a server offers / a client accepts.
pub const MAX_TOTAL: u64 = 32 << 20;
/// The most packs in an offer.
pub const MAX_ITEMS: usize = 64;
/// The most bytes the client keeps in its pack cache (audit 1124 S3: a server offering new hashes filled the disk); the files least recently used go first.
pub const CACHE_CAP_BYTES: u64 = 256 << 20;
pub const MAX_NAME: usize = 64;
/// The most offers a client reads in [`OFFER_WINDOW`] (audit 1124 S3 left: every offer reads and hashes up to 32 MiB of cache on the network thread, so a server
/// that offered over and over froze the client). A join is one offer and a live publish one more: normal play never gets near it.
pub const MAX_OFFERS_PER_WINDOW: usize = 6;
pub const OFFER_WINDOW: std::time::Duration = std::time::Duration::from_secs(60);

/// The client's always-on cap on how often it reads a server's offer (see [`MAX_OFFERS_PER_WINDOW`]): the offers past it are ignored, the pack set it holds stays.
#[derive(Debug, Default)]
pub struct OfferLimiter {
    times: VecDeque<std::time::Instant>,
}

impl OfferLimiter {
    /// Whether an offer arriving at `now` is read (and counted).
    pub fn allow(&mut self, now: std::time::Instant) -> bool {
        while self.times.front().is_some_and(|t| now.saturating_duration_since(*t) >= OFFER_WINDOW) {
            self.times.pop_front();
        }
        if self.times.len() >= MAX_OFFERS_PER_WINDOW {
            return false;
        }
        self.times.push_back(now);
        true
    }
}

const KIND_OFFER: u8 = 1;
const KIND_NEED: u8 = 2;
const KIND_CHUNK: u8 = 3;
const KIND_READY: u8 = 4;

/// Whether a `REGISTER` message lists this channel (NUL separated names).
pub fn registers(data: &[u8]) -> bool {
    data.len() <= MAX_PAYLOAD && data.split(|b| *b == 0).any(|name| name == CHANNEL.as_bytes())
}

/// The `REGISTER` message that announces this channel alone.
pub fn register_payload() -> Vec<u8> {
    CHANNEL.as_bytes().to_vec()
}

/// One pack of an offer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OfferItem {
    pub sha: [u8; 32],
    pub size: u32,
    pub name: String,
}

impl OfferItem {
    pub fn sha_hex(&self) -> String {
        self.sha.iter().map(|b| format!("{b:02x}")).collect()
    }
}

/// A decoded payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    Offer(Vec<OfferItem>),
    Need(Vec<u8>),
    Chunk { index: u8, offset: u32, data: Vec<u8> },
    Ready,
}

/// Why a payload was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WireError {
    TooBig,
    Version(u8),
    Kind(u8),
    Truncated,
    Range(&'static str),
}

pub fn encode(m: &Message) -> Vec<u8> {
    let mut out = vec![VERSION];
    match m {
        Message::Offer(items) => {
            out.push(KIND_OFFER);
            let items = &items[..items.len().min(MAX_ITEMS)];
            out.push(items.len() as u8);
            for i in items {
                out.extend_from_slice(&i.sha);
                out.extend_from_slice(&i.size.to_be_bytes());
                let mut n = i.name.len().min(MAX_NAME);
                while !i.name.is_char_boundary(n) {
                    n -= 1;
                }
                out.push(n as u8);
                out.extend_from_slice(&i.name.as_bytes()[..n]);
            }
        }
        Message::Need(ix) => {
            out.push(KIND_NEED);
            let ix = &ix[..ix.len().min(MAX_ITEMS)];
            out.push(ix.len() as u8);
            out.extend_from_slice(ix);
        }
        Message::Chunk { index, offset, data } => {
            out.push(KIND_CHUNK);
            out.push(*index);
            out.extend_from_slice(&offset.to_be_bytes());
            let data = &data[..data.len().min(CHUNK)];
            out.extend_from_slice(&(data.len() as u16).to_be_bytes());
            out.extend_from_slice(data);
        }
        Message::Ready => out.push(KIND_READY),
    }
    out
}

struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], WireError> {
        if self.0.len() < n {
            return Err(WireError::Truncated);
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }

    fn u8(&mut self) -> Result<u8, WireError> {
        Ok(self.take(1)?[0])
    }
}

pub fn decode(data: &[u8]) -> Result<Message, WireError> {
    if data.len() > MAX_PAYLOAD {
        return Err(WireError::TooBig);
    }
    let mut c = Cursor(data);
    let version = c.u8()?;
    if version != VERSION {
        return Err(WireError::Version(version));
    }
    match c.u8()? {
        KIND_OFFER => {
            let count = c.u8()? as usize;
            if count > MAX_ITEMS {
                return Err(WireError::Range("too many packs"));
            }
            let mut items = Vec::with_capacity(count);
            for _ in 0..count {
                let sha: [u8; 32] = c.take(32)?.try_into().expect("32 bytes");
                let size = u32::from_be_bytes(c.take(4)?.try_into().expect("4 bytes"));
                let n = c.u8()? as usize;
                if n > MAX_NAME {
                    return Err(WireError::Range("name too long"));
                }
                let name = String::from_utf8(c.take(n)?.to_vec()).map_err(|_| WireError::Range("name is not text"))?;
                items.push(OfferItem { sha, size, name });
            }
            Ok(Message::Offer(items))
        }
        KIND_NEED => {
            let count = c.u8()? as usize;
            if count > MAX_ITEMS {
                return Err(WireError::Range("too many packs"));
            }
            Ok(Message::Need(c.take(count)?.to_vec()))
        }
        KIND_CHUNK => {
            let index = c.u8()?;
            let offset = u32::from_be_bytes(c.take(4)?.try_into().expect("4 bytes"));
            let len = u16::from_be_bytes(c.take(2)?.try_into().expect("2 bytes")) as usize;
            if len > CHUNK {
                return Err(WireError::Range("chunk too long"));
            }
            Ok(Message::Chunk { index, offset, data: c.take(len)?.to_vec() })
        }
        KIND_READY => Ok(Message::Ready),
        k => Err(WireError::Kind(k)),
    }
}

fn unhex(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(s.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

// ------------------------------------------------------------------------------------------------------------------------------ server

/// What a server offers: the active packs of its world, in order.
#[derive(Clone, Debug)]
pub struct ServerOffer {
    pub items: Vec<(OfferItem, Arc<Vec<u8>>)>,
}

impl ServerOffer {
    /// The offer of a world's active packs. `Ok(None)`: nothing to offer. `Err`: too many / too big (nothing is offered then).
    pub fn from_content(c: &WorldContent) -> Result<Option<ServerOffer>, String> {
        let items: Vec<_> = c.active().collect();
        if items.is_empty() {
            return Ok(None);
        }
        if items.len() > MAX_ITEMS {
            return Err(format!("{} packs: at most {MAX_ITEMS} are offered to clients", items.len()));
        }
        let total: u64 = items.iter().map(|p| p.bytes.len() as u64).sum();
        if total > MAX_TOTAL {
            return Err(format!("the packs are {total} bytes: at most {MAX_TOTAL} are offered to clients (nothing is sent)"));
        }
        let mut out = Vec::new();
        for p in items {
            let sha = unhex(&p.sha256).ok_or("a pack hash is not 64 hex digits")?;
            let name: String = p.pack.manifest.name.chars().take(MAX_NAME / 4).collect();
            out.push((OfferItem { sha, size: p.bytes.len() as u32, name }, p.bytes.clone()));
        }
        Ok(Some(ServerOffer { items: out }))
    }

    pub fn offer_payload(&self) -> Vec<u8> {
        encode(&Message::Offer(self.items.iter().map(|(i, _)| i.clone()).collect()))
    }

    /// Two offers that give a client the same packs.
    pub fn same_as(&self, other: &ServerOffer) -> bool {
        self.items.len() == other.items.len() && self.items.iter().zip(&other.items).all(|(a, b)| a.0.sha == b.0.sha)
    }
}

/// One client's download: the chunks of the packs it asked for, paced by the caller.
#[derive(Clone, Debug)]
pub struct ServerSession {
    offer: Arc<ServerOffer>,
    /// (pack index, next offset) of the packs still to send, in order.
    queue: VecDeque<(u8, u32)>,
    pub ready: bool,
    pub sent_bytes: u64,
    /// `server-hardening` (audit 1115 #7): no more than this many bytes are sent in the session ([`ServerSession::limit_to_twice_the_packs`]): a client that asked
    /// for every pack again after each download was served them for ever.
    pub max_bytes: Option<u64>,
}

impl ServerSession {
    pub fn new(offer: Arc<ServerOffer>) -> Self {
        Self { offer, queue: VecDeque::new(), ready: false, sent_bytes: 0, max_bytes: None }
    }

    /// Caps the session at twice the size of the offered packs (a retry after a failed download still fits).
    pub fn limit_to_twice_the_packs(&mut self) {
        self.limit_to_packs_times(2);
    }

    /// Caps the session at `times` the size of the offered packs.
    pub fn limit_to_packs_times(&mut self, times: u64) {
        self.max_bytes = Some(self.offer.items.iter().map(|(_, b)| b.len() as u64).sum::<u64>().saturating_mul(times));
    }

    /// The client's `Need`: queue the packs (a pack already queued is not queued twice, but one part-sent starts again from its first byte, because the client
    /// asks only for what it holds none of; an index out of range is ignored).
    pub fn on_need(&mut self, indices: &[u8]) {
        for &i in indices {
            if self.max_bytes.is_some_and(|m| self.sent_bytes >= m) {
                return;
            }
            if (i as usize) >= self.offer.items.len() || self.offer.items[i as usize].1.is_empty() {
                continue;
            }
            match self.queue.iter_mut().find(|(q, _)| *q == i) {
                Some(e) => e.1 = 0,
                None => self.queue.push_back((i, 0)),
            }
        }
    }

    pub fn on_ready(&mut self) {
        self.ready = true;
    }

    pub fn pending(&self) -> bool {
        !self.queue.is_empty()
    }

    /// Up to `max` `Chunk` payloads.
    pub fn next_payloads(&mut self, max: usize) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        while out.len() < max {
            if self.max_bytes.is_some_and(|m| self.sent_bytes >= m) {
                // (over the cap: what is queued is dropped)
                self.queue.clear();
                break;
            }
            let Some(&(index, offset)) = self.queue.front() else { break };
            let data = &self.offer.items[index as usize].1;
            let end = (offset as usize + CHUNK).min(data.len());
            out.push(encode(&Message::Chunk { index, offset, data: data[offset as usize..end].to_vec() }));
            self.sent_bytes += (end - offset as usize) as u64;
            if end >= data.len() {
                self.queue.pop_front();
            } else {
                self.queue.front_mut().expect("front").1 = end as u32;
            }
        }
        out
    }
}

// ------------------------------------------------------------------------------------------------------------------------------ client

/// `<game dir>/cache/content`.
pub fn cache_dir(game_dir: &Path) -> PathBuf {
    game_dir.join("cache").join("content")
}

/// The client's side of one join.
#[derive(Debug)]
pub struct ClientSession {
    cache: PathBuf,
    offer: Vec<OfferItem>,
    have: Vec<Option<Arc<Vec<u8>>>>,
    partial: Vec<Vec<u8>>,
    pub from_cache: usize,
    pub downloaded: usize,
    pub ready_sent: bool,
    /// The most bytes the cache folder keeps ([`CACHE_CAP_BYTES`]).
    pub cache_cap: u64,
    /// Notes about offered packs this build cannot read (STUDIO-P13): such a pack is held (so the join completes and `Ready` goes out) but
    /// [`packs`](Self::packs) leaves it out; only the content that needs it is missing.
    pub notes: Vec<String>,
}

impl ClientSession {
    pub fn new(cache: PathBuf) -> Self {
        Self { cache, offer: Vec::new(), have: Vec::new(), partial: Vec::new(), from_cache: 0, downloaded: 0, ready_sent: false, cache_cap: CACHE_CAP_BYTES, notes: Vec::new() }
    }

    fn cache_file(&self, item: &OfferItem) -> PathBuf {
        self.cache.join(format!("{}.{}", item.sha_hex(), pack::EXTENSION))
    }

    /// The server's offer: look in the cache, answer with the payloads to send (a `Need` for the packs missing, a `Ready` when none is).
    pub fn on_offer(&mut self, items: Vec<OfferItem>) -> Result<Vec<Vec<u8>>, String> {
        if items.is_empty() || items.len() > MAX_ITEMS {
            return Err(format!("an offer of {} packs", items.len()));
        }
        // (the server never sends an empty item, so a 0-byte one would be waited for forever: the session would never be ready)
        if items.iter().any(|i| i.size == 0) {
            return Err("an offer with an empty pack".into());
        }
        let total: u64 = items.iter().map(|i| u64::from(i.size)).sum();
        if total > MAX_TOTAL || items.iter().any(|i| u64::from(i.size) > pack::MAX_PACK_BYTES) {
            return Err(format!("an offer of {total} bytes (the limit is {MAX_TOTAL})"));
        }
        self.have = vec![None; items.len()];
        self.partial = vec![Vec::new(); items.len()];
        self.from_cache = 0;
        self.downloaded = 0;
        self.ready_sent = false;
        self.notes.clear();
        self.offer = items;
        let mut need = Vec::new();
        for i in 0..self.offer.len() {
            let item = &self.offer[i];
            let cached = std::fs::read(self.cache_file(item)).ok().filter(|b| b.len() as u64 == u64::from(item.size) && sha256_hex(b) == item.sha_hex());
            match cached {
                Some(b) => {
                    touch(&self.cache_file(&self.offer[i]));
                    self.have[i] = Some(Arc::new(b));
                    self.from_cache += 1;
                }
                None => need.push(i as u8),
            }
        }
        let mut out = Vec::new();
        if !need.is_empty() {
            out.push(encode(&Message::Need(need)));
        } else {
            self.ready_sent = true;
            out.push(encode(&Message::Ready));
        }
        Ok(out)
    }

    /// A chunk. Returns the `Ready` payload when this completes the set. A bad chunk (too long, a wrong hash) is an error (the session should be dropped).
    ///
    /// A chunk this session did not ask for is ignored (`Ok(None)`): ATM-6, the admin published a new set while a download ran, and a `Need` of the old offer
    /// that reached the server after the swap is served against the new indices. A chunk for a pack already held, an index outside the offer, or a chunk that does
    /// not continue the pack is dropped; a chunk at offset 0 restarts its pack (the server restarts a queued pack when it is asked for again, see
    /// [`ServerSession::on_need`]).
    pub fn on_chunk(&mut self, index: u8, offset: u32, data: &[u8]) -> Result<Option<Vec<u8>>, String> {
        let i = index as usize;
        if i >= self.offer.len() || self.have[i].is_some() {
            return Ok(None);
        }
        if offset == 0 {
            self.partial[i].clear();
        } else if offset as usize != self.partial[i].len() {
            return Ok(None);
        }
        let size = self.offer[i].size as usize;
        if self.partial[i].len() + data.len() > size {
            return Err(format!("pack {index} is longer than the {size} bytes offered"));
        }
        self.partial[i].extend_from_slice(data);
        if self.partial[i].len() == size {
            let bytes = std::mem::take(&mut self.partial[i]);
            if sha256_hex(&bytes) != self.offer[i].sha_hex() {
                return Err(format!("pack {index} does not match its hash"));
            }
            // a pack this build cannot read is held without being used (no kick, no refused join: the pack's content that this build does not
            // know is the only loss), and not cached
            let readable = match pack::read(&bytes) {
                Ok(_) => true,
                Err(e) => {
                    self.notes.push(format!("pack {} ({}) is not used: {e}", index, self.offer[i].name));
                    false
                }
            };
            // (a cache that cannot be written only costs the next join a download)
            if readable && std::fs::create_dir_all(&self.cache).is_ok() {
                let _ = pack::write_bytes_file(&self.cache_file(&self.offer[i]), &bytes);
                let keep: Vec<PathBuf> = self.offer.iter().map(|o| self.cache_file(o)).collect();
                evict_cache(&self.cache, self.cache_cap, &keep);
            }
            self.have[i] = Some(Arc::new(bytes));
            self.downloaded += 1;
        }
        if !self.ready_sent && self.is_complete() {
            self.ready_sent = true;
            return Ok(Some(encode(&Message::Ready)));
        }
        Ok(None)
    }

    pub fn is_complete(&self) -> bool {
        !self.offer.is_empty() && self.have.iter().all(Option::is_some)
    }

    /// The packs of the offer, in order, once complete.
    pub fn packs(&self) -> Vec<(String, ContentPack)> {
        if !self.is_complete() {
            return Vec::new();
        }
        self.offer.iter().zip(&self.have).filter_map(|(o, b)| pack::read(b.as_ref()?).ok().map(|p| (o.name.clone(), p))).collect()
    }
}

/// Marks a cache file as used now (best effort: the eviction goes by the modified time).
fn touch(path: &Path) {
    if let Ok(f) = std::fs::OpenOptions::new().write(true).open(path) {
        let _ = f.set_modified(std::time::SystemTime::now());
    }
}

/// Deletes the least recently used pack files of `dir` until the folder holds at most `cap` bytes; the files in `keep` (the offer being joined) stay, and so does any
/// file that is not a pack. A leftover `.tmp` of an interrupted write goes at once.
pub fn evict_cache(dir: &Path, cap: u64, keep: &[PathBuf]) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut files = Vec::new();
    let mut total = 0u64;
    for e in rd.flatten() {
        let p = e.path();
        let Ok(md) = e.metadata() else { continue };
        if !md.is_file() {
            continue;
        }
        match p.extension().and_then(|x| x.to_str()) {
            Some("tmp") => {
                let _ = std::fs::remove_file(&p);
            }
            Some(x) if x == pack::EXTENSION => {
                total += md.len();
                files.push((md.modified().unwrap_or(std::time::UNIX_EPOCH), p, md.len()));
            }
            _ => {}
        }
    }
    files.sort();
    for (_, p, len) in files {
        if total <= cap {
            break;
        }
        if keep.contains(&p) {
            continue;
        }
        if std::fs::remove_file(&p).is_ok() {
            total -= len;
        }
    }
}
