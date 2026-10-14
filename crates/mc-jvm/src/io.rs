//! `java.io` streams as the game uses them, with JDK 8's exact read patterns and failure modes.
//!
//! The call pattern matters for fidelity: the game parses NBT straight from decompressing streams, so which
//! bytes get decompressed (and so which corruption is ever noticed) depends on how `DataInputStream` and
//! `BufferedInputStream` request data. Ported from the JDK 8 bytecode (verified with javap):
//! - `DataInputStream.readByte/readShort/readInt` use single-byte `read()`s (`readShort`/`readInt` read every
//!   byte before checking for EOF); `readLong`, `readUTF` bodies and byte arrays use `readFully`.
//! - `BufferedInputStream` (8192): `read()` fills the buffer with one `read(buf, 0, 8192)`; `read(b, off, len)`
//!   bypasses the buffer when it is empty and `len >= 8192`, and keeps reading while `available() > 0`.

use crate::jstring::JString;

/// The `java.io.IOException` subclasses that the game's IO code can observe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JavaIoError {
    /// `EOFException`
    Eof,
    /// `UTFDataFormatException`
    UtfDataFormat,
    /// `java.util.zip.ZipException` (corrupt compressed data, bad GZIP header/trailer)
    Zip,
}

impl JavaIoError {
    pub fn java_class(self) -> &'static str {
        match self {
            JavaIoError::Eof => "EOFException",
            JavaIoError::UtfDataFormat => "UTFDataFormatException",
            JavaIoError::Zip => "ZipException",
        }
    }
}

/// `java.io.InputStream`.
pub trait JavaInputStream {
    /// `read()`: a byte (0..=255) or -1 at end of stream.
    fn read(&mut self) -> Result<i32, JavaIoError> {
        let mut b = [0u8; 1];
        let n = self.read_into(&mut b)?;
        Ok(if n <= 0 { -1 } else { b[0] as i32 })
    }

    /// `read(b, 0, b.length)`: bytes read, or -1 at end of stream. Only called with a non-empty buffer.
    fn read_into(&mut self, buf: &mut [u8]) -> Result<i32, JavaIoError>;

    /// `available()`.
    fn available(&mut self) -> Result<i32, JavaIoError>;
}

/// `java.io.ByteArrayInputStream` (also models `FileInputStream` on a regular file: same read and
/// `available()` behaviour).
pub struct ByteArrayInputStream<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> ByteArrayInputStream<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    pub fn remaining(&self) -> usize {
        self.buf.len() - self.pos
    }
}

impl JavaInputStream for ByteArrayInputStream<'_> {
    fn read(&mut self) -> Result<i32, JavaIoError> {
        if self.pos < self.buf.len() {
            self.pos += 1;
            Ok(self.buf[self.pos - 1] as i32)
        } else {
            Ok(-1)
        }
    }

    fn read_into(&mut self, out: &mut [u8]) -> Result<i32, JavaIoError> {
        if self.pos >= self.buf.len() {
            return Ok(-1);
        }
        let n = out.len().min(self.buf.len() - self.pos);
        out[..n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n as i32)
    }

    fn available(&mut self) -> Result<i32, JavaIoError> {
        Ok(self.remaining().min(i32::MAX as usize) as i32)
    }
}

/// `java.io.BufferedInputStream` with the default 8192-byte buffer (no mark support needed by the game).
pub struct BufferedInputStream<S> {
    inner: S,
    buf: Vec<u8>,
    count: usize,
    pos: usize,
}

impl<S: JavaInputStream> BufferedInputStream<S> {
    pub fn new(inner: S) -> Self {
        Self { inner, buf: vec![0; 8192], count: 0, pos: 0 }
    }

    pub fn inner(&self) -> &S {
        &self.inner
    }

    /// `fill()` without a mark: one `read(buf, 0, buf.length)`.
    fn fill(&mut self) -> Result<(), JavaIoError> {
        self.pos = 0;
        self.count = 0;
        let n = self.inner.read_into(&mut self.buf)?;
        if n > 0 {
            self.count = n as usize;
        }
        Ok(())
    }

    fn read1(&mut self, out: &mut [u8]) -> Result<i32, JavaIoError> {
        let mut avail = self.count - self.pos;
        if avail == 0 {
            if out.len() >= self.buf.len() {
                return self.inner.read_into(out);
            }
            self.fill()?;
            avail = self.count - self.pos;
            if avail == 0 {
                return Ok(-1);
            }
        }
        let cnt = avail.min(out.len());
        out[..cnt].copy_from_slice(&self.buf[self.pos..self.pos + cnt]);
        self.pos += cnt;
        Ok(cnt as i32)
    }
}

impl<S: JavaInputStream> JavaInputStream for BufferedInputStream<S> {
    fn read(&mut self) -> Result<i32, JavaIoError> {
        if self.pos >= self.count {
            self.fill()?;
            if self.pos >= self.count {
                return Ok(-1);
            }
        }
        self.pos += 1;
        Ok(self.buf[self.pos - 1] as i32)
    }

    fn read_into(&mut self, out: &mut [u8]) -> Result<i32, JavaIoError> {
        let mut n = 0usize;
        loop {
            let nread = self.read1(&mut out[n..])?;
            if nread <= 0 {
                return Ok(if n == 0 { nread } else { n as i32 });
            }
            n += nread as usize;
            if n >= out.len() {
                return Ok(n as i32);
            }
            if self.inner.available()? <= 0 {
                return Ok(n as i32);
            }
        }
    }

    fn available(&mut self) -> Result<i32, JavaIoError> {
        let n = (self.count - self.pos) as i32;
        let avail = self.inner.available()?;
        Ok(if n > i32::MAX - avail { i32::MAX } else { n + avail })
    }
}

/// Largest single `read` request we pass down. Java asks for the whole remaining array at once; no stream in
/// the chain can return more than this in one call (one 512-byte inflater fill yields at most ~528 KiB), so
/// splitting larger requests does not change the sequence of underlying reads, and avoids allocating
/// attacker-controlled sizes up front.
const MAX_CHUNK: usize = 4 << 20;

/// `java.io.DataInputStream`.
pub struct DataInputStream<S> {
    inner: S,
}

impl<S: JavaInputStream> DataInputStream<S> {
    pub fn new(inner: S) -> Self {
        Self { inner }
    }

    pub fn inner(&self) -> &S {
        &self.inner
    }

    pub fn into_inner(self) -> S {
        self.inner
    }

    /// `readFully(new byte[len])`.
    ///
    /// The stream sees the same `read_into` calls as before PERF.md 10.3 (requests of `min(rest, MAX_CHUNK)` until
    /// `len` bytes are in); the bytes are read straight into the result instead of through a second buffer.
    pub fn read_fully(&mut self, len: usize) -> Result<Vec<u8>, JavaIoError> {
        let mut out = Vec::with_capacity(len.min(MAX_CHUNK));
        while out.len() < len {
            let start = out.len();
            let want = (len - start).min(MAX_CHUNK);
            out.resize(start + want, 0);
            let n = self.inner.read_into(&mut out[start..start + want])?;
            if n < 0 {
                return Err(JavaIoError::Eof);
            }
            out.truncate(start + n as usize);
        }
        Ok(out)
    }

    /// `readFully` into `buf` (the same `read_into` calls as [`Self::read_fully`] of `buf.len()` bytes).
    fn read_fully_into(&mut self, buf: &mut [u8]) -> Result<(), JavaIoError> {
        let mut done = 0;
        while done < buf.len() {
            let want = (buf.len() - done).min(MAX_CHUNK);
            let n = self.inner.read_into(&mut buf[done..done + want])?;
            if n < 0 {
                return Err(JavaIoError::Eof);
            }
            done += n as usize;
        }
        Ok(())
    }

    pub fn read_byte(&mut self) -> Result<i8, JavaIoError> {
        let c = self.inner.read()?;
        if c < 0 {
            return Err(JavaIoError::Eof);
        }
        Ok(c as i8)
    }

    fn read_n_singles<const N: usize>(&mut self) -> Result<[u8; N], JavaIoError> {
        let mut b = [0i32; N];
        for v in &mut b {
            *v = self.inner.read()?;
        }
        if b.iter().any(|&v| v < 0) {
            return Err(JavaIoError::Eof);
        }
        Ok(b.map(|v| v as u8))
    }

    pub fn read_unsigned_short(&mut self) -> Result<u16, JavaIoError> {
        Ok(u16::from_be_bytes(self.read_n_singles::<2>()?))
    }

    pub fn read_short(&mut self) -> Result<i16, JavaIoError> {
        Ok(i16::from_be_bytes(self.read_n_singles::<2>()?))
    }

    pub fn read_int(&mut self) -> Result<i32, JavaIoError> {
        Ok(i32::from_be_bytes(self.read_n_singles::<4>()?))
    }

    pub fn read_long(&mut self) -> Result<i64, JavaIoError> {
        Ok(i64::from_be_bytes(self.read_fully(8)?.try_into().unwrap()))
    }

    /// `readFloat` = `Float.intBitsToFloat(readInt())`: bits preserved.
    pub fn read_float(&mut self) -> Result<f32, JavaIoError> {
        Ok(f32::from_bits(self.read_int()? as u32))
    }

    pub fn read_double(&mut self) -> Result<f64, JavaIoError> {
        Ok(f64::from_bits(self.read_long()? as u64))
    }

    /// `readUTF`: unsigned-short length, `readFully`, then modified UTF-8 decoding.
    pub fn read_utf(&mut self) -> Result<JString, JavaIoError> {
        let len = self.read_unsigned_short()? as usize;
        // (NBT names and short strings: no heap buffer for the bytes, only the string itself)
        if len <= 256 {
            let mut buf = [0u8; 256];
            self.read_fully_into(&mut buf[..len])?;
            return JString::from_modified_utf8(&buf[..len]);
        }
        let bytes = self.read_fully(len)?;
        JString::from_modified_utf8(&bytes)
    }
}

/// A `DataOutputStream` into a `Vec<u8>`.
#[derive(Default)]
pub struct DataOutput {
    pub buf: Vec<u8>,
}

impl DataOutput {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn write_byte(&mut self, v: i8) {
        self.buf.push(v as u8);
    }

    pub fn write_bytes(&mut self, v: &[u8]) {
        self.buf.extend_from_slice(v);
    }

    pub fn write_short(&mut self, v: i16) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    pub fn write_int(&mut self, v: i32) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    pub fn write_long(&mut self, v: i64) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    /// `writeFloat` = `writeInt(Float.floatToIntBits(v))`: every NaN is written as `0x7fc00000`.
    pub fn write_float(&mut self, v: f32) {
        self.write_int(if v.is_nan() { 0x7fc0_0000 } else { v.to_bits() as i32 });
    }

    /// `writeDouble` = `writeLong(Double.doubleToLongBits(v))`: every NaN is written as `0x7ff8000000000000`.
    pub fn write_double(&mut self, v: f64) {
        self.write_long(if v.is_nan() { 0x7ff8_0000_0000_0000 } else { v.to_bits() as i64 });
    }

    pub fn write_utf(&mut self, s: &JString) -> Result<(), JavaIoError> {
        s.write_modified_utf8(&mut self.buf)
    }
}

#[cfg(test)]
mod read_tests {
    use super::*;

    /// A stream that hands out at most 3 bytes per read and records each request's length.
    struct Trickle<'a> {
        data: &'a [u8],
        pos: usize,
        asks: Vec<usize>,
    }

    impl JavaInputStream for Trickle<'_> {
        fn read_into(&mut self, buf: &mut [u8]) -> Result<i32, JavaIoError> {
            self.asks.push(buf.len());
            if self.pos >= self.data.len() {
                return Ok(-1);
            }
            let n = buf.len().min(3).min(self.data.len() - self.pos);
            buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
            self.pos += n;
            Ok(n as i32)
        }
        fn available(&mut self) -> Result<i32, JavaIoError> {
            Ok((self.data.len() - self.pos) as i32)
        }
    }

    /// Short and long UTF strings and `read_fully` over partial reads: the bytes, the requests the stream sees (the
    /// remaining length each time), and EOF in the middle.
    #[test]
    fn partial_reads_and_requests() {
        for len in [0usize, 1, 5, 200, 255, 256, 257, 1000] {
            let s: String = (0..len).map(|i| if i % 7 == 0 { '\u{e9}' } else { (b'a' + (i % 26) as u8) as char }).collect();
            let mut w = DataOutput::new();
            w.write_utf(&JString::from(s.as_str())).unwrap();
            let mut r = DataInputStream::new(Trickle { data: &w.buf, pos: 0, asks: vec![] });
            assert_eq!(r.read_utf().unwrap().to_string_lossy(), s);
            // the 2-byte length (two single reads), then each request asks for what is still missing
            let blen = w.buf.len() - 2;
            let want: Vec<usize> = (0..blen).step_by(3).map(|done| blen - done).collect();
            assert_eq!(&r.inner().asks[2..], &want[..], "len {len}");
        }
        let data: Vec<u8> = (0..20).collect();
        let mut r = DataInputStream::new(Trickle { data: &data, pos: 0, asks: vec![] });
        assert_eq!(r.read_fully(8).unwrap(), (0..8).collect::<Vec<u8>>());
        assert_eq!(r.inner().asks, vec![8, 5, 2]);
        assert!(matches!(r.read_fully(13), Err(JavaIoError::Eof)));
    }
}
