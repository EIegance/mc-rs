//! `net.minecraft.world.chunk.storage.RegionFile` (Anvil `.mca`), bug-for-bug.
//!
//! Layout: 1024 big-endian chunk locations (`sector << 8 | sectorCount`), 1024 save times (seconds), then
//! 4096-byte sectors. A chunk is `int length (incl. type byte)`, `byte type (1 gzip, 2 zlib)`, data.
//!
//! Original behaviour kept on purpose (all verified against oracle/golden/region.golden):
//! - Opening a file whose length is not a multiple of 4096 writes the padding zeros at the *current file
//!   pointer* (offset 0 for existing files), corrupting the start of the location table; files of length
//!   4096..8191 make the constructor throw.
//! - A chunk needs `(size + 5) / 4096 + 1` sectors (one too many on exact multiples); chunks needing 256+
//!   sectors are silently not written.
//! - First-fit reuse of freed sectors; growing appends zeroed sectors; stale bytes stay in reused sectors.
//! - `writeChunkData` does not range-check coordinates: `x + z * 32` may alias another chunk's slot.
//! - Reads use a single `read()`, so a chunk cut short by the end of the file reads as zeros.
//! - Save times come from the injected clock (`MinecraftServer.getTimeMillis() / 1000` in the original).
//!
//! Opening a region file with these semantics *modifies* it, exactly like the game. Tools that only want to
//! look (the launcher's import) must run it over a [`MemFile`] copy.

use mc_jvm::io::{BufferedInputStream, ByteArrayInputStream, JavaInputStream, JavaIoError};

use crate::compression::{self, GzipInputStream, InflaterInputStream};
use crate::nbt::{self, NamedCompound, NbtError};

/// The runtime exceptions the original can throw out of `RegionFile` (IOExceptions are caught inside).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionError {
    /// `IndexOutOfBoundsException` (`ArrayList.get/set` with index >= size).
    IndexOutOfBounds,
    /// `ArrayIndexOutOfBoundsException` (negative `ArrayList` index, or a location index outside 0..1024).
    ArrayIndexOutOfBounds,
    /// `IllegalArgumentException` (`new ArrayList(n)` with negative n: files of 2^31 bytes or more).
    IllegalArgument,
    /// `NullPointerException` (writing through the null `getChunkOutputStream` of an out-of-range chunk).
    NullPointer,
}

impl RegionError {
    pub fn java_class(self) -> &'static str {
        match self {
            RegionError::IndexOutOfBounds => "IndexOutOfBoundsException",
            RegionError::ArrayIndexOutOfBounds => "ArrayIndexOutOfBoundsException",
            RegionError::IllegalArgument => "IllegalArgumentException",
            RegionError::NullPointer => "NullPointerException",
        }
    }
}

/// `java.io.IOException` inside `RegionFile` (always caught by the original).
#[derive(Debug)]
pub struct IoError;

/// How a `try` block in the original ended: a caught IOException or an escaping runtime exception.
enum Fail {
    Io,
    Runtime(RegionError),
}

impl From<IoError> for Fail {
    fn from(_: IoError) -> Self {
        Fail::Io
    }
}

impl From<RegionError> for Fail {
    fn from(e: RegionError) -> Self {
        Fail::Runtime(e)
    }
}

/// The subset of `java.io.RandomAccessFile` that `RegionFile` uses.
pub trait RandomAccess {
    fn length(&self) -> u64;
    fn pointer(&self) -> u64;
    /// `seek`: negative positions throw IOException.
    fn seek(&mut self, pos: i64) -> Result<(), IoError>;
    /// Writes at the pointer, extending the file (a gap after a seek past the end reads as zeros).
    fn write(&mut self, data: &[u8]) -> Result<(), IoError>;
    /// `read(byte[])`: up to `buf.len()` bytes; `-1` at end of file.
    fn read(&mut self, buf: &mut [u8]) -> Result<i32, IoError>;

    fn read_fully(&mut self, buf: &mut [u8]) -> Result<(), IoError> {
        let mut n = 0;
        while n < buf.len() {
            let r = self.read(&mut buf[n..])?;
            if r < 0 {
                return Err(IoError); // EOFException
            }
            n += r as usize;
        }
        Ok(())
    }

    fn read_int(&mut self) -> Result<i32, IoError> {
        let mut b = [0u8; 4];
        self.read_fully(&mut b)?;
        Ok(i32::from_be_bytes(b))
    }

    fn read_byte(&mut self) -> Result<i8, IoError> {
        let mut b = [0u8; 1];
        self.read_fully(&mut b)?;
        Ok(b[0] as i8)
    }

    fn write_int(&mut self, v: i32) -> Result<(), IoError> {
        self.write(&v.to_be_bytes())
    }
}

/// An in-memory file with `RandomAccessFile` semantics.
#[derive(Clone, Debug, Default)]
pub struct MemFile {
    pub data: Vec<u8>,
    pos: u64,
}

impl MemFile {
    pub fn new(data: Vec<u8>) -> Self {
        Self { data, pos: 0 }
    }
}

impl RandomAccess for MemFile {
    fn length(&self) -> u64 {
        self.data.len() as u64
    }

    fn pointer(&self) -> u64 {
        self.pos
    }

    fn seek(&mut self, pos: i64) -> Result<(), IoError> {
        if pos < 0 {
            return Err(IoError);
        }
        self.pos = pos as u64;
        Ok(())
    }

    fn write(&mut self, d: &[u8]) -> Result<(), IoError> {
        let start = self.pos as usize;
        let end = start + d.len();
        if self.data.len() < end {
            self.data.resize(end, 0);
        }
        self.data[start..end].copy_from_slice(d);
        self.pos = end as u64;
        Ok(())
    }

    fn read(&mut self, buf: &mut [u8]) -> Result<i32, IoError> {
        if buf.is_empty() {
            return Ok(0);
        }
        let start = self.pos as usize;
        if start >= self.data.len() {
            return Ok(-1);
        }
        let n = buf.len().min(self.data.len() - start);
        buf[..n].copy_from_slice(&self.data[start..start + n]);
        self.pos += n as u64;
        Ok(n as i32)
    }
}

/// `java.util.ArrayList<Boolean>` index checks as used for the sector bitmap.
#[derive(Clone, Debug)]
struct SectorFlags(Vec<bool>);

impl SectorFlags {
    fn check(&self, i: i32) -> Result<usize, RegionError> {
        if i < 0 {
            Err(RegionError::ArrayIndexOutOfBounds)
        } else if i as usize >= self.0.len() {
            Err(RegionError::IndexOutOfBounds)
        } else {
            Ok(i as usize)
        }
    }

    fn get(&self, i: i32) -> Result<bool, RegionError> {
        Ok(self.0[self.check(i)?])
    }

    fn set(&mut self, i: i32, v: bool) -> Result<(), RegionError> {
        let i = self.check(i)?;
        self.0[i] = v;
        Ok(())
    }

    fn size(&self) -> i32 {
        self.0.len() as i32
    }
}

/// The compression byte of a chunk stored as a zstd frame (ZSTD-WIRE; our own format, 1 and 2 are the vanilla gzip and zlib). Not 3 / 4: the
/// modern game uses those for uncompressed and LZ4 chunks.
pub const COMPRESSION_ZSTD: u8 = 5;

/// The compression byte of an oversize chunk's stub (the modern game's "external chunk" flag, `0x80 | 2`).
pub const OVERSIZE_STUB: u8 = 0x82;

/// Compressed chunk bytes as found in the file, decompressed on [`ChunkStream::read_all`].
#[derive(Clone, Debug)]
pub struct ChunkStream {
    pub compression: u8,
    pub data: Vec<u8>,
}

impl ChunkStream {
    /// Read the whole stream through `BufferedInputStream(InflaterInputStream | GZIPInputStream)` with 8192-byte
    /// reads (as the oracle probe does), e.g. to inspect raw chunk bytes.
    pub fn read_all(&self) -> Result<Vec<u8>, JavaIoError> {
        fn drain<S: JavaInputStream>(mut s: S) -> Result<Vec<u8>, JavaIoError> {
            let mut out = Vec::new();
            let mut buf = vec![0u8; 8192];
            loop {
                let n = s.read_into(&mut buf)?;
                if n <= 0 {
                    return Ok(out);
                }
                out.extend_from_slice(&buf[..n as usize]);
            }
        }
        match self.compression {
            COMPRESSION_ZSTD => compression::zstd_decompress(&self.data, compression::ZSTD_MAX_OUT),
            1 => drain(BufferedInputStream::new(GzipInputStream::new(ByteArrayInputStream::new(&self.data))?)),
            _ => drain(BufferedInputStream::new(InflaterInputStream::new(ByteArrayInputStream::new(&self.data)))),
        }
    }

    /// The chunk NBT exactly as `AnvilChunkStorage.loadChunk` reads it (`NbtIo.read` on the stream): only the
    /// bytes the root compound needs are decompressed, so damage after them goes unnoticed, as in the game.
    pub fn read_nbt(&self) -> Result<NamedCompound, NbtError> {
        match self.compression {
            1 => {
                let gz = GzipInputStream::new(ByteArrayInputStream::new(&self.data))?;
                nbt::read_from(&mut mc_jvm::io::DataInputStream::new(BufferedInputStream::new(gz)))
            }
            _ => nbt::read_zlib(&self.data),
        }
    }
}

pub struct RegionFile<F: RandomAccess> {
    file: F,
    locations: [i32; 1024],
    save_times: [i32; 1024],
    flags: SectorFlags,
    clock: Box<dyn FnMut() -> i32 + Send>,
}

impl<F: RandomAccess> RegionFile<F> {
    /// `new RegionFile(file)`. `clock` returns `(int)(MinecraftServer.getTimeMillis() / 1000)`.
    /// IOExceptions are swallowed like the original (the rest of the constructor is skipped); runtime
    /// exceptions escape and are returned.
    pub fn open(mut file: F, clock: Box<dyn FnMut() -> i32 + Send>) -> Result<Self, RegionError> {
        let mut locations = [0i32; 1024];
        let mut save_times = [0i32; 1024];
        let mut flags = SectorFlags(Vec::new());
        match Self::construct(&mut file, &mut locations, &mut save_times, &mut flags) {
            Err(Fail::Runtime(e)) => return Err(e),
            Err(Fail::Io) | Ok(()) => {}
        }
        Ok(Self { file, locations, save_times, flags, clock })
    }

    /// The body of the constructor's `try { ... } catch (IOException e)`.
    fn construct(
        file: &mut F,
        locations: &mut [i32; 1024],
        save_times: &mut [i32; 1024],
        flags: &mut SectorFlags,
    ) -> Result<(), Fail> {
        if file.length() < 4096 {
            file.write(&[0u8; 8192])?;
        }
        // `for (i = 0; i < (raf.length() & 4095); i++) raf.write(0);` - at the current file pointer.
        let mut i = 0u64;
        while i < (file.length() & 4095) {
            file.write(&[0])?;
            i += 1;
        }
        let sectors = (file.length() as i64 as i32) / 4096;
        if sectors < 0 {
            return Err(Fail::Runtime(RegionError::IllegalArgument));
        }
        *flags = SectorFlags(vec![true; sectors as usize]);
        flags.set(0, false)?;
        flags.set(1, false)?;
        file.seek(0)?;
        for loc in locations.iter_mut() {
            let v = file.read_int()?;
            *loc = v;
            if v != 0 && (v >> 8).wrapping_add(v & 0xFF) <= flags.size() {
                for k in 0..(v & 0xFF) {
                    flags.set((v >> 8) + k, false)?;
                }
            }
        }
        for t in save_times.iter_mut() {
            *t = file.read_int()?;
        }
        Ok(())
    }

    pub fn into_inner(self) -> F {
        self.file
    }

    pub fn file(&self) -> &F {
        &self.file
    }

    fn outside(x: i32, z: i32) -> bool {
        !(0..32).contains(&x) || !(0..32).contains(&z)
    }

    /// `chunkBlockInfo[x + z * 32]` (an int array: out-of-range is ArrayIndexOutOfBounds).
    fn slot(x: i32, z: i32) -> Result<usize, RegionError> {
        let i = x.wrapping_add(z.wrapping_mul(32));
        if (0..1024).contains(&i) {
            Ok(i as usize)
        } else {
            Err(RegionError::ArrayIndexOutOfBounds)
        }
    }

    pub fn has_chunk(&self, x: i32, z: i32) -> Result<bool, RegionError> {
        Ok(self.locations[Self::slot(x, z)?] != 0)
    }

    pub fn location(&self, x: i32, z: i32) -> Option<i32> {
        Self::slot(x, z).ok().map(|i| self.locations[i])
    }

    pub fn save_time(&self, x: i32, z: i32) -> Option<i32> {
        Self::slot(x, z).ok().map(|i| self.save_times[i])
    }

    /// `getChunkInputStream`: `None` wherever the original returns null (including caught IOExceptions).
    pub fn chunk_stream(&mut self, x: i32, z: i32) -> Option<ChunkStream> {
        if Self::outside(x, z) {
            return None;
        }
        let info = self.locations[(x + z * 32) as usize];
        if info == 0 {
            return None;
        }
        let sector = info >> 8;
        let count = info & 0xFF;
        if sector.wrapping_add(count) > self.flags.size() {
            return None;
        }
        self.file.seek(sector.wrapping_mul(4096) as i64).ok()?;
        let len = self.file.read_int().ok()?;
        if len > 4096i32.wrapping_mul(count) || len <= 0 {
            return None;
        }
        let compression = self.file.read_byte().ok()? as u8;
        if compression != 1 && compression != 2 && compression != COMPRESSION_ZSTD {
            return None;
        }
        let mut data = vec![0u8; (len - 1) as usize];
        // A single read(): a chunk cut off by the end of the file leaves zeros.
        self.file.read(&mut data).ok()?;
        if compression == 1 {
            // new GZIPInputStream(...) reads the header in its constructor: header errors -> null.
            if GzipInputStream::new(ByteArrayInputStream::new(&data)).is_err() {
                return None;
            }
        }
        Some(ChunkStream { compression, data })
    }

    /// `writeChunkData(x, z, data, size)` with `size = data.len()`. IOExceptions are swallowed (the rest of the
    /// method, including the save time, is skipped); runtime exceptions are returned.
    pub fn write_chunk(&mut self, x: i32, z: i32, data: &[u8]) -> Result<(), RegionError> {
        // (ZSTD-WIRE: `compression::compress_chunk` hands over a zstd frame or zlib bytes; a frame is stored as type 5, everything else as 2)
        let kind = if compression::is_zstd(data) { COMPRESSION_ZSTD } else { 2 };
        match self.write_chunk_body(x, z, data, kind) {
            Err(Fail::Runtime(e)) => Err(e),
            Err(Fail::Io) | Ok(()) => Ok(()),
        }
    }

    /// SAVE-AUDIT 4 (our own format, not vanilla's): a chunk that compresses to 256 sectors or more does not fit the sector count's byte;
    /// vanilla silently keeps the old copy. The region file then holds a one-sector stub whose compression byte is [`OVERSIZE_STUB`]
    /// (`chunk_stream` reads it as absent, as the older builds do) and the chunk's zlib bytes are in a side file the caller writes.
    pub fn write_oversize_stub(&mut self, x: i32, z: i32) -> Result<(), RegionError> {
        match self.write_chunk_body(x, z, &[], OVERSIZE_STUB) {
            Err(Fail::Runtime(e)) => Err(e),
            Err(Fail::Io) | Ok(()) => Ok(()),
        }
    }

    /// Whether the slot holds the [`OVERSIZE_STUB`] of [`RegionFile::write_oversize_stub`].
    pub fn is_oversize_stub(&mut self, x: i32, z: i32) -> bool {
        let Some(info) = self.location(x, z).filter(|&i| i != 0) else { return false };
        let sector = info >> 8;
        if sector.wrapping_add(info & 0xFF) > self.flags.size() {
            return false;
        }
        if self.file.seek(sector.wrapping_mul(4096) as i64).is_err() {
            return false;
        }
        matches!((self.file.read_int(), self.file.read_byte()), (Ok(1), Ok(b)) if b as u8 == OVERSIZE_STUB)
    }

    fn write_chunk_body(&mut self, x: i32, z: i32, data: &[u8], version: u8) -> Result<(), Fail> {
        let size = data.len() as i32;
        let slot = Self::slot(x, z)?;
        let info = self.locations[slot];
        let mut sector = info >> 8;
        let old_count = info & 0xFF;
        let needed = (size + 5) / 4096 + 1;
        if needed >= 256 {
            return Ok(());
        }
        if sector != 0 && old_count == needed {
            self.write_data(sector, data, version)?;
        } else {
            for k in 0..old_count {
                self.flags.set(sector + k, true)?;
            }
            let mut run_start = self.flags.0.iter().position(|&f| f).map_or(-1, |p| p as i32);
            let mut run = 0;
            if run_start != -1 {
                let mut k = run_start;
                while k < self.flags.size() {
                    if run != 0 {
                        if self.flags.get(k)? {
                            run += 1;
                        } else {
                            run = 0;
                        }
                    } else if self.flags.get(k)? {
                        run_start = k;
                        run = 1;
                    }
                    if run >= needed {
                        break;
                    }
                    k += 1;
                }
            }
            if run >= needed {
                sector = run_start;
                self.write_location(slot, sector << 8 | needed)?;
                for k in 0..needed {
                    self.flags.set(sector + k, false)?;
                }
                self.write_data(sector, data, version)?;
            } else {
                let len = self.file.length();
                self.file.seek(len as i64)?;
                sector = self.flags.size();
                for _ in 0..needed {
                    self.file.write(&[0u8; 4096])?;
                    self.flags.0.push(false);
                }
                self.write_data(sector, data, version)?;
                self.write_location(slot, sector << 8 | needed)?;
            }
        }
        let t = (self.clock)();
        self.save_times[slot] = t;
        self.file.seek(4096 + slot as i64 * 4)?;
        self.file.write_int(t)?;
        Ok(())
    }

    fn write_data(&mut self, sector: i32, data: &[u8], version: u8) -> Result<(), IoError> {
        self.file.seek(sector.wrapping_mul(4096) as i64)?;
        self.file.write_int(data.len() as i32 + 1)?;
        self.file.write(&[version])?;
        self.file.write(data)
    }

    fn write_location(&mut self, slot: usize, info: i32) -> Result<(), IoError> {
        self.locations[slot] = info;
        self.file.seek(slot as i64 * 4)?;
        self.file.write_int(info)
    }

    /// Compress `nbt` like `getChunkOutputStream` (DeflaterOutputStream) and store it. Out-of-range chunks get a
    /// null stream in the original, so the caller fails with NullPointerException.
    pub fn write_chunk_nbt(&mut self, x: i32, z: i32, uncompressed: &[u8]) -> Result<(), RegionError> {
        if Self::outside(x, z) {
            return Err(RegionError::NullPointer);
        }
        self.write_chunk(x, z, &compression::compress_chunk(uncompressed))
    }
}
