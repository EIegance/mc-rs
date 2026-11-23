//! The 1.6.4 network protocol (version 78): packet codecs with `DataInput` / `DataOutput` semantics and the same
//! failure modes as the original (`EOFException`, `IOException`, `NullPointerException` for a packet that cannot be
//! written back, ...). Each packet struct keeps the original's field names (so the oracle's field dump can be compared
//! as text) and implements [`Packet`]: `read`, `write`, `getSize`, `dump`.
//!
//! Most packets are generated from the decompiled classes (`tools/scripts/gen_packets.py` -> `packets_gen.rs`); the
//! irregular ones are in `packets.rs`.
#![allow(non_snake_case)]

use mc_core::nbt::{self, NamedCompound, NbtError};
use mc_jvm::io::{ByteArrayInputStream, DataInputStream, JavaIoError};
pub use mc_jvm::jstring::JString;

pub mod art_channel;
pub mod art_client;
pub mod biome_channel;
pub mod cfb8;
pub mod chunk_pace;
pub mod day_channel;
pub mod ench_channel;
pub mod sort_channel;
pub mod ext_channel;
pub mod dust_channel;
pub mod prec_channel;
pub mod zstd_channel;
pub mod far_ring;
pub mod hook_channel;
pub mod ids_channel;
pub mod keepalive;
pub mod lod_channel;
pub mod gen_channel;
pub mod packets;
pub mod packets_gen;
pub mod pick_channel;
pub mod ragdoll_channel;
pub mod vox_channel;
pub mod vehicle_channel;
pub mod proto2;
mod registry;
pub mod skin_channel;
pub mod sonar_channel;
pub mod spec_channel;
pub mod suggest_channel;
pub mod voice_packet;

pub use registry::create;
pub use keepalive::take_keepalives;

/// How a read or write failed, as the Java exception class (simple name) the original would throw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetError {
    Eof,
    /// `IOException` (the game's own checks: "Bad packet id", string too long, ...).
    Io,
    Zip,
    UtfDataFormat,
    NegativeArraySize,
    NullPointer,
    ArrayIndexOutOfBounds,
    OutOfMemory,
    /// Any other exception class (kept by name for the oracle's comparison).
    Other(&'static str),
}

impl NetError {
    pub fn java_class(self) -> &'static str {
        match self {
            NetError::Eof => "EOFException",
            NetError::Io => "IOException",
            NetError::Zip => "ZipException",
            NetError::UtfDataFormat => "UTFDataFormatException",
            NetError::NegativeArraySize => "NegativeArraySizeException",
            NetError::NullPointer => "NullPointerException",
            NetError::ArrayIndexOutOfBounds => "ArrayIndexOutOfBoundsException",
            NetError::OutOfMemory => "OutOfMemoryError",
            NetError::Other(s) => s,
        }
    }
}

impl From<JavaIoError> for NetError {
    fn from(e: JavaIoError) -> Self {
        match e {
            JavaIoError::Eof => NetError::Eof,
            JavaIoError::UtfDataFormat => NetError::UtfDataFormat,
            JavaIoError::Zip => NetError::Zip,
        }
    }
}

impl From<NbtError> for NetError {
    fn from(e: NbtError) -> Self {
        match e {
            NbtError::Io(io) => io.into(),
            NbtError::RootNotCompound => NetError::Io,
            NbtError::Crash(_) => NetError::Other("CrashException"),
            NbtError::TooDeep => NetError::Other("RuntimeException"),
            NbtError::NegativeArraySize => NetError::NegativeArraySize,
            NbtError::NullPointer => NetError::NullPointer,
            NbtError::OutOfMemory => NetError::OutOfMemory,
        }
    }
}

/// An `ItemStack` as the wire carries it: the stack's tag keeps its root name (the original stores the compound).
#[derive(Clone, Debug)]
pub struct NetItem {
    pub id: i32,
    pub size: i32,
    pub metadata: i32,
    pub nbt: Option<NamedCompound>,
}

/// What lets a parsed packet cross a thread and come back as its own type (`Box<dyn Packet>` -> `Box<T>`): the client's reader parses a
/// packet on its thread and the game takes the typed value out on the main thread, without reading the bytes again.
pub trait PacketAny: std::any::Any + Send {
    fn into_any(self: Box<Self>) -> Box<dyn std::any::Any + Send>;
}

impl<T: std::any::Any + Send> PacketAny for T {
    fn into_any(self: Box<Self>) -> Box<dyn std::any::Any + Send> {
        self
    }
}

/// A packet. `read` fills `self` from the bytes after the id; `write` is the inverse; `size` is `getSize()`.
pub trait Packet: PacketAny {
    fn id(&self) -> u8;
    fn read(&mut self, r: &mut In) -> Result<(), NetError>;
    fn write(&self, w: &mut Out) -> Result<(), NetError>;
    fn size(&self) -> Result<i32, NetError>;
    /// The fields in declaration order as `name=value;` (the format of the oracle's reflection dump).
    fn dump(&self) -> String;
    /// `LocalConnection` hands the server the packet object itself, not its bytes: a field the wire format rounds (the use packet's cursor,
    /// `(int)(faceX * 16.0F)`) arrives exact in an integrated game. The values of such a packet (`PlayerUse`: faceX, faceY, faceZ), else `None`.
    fn exact_cursor(&self) -> Option<[f32; 3]> {
        None
    }
}

/// `DataInput` over a byte slice.
pub struct In<'a> {
    d: DataInputStream<ByteArrayInputStream<'a>>,
}

impl<'a> In<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { d: DataInputStream::new(ByteArrayInputStream::new(bytes)) }
    }
    /// Bytes not read yet.
    pub fn remaining(&self) -> usize {
        self.d.inner().remaining()
    }
    pub fn byte(&mut self) -> Result<i8, NetError> {
        Ok(self.d.read_byte()?)
    }
    /// `readUnsignedByte()` (an int).
    pub fn ubyte(&mut self) -> Result<i32, NetError> {
        Ok(self.d.read_byte()? as u8 as i32)
    }
    pub fn short(&mut self) -> Result<i16, NetError> {
        Ok(self.d.read_short()?)
    }
    /// `readUnsignedShort()` (an int).
    pub fn ushort(&mut self) -> Result<i32, NetError> {
        Ok(self.d.read_unsigned_short()? as i32)
    }
    pub fn int(&mut self) -> Result<i32, NetError> {
        Ok(self.d.read_int()?)
    }
    pub fn long(&mut self) -> Result<i64, NetError> {
        Ok(self.d.read_long()?)
    }
    pub fn float(&mut self) -> Result<f32, NetError> {
        Ok(self.d.read_float()?)
    }
    pub fn double(&mut self) -> Result<f64, NetError> {
        Ok(self.d.read_double()?)
    }
    /// `readBoolean()`: a nonzero byte.
    pub fn boolean(&mut self) -> Result<bool, NetError> {
        Ok(self.d.read_byte()? != 0)
    }
    /// `readFully(new byte[n])` (a negative `n` is `NegativeArraySizeException`).
    pub fn fully(&mut self, n: i32) -> Result<Vec<u8>, NetError> {
        if n < 0 {
            return Err(NetError::NegativeArraySize);
        }
        Ok(self.d.read_fully(n as usize)?)
    }
    /// `Packet.readString(input, max)`: a short length, then that many UTF-16 units.
    pub fn string(&mut self, max: i32) -> Result<JString, NetError> {
        let n = self.d.read_short()? as i32;
        if n > max || n < 0 {
            return Err(NetError::Io);
        }
        let mut units = Vec::with_capacity(n as usize);
        for _ in 0..n {
            units.push(self.d.read_unsigned_short()?);
        }
        Ok(JString(units))
    }
    /// `Packet.readData`: a short length (negative: IOException), then the bytes.
    pub fn data(&mut self) -> Result<Vec<u8>, NetError> {
        let n = self.d.read_short()? as i32;
        if n < 0 {
            return Err(NetError::Io);
        }
        self.fully(n)
    }
    /// `Packet.readCompound`: a short length (negative: none), then a gzip-compressed NBT compound.
    pub fn compound(&mut self) -> Result<Option<NamedCompound>, NetError> {
        let n = self.d.read_short()? as i32;
        if n < 0 {
            return Ok(None);
        }
        let bytes = self.fully(n)?;
        Ok(Some(nbt::read_compressed_net(&bytes)?))
    }
    /// `Packet.readItem`.
    pub fn item(&mut self) -> Result<Option<NetItem>, NetError> {
        let id = self.d.read_short()? as i32;
        if id < 0 {
            return Ok(None);
        }
        let size = self.d.read_byte()? as i32;
        let metadata = self.d.read_short()? as i32;
        let nbt = self.compound()?;
        Ok(Some(NetItem { id, size, metadata: metadata.max(0), nbt }))
    }
}

/// `DataOutput` into a byte vector.
#[derive(Default)]
pub struct Out {
    pub buf: Vec<u8>,
}

impl Out {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn byte(&mut self, v: i8) {
        self.buf.push(v as u8);
    }
    pub fn short(&mut self, v: i16) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }
    pub fn int(&mut self, v: i32) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }
    pub fn long(&mut self, v: i64) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }
    /// `writeFloat`: `floatToIntBits` (every NaN becomes the canonical one).
    pub fn float(&mut self, v: f32) {
        let bits = if v.is_nan() { 0x7fc00000 } else { v.to_bits() };
        self.buf.extend_from_slice(&bits.to_be_bytes());
    }
    pub fn double(&mut self, v: f64) {
        let bits = if v.is_nan() { 0x7ff8000000000000 } else { v.to_bits() };
        self.buf.extend_from_slice(&bits.to_be_bytes());
    }
    pub fn boolean(&mut self, v: bool) {
        self.buf.push(v as u8);
    }
    pub fn bytes(&mut self, v: &[u8]) {
        self.buf.extend_from_slice(v);
    }
    /// `Packet.writeString`: longer than 32767 units is an IOException ("String too big").
    pub fn string(&mut self, s: &JString) -> Result<(), NetError> {
        if s.len() > 32767 {
            return Err(NetError::Io);
        }
        self.short(s.len() as i16);
        for &u in s.units() {
            self.buf.extend_from_slice(&u.to_be_bytes());
        }
        Ok(())
    }
    /// `Packet.writeData`: a short length (wrapping above 32767) then the bytes.
    pub fn data(&mut self, d: &[u8]) -> Result<(), NetError> {
        self.short(d.len() as i16);
        self.bytes(d);
        Ok(())
    }
    /// `Packet.writeCompound`: none is -1; else a short length of the gzip bytes (cast: wraps) and the bytes.
    pub fn compound(&mut self, c: &Option<NamedCompound>) -> Result<(), NetError> {
        match c {
            None => self.short(-1),
            Some(n) => {
                let raw = nbt::write(n)?;
                let gz = mc_core::compression::gzip_compress(&raw);
                self.short(gz.len() as i16);
                self.bytes(&gz);
            }
        }
        Ok(())
    }
    /// `Packet.writeItem`: every registered item syncs its tag (`shouldSyncNbt` is true for all in 1.6.4); an
    /// unregistered id is a NullPointerException (`Item.BY_ID[id]`), one outside the table an
    /// ArrayIndexOutOfBoundsException.
    pub fn item(&mut self, i: &Option<NetItem>) -> Result<(), NetError> {
        match i {
            None => self.short(-1),
            Some(it) => {
                self.short(it.id as i16);
                self.byte(it.size as i8);
                self.short(it.metadata as i16);
                if it.id < 0 || it.id >= 32000 {
                    return Err(NetError::ArrayIndexOutOfBounds);
                }
                if mc_core::item::by_id(it.id).is_none() {
                    return Err(NetError::NullPointer);
                }
                self.compound(&it.nbt)?;
            }
        }
        Ok(())
    }
}

// ---- the dump format

/// A value in the oracle's reflection dump.
pub trait Dump {
    fn dump(&self) -> String;
}

macro_rules! dump_int {
    ($($t:ty),*) => {$(impl Dump for $t { fn dump(&self) -> String { self.to_string() } })*};
}
dump_int!(i8, i16, i32, i64);

/// A byte of a Java `byte[]` (signed).
impl Dump for u8 {
    fn dump(&self) -> String {
        (*self as i8).to_string()
    }
}

impl Dump for f32 {
    fn dump(&self) -> String {
        format!("f{:08x}", self.to_bits())
    }
}
impl Dump for f64 {
    fn dump(&self) -> String {
        format!("d{:016x}", self.to_bits())
    }
}
impl Dump for bool {
    fn dump(&self) -> String {
        if *self { "z1".into() } else { "z0".into() }
    }
}
impl Dump for JString {
    fn dump(&self) -> String {
        let mut s = String::from("s");
        for u in self.units() {
            s.push_str(&format!("{u:04x}"));
        }
        s
    }
}
impl<T: Dump> Dump for Vec<T> {
    fn dump(&self) -> String {
        let mut s = String::from("[");
        for (i, v) in self.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            s.push_str(&v.dump());
        }
        s.push(']');
        s
    }
}
impl<T: Dump> Dump for Option<T> {
    fn dump(&self) -> String {
        match self {
            None => "null".into(),
            Some(v) => v.dump(),
        }
    }
}

/// The dump's hex of a byte string ("-" for none).
pub fn hex(b: &[u8]) -> String {
    if b.is_empty() {
        return "-".into();
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}

impl Dump for NamedCompound {
    fn dump(&self) -> String {
        let raw = nbt::write(self).expect("a compound read from the wire encodes");
        format!("nbt({})", hex(&mc_core::compression::gzip_compress(&raw)))
    }
}

impl Dump for NetItem {
    fn dump(&self) -> String {
        let nbt = match &self.nbt {
            None => "-".to_string(),
            Some(n) => {
                let raw = nbt::write(n).expect("a compound read from the wire encodes");
                hex(&mc_core::compression::gzip_compress(&raw))
            }
        };
        format!("item({},{},{},{})", self.id, self.size, self.metadata, nbt)
    }
}
