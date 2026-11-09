//! `MCRS|Art` (CUSTOM-ART A2, `docs/extensions/custom-art/PLAN.md` section 5): the Rust port's own plugin channel (packet 250, extension, not a vanilla
//! one) that carries custom paintings and custom music discs between a client and the server, over the game connection. Same convention as the other `MCRS|`
//! channels: the client lists the channel in its `REGISTER` message; a vanilla client or server never sees a byte of it.
//!
//! Every message is `[VERSION u8][kind u8][body]`; integers are big endian; a "hash" is the 32 bytes of the sha256 of a file's bytes (the file's only name);
//! a payload is refused as a whole when it is malformed (wrong version, unknown kind, a length that does not fit, trailing bytes). Nothing is allocated from a
//! length before it is checked against the payload.
//!
//! | direction | kind | body |
//! |---|---|---|
//! | server -> client | 1 `Hello` | `[flags u8: bit 0 = Custom Art on, bit 1 = this player may upload][max px per block u8][max disc seconds u16][max painting bytes u32][max disc bytes u32][quota bytes u64][used bytes u64][download kB/s u16][fetch timeout s u8: 0 = never][usage][painting fallback][disc fallback]` (v2 added the fetch timeout and the fallbacks; v3 the usage: per kind `[count u32][count limit u32][bytes u64][bytes limit u64]` (paintings, then discs; a limit of `u32::MAX` / `u64::MAX` is none), then `[store bytes u64][store cap u64][trash days u16]`; a painting fallback is `0` canvas, `1` placeholder, `2` vanilla motive, `3` + hash an owner's image; a disc fallback is `0` silence, `1` + record index a vanilla record, `2` + hash an owner's sound) |
//! | server -> client | 2 `Result` | `[hash][code u8][offset u32]`: the answer to a `Begin` / the end of an upload (see [`Code`]; `Continue` carries the offset the server holds) |
//! | server -> client | 3 `Chunk` | `[hash][total u32][offset u32][length u16][bytes]`, at most [`CHUNK`] bytes, in order |
//! | server -> client | 4 `Missing` | `[hash]`: the server has no such file |
//! | server -> client | 5 `Removed` | `[hash]`: the file is removed (the answer to a `Want`; show the fallback) |
//! | server -> client | 9 `Revoked` | `[count u8: 1..=`[`MAX_REVOKED`]`]` then `[hash][instead u8: 0 or 1][instead hash if 1]` each (ART-MANAGE M2, v2): these files were removed (sent for every one at the `Hello` and on each removal): the client deletes its cached copy, stops what plays and shows the fallback, or the `instead` file when there is one |
//! | server -> client | 10 `Restored` | `[hash]` (v2): the file is back (out of the trash): the client asks for it again |
//! | server -> client | 11 `MyList` | `[more u8: 0 or 1][count u8: 0..=`[`MAX_MY_ROWS`]`]` then the rows of the player's own files (ART-MANAGE M3, v3; a reply to `ListMine`, paged: the pages come in order and the last has `more` 0, and an empty list is one page of 0 rows): `[hash][meta][bytes u32][created u64 unix s][flags u8: bit 0 = shared with another player, bit 1 = in the trash][trash days left u16][uses u32: [`USES_UNKNOWN`] when no scan knows][title: u8 length + UTF-8]` |
//! | server -> client | 12 `MineResult` | `[hash][action u8: 0 delete, 1 restore][code u8]`: the answer to a `DeleteMine` / `RestoreMine` ([`Code::Ok`] = done; the server then sends a new `Hello` and `MyList`) |
//! | server -> client | 13 `OpenMine` | (empty): `/art mine`: the client opens its "My Art" screen |
//! | client -> server | 21 `ListMine` | (empty): the player's own files, newest first (the answer is `MyList`) |
//! | client -> server | 22 `DeleteMine` | `[hash]`: the player stops owning the file (it goes to the trash when nobody else owns it) |
//! | client -> server | 23 `RestoreMine` | `[hash]`: the player brings a file of theirs back out of the trash (their limits apply) |
//! | client -> server | 16 `Begin` | `[hash][total u32][window u8][meta][title: u8 length + UTF-8]`; meta is `0 [w u8][h u8][px u8]` (a PNG painting) or `1 [seconds u16][signal u8]` (an Ogg disc) |
//! | client -> server | 17 `UploadChunk` | `[hash][offset u32][length u16][bytes]`, at most [`CHUNK`] bytes, in order |
//! | client -> server | 18 `Want` | `[count u8: 1..=16]` then `[hash][offset u32]` each: the files to send, most wanted first, each from the offset the client already holds |
//! | client -> server | 19 `WriteDisc` | `[window u8][hash][signal u8][pattern u8][colour A u8][colour B u8][title: u8 length + UTF-8]`: the Disc Lathe (open window `window`) writes the stored disc `hash` with its look (A5; the look is LATHE-COLORS, COMPAT 18: a pattern or colour out of range is clamped) |
//! | server -> client | 6 `PlayDisc` | `[x i32][y i32][z i32][hash][seconds u16][at ms u32][title: u8 length + UTF-8]`: a Custom Disc plays in the jukebox at x y z, `at` ms after its start (a player who arrives mid-song joins there; A6) |
//! | client -> server | 20 `WritePainting` | `[window u8][hash][w u8][h u8][flags u8: bit 0 = transparent][title: u8 length + UTF-8]`: the Easel (open window `window`) writes the stored painting `hash` of w x h blocks (the dye and the Painting item are paid from its slots); a transparent painting (EASEL-SHAPES, COMPAT 19) hangs with no frame |
//! | server -> client | 8 `AddCustomPainting` | `[entity id i32][x i32][y i32][z i32][facing u8][w u8][h u8][flags u8: bit 0 = transparent][hash]`: a Custom Painting hangs on the block x y z (the wall block it is on), facing 0..=3, w x h blocks (replaces packet 25 for these entities; the entity is removed by the ordinary packet 29) |
//! | server -> client | 7 `StopDisc` | `[x i32][y i32][z i32]`: the Custom Disc of that jukebox stopped (ejected, broken, replaced) |
//!
//! `window` in `Begin` is the Easel / Disc Lathe window id (13 / 14) the upload belongs to; those windows come with the slices after A2, until then the server
//! does not read it.

use mc_core::custom_art::tag::DiscLook;
use std::fmt;

/// The channel's name (at most 20 characters, the limit of packet 250's channel string).
pub const CHANNEL: &str = "MCRS|Art";
pub const REGISTER: &str = "REGISTER";
/// The payload format.
pub const VERSION: u8 = 3;
/// The most bytes of file data in one chunk (packet 250 holds 32 767 bytes).
pub const CHUNK: usize = 30_000;
/// Any payload over this is refused before it is looked at.
pub const MAX_PAYLOAD: usize = 32_000;
/// The most files in one `Want`.
pub const MAX_WANT: usize = 16;
/// The most files in one `Revoked`.
pub const MAX_REVOKED: usize = 64;
/// The most rows in one `MyList` page (a row is at most 185 bytes).
pub const MAX_MY_ROWS: usize = 100;
/// `MyRow::uses` when no scan knows how many places use the file.
pub const USES_UNKNOWN: u32 = u32::MAX;
/// The vanilla records a disc fallback may name (the index goes in the `Hello`), the names of their sound files `records/<name>.ogg`.
pub const RECORDS: [&str; 12] = ["13", "cat", "blocks", "chirp", "far", "mall", "mellohi", "stal", "strad", "ward", "11", "wait"];
/// The fetch timeout of a server that does not say (seconds).
pub const DEFAULT_FETCH_TIMEOUT: u8 = 20;
/// The longest title in bytes (32 characters of up to 4 bytes).
pub const MAX_TITLE_BYTES: usize = 128;

/// The 32 bytes of a sha256.
pub type Hash = [u8; 32];

const K_HELLO: u8 = 1;
const K_RESULT: u8 = 2;
const K_CHUNK: u8 = 3;
const K_MISSING: u8 = 4;
const K_REMOVED: u8 = 5;
const K_PLAY_DISC: u8 = 6;
const K_STOP_DISC: u8 = 7;
const K_ADD_CUSTOM_PAINTING: u8 = 8;
const K_REVOKED: u8 = 9;
const K_RESTORED: u8 = 10;
const K_MY_LIST: u8 = 11;
const K_MINE_RESULT: u8 = 12;
const K_OPEN_MINE: u8 = 13;
const K_BEGIN: u8 = 16;
const K_UPLOAD_CHUNK: u8 = 17;
const K_WANT: u8 = 18;
const K_WRITE_DISC: u8 = 19;
const K_WRITE_PAINTING: u8 = 20;
const K_LIST_MINE: u8 = 21;
const K_DELETE_MINE: u8 = 22;
const K_RESTORE_MINE: u8 = 23;

/// The 64 lowercase hex digits of a hash.
pub fn hex(h: &Hash) -> String {
    mc_update::sha::hex(h)
}

/// The hash a 64-digit hex name stands for (any case); None for anything else.
pub fn unhex(s: &str) -> Option<Hash> {
    mc_update::sha::unhex32(s)
}

/// The sha256 of `data`.
pub fn sha256(data: &[u8]) -> Hash {
    mc_update::sha::sha256(data)
}

/// Why a payload was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArtError {
    TooBig,
    Version,
    Kind,
    Length,
    Text,
    Value,
}

impl fmt::Display for ArtError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

/// The `REGISTER` message that announces this channel alone.
pub fn register_payload() -> Vec<u8> {
    CHANNEL.as_bytes().to_vec()
}

/// Whether a `REGISTER` message lists this channel (NUL separated names).
pub fn registers(data: &[u8]) -> bool {
    data.len() <= MAX_PAYLOAD && data.split(|b| *b == 0).any(|name| name == CHANNEL.as_bytes())
}

/// The answer of the server to an upload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Code {
    /// The file is stored (or was already): nothing more to send.
    Ok = 0,
    /// Send the file from `offset` on.
    Continue = 1,
    /// The player's quota (bytes or count) would be exceeded.
    Quota = 2,
    /// Over the size limit of its kind.
    TooBig = 3,
    /// Not a valid file of its declared kind and size, or a bad request.
    Invalid = 4,
    /// Uploads are not allowed for this player, or the file was removed by an operator.
    NotAllowed = 5,
    /// Stored, waiting for an operator's approval (`ca_approval`, a later slice).
    Pending = 6,
    /// Another upload of this player is being checked, or the server holds too many partial uploads.
    Busy = 7,
    /// Custom Art is off on this server.
    Disabled = 8,
    /// The bytes received do not hash to the declared hash.
    Mismatch = 9,
    /// The server's art store is full (`ca-total-mb`, v2): not this player's quota, nobody can add a new file.
    ServerFull = 10,
}

impl Code {
    pub fn from_u8(b: u8) -> Option<Code> {
        Some(match b {
            0 => Code::Ok,
            1 => Code::Continue,
            2 => Code::Quota,
            3 => Code::TooBig,
            4 => Code::Invalid,
            5 => Code::NotAllowed,
            6 => Code::Pending,
            7 => Code::Busy,
            8 => Code::Disabled,
            9 => Code::Mismatch,
            10 => Code::ServerFull,
            _ => return None,
        })
    }

    /// A short reason for a screen.
    pub fn text(self) -> &'static str {
        match self {
            Code::Ok => "stored",
            Code::Continue => "uploading",
            Code::Quota => "over your space on this server",
            Code::TooBig => "file too big",
            Code::Invalid => "not a valid file",
            Code::NotAllowed => "not allowed",
            Code::Pending => "waiting for approval",
            Code::Busy => "server busy, try again",
            Code::Disabled => "Custom Art is off on this server",
            Code::Mismatch => "the file arrived damaged",
            Code::ServerFull => "the server's art storage is full",
        }
    }
}

/// What kind of file a hash names (the cache extension and the validator).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Painting,
    Disc,
}

impl Kind {
    pub fn ext(self) -> &'static str {
        match self {
            Kind::Painting => "png",
            Kind::Disc => "ogg",
        }
    }
}

/// What a painting shows when its file is removed, missing, or has not arrived within the fetch timeout (set by the owner; the real picture replaces it the moment it
/// arrives).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PaintingFallback {
    /// The blank canvas (the painting's back), as before.
    #[default]
    Canvas,
    /// The canvas with a "?" mark.
    Placeholder,
    /// A vanilla motive of the same size, picked by the picture's hash (a size vanilla lacks: the canvas).
    Vanilla,
    /// One stored picture of the owner's, cropped to the painting's shape.
    Image(Hash),
}

/// What a disc does when its file is removed, missing, or has not arrived within the fetch timeout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DiscFallback {
    /// Silence; "Now playing: <title>" shows as usual.
    #[default]
    Silent,
    /// A vanilla record, [`RECORDS`]`[index]`, cut at the disc's length.
    Record(u8),
    /// One stored sound of the owner's, cut at the disc's length.
    Sound(Hash),
}

/// What a player keeps of one kind, against their limit (v3; a limit of `u32::MAX` / `u64::MAX` is none).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KindUsage {
    pub count: u32,
    pub count_limit: u32,
    pub bytes: u64,
    pub bytes_limit: u64,
}

impl KindUsage {
    pub fn count_limit(&self) -> Option<u32> {
        (self.count_limit != u32::MAX).then_some(self.count_limit)
    }
    pub fn bytes_limit(&self) -> Option<u64> {
        (self.bytes_limit != u64::MAX).then_some(self.bytes_limit)
    }
}

/// The player's usage against their limits, the whole store against the server's cap, and the days a deleted file waits in the trash (v3: the "My Art" bars).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ArtUsage {
    pub paintings: KindUsage,
    pub discs: KindUsage,
    /// The bytes the whole store holds and its cap (`u64::MAX`: none).
    pub store_bytes: u64,
    pub store_cap: u64,
    pub trash_days: u16,
}

/// The server's limits and this player's rights, sent at the `REGISTER`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hello {
    /// Custom Art is on at the server (`ca-enabled`): what the client's recipes and creative list follow.
    pub enabled: bool,
    pub may_upload: bool,
    /// The largest pixels per block of a painting (16, 32 or 64).
    pub max_px: u8,
    pub max_disc_secs: u16,
    pub max_painting_bytes: u32,
    pub max_disc_bytes: u32,
    /// This player's quota and the bytes it uses (an operator's quota is `u64::MAX`).
    pub quota_bytes: u64,
    pub used_bytes: u64,
    pub rate_kbps: u16,
    /// Seconds a download may take before the fallback shows (0: never; the download goes on and replaces the fallback when it ends).
    pub fetch_timeout_secs: u8,
    pub usage: ArtUsage,
    pub painting_fallback: PaintingFallback,
    pub disc_fallback: DiscFallback,
}

impl Hello {
    /// The Hello of a server with Custom Art off.
    pub fn disabled() -> Hello {
        Hello {
            enabled: false,
            may_upload: false,
            max_px: 0,
            max_disc_secs: 0,
            max_painting_bytes: 0,
            max_disc_bytes: 0,
            quota_bytes: 0,
            used_bytes: 0,
            rate_kbps: 0,
            fetch_timeout_secs: DEFAULT_FETCH_TIMEOUT,
            usage: ArtUsage::default(),
            painting_fallback: PaintingFallback::Canvas,
            disc_fallback: DiscFallback::Silent,
        }
    }
}

/// One of the player's own files in a `MyList` (ART-MANAGE M3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MyRow {
    pub hash: Hash,
    pub meta: Meta,
    pub bytes: u32,
    /// Unix seconds.
    pub created: u64,
    /// Another player owns it too.
    pub shared: bool,
    /// In the trash (the player deleted it; they may restore it for `days_left` more days, 0 = until the next purge).
    pub trashed: bool,
    pub days_left: u16,
    /// Places in the world that use it ([`USES_UNKNOWN`] when no scan knows).
    pub uses: u32,
    pub title: String,
}

/// What an upload declares about its file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Meta {
    /// A PNG painting of `w` x `h` blocks at `px` pixels per block (so the image is `w*px` x `h*px`).
    Painting { w: u8, h: u8, px: u8 },
    /// An Ogg Vorbis disc of about `seconds` seconds and the jukebox's comparator signal.
    Disc { seconds: u16, signal: u8 },
}

impl Meta {
    pub fn kind(&self) -> Kind {
        match self {
            Meta::Painting { .. } => Kind::Painting,
            Meta::Disc { .. } => Kind::Disc,
        }
    }
}

/// `Begin`: the first message of an upload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Begin {
    pub hash: Hash,
    pub total: u32,
    pub window: u8,
    pub meta: Meta,
    pub title: String,
}

/// A message the client sends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToServer {
    Begin(Begin),
    Chunk { hash: Hash, offset: u32, data: Vec<u8> },
    Want(Vec<(Hash, u32)>),
    /// The Disc Lathe of open window `window` writes the stored disc `hash` with this comparator signal, look (pattern and two dye colours) and title.
    WriteDisc { window: u8, hash: Hash, signal: u8, look: DiscLook, title: String },
    /// The Easel of open window `window` writes the stored painting `hash` of `w` x `h` blocks with this title.
    WritePainting { window: u8, hash: Hash, w: u8, h: u8, clear: bool, title: String },
    /// The player's own files (v3; the answer is a `MyList`).
    ListMine,
    /// The player stops owning the file (v3).
    DeleteMine(Hash),
    /// The player brings a trashed file of theirs back (v3).
    RestoreMine(Hash),
}

/// A Custom Painting that hangs in the world (`AddCustomPainting`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddPainting {
    /// The entity's network id (the ordinary `RemoveEntities` removes it).
    pub id: i32,
    /// The wall block it hangs on.
    pub x: i32,
    pub y: i32,
    pub z: i32,
    /// 0..=3, as packet 25's facing.
    pub facing: u8,
    pub w: u8,
    pub h: u8,
    /// A transparent painting: no frame, no back.
    pub clear: bool,
    pub hash: Hash,
}

/// A Custom Disc playing in a jukebox (`PlayDisc`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayDisc {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub hash: Hash,
    pub seconds: u16,
    /// How far into the disc playback is now, ms (0 at the start; a player who arrives later joins there).
    pub at_ms: u32,
    pub title: String,
}

/// A message the server sends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToClient {
    Hello(Hello),
    Result { hash: Hash, code: Code, offset: u32 },
    Chunk { hash: Hash, total: u32, offset: u32, data: Vec<u8> },
    Missing(Hash),
    Removed(Hash),
    /// Files that were removed, each with the file to show instead when there is one (v2).
    Revoked(Vec<(Hash, Option<Hash>)>),
    /// A removed file is back (v2).
    Restored(Hash),
    PlayDisc(PlayDisc),
    StopDisc { x: i32, y: i32, z: i32 },
    AddCustomPainting(AddPainting),
    /// A page of the player's own files (v3): `more` says another page follows.
    MyList { more: bool, rows: Vec<MyRow> },
    /// The answer to a `DeleteMine` / `RestoreMine` (v3).
    MineResult { hash: Hash, restore: bool, code: Code },
    /// Open the "My Art" screen (v3, `/art mine`).
    OpenMine,
}

fn put_title(w: &mut Writer, t: &str) -> Result<(), ArtError> {
    if t.len() > MAX_TITLE_BYTES {
        return Err(ArtError::Text);
    }
    w.u8(t.len() as u8);
    w.bytes(t.as_bytes());
    Ok(())
}

/// A flags byte that holds only bit 0 (a transparent painting): 0 or 1, anything else is malformed.
fn flag(b: u8) -> Result<bool, ArtError> {
    match b {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(ArtError::Value),
    }
}

fn put_meta(w: &mut Writer, m: Meta) {
    match m {
        Meta::Painting { w: bw, h, px } => {
            w.u8(0);
            w.u8(bw);
            w.u8(h);
            w.u8(px);
        }
        Meta::Disc { seconds, signal } => {
            w.u8(1);
            w.u16(seconds);
            w.u8(signal);
        }
    }
}

fn get_meta(r: &mut Reader<'_>) -> Result<Meta, ArtError> {
    Ok(match r.u8()? {
        0 => Meta::Painting { w: r.u8()?, h: r.u8()?, px: r.u8()? },
        1 => Meta::Disc { seconds: r.u16()?, signal: r.u8()? },
        _ => return Err(ArtError::Value),
    })
}

fn get_title(r: &mut Reader<'_>) -> Result<String, ArtError> {
    let n = r.u8()? as usize;
    if n > MAX_TITLE_BYTES {
        return Err(ArtError::Text);
    }
    Ok(std::str::from_utf8(r.take(n)?).map_err(|_| ArtError::Text)?.to_string())
}

struct Writer(Vec<u8>);

impl Writer {
    fn new(kind: u8) -> Writer {
        Writer(vec![VERSION, kind])
    }
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn bytes(&mut self, v: &[u8]) {
        self.0.extend_from_slice(v);
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], ArtError> {
        if self.0.len() < n {
            return Err(ArtError::Length);
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn u8(&mut self) -> Result<u8, ArtError> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, ArtError> {
        Ok(u16::from_be_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, ArtError> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, ArtError> {
        Ok(u64::from_be_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn i32(&mut self) -> Result<i32, ArtError> {
        Ok(i32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn hash(&mut self) -> Result<Hash, ArtError> {
        Ok(self.take(32)?.try_into().unwrap())
    }
    fn end(&self) -> Result<(), ArtError> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(ArtError::Length)
        }
    }
}

fn open(data: &[u8]) -> Result<(u8, Reader<'_>), ArtError> {
    if data.len() > MAX_PAYLOAD {
        return Err(ArtError::TooBig);
    }
    let mut r = Reader(data);
    if r.u8()? != VERSION {
        return Err(ArtError::Version);
    }
    let kind = r.u8()?;
    Ok((kind, r))
}

impl ToServer {
    /// The payload of the message. Fails (a bug of the caller) for a chunk over [`CHUNK`], a title over [`MAX_TITLE_BYTES`] or a `Want` of 0 or more than
    /// [`MAX_WANT`] files.
    pub fn encode(&self) -> Result<Vec<u8>, ArtError> {
        Ok(match self {
            ToServer::Begin(b) => {
                if b.title.len() > MAX_TITLE_BYTES {
                    return Err(ArtError::Text);
                }
                let mut w = Writer::new(K_BEGIN);
                w.bytes(&b.hash);
                w.u32(b.total);
                w.u8(b.window);
                match b.meta {
                    Meta::Painting { w: bw, h, px } => {
                        w.u8(0);
                        w.u8(bw);
                        w.u8(h);
                        w.u8(px);
                    }
                    Meta::Disc { seconds, signal } => {
                        w.u8(1);
                        w.u16(seconds);
                        w.u8(signal);
                    }
                }
                w.u8(b.title.len() as u8);
                w.bytes(b.title.as_bytes());
                w.0
            }
            ToServer::Chunk { hash, offset, data } => {
                if data.len() > CHUNK {
                    return Err(ArtError::TooBig);
                }
                let mut w = Writer::new(K_UPLOAD_CHUNK);
                w.bytes(hash);
                w.u32(*offset);
                w.u16(data.len() as u16);
                w.bytes(data);
                w.0
            }
            ToServer::Want(list) => {
                if list.is_empty() || list.len() > MAX_WANT {
                    return Err(ArtError::Value);
                }
                let mut w = Writer::new(K_WANT);
                w.u8(list.len() as u8);
                for (h, off) in list {
                    w.bytes(h);
                    w.u32(*off);
                }
                w.0
            }
            ToServer::WriteDisc { window, hash, signal, look, title } => {
                let mut w = Writer::new(K_WRITE_DISC);
                w.u8(*window);
                w.bytes(hash);
                w.u8(*signal);
                w.u8(look.pattern);
                w.u8(look.color_a);
                w.u8(look.color_b);
                put_title(&mut w, title)?;
                w.0
            }
            ToServer::WritePainting { window, hash, w: bw, h, clear, title } => {
                let mut w = Writer::new(K_WRITE_PAINTING);
                w.u8(*window);
                w.bytes(hash);
                w.u8(*bw);
                w.u8(*h);
                w.u8(u8::from(*clear));
                put_title(&mut w, title)?;
                w.0
            }
            ToServer::ListMine => Writer::new(K_LIST_MINE).0,
            ToServer::DeleteMine(h) => {
                let mut w = Writer::new(K_DELETE_MINE);
                w.bytes(h);
                w.0
            }
            ToServer::RestoreMine(h) => {
                let mut w = Writer::new(K_RESTORE_MINE);
                w.bytes(h);
                w.0
            }
        })
    }

    /// The message of a client's payload; any malformed payload is an error (never a panic).
    pub fn decode(data: &[u8]) -> Result<ToServer, ArtError> {
        let (kind, mut r) = open(data)?;
        let msg = match kind {
            K_BEGIN => {
                let hash = r.hash()?;
                let total = r.u32()?;
                let window = r.u8()?;
                let meta = match r.u8()? {
                    0 => Meta::Painting { w: r.u8()?, h: r.u8()?, px: r.u8()? },
                    1 => Meta::Disc { seconds: r.u16()?, signal: r.u8()? },
                    _ => return Err(ArtError::Value),
                };
                let n = r.u8()? as usize;
                if n > MAX_TITLE_BYTES {
                    return Err(ArtError::Text);
                }
                let title = std::str::from_utf8(r.take(n)?).map_err(|_| ArtError::Text)?.to_string();
                ToServer::Begin(Begin { hash, total, window, meta, title })
            }
            K_UPLOAD_CHUNK => {
                let hash = r.hash()?;
                let offset = r.u32()?;
                let n = r.u16()? as usize;
                if n > CHUNK {
                    return Err(ArtError::TooBig);
                }
                ToServer::Chunk { hash, offset, data: r.take(n)?.to_vec() }
            }
            K_WANT => {
                let n = r.u8()? as usize;
                if n == 0 || n > MAX_WANT {
                    return Err(ArtError::Value);
                }
                let mut list = Vec::with_capacity(n);
                for _ in 0..n {
                    list.push((r.hash()?, r.u32()?));
                }
                ToServer::Want(list)
            }
            K_WRITE_DISC => {
                let window = r.u8()?;
                let hash = r.hash()?;
                let signal = r.u8()?;
                let look = DiscLook::new(r.u8()? as i32, r.u8()? as i32, r.u8()? as i32);
                ToServer::WriteDisc { window, hash, signal, look, title: get_title(&mut r)? }
            }
            K_WRITE_PAINTING => {
                let window = r.u8()?;
                let hash = r.hash()?;
                let (w, h) = (r.u8()?, r.u8()?);
                let clear = flag(r.u8()?)?;
                ToServer::WritePainting { window, hash, w, h, clear, title: get_title(&mut r)? }
            }
            K_LIST_MINE => ToServer::ListMine,
            K_DELETE_MINE => ToServer::DeleteMine(r.hash()?),
            K_RESTORE_MINE => ToServer::RestoreMine(r.hash()?),
            _ => return Err(ArtError::Kind),
        };
        r.end()?;
        Ok(msg)
    }
}

impl ToClient {
    /// The payload of the message. Fails (a bug of the caller) for a chunk over [`CHUNK`].
    pub fn encode(&self) -> Result<Vec<u8>, ArtError> {
        Ok(match self {
            ToClient::Hello(h) => {
                let mut w = Writer::new(K_HELLO);
                w.u8(h.enabled as u8 | (h.may_upload as u8) << 1);
                w.u8(h.max_px);
                w.u16(h.max_disc_secs);
                w.u32(h.max_painting_bytes);
                w.u32(h.max_disc_bytes);
                w.u64(h.quota_bytes);
                w.u64(h.used_bytes);
                w.u16(h.rate_kbps);
                w.u8(h.fetch_timeout_secs);
                for k in [&h.usage.paintings, &h.usage.discs] {
                    w.u32(k.count);
                    w.u32(k.count_limit);
                    w.u64(k.bytes);
                    w.u64(k.bytes_limit);
                }
                w.u64(h.usage.store_bytes);
                w.u64(h.usage.store_cap);
                w.u16(h.usage.trash_days);
                match h.painting_fallback {
                    PaintingFallback::Canvas => w.u8(0),
                    PaintingFallback::Placeholder => w.u8(1),
                    PaintingFallback::Vanilla => w.u8(2),
                    PaintingFallback::Image(hash) => {
                        w.u8(3);
                        w.bytes(&hash);
                    }
                }
                match h.disc_fallback {
                    DiscFallback::Silent => w.u8(0),
                    DiscFallback::Record(i) => {
                        w.u8(1);
                        w.u8(i);
                    }
                    DiscFallback::Sound(hash) => {
                        w.u8(2);
                        w.bytes(&hash);
                    }
                }
                w.0
            }
            ToClient::Result { hash, code, offset } => {
                let mut w = Writer::new(K_RESULT);
                w.bytes(hash);
                w.u8(*code as u8);
                w.u32(*offset);
                w.0
            }
            ToClient::Chunk { hash, total, offset, data } => {
                if data.len() > CHUNK {
                    return Err(ArtError::TooBig);
                }
                let mut w = Writer::new(K_CHUNK);
                w.bytes(hash);
                w.u32(*total);
                w.u32(*offset);
                w.u16(data.len() as u16);
                w.bytes(data);
                w.0
            }
            ToClient::Missing(h) => {
                let mut w = Writer::new(K_MISSING);
                w.bytes(h);
                w.0
            }
            ToClient::Removed(h) => {
                let mut w = Writer::new(K_REMOVED);
                w.bytes(h);
                w.0
            }
            ToClient::Revoked(list) => {
                if list.is_empty() || list.len() > MAX_REVOKED {
                    return Err(ArtError::Value);
                }
                let mut w = Writer::new(K_REVOKED);
                w.u8(list.len() as u8);
                for (hash, instead) in list {
                    w.bytes(hash);
                    match instead {
                        None => w.u8(0),
                        Some(i) => {
                            w.u8(1);
                            w.bytes(i);
                        }
                    }
                }
                w.0
            }
            ToClient::Restored(h) => {
                let mut w = Writer::new(K_RESTORED);
                w.bytes(h);
                w.0
            }
            ToClient::PlayDisc(p) => {
                let mut w = Writer::new(K_PLAY_DISC);
                w.u32(p.x as u32);
                w.u32(p.y as u32);
                w.u32(p.z as u32);
                w.bytes(&p.hash);
                w.u16(p.seconds);
                w.u32(p.at_ms);
                put_title(&mut w, &p.title)?;
                w.0
            }
            ToClient::StopDisc { x, y, z } => {
                let mut w = Writer::new(K_STOP_DISC);
                w.u32(*x as u32);
                w.u32(*y as u32);
                w.u32(*z as u32);
                w.0
            }
            ToClient::AddCustomPainting(p) => {
                let mut w = Writer::new(K_ADD_CUSTOM_PAINTING);
                w.u32(p.id as u32);
                w.u32(p.x as u32);
                w.u32(p.y as u32);
                w.u32(p.z as u32);
                w.u8(p.facing);
                w.u8(p.w);
                w.u8(p.h);
                w.u8(u8::from(p.clear));
                w.bytes(&p.hash);
                w.0
            }
            ToClient::MyList { more, rows } => {
                if rows.len() > MAX_MY_ROWS {
                    return Err(ArtError::Value);
                }
                let mut w = Writer::new(K_MY_LIST);
                w.u8(u8::from(*more));
                w.u8(rows.len() as u8);
                for r in rows {
                    w.bytes(&r.hash);
                    put_meta(&mut w, r.meta);
                    w.u32(r.bytes);
                    w.u64(r.created);
                    w.u8(u8::from(r.shared) | u8::from(r.trashed) << 1);
                    w.u16(r.days_left);
                    w.u32(r.uses);
                    put_title(&mut w, &r.title)?;
                }
                w.0
            }
            ToClient::MineResult { hash, restore, code } => {
                let mut w = Writer::new(K_MINE_RESULT);
                w.bytes(hash);
                w.u8(u8::from(*restore));
                w.u8(*code as u8);
                w.0
            }
            ToClient::OpenMine => Writer::new(K_OPEN_MINE).0,
        })
    }

    /// The message of a server's payload; any malformed payload is an error (never a panic).
    pub fn decode(data: &[u8]) -> Result<ToClient, ArtError> {
        let (kind, mut r) = open(data)?;
        let msg = match kind {
            K_HELLO => {
                let flags = r.u8()?;
                if flags & !3 != 0 {
                    return Err(ArtError::Value);
                }
                ToClient::Hello(Hello {
                    enabled: flags & 1 != 0,
                    may_upload: flags & 2 != 0,
                    max_px: r.u8()?,
                    max_disc_secs: r.u16()?,
                    max_painting_bytes: r.u32()?,
                    max_disc_bytes: r.u32()?,
                    quota_bytes: r.u64()?,
                    used_bytes: r.u64()?,
                    rate_kbps: r.u16()?,
                    fetch_timeout_secs: r.u8()?,
                    usage: {
                        let kind = |r: &mut Reader<'_>| -> Result<KindUsage, ArtError> { Ok(KindUsage { count: r.u32()?, count_limit: r.u32()?, bytes: r.u64()?, bytes_limit: r.u64()? }) };
                        let paintings = kind(&mut r)?;
                        let discs = kind(&mut r)?;
                        ArtUsage { paintings, discs, store_bytes: r.u64()?, store_cap: r.u64()?, trash_days: r.u16()? }
                    },
                    painting_fallback: match r.u8()? {
                        0 => PaintingFallback::Canvas,
                        1 => PaintingFallback::Placeholder,
                        2 => PaintingFallback::Vanilla,
                        3 => PaintingFallback::Image(r.hash()?),
                        _ => return Err(ArtError::Value),
                    },
                    disc_fallback: match r.u8()? {
                        0 => DiscFallback::Silent,
                        1 => {
                            let i = r.u8()?;
                            if i as usize >= RECORDS.len() {
                                return Err(ArtError::Value);
                            }
                            DiscFallback::Record(i)
                        }
                        2 => DiscFallback::Sound(r.hash()?),
                        _ => return Err(ArtError::Value),
                    },
                })
            }
            K_RESULT => {
                let hash = r.hash()?;
                let code = Code::from_u8(r.u8()?).ok_or(ArtError::Value)?;
                ToClient::Result { hash, code, offset: r.u32()? }
            }
            K_CHUNK => {
                let hash = r.hash()?;
                let total = r.u32()?;
                let offset = r.u32()?;
                let n = r.u16()? as usize;
                if n > CHUNK {
                    return Err(ArtError::TooBig);
                }
                let data = r.take(n)?.to_vec();
                if offset as u64 + n as u64 > total as u64 {
                    return Err(ArtError::Value);
                }
                ToClient::Chunk { hash, total, offset, data }
            }
            K_MISSING => ToClient::Missing(r.hash()?),
            K_REMOVED => ToClient::Removed(r.hash()?),
            K_REVOKED => {
                let n = r.u8()? as usize;
                if n == 0 || n > MAX_REVOKED {
                    return Err(ArtError::Value);
                }
                let mut list = Vec::with_capacity(n);
                for _ in 0..n {
                    let hash = r.hash()?;
                    let instead = match r.u8()? {
                        0 => None,
                        1 => Some(r.hash()?),
                        _ => return Err(ArtError::Value),
                    };
                    list.push((hash, instead));
                }
                ToClient::Revoked(list)
            }
            K_RESTORED => ToClient::Restored(r.hash()?),
            K_PLAY_DISC => {
                let (x, y, z) = (r.i32()?, r.i32()?, r.i32()?);
                let hash = r.hash()?;
                let seconds = r.u16()?;
                let at_ms = r.u32()?;
                ToClient::PlayDisc(PlayDisc { x, y, z, hash, seconds, at_ms, title: get_title(&mut r)? })
            }
            K_STOP_DISC => ToClient::StopDisc { x: r.i32()?, y: r.i32()?, z: r.i32()? },
            K_ADD_CUSTOM_PAINTING => {
                let (id, x, y, z) = (r.i32()?, r.i32()?, r.i32()?, r.i32()?);
                let (facing, w, h) = (r.u8()?, r.u8()?, r.u8()?);
                if facing > 3 {
                    return Err(ArtError::Value);
                }
                let clear = flag(r.u8()?)?;
                ToClient::AddCustomPainting(AddPainting { id, x, y, z, facing, w, h, clear, hash: r.hash()? })
            }
            K_MY_LIST => {
                let more = flag(r.u8()?)?;
                let n = r.u8()? as usize;
                if n > MAX_MY_ROWS {
                    return Err(ArtError::Value);
                }
                let mut rows = Vec::with_capacity(n);
                for _ in 0..n {
                    let hash = r.hash()?;
                    let meta = get_meta(&mut r)?;
                    let bytes = r.u32()?;
                    let created = r.u64()?;
                    let flags = r.u8()?;
                    if flags & !3 != 0 {
                        return Err(ArtError::Value);
                    }
                    let days_left = r.u16()?;
                    let uses = r.u32()?;
                    rows.push(MyRow { hash, meta, bytes, created, shared: flags & 1 != 0, trashed: flags & 2 != 0, days_left, uses, title: get_title(&mut r)? });
                }
                ToClient::MyList { more, rows }
            }
            K_MINE_RESULT => {
                let hash = r.hash()?;
                let restore = flag(r.u8()?)?;
                ToClient::MineResult { hash, restore, code: Code::from_u8(r.u8()?).ok_or(ArtError::Value)? }
            }
            K_OPEN_MINE => ToClient::OpenMine,
            _ => return Err(ArtError::Kind),
        };
        r.end()?;
        Ok(msg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(n: u8) -> Hash {
        [n; 32]
    }

    fn hello() -> Hello {
        Hello { enabled: true, may_upload: true, max_px: 64, max_disc_secs: 360, max_painting_bytes: 1 << 20, max_disc_bytes: 12 << 20, quota_bytes: 64 << 20, used_bytes: 1234, rate_kbps: 512, ..Hello::disabled() }
    }

    fn usage() -> ArtUsage {
        ArtUsage {
            paintings: KindUsage { count: 12, count_limit: 100, bytes: 3_200_000, bytes_limit: 32 << 20 },
            discs: KindUsage { count: 2, count_limit: 20, bytes: 9_800_000, bytes_limit: 128 << 20 },
            store_bytes: 1 << 30,
            store_cap: 2048 << 20,
            trash_days: 30,
        }
    }

    fn row(n: u8, trashed: bool) -> MyRow {
        MyRow {
            hash: h(n),
            meta: if n.is_multiple_of(2) { Meta::Painting { w: 3, h: 2, px: 16 } } else { Meta::Disc { seconds: 61, signal: 7 } },
            bytes: 12_345 + n as u32,
            created: 1_800_000_000 + n as u64,
            shared: n.is_multiple_of(5),
            trashed,
            days_left: if trashed { 12 } else { 0 },
            uses: if n.is_multiple_of(4) { 3 } else { USES_UNKNOWN },
            title: "Sunset \u{e9}".repeat(1 + n as usize % 3),
        }
    }

    fn begin() -> Begin {
        Begin { hash: h(3), total: 5000, window: 13, meta: Meta::Painting { w: 4, h: 3, px: 64 }, title: "Sunset \u{e9}".to_string() }
    }

    #[test]
    fn the_channel_name_fits_packet_250() {
        const { assert!(CHANNEL.len() <= 20 && REGISTER.len() <= 20) };
        const { assert!(CHUNK + 64 < MAX_PAYLOAD && MAX_PAYLOAD < 32767) };
    }

    #[test]
    fn every_client_message_round_trips() {
        let all = [
            ToServer::Begin(begin()),
            ToServer::Begin(Begin { meta: Meta::Disc { seconds: 360, signal: 15 }, title: String::new(), ..begin() }),
            ToServer::Chunk { hash: h(4), offset: 60_000, data: vec![7; CHUNK] },
            ToServer::Chunk { hash: h(4), offset: 0, data: Vec::new() },
            ToServer::Want(vec![(h(1), 0), (h(2), 29_999)]),
            ToServer::Want((0..MAX_WANT as u8).map(|i| (h(i), i as u32)).collect()),
            ToServer::WriteDisc { window: 7, hash: h(9), signal: 15, look: DiscLook { pattern: 4, color_a: 0, color_b: 15 }, title: "Song \u{e9}".into() },
            ToServer::WriteDisc { window: 100, hash: h(9), signal: 1, look: DiscLook::default(), title: String::new() },
            ToServer::WritePainting { window: 13, hash: h(3), w: 4, h: 3, clear: true, title: "Sunset \u{e9}".into() },
            ToServer::ListMine,
            ToServer::DeleteMine(h(5)),
            ToServer::RestoreMine(h(6)),
        ];
        for m in all {
            let d = m.encode().unwrap();
            assert!(d.len() <= MAX_PAYLOAD);
            assert_eq!(ToServer::decode(&d).unwrap(), m);
        }
    }

    #[test]
    fn every_server_message_round_trips() {
        let all = [
            ToClient::Hello(hello()),
            ToClient::Hello(Hello::disabled()),
            ToClient::Hello(Hello { may_upload: false, quota_bytes: u64::MAX, ..hello() }),
            ToClient::Hello(Hello { fetch_timeout_secs: 0, painting_fallback: PaintingFallback::Image(h(9)), disc_fallback: DiscFallback::Sound(h(8)), ..hello() }),
            ToClient::Hello(Hello { fetch_timeout_secs: 255, painting_fallback: PaintingFallback::Vanilla, disc_fallback: DiscFallback::Record(11), ..hello() }),
            ToClient::Hello(Hello { painting_fallback: PaintingFallback::Placeholder, ..hello() }),
            ToClient::Hello(Hello { usage: usage(), ..hello() }),
            ToClient::Hello(Hello { usage: ArtUsage { paintings: KindUsage { count: 0, count_limit: u32::MAX, bytes: 0, bytes_limit: u64::MAX }, store_cap: u64::MAX, ..usage() }, ..hello() }),
            ToClient::MyList { more: false, rows: Vec::new() },
            ToClient::MyList { more: true, rows: vec![row(1, false), row(2, true)] },
            ToClient::MyList { more: false, rows: (0..MAX_MY_ROWS as u8).map(|i| row(i, i.is_multiple_of(3))).collect() },
            ToClient::MineResult { hash: h(4), restore: false, code: Code::Ok },
            ToClient::MineResult { hash: h(4), restore: true, code: Code::ServerFull },
            ToClient::OpenMine,
            ToClient::Revoked(vec![(h(1), None)]),
            ToClient::Revoked(vec![(h(1), Some(h(2))), (h(3), None)]),
            ToClient::Revoked((0..MAX_REVOKED as u8).map(|i| (h(i), (i % 2 == 0).then(|| h(i + 100)))).collect()),
            ToClient::Restored(h(6)),
            ToClient::Result { hash: h(5), code: Code::Continue, offset: 90_000 },
            ToClient::Result { hash: h(5), code: Code::Mismatch, offset: 0 },
            ToClient::Chunk { hash: h(6), total: 70_000, offset: 30_000, data: vec![1; CHUNK] },
            ToClient::Missing(h(7)),
            ToClient::Removed(h(8)),
            ToClient::PlayDisc(PlayDisc { x: -30_000_000, y: 300, z: 12, hash: h(9), seconds: 360, at_ms: 359_999, title: "Night \u{e9}".into() }),
            ToClient::PlayDisc(PlayDisc { x: 1, y: -64, z: -1, hash: h(1), seconds: 1, at_ms: 0, title: String::new() }),
            ToClient::StopDisc { x: -5, y: 70, z: 29_999_999 },
            ToClient::AddCustomPainting(AddPainting { id: 1_000_000, x: -30_000_000, y: 255, z: 5, facing: 3, w: 3, h: 2, clear: true, hash: h(4) }),
        ];
        for m in all {
            let d = m.encode().unwrap();
            assert_eq!(ToClient::decode(&d).unwrap(), m);
        }
        for code in 0..=10u8 {
            assert_eq!(Code::from_u8(code).unwrap() as u8, code);
        }
        assert_eq!(Code::from_u8(10), Some(Code::ServerFull));
        assert!(Code::from_u8(11).is_none());
    }

    #[test]
    fn the_encoder_refuses_what_the_decoder_would() {
        assert_eq!(ToServer::Chunk { hash: h(1), offset: 0, data: vec![0; CHUNK + 1] }.encode(), Err(ArtError::TooBig));
        assert_eq!(ToServer::Want(Vec::new()).encode(), Err(ArtError::Value));
        assert_eq!(ToServer::Want(vec![(h(1), 0); MAX_WANT + 1]).encode(), Err(ArtError::Value));
        assert_eq!(ToServer::Begin(Begin { title: "x".repeat(MAX_TITLE_BYTES + 1), ..begin() }).encode(), Err(ArtError::Text));
        assert_eq!(ToClient::Chunk { hash: h(1), total: 1 << 20, offset: 0, data: vec![0; CHUNK + 1] }.encode(), Err(ArtError::TooBig));
    }

    #[test]
    fn malformed_payloads_are_errors_not_panics() {
        assert_eq!(ToServer::decode(&[]), Err(ArtError::Length));
        assert_eq!(ToServer::decode(&[VERSION]), Err(ArtError::Length));
        assert_eq!(ToServer::decode(&[VERSION + 1, K_WANT]), Err(ArtError::Version));
        assert_eq!(ToServer::decode(&[VERSION, 99]), Err(ArtError::Kind));
        assert_eq!(ToClient::decode(&[VERSION, K_BEGIN]), Err(ArtError::Kind), "a client message is not a server message");
        assert_eq!(ToServer::decode(&[VERSION, K_HELLO]), Err(ArtError::Kind));
        assert_eq!(ToServer::decode(&vec![0; MAX_PAYLOAD + 1]), Err(ArtError::TooBig));
        // every truncation of every message is refused
        let msgs = [
            ToServer::Begin(begin()).encode().unwrap(),
            ToServer::Chunk { hash: h(4), offset: 8, data: vec![1; 40] }.encode().unwrap(),
            ToServer::Want(vec![(h(1), 5), (h(2), 6)]).encode().unwrap(),
        ];
        for m in &msgs {
            for cut in 0..m.len() {
                assert!(ToServer::decode(&m[..cut]).is_err(), "cut at {cut} of {}", m[1]);
            }
            let mut long = m.clone();
            long.push(0);
            assert_eq!(ToServer::decode(&long), Err(ArtError::Length), "one byte too many");
        }
        let hello_bytes = ToClient::Hello(hello()).encode().unwrap();
        for cut in 0..hello_bytes.len() {
            assert!(ToClient::decode(&hello_bytes[..cut]).is_err());
        }
        // the disc messages (A5/A6): every cut, one byte too many, a title too long or not UTF-8
        let play = ToClient::PlayDisc(PlayDisc { x: 1, y: 2, z: 3, hash: h(2), seconds: 10, at_ms: 5, title: "ab".into() }).encode().unwrap();
        for m in [play.clone(), ToClient::StopDisc { x: 1, y: 2, z: 3 }.encode().unwrap()] {
            for cut in 0..m.len() {
                assert!(ToClient::decode(&m[..cut]).is_err());
            }
            let mut long = m.clone();
            long.push(0);
            assert_eq!(ToClient::decode(&long), Err(ArtError::Length));
        }
        // the painting messages
        let add = ToClient::AddCustomPainting(AddPainting { id: 5, x: 1, y: 2, z: 3, facing: 1, w: 4, h: 3, clear: false, hash: h(2) }).encode().unwrap();
        let wp = ToServer::WritePainting { window: 13, hash: h(2), w: 2, h: 1, clear: false, title: "ab".into() }.encode().unwrap();
        for cut in 0..add.len() {
            assert!(ToClient::decode(&add[..cut]).is_err());
        }
        for cut in 0..wp.len() {
            assert!(ToServer::decode(&wp[..cut]).is_err());
        }
        let mut long = add.clone();
        long.push(0);
        assert_eq!(ToClient::decode(&long), Err(ArtError::Length));
        let mut bad_facing = add.clone();
        bad_facing[2 + 16] = 4;
        assert_eq!(ToClient::decode(&bad_facing), Err(ArtError::Value), "a facing past 3");
        let mut bad_flags = add.clone();
        bad_flags[2 + 16 + 3] = 2;
        assert_eq!(ToClient::decode(&bad_flags), Err(ArtError::Value), "flag bits other than 0");
        assert_eq!(ToServer::WritePainting { window: 1, hash: h(2), w: 1, h: 1, clear: false, title: "x".repeat(MAX_TITLE_BYTES + 1) }.encode(), Err(ArtError::Text));
        let write = ToServer::WriteDisc { window: 1, hash: h(2), signal: 3, look: DiscLook::default(), title: "ab".into() }.encode().unwrap();
        for cut in 0..write.len() {
            assert!(ToServer::decode(&write[..cut]).is_err());
        }
        // the look is clamped on the way in: pattern 200, colours 99 / 16
        let wild = ToServer::WriteDisc { window: 1, hash: h(2), signal: 3, look: DiscLook { pattern: 200, color_a: 99, color_b: 16 }, title: "ab".into() }.encode().unwrap();
        assert_eq!(
            ToServer::decode(&wild),
            Ok(ToServer::WriteDisc { window: 1, hash: h(2), signal: 3, look: DiscLook { pattern: mc_core::custom_art::tag::DISC_PATTERNS - 1, color_a: 15, color_b: 15 }, title: "ab".into() })
        );
        let mut bad = write.clone();
        let n = bad.len();
        bad[n - 1] = 0xff;
        assert_eq!(ToServer::decode(&bad), Err(ArtError::Text));
        assert_eq!(ToServer::WriteDisc { window: 1, hash: h(2), signal: 3, look: DiscLook::default(), title: "x".repeat(MAX_TITLE_BYTES + 1) }.encode(), Err(ArtError::Text));
        let mut huge = play.clone();
        let t = huge.len() - 3;
        huge[t] = 200;
        assert_eq!(ToClient::decode(&huge), Err(ArtError::Text));
        // a length that lies
        let mut c = ToServer::Chunk { hash: h(4), offset: 0, data: vec![1; 10] }.encode().unwrap();
        let len_at = 2 + 32 + 4;
        c[len_at..len_at + 2].copy_from_slice(&40_000u16.to_be_bytes());
        assert_eq!(ToServer::decode(&c), Err(ArtError::TooBig));
        c[len_at..len_at + 2].copy_from_slice(&11u16.to_be_bytes());
        assert_eq!(ToServer::decode(&c), Err(ArtError::Length));
        // a want of 0 or 17 files; an unknown meta, a bad code, a chunk that ends past its total, bad hello flags, a title that is not UTF-8
        assert_eq!(ToServer::decode(&[VERSION, K_WANT, 0]), Err(ArtError::Value));
        assert_eq!(ToServer::decode(&[VERSION, K_WANT, 17]), Err(ArtError::Value));
        let mut b = ToServer::Begin(begin()).encode().unwrap();
        b[2 + 32 + 4 + 1] = 9;
        assert_eq!(ToServer::decode(&b), Err(ArtError::Value));
        let mut r = ToClient::Result { hash: h(1), code: Code::Ok, offset: 0 }.encode().unwrap();
        r[2 + 32] = 200;
        assert_eq!(ToClient::decode(&r), Err(ArtError::Value));
        assert_eq!(ToClient::decode(&ToClient::Chunk { hash: h(1), total: 10, offset: 5, data: vec![0; 6] }.encode().unwrap()), Err(ArtError::Value));
        let mut hb = hello_bytes.clone();
        hb[2] = 0x80;
        assert_eq!(ToClient::decode(&hb), Err(ArtError::Value));
        let mut t = ToServer::Begin(Begin { title: "ab".into(), ..begin() }).encode().unwrap();
        let n = t.len();
        t[n - 1] = 0xff;
        t[n - 2] = 0xfe;
        assert_eq!(ToServer::decode(&t), Err(ArtError::Text));
    }

    #[test]
    fn the_v3_messages_refuse_every_cut_and_bad_value() {
        for m in [
            ToClient::MyList { more: true, rows: vec![row(1, false), row(2, true)] }.encode().unwrap(),
            ToClient::MineResult { hash: h(4), restore: true, code: Code::Quota }.encode().unwrap(),
            ToClient::Hello(Hello { usage: usage(), ..hello() }).encode().unwrap(),
        ] {
            for cut in 0..m.len() {
                assert!(ToClient::decode(&m[..cut]).is_err(), "cut at {cut} of kind {}", m[1]);
            }
            let mut long = m.clone();
            long.push(0);
            assert_eq!(ToClient::decode(&long), Err(ArtError::Length));
        }
        for m in [ToServer::DeleteMine(h(1)).encode().unwrap(), ToServer::RestoreMine(h(1)).encode().unwrap(), ToServer::ListMine.encode().unwrap()] {
            for cut in 0..m.len() {
                assert!(ToServer::decode(&m[..cut]).is_err());
            }
            let mut long = m.clone();
            long.push(0);
            assert_eq!(ToServer::decode(&long), Err(ArtError::Length));
        }
        assert_eq!(ToClient::decode(&ToClient::OpenMine.encode().unwrap()), Ok(ToClient::OpenMine));
        let mut long = ToClient::OpenMine.encode().unwrap();
        long.push(0);
        assert_eq!(ToClient::decode(&long), Err(ArtError::Length));
        // too many rows, a bad `more`, bad row flags, an unknown meta, a title too long, a bad action or code
        assert_eq!(ToClient::MyList { more: false, rows: vec![row(1, false); MAX_MY_ROWS + 1] }.encode(), Err(ArtError::Value));
        assert_eq!(ToClient::decode(&[VERSION, K_MY_LIST, 0, (MAX_MY_ROWS + 1) as u8]), Err(ArtError::Value));
        assert_eq!(ToClient::decode(&[VERSION, K_MY_LIST, 2, 0]), Err(ArtError::Value));
        let ok = ToClient::MyList { more: false, rows: vec![row(2, false)] }.encode().unwrap();
        let mut b = ok.clone();
        b[4 + 32 + 4 + 4 + 8] = 4;
        assert_eq!(ToClient::decode(&b), Err(ArtError::Value), "row flags past bit 1");
        let mut b = ok.clone();
        b[4 + 32] = 2;
        assert_eq!(ToClient::decode(&b), Err(ArtError::Value), "unknown meta");
        assert_eq!(ToClient::MyList { more: false, rows: vec![MyRow { title: "x".repeat(MAX_TITLE_BYTES + 1), ..row(1, false) }] }.encode(), Err(ArtError::Text));
        let mut r = ToClient::MineResult { hash: h(1), restore: false, code: Code::Ok }.encode().unwrap();
        r[2 + 32] = 2;
        assert_eq!(ToClient::decode(&r), Err(ArtError::Value));
        let mut r = ToClient::MineResult { hash: h(1), restore: false, code: Code::Ok }.encode().unwrap();
        r[2 + 33] = 200;
        assert_eq!(ToClient::decode(&r), Err(ArtError::Value));
        // a client message is no server message and the other way round
        assert_eq!(ToClient::decode(&ToServer::ListMine.encode().unwrap()), Err(ArtError::Kind));
        assert_eq!(ToServer::decode(&ToClient::OpenMine.encode().unwrap()), Err(ArtError::Kind));
        // the largest page fits a payload
        let page = ToClient::MyList { more: true, rows: (0..MAX_MY_ROWS as u8).map(|i| MyRow { title: "\u{20ac}".repeat(32), ..row(i, true) }).collect() }.encode().unwrap();
        assert!(page.len() <= MAX_PAYLOAD, "{}", page.len());
    }

    #[test]
    fn the_v2_messages_refuse_every_cut_and_bad_value() {
        for m in [
            ToClient::Revoked(vec![(h(1), Some(h(2))), (h(3), None)]).encode().unwrap(),
            ToClient::Restored(h(4)).encode().unwrap(),
            ToClient::Hello(Hello { painting_fallback: PaintingFallback::Image(h(9)), disc_fallback: DiscFallback::Sound(h(8)), ..hello() }).encode().unwrap(),
        ] {
            for cut in 0..m.len() {
                assert!(ToClient::decode(&m[..cut]).is_err(), "cut at {cut} of kind {}", m[1]);
            }
            let mut long = m.clone();
            long.push(0);
            assert_eq!(ToClient::decode(&long), Err(ArtError::Length));
        }
        assert_eq!(ToClient::Revoked(Vec::new()).encode(), Err(ArtError::Value));
        assert_eq!(ToClient::Revoked(vec![(h(1), None); MAX_REVOKED + 1]).encode(), Err(ArtError::Value));
        assert_eq!(ToClient::decode(&[VERSION, K_REVOKED, 0]), Err(ArtError::Value));
        assert_eq!(ToClient::decode(&[VERSION, K_REVOKED, (MAX_REVOKED + 1) as u8]), Err(ArtError::Value));
        let mut bad = ToClient::Revoked(vec![(h(1), None)]).encode().unwrap();
        bad[2 + 1 + 32] = 2;
        assert_eq!(ToClient::decode(&bad), Err(ArtError::Value), "the instead flag is 0 or 1");
        // a hello with an unknown painting mode, an unknown disc mode, a record that does not exist
        let ok = ToClient::Hello(hello()).encode().unwrap();
        let n = ok.len();
        let mut b = ok.clone();
        b[n - 2] = 4;
        assert_eq!(ToClient::decode(&b), Err(ArtError::Value));
        let mut b = ok.clone();
        b[n - 1] = 3;
        assert_eq!(ToClient::decode(&b), Err(ArtError::Value));
        let mut b = ok;
        b[n - 1] = 1;
        b.push(RECORDS.len() as u8);
        assert_eq!(ToClient::decode(&b), Err(ArtError::Value), "record {} of {}", RECORDS.len(), RECORDS.len());
    }

    /// A peer of an older version of the channel (a build before ART-MANAGE M3 / M2): its messages and ours are refused as a whole, never half understood, so the two
    /// sides simply do not talk (no `Hello` arrives, the client sends nothing and the world is unharmed). Both sides are our own builds; `mc_update::COMPAT` makes the
    /// older one update.
    #[test]
    fn an_older_peer_is_refused_whole() {
        assert_eq!(VERSION, 3);
        for old in [1u8, 2] {
            let mut hello_old = ToClient::Hello(hello()).encode().unwrap();
            hello_old[0] = old;
            assert_eq!(ToClient::decode(&hello_old), Err(ArtError::Version));
            let mut want_old = ToServer::Want(vec![(h(1), 0)]).encode().unwrap();
            want_old[0] = old;
            assert_eq!(ToServer::decode(&want_old), Err(ArtError::Version));
        }
        // (and a v1 Hello without the v2 tail would not parse as a v2 one either)
        let mut short = ToClient::Hello(hello()).encode().unwrap();
        short.truncate(short.len() - 3);
        assert!(ToClient::decode(&short).is_err());
    }

    #[test]
    fn register_lists_and_hex_names() {
        assert!(registers(&register_payload()));
        assert!(registers(b"MC|Other\0MCRS|Art\0MCRS|Skin"));
        assert!(!registers(b"MCRS|Artistic"));
        assert!(!registers(&vec![0u8; MAX_PAYLOAD + 1]));
        let hash = sha256(b"abc");
        assert_eq!(hex(&hash), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(unhex(&hex(&hash)), Some(hash));
        assert_eq!(unhex("../etc/passwd"), None);
    }
}
