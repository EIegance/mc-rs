//! `java.util.zip` as used by the game.
//!
//! Writing: `GZIPOutputStream` (level.dat, player data) and `DeflaterOutputStream` (region chunks), via statically
//! linked C zlib, which reproduces the JVM's output byte for byte (oracle/golden/compress.golden).
//!
//! Reading: [`InflaterInputStream`] and [`GzipInputStream`] port JDK 8's streams on top of zlib's `inflate`, with
//! the JDK's buffering (512-byte input fills), its native `Inflater` contract and `GZIPInputStream`'s header and
//! trailer handling. Combined with `mc_jvm::io::{BufferedInputStream, DataInputStream}` they read exactly the
//! bytes the game reads, so damage the game never reaches is never reported (oracle/golden/streamread.golden).

use std::io::Write;

use flate2::write::{DeflateEncoder, ZlibEncoder};
use flate2::{Compression, Crc, Decompress, FlushDecompress, Status};
use mc_jvm::io::{JavaInputStream, JavaIoError};

/// `Deflater.DEFAULT_COMPRESSION` (-1) = zlib level 6.
const LEVEL: u32 = 6;

/// Java's `GZIPOutputStream` header: magic, CM=8, FLG=0, MTIME=0, XFL=0, OS=0.
const GZIP_HEADER: [u8; 10] = [0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0];

/// `InflaterInputStream` / `GZIPInputStream` default buffer size.
const INPUT_BUFFER: usize = 512;

/// `DeflaterOutputStream` (zlib wrapper), as used for region chunks.
pub fn zlib_compress(data: &[u8]) -> Vec<u8> {
    let mut e = ZlibEncoder::new(Vec::new(), Compression::new(LEVEL));
    e.write_all(data).expect("in-memory write");
    e.finish().expect("in-memory write")
}

/// `GZIPOutputStream`: Java's fixed header, raw deflate, CRC32 and ISIZE (little-endian).
pub fn gzip_compress(data: &[u8]) -> Vec<u8> {
    let mut e = DeflateEncoder::new(Vec::new(), Compression::new(LEVEL));
    e.write_all(data).expect("in-memory write");
    let body = e.finish().expect("in-memory write");
    let mut out = GZIP_HEADER.to_vec();
    out.extend_from_slice(&body);
    let mut crc = Crc::new();
    crc.update(data);
    out.extend_from_slice(&crc.sum().to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out
}

/// `java.util.zip.Inflater` (JDK 8: Java fields + native `inflateBytes`).
struct Inflater {
    z: Decompress,
    nowrap: bool,
    /// Unconsumed input: `buf[off .. off + len]` in Java; we keep a copy of the slice.
    input: Vec<u8>,
    off: usize,
    finished: bool,
    need_dict: bool,
    bytes_written: u64,
}

impl Inflater {
    fn new(nowrap: bool) -> Self {
        Self {
            z: Decompress::new(!nowrap),
            nowrap,
            input: Vec::new(),
            off: 0,
            finished: false,
            need_dict: false,
            bytes_written: 0,
        }
    }

    fn set_input(&mut self, data: &[u8]) {
        self.input = data.to_vec();
        self.off = 0;
    }

    fn remaining(&self) -> usize {
        self.input.len() - self.off
    }

    fn needs_input(&self) -> bool {
        self.remaining() == 0
    }

    fn reset(&mut self) {
        self.z = Decompress::new(!self.nowrap);
        self.input.clear();
        self.off = 0;
        self.finished = false;
        self.need_dict = false;
        self.bytes_written = 0;
    }

    /// `inflate(b, off, len)`: bytes produced; `Err(Zip)` for `DataFormatException`.
    fn inflate(&mut self, out: &mut [u8]) -> Result<usize, JavaIoError> {
        let in_before = self.z.total_in();
        let out_before = self.z.total_out();
        // Java calls inflate(strm, Z_PARTIAL_FLUSH); for inflate only Z_FINISH/Z_BLOCK change behaviour.
        let r = self.z.decompress(&self.input[self.off..], out, FlushDecompress::None);
        let consumed = (self.z.total_in() - in_before) as usize;
        let produced = (self.z.total_out() - out_before) as usize;
        match r {
            Ok(Status::StreamEnd) => {
                self.finished = true;
                self.off += consumed;
                self.bytes_written += produced as u64;
                Ok(produced)
            }
            Ok(Status::Ok) => {
                self.off += consumed;
                self.bytes_written += produced as u64;
                Ok(produced)
            }
            // Z_BUF_ERROR: no progress possible; Java returns 0 without touching its fields.
            Ok(Status::BufError) => Ok(0),
            Err(e) if e.needs_dictionary().is_some() => {
                // Z_NEED_DICT: needDict = true, input consumed so far is accounted, returns 0.
                self.need_dict = true;
                self.off += consumed;
                Ok(0)
            }
            Err(_) => Err(JavaIoError::Zip),
        }
    }
}

// ---- zstd (ZSTD-WIRE: our own chunk packets, region chunks and LOD blobs; vanilla files and peers stay zlib) -------------------------

/// The first four bytes of every zstd frame. No zlib stream starts with them (`0x28 0xB5` fails zlib's header check: the 16-bit value must be a
/// multiple of 31), so a reader tells the two codecs apart by looking at the data: nothing is tagged twice.
pub const ZSTD_MAGIC: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];

/// Level of the chunk packets: by measurement (crates/mc-server/tests/zstd_bench.rs, real chunks) level 5 is within 3 % of zlib 6's size at a
/// quarter of its CPU; level 1 is 12x cheaper but 15 % bigger on the wire.
pub const ZSTD_WIRE_LEVEL: i32 = 5;
/// Level of region chunks: 5 % smaller than zlib 6 at half its CPU (level 12 and up cost 2-3x zlib for 1 % more).
pub const ZSTD_DISK_LEVEL: i32 = 9;
/// Largest chunk we inflate from a zstd frame (a vanilla chunk is below 1 MB; this bounds a frame that lies about its size).
pub const ZSTD_MAX_OUT: usize = 64 << 20;

/// Whether `data` is a zstd frame (see [`ZSTD_MAGIC`]).
pub fn is_zstd(data: &[u8]) -> bool {
    data.len() >= 4 && data[..4] == ZSTD_MAGIC
}

thread_local! {
    static ZSTD_ENC: std::cell::RefCell<Option<(i32, zstd::bulk::Compressor<'static>)>> = const { std::cell::RefCell::new(None) };
    static ZSTD_DEC: std::cell::RefCell<Option<zstd::bulk::Decompressor<'static>>> = const { std::cell::RefCell::new(None) };
}

/// One zstd frame of `data` at `level` (the frame carries the content size). The context is kept per thread: making one costs more than a small
/// chunk's compression at level 1.
pub fn zstd_compress(data: &[u8], level: i32) -> Vec<u8> {
    ZSTD_ENC.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.as_ref().is_none_or(|(l, _)| *l != level) {
            *slot = Some((level, zstd::bulk::Compressor::new(level).expect("zstd context")));
        }
        slot.as_mut().unwrap().1.compress(data).expect("in-memory zstd")
    })
}

/// The bytes of a zstd frame; `Err(Zip)` for a corrupt one or one larger than `limit`.
pub fn zstd_decompress(input: &[u8], limit: usize) -> Result<Vec<u8>, JavaIoError> {
    let size = zstd::zstd_safe::get_frame_content_size(input).ok().flatten();
    match size {
        Some(n) if n as usize <= limit => {
            let mut out = vec![0u8; n as usize];
            let got = zstd_decompress_into(input, &mut out)?;
            out.truncate(got);
            Ok(out)
        }
        Some(_) => Err(JavaIoError::Zip),
        None => {
            use std::io::Read;
            let mut out = Vec::new();
            let dec = zstd::stream::read::Decoder::new(input).map_err(|_| JavaIoError::Zip)?;
            dec.take(limit as u64 + 1).read_to_end(&mut out).map_err(|_| JavaIoError::Zip)?;
            if out.len() > limit {
                return Err(JavaIoError::Zip);
            }
            Ok(out)
        }
    }
}

/// A zstd frame inflated into `out`; the bytes produced. `Err(Zip)` when it is corrupt or does not fit.
pub fn zstd_decompress_into(input: &[u8], out: &mut [u8]) -> Result<usize, JavaIoError> {
    ZSTD_DEC.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.is_none() {
            *slot = Some(zstd::bulk::Decompressor::new().map_err(|_| JavaIoError::Zip)?);
        }
        slot.as_mut().unwrap().decompress_to_buffer(input, out).map_err(|_| JavaIoError::Zip)
    })
}

static ZSTD_STORE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether region chunks are written as zstd. The library default is off (zlib, the vanilla bytes: the oracle tests and every golden run
/// with it); the game's binaries call [`init_codec_from_env`] at start-up.
pub fn zstd_store_enabled() -> bool {
    ZSTD_STORE.load(std::sync::atomic::Ordering::Relaxed)
}

/// Switch region chunk writing between zstd (type 5) and zlib (type 2). Reading handles both whatever this says.
pub fn set_zstd_store(on: bool) {
    ZSTD_STORE.store(on, std::sync::atomic::Ordering::Relaxed);
    // (the LOD store's sections follow the same switch)
    mc_lod::codec::set_zstd_write(on);
}

/// Whether the environment asks for zlib everywhere (`MC_CHUNK_CODEC=zlib`): the escape hatch of the zstd default.
pub fn env_forces_zlib() -> bool {
    std::env::var("MC_CHUNK_CODEC").is_ok_and(|v| v.eq_ignore_ascii_case("zlib"))
}

/// The game's start-up: zstd for region chunks and LOD sections unless `MC_CHUNK_CODEC=zlib` (a server reads the same variable for its chunk packets).
pub fn init_codec_from_env() {
    set_zstd_store(!env_forces_zlib());
}

/// The stored form of one chunk's NBT: zstd (disk level) when [`zstd_store_enabled`], else the vanilla zlib bytes. `RegionFile::write_chunk` tells
/// the two apart by the data and writes the matching compression type.
pub fn compress_chunk(raw: &[u8]) -> Vec<u8> {
    if zstd_store_enabled() {
        zstd_compress(raw, ZSTD_DISK_LEVEL)
    } else {
        zlib_compress(raw)
    }
}

/// `Inflater inf = new Inflater(); inf.setInput(input); inf.inflate(out)`: ONE inflate call (a truncated stream just
/// stops, a missing dictionary yields nothing); a corrupt stream is `Err(Zip)` (`DataFormatException`). Returns the
/// bytes produced.
pub fn inflate_once(input: &[u8], out: &mut [u8]) -> Result<usize, JavaIoError> {
    if is_zstd(input) {
        return zstd_decompress_into(input, out);
    }
    let mut inf = Inflater::new(false);
    inf.set_input(input);
    inf.inflate(out)
}

/// Shared core of `InflaterInputStream` (and of `GZIPInputStream`, which extends it).
struct InflaterCore<S> {
    src: S,
    inf: Inflater,
    /// `buf` and `len` of InflaterInputStream: the last `fill()`.
    buf: Vec<u8>,
    len: usize,
    reach_eof: bool,
}

impl<S: JavaInputStream> InflaterCore<S> {
    /// `fill()`: one `in.read(buf, 0, buf.length)`; end of input is `EOFException`.
    fn fill(&mut self) -> Result<(), JavaIoError> {
        let n = self.src.read_into(&mut self.buf)?;
        if n == -1 {
            return Err(JavaIoError::Eof); // "Unexpected end of ZLIB input stream"
        }
        self.len = n as usize;
        let filled = self.buf[..self.len].to_vec();
        self.inf.set_input(&filled);
        Ok(())
    }

    /// `InflaterInputStream.read(b, off, len)`.
    fn read_into(&mut self, out: &mut [u8]) -> Result<i32, JavaIoError> {
        if out.is_empty() {
            return Ok(0);
        }
        loop {
            let n = self.inf.inflate(out)?;
            if n != 0 {
                return Ok(n as i32);
            }
            if self.inf.finished || self.inf.need_dict {
                self.reach_eof = true;
                return Ok(-1);
            }
            if self.inf.needs_input() {
                self.fill()?;
            }
        }
    }

    fn available(&self) -> i32 {
        if self.reach_eof { 0 } else { 1 }
    }
}

/// `new InflaterInputStream(in)` (zlib format, default `Inflater`, 512-byte buffer).
pub struct InflaterInputStream<S> {
    core: InflaterCore<S>,
}

impl<S: JavaInputStream> InflaterInputStream<S> {
    pub fn new(src: S) -> Self {
        Self {
            core: InflaterCore { src, inf: Inflater::new(false), buf: vec![0; INPUT_BUFFER], len: 0, reach_eof: false },
        }
    }
}

impl<S: JavaInputStream> JavaInputStream for InflaterInputStream<S> {
    fn read_into(&mut self, out: &mut [u8]) -> Result<i32, JavaIoError> {
        self.core.read_into(out)
    }

    fn available(&mut self) -> Result<i32, JavaIoError> {
        Ok(self.core.available())
    }
}

/// `new GZIPInputStream(in)`: reads and checks the header in the constructor.
pub struct GzipInputStream<S> {
    core: InflaterCore<S>,
    crc: Crc,
    eos: bool,
}

const FHCRC: u8 = 2;
const FEXTRA: u8 = 4;
const FNAME: u8 = 8;
const FCOMMENT: u8 = 16;

/// A byte source for header/trailer parsing: first the inflater's unused input (Java's
/// `SequenceInputStream(ByteArrayInputStream(buf, len - n, n), in)`), then the raw stream.
struct TailSource<'a, S> {
    pending: &'a [u8],
    pos: usize,
    src: &'a mut S,
}

impl<S: JavaInputStream> TailSource<'_, S> {
    fn read(&mut self) -> Result<i32, JavaIoError> {
        if self.pos < self.pending.len() {
            self.pos += 1;
            return Ok(self.pending[self.pos - 1] as i32);
        }
        self.src.read()
    }
}

/// `GZIPInputStream.readHeader(in)` over a [`TailSource`]: returns the header length. Every byte read (incl.
/// skipped ones) passes through a `CheckedInputStream`, so the FHCRC check covers them all.
fn read_gzip_header<T: JavaInputStream>(t: &mut TailSource<'_, T>) -> Result<usize, JavaIoError> {
    let mut seen: Vec<u8> = Vec::new();
    fn ubyte<T: JavaInputStream>(t: &mut TailSource<'_, T>, seen: &mut Vec<u8>) -> Result<u32, JavaIoError> {
        let b = t.read()?;
        if b == -1 {
            return Err(JavaIoError::Eof);
        }
        seen.push(b as u8);
        Ok(b as u32)
    }
    fn ushort<T: JavaInputStream>(t: &mut TailSource<'_, T>, seen: &mut Vec<u8>) -> Result<u32, JavaIoError> {
        let b = ubyte(t, seen)?;
        Ok((ubyte(t, seen)? << 8) | b)
    }
    /// `skipBytes`: reads of up to 128 bytes through the checked stream.
    fn skip<T: JavaInputStream>(t: &mut TailSource<'_, T>, seen: &mut Vec<u8>, mut n: usize) -> Result<(), JavaIoError> {
        while n > 0 {
            let want = n.min(128);
            if t.pos < t.pending.len() {
                let k = want.min(t.pending.len() - t.pos);
                seen.extend_from_slice(&t.pending[t.pos..t.pos + k]);
                t.pos += k;
                n -= k;
                continue;
            }
            let mut tmp = vec![0u8; want];
            let len = t.src.read_into(&mut tmp)?;
            if len == -1 {
                return Err(JavaIoError::Eof);
            }
            seen.extend_from_slice(&tmp[..len as usize]);
            n -= len as usize;
        }
        Ok(())
    }
    if ushort(t, &mut seen)? != 0x8b1f {
        return Err(JavaIoError::Zip); // "Not in GZIP format"
    }
    if ubyte(t, &mut seen)? != 8 {
        return Err(JavaIoError::Zip); // "Unsupported compression method"
    }
    let flg = ubyte(t, &mut seen)? as u8;
    skip(t, &mut seen, 6)?;
    let mut n = 2 + 2 + 6;
    if flg & FEXTRA == FEXTRA {
        let m = ushort(t, &mut seen)? as usize;
        skip(t, &mut seen, m)?;
        n += m + 2;
    }
    for flag in [FNAME, FCOMMENT] {
        if flg & flag == flag {
            loop {
                n += 1;
                if ubyte(t, &mut seen)? == 0 {
                    break;
                }
            }
        }
    }
    if flg & FHCRC == FHCRC {
        let mut c = Crc::new();
        c.update(&seen);
        let v = c.sum() & 0xffff;
        if ushort(t, &mut seen)? != v {
            return Err(JavaIoError::Zip); // "Corrupt GZIP header"
        }
        n += 2;
    }
    Ok(n)
}

impl<S: JavaInputStream> GzipInputStream<S> {
    /// `new GZIPInputStream(in)`: header errors are thrown here (raw ZipException / EOFException).
    pub fn new(mut src: S) -> Result<Self, JavaIoError> {
        let mut tail = TailSource { pending: &[], pos: 0, src: &mut src };
        read_gzip_header(&mut tail)?;
        Ok(Self {
            core: InflaterCore { src, inf: Inflater::new(true), buf: vec![0; INPUT_BUFFER], len: 0, reach_eof: false },
            crc: Crc::new(),
            eos: false,
        })
    }

    /// `readTrailer()`: true at end of stream, false when another member follows (its header is consumed).
    fn read_trailer(&mut self) -> Result<bool, JavaIoError> {
        let n = self.core.inf.remaining();
        let pending: Vec<u8> = if n > 0 { self.core.buf[self.core.len - n..self.core.len].to_vec() } else { Vec::new() };
        let crc_value = self.crc.sum();
        let written = self.core.inf.bytes_written as u32;
        let (more, header_len, consumed_pending) = {
            let mut tail = TailSource { pending: &pending, pos: 0, src: &mut self.core.src };
            let read_uint = |t: &mut TailSource<'_, S>| -> Result<u32, JavaIoError> {
                let mut v = [0u32; 4];
                for b in &mut v {
                    let x = t.read()?;
                    if x == -1 {
                        return Err(JavaIoError::Eof);
                    }
                    *b = x as u32;
                }
                Ok(v[0] | v[1] << 8 | v[2] << 16 | v[3] << 24)
            };
            // Left-to-right: CRC first; ISIZE only read if the CRC matched.
            if read_uint(&mut tail)? != crc_value || read_uint(&mut tail)? != written {
                return Err(JavaIoError::Zip); // "Corrupt GZIP trailer"
            }
            if tail.src.available()? > 0 || n > 26 {
                match read_gzip_header(&mut tail) {
                    Ok(h) => (true, h, tail.pos),
                    Err(_) => return Ok(true), // malformed following data is ignored
                }
            } else {
                return Ok(true);
            }
        };
        debug_assert!(more);
        let m = 8 + header_len;
        self.core.inf.reset();
        if n > m {
            let start = self.core.len - n + m;
            let rest = self.core.buf[start..self.core.len].to_vec();
            self.core.inf.set_input(&rest);
        }
        let _ = consumed_pending;
        Ok(false)
    }
}

impl<S: JavaInputStream> JavaInputStream for GzipInputStream<S> {
    fn read_into(&mut self, out: &mut [u8]) -> Result<i32, JavaIoError> {
        loop {
            if self.eos {
                return Ok(-1);
            }
            let n = self.core.read_into(out)?;
            if n == -1 {
                if self.read_trailer()? {
                    self.eos = true;
                } else {
                    // `return this.read(buf, off, len)` with a fresh member
                    self.core.reach_eof = false;
                    self.crc.reset();
                    continue;
                }
            } else {
                self.crc.update(&out[..n as usize]);
                return Ok(n);
            }
        }
    }

    fn available(&mut self) -> Result<i32, JavaIoError> {
        Ok(self.core.available())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_jvm::io::{BufferedInputStream, ByteArrayInputStream, DataInputStream};

    fn read_all<S: JavaInputStream>(mut s: S) -> Result<Vec<u8>, JavaIoError> {
        let mut out = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            let n = s.read_into(&mut buf)?;
            if n <= 0 {
                return Ok(out);
            }
            out.extend_from_slice(&buf[..n as usize]);
        }
    }

    #[test]
    fn streams_round_trip() {
        let data = b"hello hello hello world".repeat(500);
        let z = zlib_compress(&data);
        assert_eq!(read_all(InflaterInputStream::new(ByteArrayInputStream::new(&z))).unwrap(), data);
        let gz = gzip_compress(&data);
        let g = GzipInputStream::new(ByteArrayInputStream::new(&gz)).unwrap();
        assert_eq!(read_all(BufferedInputStream::new(g)).unwrap(), data);
        let mut two = gz.clone();
        two.extend_from_slice(&gz);
        let g = GzipInputStream::new(ByteArrayInputStream::new(&two)).unwrap();
        assert_eq!(read_all(g).unwrap().len(), data.len() * 2, "concatenated members");
        let mut d = DataInputStream::new(BufferedInputStream::new(InflaterInputStream::new(ByteArrayInputStream::new(&z))));
        assert_eq!(d.read_fully(5).unwrap(), b"hello");
    }
}
