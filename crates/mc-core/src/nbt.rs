//! `net.minecraft.nbt` (1.6.4 named-tag format), bug-for-bug.
//!
//! Format facts kept from the original:
//! - Compound children are written in `java.util.HashMap` iteration order ([`JavaHashMap`]), each as a named
//!   tag (type, `writeUTF` name, payload); the compound ends with a 0 byte.
//! - Lists write the type of their *first* element, or 1 (BYTE) when empty, then the payloads (no names).
//! - Strings are Java strings (UTF-16, lone surrogates allowed) in modified UTF-8.
//! - Floats/doubles are written with `floatToIntBits`/`doubleToLongBits`: NaNs become canonical.
//! - Reading: depth > 512 throws, unknown types NPE, negative array sizes throw, IOExceptions inside a tag are
//!   wrapped in `CrashException("Loading NBT data")`, duplicate keys replace the value in place.

use std::cell::Cell;

use mc_jvm::io::{BufferedInputStream, ByteArrayInputStream, DataInputStream, DataOutput, JavaInputStream, JavaIoError};

use crate::compression::GzipInputStream;
use mc_jvm::{JString, JavaHashMap};

pub const TAG_END: u8 = 0;
pub const TAG_BYTE: u8 = 1;
pub const TAG_SHORT: u8 = 2;
pub const TAG_INT: u8 = 3;
pub const TAG_LONG: u8 = 4;
pub const TAG_FLOAT: u8 = 5;
pub const TAG_DOUBLE: u8 = 6;
pub const TAG_BYTE_ARRAY: u8 = 7;
pub const TAG_STRING: u8 = 8;
pub const TAG_LIST: u8 = 9;
pub const TAG_COMPOUND: u8 = 10;
pub const TAG_INT_ARRAY: u8 = 11;

/// `NbtElement.TYPE_NAMES`.
pub const TYPE_NAMES: [&str; 12] =
    ["END", "BYTE", "SHORT", "INT", "LONG", "FLOAT", "DOUBLE", "BYTE[]", "STRING", "LIST", "COMPOUND", "INT[]"];

/// Lists of END tags need no input bytes per element; Java would allocate one object each until the heap runs
/// out (heap-size dependent). We refuse absurd counts instead (DECISIONS D18).
const MAX_END_LIST: i32 = 1 << 24;

/// Heap assumed when deciding whether `new byte[n]` / `new int[n]` would throw `OutOfMemoryError`: the
/// launcher's default `-Xmx1024M`. Lengths of `Integer.MAX_VALUE` and `MAX_VALUE - 1` always throw ("Requested
/// array size exceeds VM limit"); smaller ones depend on the real heap in Java (DECISIONS D18).
const ASSUMED_HEAP_BYTES: u64 = 1 << 30;

thread_local! {
    /// Network limits (see [`read_compressed_net`]): the decoded bytes still allowed, `i64::MAX` while no limit is set (files, regions).
    static BUDGET: Cell<i64> = const { Cell::new(i64::MAX) };
    /// The deepest nesting allowed; 512 (the original's) while no network limit is set.
    static MAX_DEPTH: Cell<i32> = const { Cell::new(512) };
}

/// Total decoded size a client-sent NBT tree may have (an element is charged its in-memory size, arrays and strings their payload).
pub const NET_MAX_BYTES: i64 = 2 * 1024 * 1024;
/// `server-hardening` (audit 11-13 row 8): the dedicated server lowers the budget to this ([`set_net_bytes_cap`]); a written book of 50 full pages is about 60 KB, and
/// 32 KB of gzip inflated and parsed up to 2 MB, twice, for every item packet.
pub const NET_HARDENED_BYTES: i64 = 256 * 1024;
static NET_BYTES_CAP: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(NET_MAX_BYTES);
/// Sets the decoded-size budget of [`read_compressed_net`] for the whole process (the server's start; [`NET_MAX_BYTES`] is the default).
pub fn set_net_bytes_cap(bytes: i64) {
    NET_BYTES_CAP.store(bytes.clamp(1024, NET_MAX_BYTES), std::sync::atomic::Ordering::Relaxed);
}
/// Nesting depth a client-sent NBT tree may have (items nest a few levels; each level is a few stack frames).
pub const NET_MAX_DEPTH: i32 = 64;
/// What one decoded element is charged (about its size in memory, with the map entry that holds it).
const NODE_COST: i64 = 96;

/// Charges `cost` bytes to the network budget: `OutOfMemory` when it is used up. Free while no limit is set.
#[inline]
fn charge(cost: i64) -> Result<(), NbtError> {
    let b = BUDGET.with(Cell::get);
    if b == i64::MAX {
        return Ok(());
    }
    if cost > b {
        return Err(NbtError::OutOfMemory);
    }
    BUDGET.with(|c| c.set(b - cost));
    Ok(())
}

/// Sets the network limits for the current thread, and restores the unlimited state when dropped.
struct NetLimits;

impl NetLimits {
    fn set() -> Self {
        Self::set_with(NET_BYTES_CAP.load(std::sync::atomic::Ordering::Relaxed))
    }

    fn set_with(bytes: i64) -> Self {
        BUDGET.with(|c| c.set(bytes));
        MAX_DEPTH.with(|c| c.set(NET_MAX_DEPTH));
        NetLimits
    }
}

impl Drop for NetLimits {
    fn drop(&mut self) {
        BUDGET.with(|c| c.set(i64::MAX));
        MAX_DEPTH.with(|c| c.set(512));
    }
}

/// Whether allocating `len` elements of `elem_size` bytes would throw `OutOfMemoryError` in the original.
fn array_oom(len: i32, elem_size: u64) -> bool {
    len >= i32::MAX - 1 || len as u64 * elem_size > ASSUMED_HEAP_BYTES
}

#[derive(Clone, Debug)]
pub enum Nbt {
    End,
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<u8>),
    String(JString),
    List(NbtList),
    Compound(NbtCompound),
    IntArray(Vec<i32>),
}

#[derive(Clone, Debug, Default)]
pub struct NbtList {
    /// Java's `type` field: set by `read`, `addElement` and (on write) from the first element.
    elem_type: Cell<u8>,
    pub elements: Vec<Nbt>,
}

#[derive(Clone, Default)]
pub struct NbtCompound {
    map: JavaHashMap<Nbt, NbtKey>,
    /// `NbtElement.name`: set when the tag is put under a key (an item stack's tag is renamed "tag" each time the stack is
    /// saved); written as the root's name by `Packet.writeItemStack`.
    pub name: JString,
}

impl std::fmt::Debug for NbtCompound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map().entries(self.map.iter().map(|(k, v)| (k.as_j(), v))).finish()
    }
}

/// How reading or writing failed, mirroring the Java exception the original would throw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NbtError {
    /// A raw `EOFException` / `UTFDataFormatException` (outside any tag's try block).
    Io(JavaIoError),
    /// `IOException("Root tag must be a named compound tag")`.
    RootNotCompound,
    /// `CrashException("Loading NBT data")` wrapping an IOException raised inside a tag.
    Crash(JavaIoError),
    /// `RuntimeException("Tried to read NBT tag with too high complexity, depth > 512")`.
    TooDeep,
    /// `NegativeArraySizeException`.
    NegativeArraySize,
    /// `NullPointerException` (unknown tag type: `create` returned null).
    NullPointer,
    /// Java would exhaust its heap (`OutOfMemoryError`); see [`MAX_END_LIST`].
    OutOfMemory,
}

impl NbtError {
    /// The Java exception class name (and cause for CrashException), as recorded by the oracle.
    pub fn java_name(self) -> String {
        match self {
            NbtError::Io(e) => e.java_class().into(),
            NbtError::RootNotCompound => "IOException".into(),
            NbtError::Crash(e) => format!("CrashException/{}", e.java_class()),
            NbtError::TooDeep => "RuntimeException".into(),
            NbtError::NegativeArraySize => "NegativeArraySizeException".into(),
            NbtError::NullPointer => "NullPointerException".into(),
            NbtError::OutOfMemory => "OutOfMemoryError".into(),
        }
    }

    /// Whether Java would see this as an `IOException` (and so wrap it in a CrashException one level up).
    fn as_io(self) -> Option<JavaIoError> {
        match self {
            NbtError::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<JavaIoError> for NbtError {
    fn from(e: JavaIoError) -> Self {
        NbtError::Io(e)
    }
}

impl Nbt {
    pub fn type_id(&self) -> u8 {
        match self {
            Nbt::End => TAG_END,
            Nbt::Byte(_) => TAG_BYTE,
            Nbt::Short(_) => TAG_SHORT,
            Nbt::Int(_) => TAG_INT,
            Nbt::Long(_) => TAG_LONG,
            Nbt::Float(_) => TAG_FLOAT,
            Nbt::Double(_) => TAG_DOUBLE,
            Nbt::ByteArray(_) => TAG_BYTE_ARRAY,
            Nbt::String(_) => TAG_STRING,
            Nbt::List(_) => TAG_LIST,
            Nbt::Compound(_) => TAG_COMPOUND,
            Nbt::IntArray(_) => TAG_INT_ARRAY,
        }
    }

    /// `NbtElement.create(type, name)`: `None` for unknown types (Java returns null).
    fn create(type_id: u8) -> Option<Nbt> {
        Some(match type_id {
            TAG_END => Nbt::End,
            TAG_BYTE => Nbt::Byte(0),
            TAG_SHORT => Nbt::Short(0),
            TAG_INT => Nbt::Int(0),
            TAG_LONG => Nbt::Long(0),
            TAG_FLOAT => Nbt::Float(0.0),
            TAG_DOUBLE => Nbt::Double(0.0),
            TAG_BYTE_ARRAY => Nbt::ByteArray(Vec::new()),
            TAG_STRING => Nbt::String(JString::new()),
            TAG_LIST => Nbt::List(NbtList::default()),
            TAG_COMPOUND => Nbt::Compound(NbtCompound::default()),
            TAG_INT_ARRAY => Nbt::IntArray(Vec::new()),
            _ => return None,
        })
    }

    /// The tag's `read(DataInput, depth)` (payload only).
    fn read_payload<S: JavaInputStream>(&mut self, r: &mut DataInputStream<S>, depth: i32) -> Result<(), NbtError> {
        match self {
            Nbt::End => {}
            Nbt::Byte(v) => *v = r.read_byte()?,
            Nbt::Short(v) => *v = r.read_short()?,
            Nbt::Int(v) => *v = r.read_int()?,
            Nbt::Long(v) => *v = r.read_long()?,
            Nbt::Float(v) => *v = r.read_float()?,
            Nbt::Double(v) => *v = r.read_double()?,
            Nbt::ByteArray(v) => {
                let len = r.read_int()?;
                if len < 0 {
                    return Err(NbtError::NegativeArraySize);
                }
                if array_oom(len, 1) {
                    return Err(NbtError::OutOfMemory);
                }
                charge(len as i64)?;
                *v = r.read_fully(len as usize)?;
            }
            Nbt::String(v) => {
                *v = r.read_utf()?;
                charge(v.0.len() as i64 * 2)?;
            }
            Nbt::List(l) => {
                if depth > MAX_DEPTH.with(Cell::get) {
                    return Err(NbtError::TooDeep);
                }
                let t = r.read_byte()? as u8;
                l.elem_type.set(t);
                let count = r.read_int()?;
                l.elements = Vec::new();
                if t == TAG_END && count > MAX_END_LIST {
                    return Err(NbtError::OutOfMemory);
                }
                for _ in 0..count.max(0) {
                    charge(NODE_COST)?;
                    let mut e = Nbt::create(t).ok_or(NbtError::NullPointer)?;
                    e.read_payload(r, depth + 1)?;
                    l.elements.push(e);
                }
            }
            Nbt::Compound(c) => {
                if depth > MAX_DEPTH.with(Cell::get) {
                    return Err(NbtError::TooDeep);
                }
                c.map.clear();
                while let Some((name, tag)) = deserialize(r, depth + 1)? {
                    c.map.insert(NbtKey::Owned(name), tag);
                }
            }
            Nbt::IntArray(v) => {
                let len = r.read_int()?;
                if len < 0 {
                    return Err(NbtError::NegativeArraySize);
                }
                if array_oom(len, 4) {
                    return Err(NbtError::OutOfMemory);
                }
                charge(len as i64 * 4)?;
                // `new int[len]` then readInt() each: EOF once the input runs out.
                let mut out = Vec::with_capacity((len as usize).min(1 << 20));
                for _ in 0..len {
                    out.push(r.read_int()?);
                }
                *v = out;
            }
        }
        Ok(())
    }

    /// The tag's `write(DataOutput)` (payload only).
    fn write_payload(&self, w: &mut DataOutput) -> Result<(), JavaIoError> {
        match self {
            Nbt::End => {}
            Nbt::Byte(v) => w.write_byte(*v),
            Nbt::Short(v) => w.write_short(*v),
            Nbt::Int(v) => w.write_int(*v),
            Nbt::Long(v) => w.write_long(*v),
            Nbt::Float(v) => w.write_float(*v),
            Nbt::Double(v) => w.write_double(*v),
            Nbt::ByteArray(v) => {
                w.write_int(v.len() as i32);
                w.write_bytes(v);
            }
            Nbt::String(v) => w.write_utf(v)?,
            Nbt::List(l) => {
                let t = l.elements.first().map_or(TAG_BYTE, Nbt::type_id);
                l.elem_type.set(t);
                w.write_byte(t as i8);
                w.write_int(l.elements.len() as i32);
                for e in &l.elements {
                    e.write_payload(w)?;
                }
            }
            Nbt::Compound(c) => {
                for (name, tag) in c.map.iter() {
                    serialize(name.as_j(), tag, w)?;
                }
                w.write_byte(0);
            }
            Nbt::IntArray(v) => {
                w.write_int(v.len() as i32);
                for x in v {
                    w.write_int(*x);
                }
            }
        }
        Ok(())
    }
}

impl NbtList {
    pub fn new() -> Self {
        Self::default()
    }

    /// Java's `type` field.
    pub fn elem_type(&self) -> u8 {
        self.elem_type.get()
    }

    /// `addElement`: also sets the list type to the element's type.
    pub fn add(&mut self, e: Nbt) {
        self.elem_type.set(e.type_id());
        self.elements.push(e);
    }
}

/// A compound key made once per process (see [`nbt_key!`]): the string and its `hashCode()`.
pub struct StaticKey {
    js: JString,
    hash: i32,
}

impl StaticKey {
    pub fn string(&self) -> String {
        self.js.to_string_lossy()
    }

    pub fn new(s: &str) -> Self {
        let js = JString::from(s);
        let hash = js.hash_code();
        Self { js, hash }
    }
}

/// A compound's key: a shared static one (no allocation, free clone) or an owned `JString`. The same `String` semantics
/// either way: hash code, equals and ordering are those of the characters.
#[derive(Clone)]
pub enum NbtKey {
    Static(&'static StaticKey),
    Owned(JString),
}

impl NbtKey {
    pub fn as_j(&self) -> &JString {
        match self {
            NbtKey::Static(k) => &k.js,
            NbtKey::Owned(j) => j,
        }
    }
}

impl mc_jvm::JavaKey for NbtKey {
    fn hash_code(&self) -> i32 {
        match self {
            NbtKey::Static(k) => k.hash,
            NbtKey::Owned(j) => j.hash_code(),
        }
    }
    fn java_equals(&self, other: &Self) -> bool {
        self.as_j() == other.as_j()
    }
    fn compare_to(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.as_j().0.cmp(&other.as_j().0))
    }
}

/// A `&'static StaticKey` for a string literal, built on first use: `nbt_key!("Blocks")`.
#[macro_export]
macro_rules! nbt_key {
    ($s:literal) => {{
        static K: ::std::sync::OnceLock<$crate::nbt::StaticKey> = ::std::sync::OnceLock::new();
        K.get_or_init(|| $crate::nbt::StaticKey::new($s))
    }};
}

/// `String.hashCode()` of `s` (its UTF-16 code units), as `JString::from(s).hash_code()`.
fn str_hash(s: &str) -> i32 {
    s.encode_utf16().fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(c as i32))
}

/// `s.equals(k)`, as `JString::from(s) == *k`.
fn str_eq(s: &str, k: &JString) -> bool {
    if s.is_ascii() {
        k.0.len() == s.len() && k.0.iter().zip(s.bytes()).all(|(&a, b)| a == b as u16)
    } else {
        k.0.iter().copied().eq(s.encode_utf16())
    }
}

impl NbtCompound {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn get(&self, key: &str) -> Option<&Nbt> {
        // the same node as `get(&JString::from(key))`, without building the key (PERF.md 10.3)
        self.map.get_hashed(str_hash(key), |k| str_eq(key, k.as_j()), || NbtKey::Owned(JString::from(key)))
    }

    pub fn get_j(&self, key: &JString) -> Option<&Nbt> {
        self.map.get_hashed(key.hash_code(), |k| k.as_j() == key, || NbtKey::Owned(key.clone()))
    }

    pub fn contains(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    /// The compound child `key`, to change in place (`getCompound(key)` on an existing one).
    pub fn get_compound_mut(&mut self, key: &str) -> Option<&mut NbtCompound> {
        match self.get_mut(key) {
            Some(Nbt::Compound(c)) => Some(c),
            _ => None,
        }
    }

    /// `put(key, element)` (and the typed `putX` helpers).
    pub fn put(&mut self, key: impl Into<JString>, tag: Nbt) {
        self.map.insert(NbtKey::Owned(key.into()), tag);
    }

    /// [`NbtCompound::put`] with a key made once for the process ([`nbt_key!`]): no key allocation, the hash code is kept.
    pub fn put_key(&mut self, key: &'static StaticKey, tag: Nbt) {
        self.map.insert(NbtKey::Static(key), tag);
    }

    /// An empty compound for about `n` children: the table has the size the incremental growth reaches with `n` distinct
    /// keys (16 up to 12 children, doubling at each 3/4), so the iteration order is that of a compound grown one `put` at a
    /// time; the node storage is allocated once. Only for shapes that never hit a treeify resize (fewer than 9 colliding keys).
    pub fn with_expected(n: usize) -> Self {
        Self { map: JavaHashMap::with_expected_len(n), name: JString::default() }
    }

    pub fn remove(&mut self, key: &str) {
        self.map.remove(&NbtKey::Owned(JString::from(key)));
    }

    /// Removes the child `key` and hands it over (no copy).
    pub fn take(&mut self, key: &str) -> Option<Nbt> {
        self.map.remove(&NbtKey::Owned(JString::from(key)))
    }

    /// The child `key`, to change in place.
    pub fn get_mut(&mut self, key: &str) -> Option<&mut Nbt> {
        self.map.get_mut_hashed(str_hash(key), |k| str_eq(key, k.as_j()), || NbtKey::Owned(JString::from(key)))
    }

    /// The list child `key`, to change in place.
    pub fn get_list_mut(&mut self, key: &str) -> Option<&mut NbtList> {
        match self.get_mut(key) {
            Some(Nbt::List(l)) => Some(l),
            _ => None,
        }
    }

    /// Children in the order the original writes them.
    pub fn iter(&self) -> impl Iterator<Item = (&JString, &Nbt)> {
        self.map.iter().map(|(k, v)| (k.as_j(), v))
    }

    /// `copy()`: re-puts every child, in iteration order, into a fresh map (the order may change).
    pub fn copy(&self) -> Self {
        let mut c = NbtCompound::new();
        for (k, v) in self.map.iter() {
            c.map.insert(k.clone(), v.clone());
        }
        c.name = self.name.clone();
        c
    }

    pub fn get_int(&self, key: &str) -> Option<i32> {
        match self.get(key)? {
            Nbt::Int(v) => Some(*v),
            _ => None,
        }
    }

    pub fn get_long(&self, key: &str) -> Option<i64> {
        match self.get(key)? {
            Nbt::Long(v) => Some(*v),
            _ => None,
        }
    }

    pub fn get_string(&self, key: &str) -> Option<&JString> {
        match self.get(key)? {
            Nbt::String(v) => Some(v),
            _ => None,
        }
    }

    pub fn get_compound(&self, key: &str) -> Option<&NbtCompound> {
        match self.get(key)? {
            Nbt::Compound(v) => Some(v),
            _ => None,
        }
    }

    pub fn get_list(&self, key: &str) -> Option<&NbtList> {
        match self.get(key)? {
            Nbt::List(v) => Some(v),
            _ => None,
        }
    }
}

/// `NbtElement.deserialize(input, depth)`: `Ok(None)` for an END tag.
fn deserialize<S: JavaInputStream>(r: &mut DataInputStream<S>, depth: i32) -> Result<Option<(JString, Nbt)>, NbtError> {
    let t = r.read_byte()? as u8;
    if t == TAG_END {
        return Ok(None);
    }
    let name = r.read_utf()?;
    charge(NODE_COST + name.0.len() as i64 * 2)?;
    // `create` returning null makes the following `read` throw NullPointerException (not an IOException).
    let mut tag = Nbt::create(t).ok_or(NbtError::NullPointer)?;
    match tag.read_payload(r, depth) {
        Ok(()) => Ok(Some((name, tag))),
        // `catch (IOException e) -> throw new CrashException(...)`; runtime exceptions pass through.
        Err(e) => Err(e.as_io().map_or(e, NbtError::Crash)),
    }
}

/// `NbtElement.serialize(element, output)`.
fn serialize(name: &JString, tag: &Nbt, w: &mut DataOutput) -> Result<(), JavaIoError> {
    w.write_byte(tag.type_id() as i8);
    if tag.type_id() != TAG_END {
        w.write_utf(name)?;
        tag.write_payload(w)?;
    }
    Ok(())
}

/// A root compound with its name (`NbtIo.read` / `NbtIo.write`).
#[derive(Clone, Debug, Default)]
pub struct NamedCompound {
    pub name: JString,
    pub compound: NbtCompound,
}

/// `NbtIo.read(new DataInputStream(new ByteArrayInputStream(bytes)))`: uncompressed; trailing bytes are ignored.
pub fn read(bytes: &[u8]) -> Result<NamedCompound, NbtError> {
    read_from(&mut DataInputStream::new(ByteArrayInputStream::new(bytes)))
}

/// `NbtIo.read(DataInput)` from any stream: reads exactly what the original reads, nothing more.
pub fn read_from<S: JavaInputStream>(r: &mut DataInputStream<S>) -> Result<NamedCompound, NbtError> {
    match deserialize(r, 0)? {
        Some((name, Nbt::Compound(compound))) => Ok(NamedCompound { name, compound }),
        _ => Err(NbtError::RootNotCompound),
    }
}

/// `NbtIo.readCompressed(stream)` (level.dat, player data):
/// `DataInputStream(BufferedInputStream(GZIPInputStream(stream)))`. GZIP header errors are thrown by the
/// GZIPInputStream constructor (raw ZipException / EOFException).
pub fn read_compressed(bytes: &[u8]) -> Result<NamedCompound, NbtError> {
    let gz = GzipInputStream::new(ByteArrayInputStream::new(bytes))?;
    read_from(&mut DataInputStream::new(BufferedInputStream::new(gz)))
}

/// [`read_compressed`] for NBT a client sent: the decoded tree may take at most [`NET_MAX_BYTES`] and nest [`NET_MAX_DEPTH`] levels
/// (`OutOfMemory` / `TooDeep` past that), so a few bytes cannot claim gigabytes (an item's NBT is read before the player is trusted).
/// Everything a valid client sends is far below both limits.
pub fn read_compressed_net(bytes: &[u8]) -> Result<NamedCompound, NbtError> {
    let _limits = NetLimits::set();
    read_compressed(bytes)
}

/// [`read_compressed_net`] with the decoded size budget `bytes` (the test of the hardened limit; the process-wide one is [`set_net_bytes_cap`]).
pub fn read_compressed_net_capped(bytes_in: &[u8], bytes: i64) -> Result<NamedCompound, NbtError> {
    let _limits = NetLimits::set_with(bytes);
    read_compressed(bytes_in)
}

/// A region chunk as `AnvilChunkStorage` reads it:
/// `NbtIo.read(DataInputStream(BufferedInputStream(InflaterInputStream(ByteArrayInputStream(data)))))`.
pub fn read_zlib(bytes: &[u8]) -> Result<NamedCompound, NbtError> {
    // ZSTD-WIRE: a chunk our own build stored as zstd (region type 5, the oversize side file); the bytes tell it from zlib
    if crate::compression::is_zstd(bytes) {
        let raw = crate::compression::zstd_decompress(bytes, crate::compression::ZSTD_MAX_OUT)?;
        return read_from(&mut DataInputStream::new(BufferedInputStream::new(ByteArrayInputStream::new(&raw))));
    }
    let z = crate::compression::InflaterInputStream::new(ByteArrayInputStream::new(bytes));
    read_from(&mut DataInputStream::new(BufferedInputStream::new(z)))
}

/// `NbtIo.write(compound, DataOutput)`: uncompressed. Fails like Java when a string encodes to > 65535 bytes.
pub fn write(root: &NamedCompound) -> Result<Vec<u8>, JavaIoError> {
    write_ref(&root.name, &root.compound)
}

/// [`write`] for a name and compound held separately.
pub fn write_ref(name: &JString, compound: &NbtCompound) -> Result<Vec<u8>, JavaIoError> {
    let mut w = DataOutput::new();
    w.write_byte(TAG_COMPOUND as i8);
    w.write_utf(name)?;
    Nbt::write_compound_payload(compound, &mut w)?;
    Ok(w.buf)
}

impl Nbt {
    fn write_compound_payload(c: &NbtCompound, w: &mut DataOutput) -> Result<(), JavaIoError> {
        for (name, tag) in c.map.iter() {
            serialize(name.as_j(), tag, w)?;
        }
        w.write_byte(0);
        Ok(())
    }
}

#[cfg(test)]
mod lookup_tests {
    use super::*;

    /// The `&str` lookups find exactly the node a lookup with the built `JString` finds: ASCII and non-ASCII keys,
    /// keys with equal hash codes ("Aa" / "BB"), and a bucket that became a tree bin (many colliding keys).
    #[test]
    fn str_lookups_find_the_jstring_lookups_node() {
        // "Aa" and "BB" collide, and so does every concatenation of n of them (2^n keys with one hash)
        let mut colliding = vec![String::new()];
        for _ in 0..5 {
            colliding = colliding.iter().flat_map(|s| [format!("{s}Aa"), format!("{s}BB")]).collect();
        }
        let mut keys: Vec<String> = colliding;
        keys.extend(["Pos", "Motion", "id", "x", "\u{c4}", "\u{65e5}\u{672c}", "\u{1F600}", "", "Rotation"].iter().map(|s| s.to_string()));
        let mut c = NbtCompound::new();
        for (i, k) in keys.iter().enumerate().filter(|(i, _)| i % 3 != 1) {
            c.put(k.as_str(), Nbt::Int(i as i32));
        }
        assert!(c.map.has_tree_bins(), "the colliding keys make a tree bin");
        let extra = ["Po", "Poss", "AaBB", "\u{c4}\u{0}"];
        let probes: Vec<String> = keys.iter().cloned().chain(extra.iter().map(|s| s.to_string())).collect();
        let mut found = 0;
        for k in &probes {
            assert_eq!(str_hash(k), JString::from(k.as_str()).hash_code(), "{k:?}");
            let want = c.map.get(&NbtKey::Owned(JString::from(k.as_str()))).map(|n| n as *const Nbt);
            assert_eq!(c.get(k).map(|n| n as *const Nbt), want, "{k:?}");
            assert_eq!(c.get_mut(k).map(|n| n as *const Nbt), want, "{k:?}");
            found += want.is_some() as usize;
        }
        assert!(found > 20 && found < probes.len());
        // keys with equal hash codes where one is a prefix of the other ("", "\0" and "\0\0" all hash to 0)
        let mut z = NbtCompound::new();
        z.put("\u{0}\u{0}", Nbt::Int(2));
        assert!(z.get("").is_none() && z.get("\u{0}").is_none());
        z.put("\u{0}", Nbt::Int(1));
        assert!(z.get("").is_none());
        assert!(matches!(z.get("\u{0}"), Some(Nbt::Int(1))) && matches!(z.get("\u{0}\u{0}"), Some(Nbt::Int(2))));
    }
}

#[cfg(test)]
mod net_limit_tests {
    use super::*;
    use crate::compression::gzip_compress;

    fn root(body: &[u8]) -> Vec<u8> {
        let mut v = vec![TAG_COMPOUND, 0, 0];
        v.extend_from_slice(body);
        v.push(0);
        gzip_compress(&v)
    }

    /// A list of lists of END tags, each inner list claiming 16M elements (5 input bytes each).
    fn end_list_bomb() -> Vec<u8> {
        let mut b = vec![TAG_LIST, 0, 1, b'a', TAG_LIST];
        b.extend_from_slice(&2000i32.to_be_bytes());
        for _ in 0..2000 {
            b.push(TAG_END);
            b.extend_from_slice(&(1i32 << 24).to_be_bytes());
        }
        root(&b)
    }

    fn nested(depth: usize) -> Vec<u8> {
        let mut b = Vec::new();
        for _ in 0..depth {
            b.extend_from_slice(&[TAG_COMPOUND, 0, 1, b'a']);
        }
        b.extend(std::iter::repeat_n(0u8, depth));
        root(&b)
    }

    fn byte_array(len: usize) -> Vec<u8> {
        let mut b = vec![TAG_BYTE_ARRAY, 0, 1, b'a'];
        b.extend_from_slice(&(len as i32).to_be_bytes());
        b.extend(std::iter::repeat_n(7u8, len));
        root(&b)
    }

    /// Audit 11-13 row 8: the hardened budget refuses what the default one takes.
    #[test]
    fn a_lower_budget_refuses_a_big_item_tag() {
        let big = byte_array(300_000);
        assert!(read_compressed_net_capped(&big, NET_MAX_BYTES).is_ok());
        assert_eq!(read_compressed_net_capped(&big, NET_HARDENED_BYTES).unwrap_err(), NbtError::OutOfMemory);
        assert!(read_compressed_net_capped(&byte_array(60_000), NET_HARDENED_BYTES).is_ok(), "a 50-page book fits");
    }

    #[test]
    fn a_list_of_end_lists_is_refused_not_allocated() {
        assert_eq!(read_compressed_net(&end_list_bomb()).unwrap_err(), NbtError::OutOfMemory);
    }

    #[test]
    fn a_huge_claimed_array_is_refused() {
        let mut b = vec![TAG_INT_ARRAY, 0, 1, b'a'];
        b.extend_from_slice(&200_000_000i32.to_be_bytes());
        assert_eq!(read_compressed_net(&root(&b)).unwrap_err(), NbtError::OutOfMemory);
        let mut b = vec![TAG_BYTE_ARRAY, 0, 1, b'a'];
        b.extend_from_slice(&100_000_000i32.to_be_bytes());
        assert_eq!(read_compressed_net(&root(&b)).unwrap_err(), NbtError::OutOfMemory);
    }

    #[test]
    fn deep_nesting_is_refused_for_the_net_and_kept_for_files() {
        assert!(read_compressed_net(&nested(NET_MAX_DEPTH as usize - 2)).is_ok());
        assert_eq!(read_compressed_net(&nested(200)).unwrap_err(), NbtError::TooDeep);
        assert!(read_compressed(&nested(200)).is_ok(), "the file path keeps the original's depth 512");
        assert_eq!(read_compressed(&nested(600)).unwrap_err(), NbtError::TooDeep);
    }

    #[test]
    fn the_limit_is_set_only_for_the_net_call() {
        let big = byte_array(3 << 20);
        assert_eq!(read_compressed_net(&big).unwrap_err(), NbtError::OutOfMemory);
        // the limit is gone again: files and chunks read what they did
        assert!(read_compressed(&big).is_ok());
        assert!(read_compressed_net(&byte_array(1 << 20)).is_ok());
    }

    #[test]
    fn an_ordinary_item_tag_reads_unchanged() {
        let mut b = vec![TAG_LIST, 0, 5, b'p', b'a', b'g', b'e', b's', TAG_STRING];
        b.extend_from_slice(&50i32.to_be_bytes());
        for _ in 0..50 {
            b.extend_from_slice(&256u16.to_be_bytes());
            b.extend(std::iter::repeat_n(b'x', 256));
        }
        let r = read_compressed_net(&root(&b)).expect("a 50-page book fits");
        assert_eq!(r.compound.get_list("pages").map(|l| l.elements.len()), Some(50));
    }
}
