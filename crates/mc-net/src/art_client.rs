//! The client's half of `MCRS|Art` (CUSTOM-ART A2): the on-disk cache of downloaded art, the downloader (`Want` / `Chunk`, resumable by offset, every file checked
//! against its hash before anything may decode it) and the uploader (`Begin` / `UploadChunk`, resumable after a lost connection). Pure state machines over
//! payloads: the caller (the game's network layer) feeds the server's payloads to [`ArtClient::on_message`] and sends what [`ArtClient::poll`] returns, so the
//! logic runs the same against a real server in the tests.
//!
//! **Cache**: `<game dir>/cache/custom_art/<sha256>.<png|ogg>`, content addressed (shared between servers: the same file from two servers downloads once),
//! verified on every read (a damaged file is deleted and downloaded again), least recently used evicted past the byte limit. A download in progress is
//! `<sha256>.<ext>.part`; it survives a lost connection, and the next `Want` asks for the rest from the length it has.
//!
//! **ART-MANAGE M2**: `Revoked` (a file was removed) deletes the cached copy and any partial download and answers with a [`ArtEvent::Revoked`] event for the game to
//! show the fallback; `Restored` forgets the removal ([`ArtEvent::Restored`]). A wanted file that has not arrived after the server's fetch timeout gets one
//! [`ArtEvent::TimedOut`] (the download goes on; `Ready` replaces the fallback when it ends) and is asked for again every [`RETRY_AFTER`] until it does.

use crate::art_channel::{self as ch, ArtError, Begin, Code, Hash, Hello, Kind, Meta, ToClient, ToServer};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// The default cache limit (the plan's `ca_cache_mb`, 512 MB).
pub const DEFAULT_CACHE_BYTES: u64 = 512 << 20;
/// The largest file a server may send (the plan's 12 MB disc and a painting of 4x4 blocks at 64 pixels, with room).
pub const MAX_FILE: u32 = 16 << 20;
/// Chunks of an upload sent by one [`ArtClient::poll`].
pub const CHUNKS_PER_POLL: usize = 4;
/// A file that timed out is asked for again this often.
pub const RETRY_AFTER: Duration = Duration::from_secs(60);
/// The most rows of a player's list the client keeps (the server sends at most this many).
pub const MAX_MY_ROWS_TOTAL: usize = 1000;
/// A `.part` file nobody touched for this long is deleted.
/// The most files one connection waits for at once (audit 1124 S4).
pub const MAX_WANTS: usize = 256;
const PART_MAX_AGE: Duration = Duration::from_secs(3 * 24 * 3600);
/// A temporary file of a cache write that a crash interrupted is deleted once it is this old (A3, audit 1122: a newer one may be another game's write).
const TMP_MAX_AGE: Duration = Duration::from_secs(3600);

/// The on-disk cache.
#[derive(Clone, Debug)]
pub struct ArtCache {
    dir: PathBuf,
    max_bytes: u64,
    /// The files whose bytes were checked against their hash in this session (by [`ArtCache::get`], [`ArtCache::put`] or a finished download): a
    /// later [`ArtCache::check`] of them does not read the file again (MEDIA audit 1115 #7: a 16 MB disc was read and hashed on the game thread at
    /// every PlayDisc, dimension return and join).
    verified: Arc<Mutex<HashSet<(Hash, Kind)>>>,
}

impl ArtCache {
    pub fn new(dir: impl Into<PathBuf>, max_bytes: u64) -> ArtCache {
        ArtCache { dir: dir.into(), max_bytes, verified: Arc::default() }
    }

    fn mark_verified(&self, hash: &Hash, kind: Kind) {
        self.verified.lock().unwrap_or_else(|e| e.into_inner()).insert((*hash, kind));
    }

    /// The conventional folder under the game directory.
    pub fn dir_in(game_dir: &Path) -> PathBuf {
        game_dir.join("cache").join("custom_art")
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn file(&self, hash: &Hash, kind: Kind) -> PathBuf {
        self.dir.join(format!("{}.{}", ch::hex(hash), kind.ext()))
    }

    fn part(&self, hash: &Hash, kind: Kind) -> PathBuf {
        self.dir.join(format!("{}.{}.part", ch::hex(hash), kind.ext()))
    }

    /// The file, if the cache has it and its bytes hash to `hash` (a file that does not is deleted). A hit counts as a use for the LRU order.
    pub fn get(&self, hash: &Hash, kind: Kind) -> Option<Vec<u8>> {
        let path = self.file(hash, kind);
        let bytes = std::fs::read(&path).ok()?;
        if ch::sha256(&bytes) != *hash {
            let _ = std::fs::remove_file(&path);
            self.verified.lock().unwrap_or_else(|e| e.into_inner()).remove(&(*hash, kind));
            return None;
        }
        self.mark_verified(hash, kind);
        self.touch(&path);
        Some(bytes)
    }

    fn touch(&self, path: &Path) {
        if let Ok(f) = std::fs::OpenOptions::new().write(true).open(path) {
            let _ = f.set_modified(SystemTime::now());
        }
    }

    /// Whether the cache has the file with the right bytes, without handing them out: a file checked earlier in this session is taken as it is (it
    /// has to be there still); any other is read and hashed once ([`ArtCache::get`]). A hit counts as a use for the LRU order.
    pub fn check(&self, hash: &Hash, kind: Kind) -> bool {
        let known = self.verified.lock().unwrap_or_else(|e| e.into_inner()).contains(&(*hash, kind));
        if known {
            let path = self.file(hash, kind);
            if path.is_file() {
                self.touch(&path);
                return true;
            }
            self.verified.lock().unwrap_or_else(|e| e.into_inner()).remove(&(*hash, kind));
            return false;
        }
        self.get(hash, kind).is_some()
    }

    /// Whether a file of this name exists (not verified: [`ArtCache::get`] verifies).
    pub fn has(&self, hash: &Hash, kind: Kind) -> bool {
        self.file(hash, kind).is_file()
    }

    /// Stores a file: refused (`InvalidData`) unless its bytes hash to `hash`; written to a temporary name and renamed.
    pub fn put(&self, hash: &Hash, kind: Kind, bytes: &[u8]) -> std::io::Result<()> {
        if ch::sha256(bytes) != *hash || bytes.len() as u64 > MAX_FILE as u64 {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "the bytes do not hash to the name"));
        }
        std::fs::create_dir_all(&self.dir)?;
        let tmp = self.dir.join(format!("{}.tmp", ch::hex(hash)));
        std::fs::write(&tmp, bytes)?;
        std::fs::rename(&tmp, self.file(hash, kind))?;
        self.mark_verified(hash, kind);
        self.evict(Some(&self.file(hash, kind)));
        Ok(())
    }

    /// Deletes the cached copy of `hash` (either kind) and its partial download; true when a file was there. (A removal pushed by the server: the shared cache
    /// forgets the file for every server.)
    pub fn remove(&self, hash: &Hash) -> bool {
        let mut had = false;
        for kind in [Kind::Painting, Kind::Disc] {
            self.verified.lock().unwrap_or_else(|e| e.into_inner()).remove(&(*hash, kind));
            had |= std::fs::remove_file(self.file(hash, kind)).is_ok();
            self.drop_part(hash, kind);
        }
        had
    }

    /// The bytes of the partial download.
    pub fn part_len(&self, hash: &Hash, kind: Kind) -> u32 {
        std::fs::metadata(self.part(hash, kind)).map(|m| m.len().min(u32::MAX as u64) as u32).unwrap_or(0)
    }

    fn drop_part(&self, hash: &Hash, kind: Kind) {
        let _ = std::fs::remove_file(self.part(hash, kind));
    }

    /// Appends `data` at `offset` to the partial download; `offset` must be its current length. Returns the new length.
    fn append_part(&self, hash: &Hash, kind: Kind, offset: u32, data: &[u8]) -> std::io::Result<u32> {
        std::fs::create_dir_all(&self.dir)?;
        let mut f = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(self.part(hash, kind))?;
        if f.metadata()?.len() != offset as u64 {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not at the end of the partial file"));
        }
        f.seek(SeekFrom::End(0))?;
        f.write_all(data)?;
        Ok(offset + data.len() as u32)
    }

    /// The partial download is whole: checked against the hash and moved into the cache. `Ok(None)` when the bytes do not hash to the name (the partial file is
    /// deleted).
    fn finish_part(&self, hash: &Hash, kind: Kind) -> std::io::Result<Option<()>> {
        let part = self.part(hash, kind);
        let bytes = std::fs::read(&part)?;
        if ch::sha256(&bytes) != *hash {
            let _ = std::fs::remove_file(&part);
            return Ok(None);
        }
        let file = self.file(hash, kind);
        std::fs::rename(&part, &file)?;
        self.mark_verified(hash, kind);
        self.evict(Some(&file));
        Ok(Some(()))
    }

    /// Run when a connection starts: deletes the temporary files of interrupted writes and stale partial downloads, and trims the cache to its limit.
    pub fn sweep(&self) {
        self.evict(None);
    }

    /// Deletes the least recently used files until the cache is within its limit (`keep` is never deleted), and stale partial files.
    pub fn evict(&self, keep: Option<&Path>) {
        let Ok(rd) = std::fs::read_dir(&self.dir) else { return };
        let now = SystemTime::now();
        let mut files: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
        for e in rd.flatten() {
            let path = e.path();
            let Ok(md) = e.metadata() else { continue };
            if !md.is_file() {
                continue;
            }
            let name = e.file_name().to_string_lossy().to_string();
            let mtime = md.modified().unwrap_or(now);
            if name.ends_with(".tmp") {
                if now.duration_since(mtime).is_ok_and(|age| age > TMP_MAX_AGE) {
                    let _ = std::fs::remove_file(&path);
                }
                continue;
            }
            if name.ends_with(".part") {
                if now.duration_since(mtime).is_ok_and(|age| age > PART_MAX_AGE) {
                    let _ = std::fs::remove_file(&path);
                } else {
                    // (audit 1124 S4: partial files stayed outside the cap, a server could fill the disk with the first bytes of random hashes)
                    files.push((mtime, md.len(), path));
                }
                continue;
            }
            if name.ends_with(".png") || name.ends_with(".ogg") {
                files.push((mtime, md.len(), path));
            }
        }
        let mut total: u64 = files.iter().map(|f| f.1).sum();
        files.sort();
        for (_, len, path) in files {
            if total <= self.max_bytes {
                break;
            }
            if keep == Some(path.as_path()) {
                continue;
            }
            if std::fs::remove_file(&path).is_ok() {
                total -= len;
            }
        }
    }
}

/// Something the game should react to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArtEvent {
    /// The server's limits and this player's rights (also after an upload: the used space changed).
    Hello(Hello),
    /// The file is in the cache, verified: [`ArtCache::get`] returns it.
    Ready { hash: Hash, kind: Kind },
    /// The server does not have the file.
    Missing(Hash),
    /// The server answered a `Want` for a removed file: show the fallback.
    Removed(Hash),
    /// The server pushed the removal of the file (ART-MANAGE M2): its cached copy is deleted; show the fallback, or the `instead` file when there is one.
    Revoked { hash: Hash, instead: Option<Hash> },
    /// A removed file is back: [`ArtClient::want`] it again.
    Restored(Hash),
    /// The file has not arrived within the server's fetch timeout: show the fallback until `Ready`.
    TimedOut { hash: Hash, kind: Kind },
    /// The bytes that arrived did not hash to the name (the download was dropped).
    Damaged(Hash),
    /// The upload ended: `Code::Ok` is stored; anything else is the reason it was not.
    Upload { hash: Hash, code: Code },
    /// A Custom Disc plays in a jukebox (A6): the game plays it from the cache, or wants it first.
    PlayDisc(ch::PlayDisc),
    /// The Custom Disc of the jukebox at x y z stopped.
    StopDisc { x: i32, y: i32, z: i32 },
    /// A Custom Painting hangs in the world: the game makes the entity and wants the picture.
    AddCustomPainting(ch::AddPainting),
    /// The player's own files, every page of the server's `MyList` together (ART-MANAGE M3).
    MyList(Vec<ch::MyRow>),
    /// The server answered a delete / restore of one of the player's files (`Code::Ok`: done).
    Mine { hash: Hash, restore: bool, code: Code },
    /// `/art mine`: the game opens the "My Art" screen.
    OpenMine,
}

/// Why an upload cannot start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UploadError {
    /// No `Hello` yet, or the server has Custom Art off.
    NoServer,
    /// This player may not upload here.
    NotAllowed,
    /// Another upload is running.
    Busy,
    /// Empty, or over the server's limit for its kind.
    TooBig,
    /// The metadata does not fit the server's limits (a painting at more pixels per block than it takes).
    Invalid,
}

enum UploadState {
    /// `Begin` is to be sent (at the start and again after a reconnect).
    NeedBegin,
    /// `Begin` was sent; the answer says where to continue.
    WaitBegin,
    /// Chunks are going out; `next` is the offset of the next one.
    Sending { next: u32 },
    /// Every byte was sent; the final `Result` is awaited.
    AwaitResult,
}

struct Upload {
    begin: Begin,
    bytes: Vec<u8>,
    state: UploadState,
}

struct Pending {
    kind: Kind,
    /// The `Want` is on the wire (cleared by a reconnect or a gap).
    sent: bool,
    /// When the wait began (again after a reconnect), for the fetch timeout.
    since: Instant,
    /// The timeout fired (once); `retry_at` is when it is asked for again.
    timed_out: bool,
    retry_at: Instant,
    /// Disk writes of this download refused in a row (the wait before the next ask grows with it: [`retry_backoff`]).
    failures: u32,
}

/// Why a file is not coming.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gone {
    Missing,
    Removed,
}

/// The client's `MCRS|Art` session state (one per connection; the cache outlives it).
pub struct ArtClient {
    cache: ArtCache,
    hello: Option<Hello>,
    wants: BTreeMap<Hash, Pending>,
    /// Files the server answered `Missing` / `Removed` for in this connection (asking again is pointless; wanting one again repeats the event).
    gone: BTreeMap<Hash, Gone>,
    events: VecDeque<ArtEvent>,
    upload: Option<Upload>,
    /// Added to the clock (tests move time with [`ArtClient::advance_clock`]).
    skew: Duration,
    /// The pages of a `MyList` received so far (the last page ends the list).
    my_rows: Vec<ch::MyRow>,
}

impl ArtClient {
    pub fn new(cache: ArtCache) -> ArtClient {
        ArtClient { cache, hello: None, wants: BTreeMap::new(), gone: BTreeMap::new(), events: VecDeque::new(), upload: None, skew: Duration::ZERO, my_rows: Vec::new() }
    }

    pub fn cache(&self) -> &ArtCache {
        &self.cache
    }

    fn now(&self) -> Instant {
        Instant::now() + self.skew
    }

    /// Moves this client's clock forward (tests of the fetch timeout).
    pub fn advance_clock(&mut self, d: Duration) {
        self.skew += d;
    }

    /// The server's `Hello` of this connection, if it came.
    pub fn hello(&self) -> Option<&Hello> {
        self.hello.as_ref()
    }

    /// The events since the last call.
    pub fn take_events(&mut self) -> Vec<ArtEvent> {
        self.events.drain(..).collect()
    }

    /// The connection is gone or a new one starts: nothing is on the wire any more. Wanted files are asked for again (from the length the partial file has)
    /// and a running upload begins again (the server tells where it holds the file) once the new `Hello` arrives.
    pub fn reset_connection(&mut self) {
        self.hello = None;
        self.my_rows.clear();
        self.gone.clear();
        let now = self.now();
        for w in self.wants.values_mut() {
            w.sent = false;
            w.since = now;
            w.retry_at = now + RETRY_AFTER;
        }
        if let Some(u) = &mut self.upload {
            u.state = UploadState::NeedBegin;
        }
    }

    /// Asks for a file. A cache hit answers at once with a `Ready` event and sends nothing; a file already wanted is not asked twice.
    pub fn want(&mut self, hash: Hash, kind: Kind) {
        if self.wants.contains_key(&hash) {
            return;
        }
        if self.cache.check(&hash, kind) {
            self.events.push_back(ArtEvent::Ready { hash, kind });
            return;
        }
        if self.wants.len() >= MAX_WANTS {
            // (audit 1124 S4: a server naming endless hashes; the game shows the fallback for this one)
            self.events.push_back(ArtEvent::Missing(hash));
            return;
        }
        if let Some(why) = self.gone.get(&hash) {
            // (the game still needs to know, to show its fallback for this one too)
            self.events.push_back(match why {
                Gone::Missing => ArtEvent::Missing(hash),
                Gone::Removed => ArtEvent::Removed(hash),
            });
            return;
        }
        let now = self.now();
        self.wants.insert(hash, Pending { kind, sent: false, since: now, timed_out: false, retry_at: now + RETRY_AFTER, failures: 0 });
    }

    /// Whether the download of `hash` is past the server's fetch timeout (the fallback shows; it is still on its way).
    pub fn is_slow(&self, hash: &Hash) -> bool {
        self.wants.get(hash).is_some_and(|w| w.timed_out)
    }

    /// Whether `hash` is known to be gone (removed or missing) on this connection.
    pub fn is_gone(&self, hash: &Hash) -> bool {
        self.gone.contains_key(hash)
    }

    /// The fetch timeout: a download that has waited longer than the server's `fetch_timeout_secs` gets one `TimedOut` event; after [`RETRY_AFTER`] it is asked for again
    /// (from the length it holds), and again every [`RETRY_AFTER`].
    fn check_timeouts(&mut self) {
        let Some(h) = self.hello.filter(|h| h.enabled) else { return };
        let secs = h.fetch_timeout_secs;
        let now = self.now();
        for (hash, w) in self.wants.iter_mut() {
            if !w.timed_out {
                if secs > 0 && now.saturating_duration_since(w.since) >= Duration::from_secs(secs as u64) {
                    w.timed_out = true;
                    w.retry_at = now + RETRY_AFTER;
                    self.events.push_back(ArtEvent::TimedOut { hash: *hash, kind: w.kind });
                }
            } else if now >= w.retry_at {
                // (a download whose disk writes failed waits by the backoff; a slow one by RETRY_AFTER)
                w.sent = false;
                w.retry_at = now + if w.failures > 0 { retry_backoff(w.failures) } else { RETRY_AFTER };
            }
        }
    }

    /// Whether a download of `hash` is waiting or running.
    pub fn is_wanted(&self, hash: &Hash) -> bool {
        self.wants.contains_key(hash)
    }

    /// Starts uploading `bytes` (the final, processed file) with its metadata. The checks here are the server's own limits (from its `Hello`), so the player
    /// hears "too big" before a byte is sent; the server checks again. Returns the hash.
    pub fn start_upload(&mut self, meta: Meta, title: &str, window: u8, bytes: Vec<u8>) -> Result<Hash, UploadError> {
        let Some(h) = self.hello.filter(|h| h.enabled) else { return Err(UploadError::NoServer) };
        if !h.may_upload {
            return Err(UploadError::NotAllowed);
        }
        if self.upload.is_some() {
            return Err(UploadError::Busy);
        }
        let limit = match meta {
            Meta::Painting { px, .. } => {
                if px > h.max_px {
                    return Err(UploadError::Invalid);
                }
                h.max_painting_bytes
            }
            Meta::Disc { seconds, .. } => {
                if seconds > h.max_disc_secs {
                    return Err(UploadError::Invalid);
                }
                h.max_disc_bytes
            }
        };
        if bytes.is_empty() || bytes.len() as u64 > limit as u64 {
            return Err(UploadError::TooBig);
        }
        let hash = ch::sha256(&bytes);
        let title = clean_title(title);
        let begin = Begin { hash, total: bytes.len() as u32, window, meta, title };
        self.upload = Some(Upload { begin, bytes, state: UploadState::NeedBegin });
        Ok(hash)
    }

    /// The running upload: (bytes sent, total).
    pub fn upload_progress(&self) -> Option<(u32, u32)> {
        let u = self.upload.as_ref()?;
        let sent = match u.state {
            UploadState::NeedBegin | UploadState::WaitBegin => 0,
            UploadState::Sending { next } => next,
            UploadState::AwaitResult => u.begin.total,
        };
        Some((sent, u.begin.total))
    }

    /// The Disc Lathe's request to write the stored disc `hash` (sent after the upload ended `Ok`); `None` without a server with Custom Art on.
    pub fn write_disc(&self, window: u8, hash: Hash, signal: u8, look: mc_core::custom_art::tag::DiscLook, title: &str) -> Option<Vec<u8>> {
        self.hello.filter(|h| h.enabled)?;
        ToServer::WriteDisc { window, hash, signal, look, title: clean_title(title) }.encode().ok()
    }

    /// The Easel's request to write the stored painting `hash` of `w` x `h` blocks (sent after the upload ended `Ok`); `None` without a server with Custom Art on.
    pub fn write_painting(&self, window: u8, hash: Hash, w: u8, h: u8, clear: bool, title: &str) -> Option<Vec<u8>> {
        self.hello.filter(|h| h.enabled)?;
        ToServer::WritePainting { window, hash, w, h, clear, title: clean_title(title) }.encode().ok()
    }

    /// The request for the player's own files (ART-MANAGE M3); `None` without a server with Custom Art on.
    pub fn list_mine(&self) -> Option<Vec<u8>> {
        self.hello.filter(|h| h.enabled)?;
        ToServer::ListMine.encode().ok()
    }

    /// The request to delete one of the player's own files (it goes to the trash when nobody else owns it).
    pub fn delete_mine(&self, hash: Hash) -> Option<Vec<u8>> {
        self.hello.filter(|h| h.enabled)?;
        ToServer::DeleteMine(hash).encode().ok()
    }

    /// The request to bring a trashed file of the player's back.
    pub fn restore_mine(&self, hash: Hash) -> Option<Vec<u8>> {
        self.hello.filter(|h| h.enabled)?;
        ToServer::RestoreMine(hash).encode().ok()
    }

    /// Gives up the running upload (the server keeps what it received for a while; starting the same file again continues it).
    pub fn cancel_upload(&mut self) {
        self.upload = None;
    }

    /// The payloads to send now: `Want`s for the files not asked yet and the next chunks of an upload. Nothing before the server's `Hello` (a vanilla server
    /// never sends one) or when it has Custom Art off.
    pub fn poll(&mut self) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        let Some(h) = self.hello.filter(|h| h.enabled) else { return out };
        self.check_timeouts();
        let mut list: Vec<(Hash, u32)> = Vec::new();
        let mut asked = Vec::new();
        for (hash, w) in &self.wants {
            if !w.sent {
                list.push((*hash, self.cache.part_len(hash, w.kind)));
                asked.push(*hash);
            }
        }
        for (chunk, hashes) in list.chunks(ch::MAX_WANT).zip(asked.chunks(ch::MAX_WANT)) {
            if let Ok(p) = ToServer::Want(chunk.to_vec()).encode() {
                out.push(p);
                for hash in hashes {
                    if let Some(w) = self.wants.get_mut(hash) {
                        w.sent = true;
                    }
                }
            }
        }
        if let Some(u) = &mut self.upload {
            match u.state {
                UploadState::NeedBegin => {
                    if let Ok(p) = ToServer::Begin(u.begin.clone()).encode() {
                        out.push(p);
                        u.state = UploadState::WaitBegin;
                    }
                }
                UploadState::Sending { mut next } => {
                    for _ in 0..CHUNKS_PER_POLL {
                        if next >= u.begin.total {
                            break;
                        }
                        let end = (next as usize + ch::CHUNK).min(u.bytes.len());
                        let data = u.bytes[next as usize..end].to_vec();
                        if let Ok(p) = (ToServer::Chunk { hash: u.begin.hash, offset: next, data }).encode() {
                            out.push(p);
                        }
                        next = end as u32;
                    }
                    u.state = if next >= u.begin.total { UploadState::AwaitResult } else { UploadState::Sending { next } };
                }
                UploadState::WaitBegin | UploadState::AwaitResult => {}
            }
        }
        let _ = h;
        out
    }

    /// A payload of the server. Returns the payloads to send at once (re-asks after a gap); an `Err` is a payload that was refused (ignore it, or log it).
    pub fn on_message(&mut self, data: &[u8]) -> Result<Vec<Vec<u8>>, ArtError> {
        let msg = ToClient::decode(data)?;
        match msg {
            ToClient::Hello(h) => {
                self.hello = Some(h);
                self.events.push_back(ArtEvent::Hello(h));
            }
            ToClient::Result { hash, code, offset } => self.on_result(hash, code, offset),
            ToClient::Missing(hash) => {
                if self.wants.remove(&hash).is_some() {
                    self.gone.insert(hash, Gone::Missing);
                    self.events.push_back(ArtEvent::Missing(hash));
                }
            }
            ToClient::Removed(hash) => {
                if let Some(w) = self.wants.remove(&hash) {
                    self.cache.drop_part(&hash, w.kind);
                    self.gone.insert(hash, Gone::Removed);
                    self.events.push_back(ArtEvent::Removed(hash));
                }
            }
            ToClient::Revoked(list) => {
                for (hash, instead) in list {
                    self.wants.remove(&hash);
                    self.cache.remove(&hash);
                    self.gone.insert(hash, Gone::Removed);
                    self.events.push_back(ArtEvent::Revoked { hash, instead });
                }
            }
            ToClient::Restored(hash) => {
                self.gone.remove(&hash);
                self.events.push_back(ArtEvent::Restored(hash));
            }
            ToClient::Chunk { hash, total, offset, data } => self.on_chunk(hash, total, offset, &data),
            ToClient::PlayDisc(p) => self.events.push_back(ArtEvent::PlayDisc(p)),
            ToClient::StopDisc { x, y, z } => self.events.push_back(ArtEvent::StopDisc { x, y, z }),
            ToClient::AddCustomPainting(p) => self.events.push_back(ArtEvent::AddCustomPainting(p)),
            ToClient::MyList { more, rows } => {
                // (a list is bounded by what a server would send; a server that never ends one cannot make this grow without limit)
                if self.my_rows.len() + rows.len() <= MAX_MY_ROWS_TOTAL {
                    self.my_rows.extend(rows);
                }
                if !more {
                    self.events.push_back(ArtEvent::MyList(std::mem::take(&mut self.my_rows)));
                }
            }
            ToClient::MineResult { hash, restore, code } => self.events.push_back(ArtEvent::Mine { hash, restore, code }),
            ToClient::OpenMine => self.events.push_back(ArtEvent::OpenMine),
        }
        Ok(Vec::new())
    }

    fn on_result(&mut self, hash: Hash, code: Code, offset: u32) {
        let Some(u) = &mut self.upload else { return };
        if u.begin.hash != hash {
            return;
        }
        match code {
            Code::Continue => {
                if offset <= u.begin.total {
                    // (the server's offset rules: also when it asks to go back after a gap)
                    u.state = if offset == u.begin.total { UploadState::AwaitResult } else { UploadState::Sending { next: offset } };
                } else {
                    self.finish_upload(hash, Code::Invalid);
                }
            }
            Code::Ok | Code::Pending => {
                // (the uploader needs no download of its own file)
                let (kind, bytes) = (u.begin.meta.kind(), std::mem::take(&mut u.bytes));
                let _ = self.cache.put(&hash, kind, &bytes);
                self.finish_upload(hash, code);
            }
            other => self.finish_upload(hash, other),
        }
    }

    fn finish_upload(&mut self, hash: Hash, code: Code) {
        self.upload = None;
        self.events.push_back(ArtEvent::Upload { hash, code });
    }

    fn on_chunk(&mut self, hash: Hash, total: u32, offset: u32, data: &[u8]) {
        let Some(kind) = self.wants.get(&hash).map(|w| w.kind) else { return };
        if total == 0 || total > MAX_FILE {
            self.wants.remove(&hash);
            self.cache.drop_part(&hash, kind);
            self.events.push_back(ArtEvent::Missing(hash));
            return;
        }
        let mut have = self.cache.part_len(&hash, kind);
        if have > total {
            // (the file on the server is not the one the partial file came from)
            self.cache.drop_part(&hash, kind);
            have = 0;
        }
        if offset != have {
            if offset > have {
                // a gap: ask again from what we hold
                if let Some(w) = self.wants.get_mut(&hash) {
                    w.sent = false;
                }
            }
            return;
        }
        if data.is_empty() {
            return;
        }
        let Ok(now) = self.cache.append_part(&hash, kind, offset, data) else {
            // (the disk refused the write: full, or a scanner holds the file. The fallback shows (`TimedOut`) and the download is asked for again from
            // what it holds, after a wait that grows with each refusal up to a bound: [`retry_backoff`]. A2, audit 1122)
            self.cache.drop_part(&hash, kind);
            let at = self.now();
            let Some(w) = self.wants.get_mut(&hash) else { return };
            w.failures += 1;
            w.sent = true;
            w.timed_out = true;
            w.retry_at = at + retry_backoff(w.failures);
            self.events.push_back(ArtEvent::TimedOut { hash, kind });
            return;
        };
        if let Some(w) = self.wants.get_mut(&hash) {
            w.failures = 0;
        }
        if now < total {
            return;
        }
        self.wants.remove(&hash);
        match self.cache.finish_part(&hash, kind) {
            Ok(Some(())) => self.events.push_back(ArtEvent::Ready { hash, kind }),
            _ => self.events.push_back(ArtEvent::Damaged(hash)),
        }
    }
}

/// The wait before a download whose disk writes were refused `failures` times in a row is asked for again: 10 s, 20 s, 40 s ... 5 minutes at most.
fn retry_backoff(failures: u32) -> Duration {
    Duration::from_secs((5u64 << failures.min(6)).min(300))
}

/// A title as sent: control characters removed, 32 characters at most (the server cleans it again).
fn clean_title(s: &str) -> String {
    let t: String = s.chars().filter(|c| !c.is_control() && *c != '\u{a7}').take(32).collect();
    t.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    struct Tmp(PathBuf);
    impl Tmp {
        fn new() -> Tmp {
            static N: AtomicU32 = AtomicU32::new(0);
            let p = std::env::temp_dir().join(format!("mc_art_client_{}_{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
            let _ = std::fs::remove_dir_all(&p);
            Tmp(p)
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn hello() -> Hello {
        Hello { enabled: true, may_upload: true, max_px: 64, max_disc_secs: 360, max_painting_bytes: 1 << 20, max_disc_bytes: 12 << 20, quota_bytes: 64 << 20, used_bytes: 0, rate_kbps: 512, ..Hello::disabled() }
    }

    fn client(t: &Tmp) -> ArtClient {
        let mut c = ArtClient::new(ArtCache::new(&t.0, DEFAULT_CACHE_BYTES));
        c.on_message(&ToClient::Hello(hello()).encode().unwrap()).unwrap();
        c.take_events();
        c
    }

    fn data(n: usize, seed: u8) -> Vec<u8> {
        (0..n).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed)).collect()
    }

    fn chunk(hash: Hash, total: usize, offset: usize, bytes: &[u8]) -> Vec<u8> {
        ToClient::Chunk { hash, total: total as u32, offset: offset as u32, data: bytes.to_vec() }.encode().unwrap()
    }

    fn wants_of(payloads: &[Vec<u8>]) -> Vec<(Hash, u32)> {
        payloads.iter().flat_map(|p| match ToServer::decode(p).unwrap() {
            ToServer::Want(l) => l,
            other => panic!("not a want: {other:?}"),
        }).collect()
    }

    /// MEDIA audit 1115 #7: a file the cache has verified is not read and hashed again by every later `want` of it.
    #[test]
    fn a_cached_file_is_verified_once_per_session() {
        let t = Tmp::new();
        let bytes = data(3000, 4);
        let hash = ch::sha256(&bytes);
        std::fs::create_dir_all(&t.0).unwrap();
        // a file from an earlier session: the first want reads and checks it
        std::fs::write(t.0.join(format!("{}.{}", ch::hex(&hash), Kind::Disc.ext())), &bytes).unwrap();
        let mut c = client(&t);
        c.want(hash, Kind::Disc);
        assert_eq!(c.take_events(), vec![ArtEvent::Ready { hash, kind: Kind::Disc }]);
        // overwritten behind the cache's back: a second want does not read it (it would have found the bytes wrong and asked for the file again)
        std::fs::write(t.0.join(format!("{}.{}", ch::hex(&hash), Kind::Disc.ext())), b"changed").unwrap();
        c.want(hash, Kind::Disc);
        assert_eq!(c.take_events(), vec![ArtEvent::Ready { hash, kind: Kind::Disc }], "answered from this session's check");
        assert!(!c.is_wanted(&hash));
        // a file that is gone is not trusted
        c.cache().remove(&hash);
        c.want(hash, Kind::Disc);
        assert!(c.take_events().is_empty() && c.is_wanted(&hash), "gone from the cache: downloaded again");
        // a file that was never checked and is wrong is refused (and deleted), as before
        let other = data(100, 9);
        let oh = ch::sha256(&other);
        std::fs::write(t.0.join(format!("{}.{}", ch::hex(&oh), Kind::Disc.ext())), b"wrong").unwrap();
        c.want(oh, Kind::Disc);
        assert!(c.take_events().is_empty() && c.is_wanted(&oh));
    }

    /// Audit 1124 S4: partial downloads count toward the cache cap, and a server cannot make the client wait for endless hashes.
    #[test]
    fn partial_files_count_toward_the_cache_cap_and_the_wants_are_bounded() {
        let t = Tmp::new();
        std::fs::create_dir_all(&t.0).unwrap();
        let cache = ArtCache::new(&t.0, 5000);
        let mk = |name: &str, len: usize, secs: u64| {
            let p = t.0.join(name);
            std::fs::write(&p, vec![1u8; len]).unwrap();
            let f = std::fs::OpenOptions::new().write(true).open(&p).unwrap();
            f.set_modified(SystemTime::now() - Duration::from_secs(secs)).unwrap();
            p
        };
        let a = mk(&format!("{}.part", ch::hex(&ch::sha256(b"a"))), 3000, 300);
        let b = mk(&format!("{}.part", ch::hex(&ch::sha256(b"b"))), 3000, 200);
        let c = mk(&format!("{}.png", ch::hex(&ch::sha256(b"c"))), 3000, 100);
        cache.evict(None);
        assert!(!a.exists() && !b.exists() && c.exists(), "the oldest parts went first: {} {} {}", a.exists(), b.exists(), c.exists());

        let t2 = Tmp::new();
        let mut cl = client(&t2);
        for i in 0..MAX_WANTS + 10 {
            cl.want(ch::sha256(&(i as u32).to_le_bytes()), Kind::Painting);
        }
        let evs = cl.take_events();
        assert_eq!(evs.len(), 10, "the wants past the limit get the fallback");
        assert!(evs.iter().all(|e| matches!(e, ArtEvent::Missing(_))));
        assert_eq!(wants_of(&cl.poll()).len(), MAX_WANTS);
    }

    #[test]
    fn nothing_is_sent_before_a_hello_or_with_art_off() {
        let t = Tmp::new();
        let mut c = ArtClient::new(ArtCache::new(&t.0, DEFAULT_CACHE_BYTES));
        c.want(ch::sha256(b"x"), Kind::Painting);
        assert!(c.poll().is_empty(), "a vanilla server never sends a Hello");
        c.on_message(&ToClient::Hello(Hello::disabled()).encode().unwrap()).unwrap();
        assert!(c.poll().is_empty(), "Custom Art off on the server");
        assert_eq!(c.start_upload(Meta::Painting { w: 1, h: 1, px: 16 }, "t", 13, vec![1]), Err(UploadError::NoServer));
    }

    #[test]
    fn a_download_arrives_in_chunks_is_checked_and_cached() {
        let t = Tmp::new();
        let mut c = client(&t);
        let bytes = data(70_000, 1);
        let hash = ch::sha256(&bytes);
        c.want(hash, Kind::Painting);
        c.want(hash, Kind::Painting);
        assert_eq!(wants_of(&c.poll()), vec![(hash, 0)], "asked once");
        assert!(c.poll().is_empty());
        for (i, part) in bytes.chunks(ch::CHUNK).enumerate() {
            assert!(c.take_events().is_empty());
            c.on_message(&chunk(hash, bytes.len(), i * ch::CHUNK, part)).unwrap();
        }
        assert_eq!(c.take_events(), vec![ArtEvent::Ready { hash, kind: Kind::Painting }]);
        assert_eq!(c.cache().get(&hash, Kind::Painting).unwrap(), bytes);
        assert!(!c.is_wanted(&hash));
        assert!(!c.cache().part(&hash, Kind::Painting).exists(), "the partial file became the cache file");
    }

    #[test]
    fn a_cache_hit_sends_nothing() {
        let t = Tmp::new();
        let mut c = client(&t);
        let bytes = data(1000, 2);
        let hash = ch::sha256(&bytes);
        c.cache().put(&hash, Kind::Disc, &bytes).unwrap();
        c.want(hash, Kind::Disc);
        assert_eq!(c.take_events(), vec![ArtEvent::Ready { hash, kind: Kind::Disc }]);
        assert!(c.poll().is_empty());
        // another client (another server, another run) with the same cache folder hits too
        let mut c2 = client(&t);
        c2.want(hash, Kind::Disc);
        assert_eq!(c2.take_events().len(), 1);
    }

    #[test]
    fn a_damaged_cache_file_is_deleted_and_downloaded_again() {
        let t = Tmp::new();
        let c = client(&t);
        let bytes = data(500, 3);
        let hash = ch::sha256(&bytes);
        c.cache().put(&hash, Kind::Painting, &bytes).unwrap();
        let path = c.cache().file(&hash, Kind::Painting);
        let mut bad = bytes.clone();
        bad[10] ^= 1;
        std::fs::write(&path, bad).unwrap();
        // (a later session: this session's own checks are trusted, `a_cached_file_is_verified_once_per_session`)
        let mut c = client(&t);
        c.want(hash, Kind::Painting);
        assert!(c.take_events().is_empty(), "no hit on a file that does not hash to its name");
        assert!(!path.exists());
        assert_eq!(wants_of(&c.poll()), vec![(hash, 0)]);
    }

    #[test]
    fn bytes_that_do_not_hash_to_the_name_are_rejected() {
        let t = Tmp::new();
        let mut c = client(&t);
        let bytes = data(400, 4);
        let hash = ch::sha256(&bytes);
        assert!(c.cache().put(&hash, Kind::Painting, &data(400, 5)).is_err());
        assert!(!c.cache().has(&hash, Kind::Painting));
        c.want(hash, Kind::Painting);
        c.poll();
        // the server sends other bytes under the name
        c.on_message(&chunk(hash, 400, 0, &data(400, 5))).unwrap();
        assert_eq!(c.take_events(), vec![ArtEvent::Damaged(hash)]);
        assert!(!c.cache().has(&hash, Kind::Painting) && c.cache().part_len(&hash, Kind::Painting) == 0);
        assert!(!c.is_wanted(&hash), "not asked again in a loop");
    }

    #[test]
    fn a_lost_connection_resumes_the_download_from_the_partial_file() {
        let t = Tmp::new();
        let mut c = client(&t);
        let bytes = data(65_000, 6);
        let hash = ch::sha256(&bytes);
        c.want(hash, Kind::Painting);
        c.poll();
        c.on_message(&chunk(hash, bytes.len(), 0, &bytes[..30_000])).unwrap();
        c.reset_connection();
        assert!(c.poll().is_empty(), "no Hello yet");
        c.on_message(&ToClient::Hello(hello()).encode().unwrap()).unwrap();
        assert_eq!(wants_of(&c.poll()), vec![(hash, 30_000)], "asks for the rest");
        // a server that restarts at 0 anyway (a duplicate) is ignored; the right continuation completes the file
        c.on_message(&chunk(hash, bytes.len(), 0, &bytes[..30_000])).unwrap();
        c.on_message(&chunk(hash, bytes.len(), 30_000, &bytes[30_000..60_000])).unwrap();
        c.on_message(&chunk(hash, bytes.len(), 60_000, &bytes[60_000..])).unwrap();
        assert!(c.take_events().contains(&ArtEvent::Ready { hash, kind: Kind::Painting }));
        assert_eq!(c.cache().get(&hash, Kind::Painting).unwrap(), bytes);
        // a new run of the game finds the same partial file too
        let bytes2 = data(40_000, 7);
        let hash2 = ch::sha256(&bytes2);
        c.want(hash2, Kind::Disc);
        c.poll();
        c.on_message(&chunk(hash2, bytes2.len(), 0, &bytes2[..30_000])).unwrap();
        let mut again = client(&t);
        again.want(hash2, Kind::Disc);
        assert_eq!(wants_of(&again.poll()), vec![(hash2, 30_000)]);
    }

    #[test]
    fn a_gap_asks_again_from_the_held_length() {
        let t = Tmp::new();
        let mut c = client(&t);
        let bytes = data(90_000, 8);
        let hash = ch::sha256(&bytes);
        c.want(hash, Kind::Painting);
        c.poll();
        c.on_message(&chunk(hash, bytes.len(), 0, &bytes[..30_000])).unwrap();
        c.on_message(&chunk(hash, bytes.len(), 60_000, &bytes[60_000..])).unwrap();
        assert_eq!(wants_of(&c.poll()), vec![(hash, 30_000)]);
    }

    #[test]
    fn missing_removed_and_unsolicited_messages() {
        let t = Tmp::new();
        let mut c = client(&t);
        let a = ch::sha256(b"a");
        let b = ch::sha256(b"b");
        c.want(a, Kind::Painting);
        c.want(b, Kind::Disc);
        c.poll();
        c.on_message(&ToClient::Missing(a).encode().unwrap()).unwrap();
        c.on_message(&ToClient::Removed(b).encode().unwrap()).unwrap();
        c.on_message(&ToClient::Missing(ch::sha256(b"never asked")).encode().unwrap()).unwrap();
        c.on_message(&chunk(ch::sha256(b"never asked"), 10, 0, &[1; 10])).unwrap();
        assert_eq!(c.take_events(), vec![ArtEvent::Missing(a), ArtEvent::Removed(b)]);
        c.want(a, Kind::Painting);
        assert!(c.poll().is_empty(), "a missing file is not asked for again on this connection");
        assert_eq!(c.take_events(), vec![ArtEvent::Missing(a)], "(the game hears about it again, for its fallback)");
        // an absurd total is a refusal, not an allocation
        let big = ch::sha256(b"big");
        c.want(big, Kind::Disc);
        c.poll();
        c.on_message(&chunk(big, MAX_FILE as usize + 1, 0, &[1; 10])).unwrap();
        assert_eq!(c.take_events(), vec![ArtEvent::Missing(big)]);
        // garbage is an error, never a panic
        assert!(c.on_message(&[]).is_err() && c.on_message(&[9, 9, 9]).is_err());
    }

    #[test]
    fn the_cache_evicts_the_least_recently_used_file_past_its_limit() {
        let t = Tmp::new();
        let cache = ArtCache::new(&t.0, 2500);
        let files: Vec<Vec<u8>> = (0..3).map(|i| data(1000, 10 + i)).collect();
        let hashes: Vec<Hash> = files.iter().map(|f| ch::sha256(f)).collect();
        cache.put(&hashes[0], Kind::Painting, &files[0]).unwrap();
        std::thread::sleep(Duration::from_millis(30));
        cache.put(&hashes[1], Kind::Painting, &files[1]).unwrap();
        std::thread::sleep(Duration::from_millis(30));
        assert!(cache.get(&hashes[0], Kind::Painting).is_some(), "using the oldest makes it the newest");
        std::thread::sleep(Duration::from_millis(30));
        cache.put(&hashes[2], Kind::Painting, &files[2]).unwrap();
        assert!(cache.has(&hashes[0], Kind::Painting) && cache.has(&hashes[2], Kind::Painting));
        assert!(!cache.has(&hashes[1], Kind::Painting), "the file nobody used lost");
        // the file just stored is never the one evicted, even when it alone is over the limit
        let tiny = ArtCache::new(&t.0, 10);
        tiny.put(&hashes[1], Kind::Painting, &files[1]).unwrap();
        assert!(tiny.has(&hashes[1], Kind::Painting));
    }

    fn stored(c: &ArtClient, kind: Kind, seed: u8) -> (Hash, Vec<u8>) {
        let bytes = data(600, seed);
        let hash = ch::sha256(&bytes);
        c.cache().put(&hash, kind, &bytes).unwrap();
        (hash, bytes)
    }

    #[test]
    fn a_pushed_removal_deletes_the_cached_copy_and_the_partial_download() {
        let t = Tmp::new();
        let mut c = client(&t);
        let (hash, bytes) = stored(&c, Kind::Painting, 20);
        let (disc, _) = stored(&c, Kind::Disc, 21);
        let half = data(40_000, 22);
        let partial = ch::sha256(&half);
        c.want(partial, Kind::Disc);
        c.poll();
        c.on_message(&chunk(partial, half.len(), 0, &half[..30_000])).unwrap();
        assert!(c.cache().part_len(&partial, Kind::Disc) > 0);
        c.on_message(&ToClient::Revoked(vec![(hash, None), (disc, Some(ch::sha256(b"other"))), (partial, None)]).encode().unwrap()).unwrap();
        assert!(!c.cache().has(&hash, Kind::Painting) && !c.cache().has(&disc, Kind::Disc), "the shared cache lost both files");
        assert_eq!(c.cache().part_len(&partial, Kind::Disc), 0);
        assert!(!c.is_wanted(&partial), "the running download stopped");
        assert_eq!(
            c.take_events(),
            vec![
                ArtEvent::Revoked { hash, instead: None },
                ArtEvent::Revoked { hash: disc, instead: Some(ch::sha256(b"other")) },
                ArtEvent::Revoked { hash: partial, instead: None },
            ]
        );
        // asking for it now does not touch the server and says it is gone, every time
        c.want(hash, Kind::Painting);
        assert!(c.poll().is_empty());
        assert_eq!(c.take_events(), vec![ArtEvent::Removed(hash)]);
        c.want(hash, Kind::Painting);
        assert_eq!(c.take_events(), vec![ArtEvent::Removed(hash)]);
        // a hash nobody had is harmless
        c.on_message(&ToClient::Revoked(vec![(ch::sha256(b"never seen"), None)]).encode().unwrap()).unwrap();
        // the file is back: the removal is forgotten, the cache is empty so it is downloaded again
        c.on_message(&ToClient::Restored(hash).encode().unwrap()).unwrap();
        assert_eq!(c.take_events().len(), 2, "the revoked of the stranger and the restore");
        c.want(hash, Kind::Painting);
        assert_eq!(wants_of(&c.poll()), vec![(hash, 0)]);
        c.on_message(&chunk(hash, bytes.len(), 0, &bytes)).unwrap();
        assert_eq!(c.take_events(), vec![ArtEvent::Ready { hash, kind: Kind::Painting }]);
    }

    #[test]
    fn a_missing_file_repeats_its_event_when_wanted_again() {
        let t = Tmp::new();
        let mut c = client(&t);
        let a = ch::sha256(b"a");
        c.want(a, Kind::Disc);
        c.poll();
        c.on_message(&ToClient::Missing(a).encode().unwrap()).unwrap();
        assert_eq!(c.take_events(), vec![ArtEvent::Missing(a)]);
        c.want(a, Kind::Disc);
        assert_eq!(c.take_events(), vec![ArtEvent::Missing(a)]);
        assert!(c.is_gone(&a));
        c.reset_connection();
        assert!(!c.is_gone(&a), "a new connection asks again");
    }

    #[test]
    fn a_slow_download_times_out_once_is_asked_again_and_then_arrives() {
        let t = Tmp::new();
        let mut c = client(&t);
        let bytes = data(65_000, 30);
        let hash = ch::sha256(&bytes);
        c.want(hash, Kind::Painting);
        assert_eq!(wants_of(&c.poll()).len(), 1);
        c.on_message(&chunk(hash, bytes.len(), 0, &bytes[..30_000])).unwrap();
        c.advance_clock(Duration::from_secs(19));
        assert!(c.poll().is_empty());
        assert!(c.take_events().is_empty(), "inside the 20 s");
        c.advance_clock(Duration::from_secs(2));
        assert!(c.poll().is_empty());
        assert_eq!(c.take_events(), vec![ArtEvent::TimedOut { hash, kind: Kind::Painting }]);
        assert!(c.poll().is_empty() && c.take_events().is_empty(), "once");
        assert!(c.is_wanted(&hash), "the download is still wanted");
        // 60 s later it is asked for again, from the bytes it holds
        c.advance_clock(Duration::from_secs(59));
        assert!(c.poll().is_empty());
        c.advance_clock(Duration::from_secs(2));
        assert_eq!(wants_of(&c.poll()), vec![(hash, 30_000)]);
        c.on_message(&chunk(hash, bytes.len(), 30_000, &bytes[30_000..60_000])).unwrap();
        c.on_message(&chunk(hash, bytes.len(), 60_000, &bytes[60_000..])).unwrap();
        assert_eq!(c.take_events(), vec![ArtEvent::Ready { hash, kind: Kind::Painting }]);
        c.advance_clock(Duration::from_secs(500));
        assert!(c.poll().is_empty() && c.take_events().is_empty(), "arrived: nothing more");
    }

    /// A2 (audit 1122): a disk that refuses the write shows the fallback and asks again, each time after a longer wait; when the disk is back the download arrives.
    /// (The cache folder is a file here, so nothing can be created in it.)
    #[test]
    fn a_refused_disk_write_shows_the_fallback_and_is_retried_with_a_growing_wait() {
        let t = Tmp::new();
        std::fs::create_dir_all(&t.0).unwrap();
        let cdir = t.0.join("cache");
        std::fs::write(&cdir, b"not a folder").unwrap();
        let mut c = ArtClient::new(ArtCache::new(&cdir, DEFAULT_CACHE_BYTES));
        c.on_message(&ToClient::Hello(hello()).encode().unwrap()).unwrap();
        c.take_events();
        let bytes = data(65_000, 40);
        let hash = ch::sha256(&bytes);
        c.want(hash, Kind::Painting);
        assert_eq!(wants_of(&c.poll()).len(), 1);
        c.on_message(&chunk(hash, bytes.len(), 0, &bytes[..30_000])).unwrap();
        assert_eq!(c.take_events(), vec![ArtEvent::TimedOut { hash, kind: Kind::Painting }]);
        assert!(c.is_wanted(&hash) && c.is_slow(&hash), "the fallback shows and the download is still wanted");
        c.advance_clock(Duration::from_secs(9));
        assert!(c.poll().is_empty(), "inside the first 10 s");
        c.advance_clock(Duration::from_secs(2));
        assert_eq!(wants_of(&c.poll()).len(), 1, "after 10 s it is asked again");
        // refused again: the next wait is 20 s
        c.on_message(&chunk(hash, bytes.len(), 0, &bytes[..30_000])).unwrap();
        c.advance_clock(Duration::from_secs(19));
        assert!(c.poll().is_empty(), "inside the 20 s");
        c.advance_clock(Duration::from_secs(2));
        assert_eq!(wants_of(&c.poll()).len(), 1, "then after 20 s");
        // the disk is back: the download goes on from the start and arrives
        std::fs::remove_file(&cdir).unwrap();
        std::fs::create_dir_all(&cdir).unwrap();
        c.on_message(&chunk(hash, bytes.len(), 0, &bytes[..30_000])).unwrap();
        c.on_message(&chunk(hash, bytes.len(), 30_000, &bytes[30_000..60_000])).unwrap();
        c.on_message(&chunk(hash, bytes.len(), 60_000, &bytes[60_000..])).unwrap();
        assert!(c.take_events().contains(&ArtEvent::Ready { hash, kind: Kind::Painting }));
        assert!(!c.is_wanted(&hash));
    }

    /// A3 (audit 1122): a crash in the middle of a cache write leaves its `.tmp` file; a later start deletes the old ones and keeps a fresh one.
    #[test]
    fn leftover_temporary_files_of_an_interrupted_write_are_deleted_on_start() {
        let t = Tmp::new();
        std::fs::create_dir_all(&t.0).unwrap();
        let old = t.0.join(format!("{}.tmp", ch::hex(&ch::sha256(b"old"))));
        let fresh = t.0.join(format!("{}.tmp", ch::hex(&ch::sha256(b"fresh"))));
        std::fs::write(&old, vec![1u8; 1000]).unwrap();
        std::fs::write(&fresh, vec![2u8; 1000]).unwrap();
        std::fs::File::options().write(true).open(&old).unwrap().set_modified(SystemTime::now() - Duration::from_secs(2 * 3600)).unwrap();
        ArtCache::new(&t.0, DEFAULT_CACHE_BYTES).sweep();
        assert!(!old.exists(), "an hour old: deleted");
        assert!(fresh.exists(), "a fresh one may be another game's write in progress");
    }

    #[test]
    fn a_server_that_says_never_never_times_out() {
        let t = Tmp::new();
        let mut c = client(&t);
        c.on_message(&ToClient::Hello(Hello { fetch_timeout_secs: 0, ..hello() }).encode().unwrap()).unwrap();
        c.take_events();
        let hash = ch::sha256(b"slow");
        c.want(hash, Kind::Disc);
        c.poll();
        c.advance_clock(Duration::from_secs(3600));
        assert!(c.poll().is_empty() && c.take_events().is_empty());
        // and a server with a shorter timeout
        c.on_message(&ToClient::Hello(Hello { fetch_timeout_secs: 5, ..hello() }).encode().unwrap()).unwrap();
        c.take_events();
        c.poll();
        assert_eq!(c.take_events(), vec![ArtEvent::TimedOut { hash, kind: Kind::Disc }]);
    }

    fn painting() -> Meta {
        Meta::Painting { w: 2, h: 1, px: 16 }
    }

    #[test]
    fn an_upload_sends_begin_then_chunks_from_the_offset_the_server_names() {
        let t = Tmp::new();
        let mut c = client(&t);
        let bytes = data(100_000, 9);
        let hash = c.start_upload(painting(), "My \u{a7}cView", 13, bytes.clone()).unwrap();
        assert_eq!(hash, ch::sha256(&bytes));
        assert_eq!(c.start_upload(painting(), "x", 13, vec![1]), Err(UploadError::Busy));
        let begin = c.poll();
        assert_eq!(begin.len(), 1);
        let ToServer::Begin(b) = ToServer::decode(&begin[0]).unwrap() else { panic!("a Begin") };
        assert_eq!((b.hash, b.total, b.title.as_str(), b.window), (hash, 100_000, "My cView", 13));
        assert!(c.poll().is_empty(), "waits for the server's answer");
        c.on_message(&ToClient::Result { hash, code: Code::Continue, offset: 30_000 }.encode().unwrap()).unwrap();
        let mut got = Vec::new();
        for _ in 0..3 {
            for p in c.poll() {
                let ToServer::Chunk { offset, data, .. } = ToServer::decode(&p).unwrap() else { panic!("a chunk") };
                assert_eq!(offset as usize, 30_000 + got.len());
                got.extend(data);
            }
        }
        assert_eq!(got, bytes[30_000..]);
        assert_eq!(c.upload_progress(), Some((100_000, 100_000)));
        c.on_message(&ToClient::Result { hash, code: Code::Ok, offset: 0 }.encode().unwrap()).unwrap();
        assert_eq!(c.take_events(), vec![ArtEvent::Upload { hash, code: Code::Ok }]);
        assert!(c.upload_progress().is_none());
        assert!(c.cache().get(&hash, Kind::Painting).is_some(), "the uploader has its own file in the cache");
    }

    #[test]
    fn an_upload_resumes_after_a_reconnect_and_after_a_server_side_gap() {
        let t = Tmp::new();
        let mut c = client(&t);
        let bytes = data(95_000, 11);
        let hash = c.start_upload(painting(), "t", 13, bytes.clone()).unwrap();
        c.poll();
        c.on_message(&ToClient::Result { hash, code: Code::Continue, offset: 0 }.encode().unwrap()).unwrap();
        assert_eq!(c.poll().len(), CHUNKS_PER_POLL);
        c.reset_connection();
        assert!(c.poll().is_empty());
        c.on_message(&ToClient::Hello(hello()).encode().unwrap()).unwrap();
        let again = c.poll();
        assert!(matches!(ToServer::decode(&again[0]).unwrap(), ToServer::Begin(_)), "Begin again; the server says where it is");
        c.on_message(&ToClient::Result { hash, code: Code::Continue, offset: 60_000 }.encode().unwrap()).unwrap();
        let rest = c.poll();
        assert_eq!(rest.len(), 2);
        let ToServer::Chunk { offset, .. } = ToServer::decode(&rest[0]).unwrap() else { panic!() };
        assert_eq!(offset, 60_000);
        // the server lost a chunk and asks to go back
        c.on_message(&ToClient::Result { hash, code: Code::Continue, offset: 30_000 }.encode().unwrap()).unwrap();
        let ToServer::Chunk { offset, .. } = ToServer::decode(&c.poll()[0]).unwrap() else { panic!() };
        assert_eq!(offset, 30_000);
    }

    #[test]
    fn an_upload_error_ends_it_and_the_limits_are_checked_before_sending() {
        let t = Tmp::new();
        let mut c = client(&t);
        assert_eq!(c.start_upload(painting(), "t", 13, Vec::new()), Err(UploadError::TooBig));
        assert_eq!(c.start_upload(painting(), "t", 13, vec![0; (1 << 20) + 1]), Err(UploadError::TooBig));
        assert_eq!(c.start_upload(Meta::Painting { w: 1, h: 1, px: 128 }, "t", 13, vec![1]), Err(UploadError::Invalid));
        assert_eq!(c.start_upload(Meta::Disc { seconds: 361, signal: 1 }, "t", 14, vec![1]), Err(UploadError::Invalid));
        let hash = c.start_upload(painting(), "t", 13, vec![1, 2, 3]).unwrap();
        c.poll();
        c.on_message(&ToClient::Result { hash, code: Code::Quota, offset: 0 }.encode().unwrap()).unwrap();
        assert_eq!(c.take_events(), vec![ArtEvent::Upload { hash, code: Code::Quota }]);
        assert!(c.start_upload(painting(), "t", 13, vec![1, 2, 3]).is_ok(), "free again");
        // no right to upload
        let mut d = ArtClient::new(ArtCache::new(&t.0, 1));
        d.on_message(&ToClient::Hello(Hello { may_upload: false, ..hello() }).encode().unwrap()).unwrap();
        assert_eq!(d.start_upload(painting(), "t", 13, vec![1]), Err(UploadError::NotAllowed));
        // an answer about another file is ignored
        c.on_message(&ToClient::Result { hash: ch::sha256(b"other"), code: Code::Invalid, offset: 0 }.encode().unwrap()).unwrap();
        assert!(c.take_events().is_empty());
    }
    fn my_row(n: u8) -> ch::MyRow {
        ch::MyRow { hash: [n; 32], meta: painting(), bytes: 100, created: 5, shared: false, trashed: false, days_left: 0, uses: ch::USES_UNKNOWN, title: format!("t{n}") }
    }

    #[test]
    fn my_art_requests_need_a_server_and_the_list_pages_join_into_one_event() {
        let t = Tmp::new();
        let mut c = ArtClient::new(ArtCache::new(&t.0, DEFAULT_CACHE_BYTES));
        assert!(c.list_mine().is_none() && c.delete_mine([1; 32]).is_none() && c.restore_mine([1; 32]).is_none(), "no Hello yet");
        c.on_message(&ToClient::Hello(Hello::disabled()).encode().unwrap()).unwrap();
        assert!(c.list_mine().is_none(), "Custom Art off at the server");
        let mut c = client(&t);
        assert_eq!(ToServer::decode(&c.list_mine().unwrap()), Ok(ToServer::ListMine));
        assert_eq!(ToServer::decode(&c.delete_mine([2; 32]).unwrap()), Ok(ToServer::DeleteMine([2; 32])));
        assert_eq!(ToServer::decode(&c.restore_mine([3; 32]).unwrap()), Ok(ToServer::RestoreMine([3; 32])));
        // two pages: one event, at the last
        c.on_message(&ToClient::MyList { more: true, rows: vec![my_row(1), my_row(2)] }.encode().unwrap()).unwrap();
        assert!(c.take_events().is_empty(), "the list is not complete");
        c.on_message(&ToClient::MyList { more: false, rows: vec![my_row(3)] }.encode().unwrap()).unwrap();
        assert_eq!(c.take_events(), vec![ArtEvent::MyList(vec![my_row(1), my_row(2), my_row(3)])]);
        // an empty list is one empty page; the next list starts clean
        c.on_message(&ToClient::MyList { more: false, rows: Vec::new() }.encode().unwrap()).unwrap();
        assert_eq!(c.take_events(), vec![ArtEvent::MyList(Vec::new())]);
        // a list cut off by a lost connection does not leak into the next one
        c.on_message(&ToClient::MyList { more: true, rows: vec![my_row(9)] }.encode().unwrap()).unwrap();
        c.reset_connection();
        c.on_message(&ToClient::Hello(hello()).encode().unwrap()).unwrap();
        c.take_events();
        c.on_message(&ToClient::MyList { more: false, rows: vec![my_row(4)] }.encode().unwrap()).unwrap();
        assert_eq!(c.take_events(), vec![ArtEvent::MyList(vec![my_row(4)])]);
        // the answers
        c.on_message(&ToClient::MineResult { hash: [5; 32], restore: true, code: Code::Quota }.encode().unwrap()).unwrap();
        c.on_message(&ToClient::OpenMine.encode().unwrap()).unwrap();
        assert_eq!(c.take_events(), vec![ArtEvent::Mine { hash: [5; 32], restore: true, code: Code::Quota }, ArtEvent::OpenMine]);
    }
}
