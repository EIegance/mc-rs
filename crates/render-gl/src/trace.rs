//! The GL call trace (feature `gl-trace`; docs/decisions/pending/s0-gl-trace.md). `build.rs` wraps every GL command the sources
//! call; each wrapper calls the real function, then records the call here when `MC_GL_TRACE=<file>` is set (one relaxed atomic
//! load when it is not).
//!
//! File format (`tools/scripts/gltrace.py` reads it): the magic `GLTRACE1\n`, the metadata (count, then key and value as
//! length-prefixed strings: the driver's vendor, renderer, version and a hash of the extensions string), the function table (count,
//! then name and kinds string per function; the id of a function is its index + 1), then records until the end of the file. A
//! record is `id`, the number of words, the words, all LEB128 varints. Id 0 is a frame mark (`trace_frame`). The first words of a
//! record are the arguments in order (floats and doubles as their bits, integers as their unsigned bits of the type's width, a
//! pointer as a content hash or 0); then the return value, then data read out of the call (out-values, name lists, hashes).
//! The pointers themselves are never recorded (they differ from run to run).

use crate::gl;
use std::ffi::c_void;
use std::io::Write;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, MutexGuard};

include!(concat!(env!("OUT_DIR"), "/gl_trace_table.rs"));

const OFF: u8 = 1;
const ON: u8 = 2;
static STATE: AtomicU8 = AtomicU8::new(0);
static TRACER: Mutex<Option<Tracer>> = Mutex::new(None);

/// Client array slots: vertex, colour, normal, then one texture-coordinate array per unit.
pub const ARR_VERTEX: usize = 0;
pub const ARR_COLOR: usize = 1;
pub const ARR_NORMAL: usize = 2;
/// Marker: `set_array` adds the client-active unit to the slot.
pub const ARR_TEXCOORD: usize = 3;
const UNITS: usize = 8;
const SLOTS: usize = 3 + UNITS;

#[derive(Clone, Copy, Default)]
struct Array {
    enabled: bool,
    size: i32,
    ty: u32,
    stride: i32,
    ptr: usize,
}

pub struct Tracer {
    out: Box<dyn Write + Send>,
    id: u64,
    words: Vec<u64>,
    arrays: [Array; SLOTS],
    client_unit: usize,
    unpack_align: i32,
    pack_align: i32,
}

/// True when the trace is on (the environment is read at the first call).
#[inline]
pub fn on() -> bool {
    match STATE.load(Ordering::Relaxed) {
        ON => true,
        OFF => false,
        _ => init(),
    }
}

#[cold]
fn init() -> bool {
    let mut g = lock();
    if g.is_some() {
        return true;
    }
    let Some(path) = std::env::var_os("MC_GL_TRACE") else {
        STATE.store(OFF, Ordering::Relaxed);
        return false;
    };
    let file = std::fs::File::create(&path).unwrap_or_else(|e| panic!("MC_GL_TRACE: cannot create {}: {e}", path.to_string_lossy()));
    let get = |name: u32| -> Vec<u8> {
        // the context is current: this is called from the first wrapper, after the real call
        let p = unsafe { gl::raw::GetString(name) };
        if p.is_null() {
            Vec::new()
        } else {
            unsafe { std::ffi::CStr::from_ptr(p as *const std::os::raw::c_char) }.to_bytes().to_vec()
        }
    };
    let ext = get(gl::EXTENSIONS);
    let meta: [(&str, Vec<u8>); 4] = [
        ("vendor", get(gl::VENDOR)),
        ("renderer", get(gl::RENDERER)),
        ("version", get(gl::VERSION)),
        ("extensions", format!("{:016x} {}", fnv(&ext), ext.split(|&b| b == b' ').filter(|s| !s.is_empty()).count()).into_bytes()),
    ];
    let mut t = Tracer::new(Box::new(std::io::BufWriter::with_capacity(1 << 20, file)));
    t.out.write_all(&header(&meta, FUNCS)).expect("MC_GL_TRACE: write failed");
    *g = Some(t);
    STATE.store(ON, Ordering::Relaxed);
    true
}

/// The file header: the magic, the metadata, the function table.
fn header(meta: &[(&str, Vec<u8>)], funcs: &[(&str, &str)]) -> Vec<u8> {
    let mut head = Vec::new();
    head.extend_from_slice(b"GLTRACE1\n");
    varint(&mut head, meta.len() as u64);
    for (k, v) in meta {
        string(&mut head, k.as_bytes());
        string(&mut head, v);
    }
    varint(&mut head, funcs.len() as u64);
    for (name, kinds) in funcs {
        string(&mut head, name.as_bytes());
        string(&mut head, kinds.as_bytes());
    }
    head
}

impl Tracer {
    pub fn new(out: Box<dyn Write + Send>) -> Self {
        Tracer { out, id: 0, words: Vec::with_capacity(64), arrays: [Array::default(); SLOTS], client_unit: 0, unpack_align: 4, pack_align: 4 }
    }

    /// Starts the record of function `id` (0 is a frame mark).
    pub fn start(&mut self, id: usize) {
        self.id = id as u64;
        self.words.clear();
    }

    /// Writes the record started by `start` and filled by the methods below.
    pub fn finish(&mut self) {
        let mut buf = Vec::with_capacity(8 + self.words.len() * 2);
        varint(&mut buf, self.id);
        varint(&mut buf, self.words.len() as u64);
        for &w in &self.words {
            varint(&mut buf, w);
        }
        self.out.write_all(&buf).expect("MC_GL_TRACE: write failed");
    }
}

fn lock() -> MutexGuard<'static, Option<Tracer>> {
    TRACER.lock().unwrap_or_else(|e| e.into_inner())
}

fn varint(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn string(out: &mut Vec<u8>, s: &[u8]) {
    varint(out, s.len() as u64);
    out.extend_from_slice(s);
}

/// FNV-1a, 64 bit.
pub fn fnv(bytes: &[u8]) -> u64 {
    fnv_extend(0xcbf2_9ce4_8422_2325, bytes)
}

fn fnv_extend(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h = (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// The frame mark: the client calls it right after each `swap_buffers`.
pub fn frame() {
    if !on() {
        return;
    }
    drop(begin(0));
}

/// Writes the buffered trace to the file (the client calls it before it exits).
pub fn flush() {
    if let Some(t) = lock().as_mut() {
        let _ = t.out.flush();
    }
}

/// A record being built (the tracer, locked); written when dropped.
pub struct Rec(MutexGuard<'static, Option<Tracer>>);

/// Starts the record of function `id` (the table index + 1; 0 is a frame mark).
pub fn begin(id: usize) -> Rec {
    let mut g = lock();
    g.as_mut().expect("trace: begin without init").start(id);
    Rec(g)
}

impl std::ops::Deref for Rec {
    type Target = Tracer;
    fn deref(&self) -> &Tracer {
        self.0.as_ref().unwrap()
    }
}

impl std::ops::DerefMut for Rec {
    fn deref_mut(&mut self) -> &mut Tracer {
        self.0.as_mut().unwrap()
    }
}

impl Drop for Rec {
    fn drop(&mut self) {
        self.0.as_mut().unwrap().finish();
    }
}

/// An argument as the unsigned bits of its type.
pub trait Word {
    fn word(self) -> u64;
}
macro_rules! word_int {
    ($($t:ty => |$s:ident| $e:expr),*) => {$(impl Word for $t { #[inline] fn word(self) -> u64 { let $s = self; $e } })*};
}
word_int!(u8 => |v| u64::from(v), u16 => |v| u64::from(v), u32 => |v| u64::from(v), u64 => |v| v,
          i8 => |v| u64::from(v as u8), i16 => |v| u64::from(v as u16), i32 => |v| u64::from(v as u32), i64 => |v| v as u64);
impl Word for f32 {
    #[inline]
    fn word(self) -> u64 {
        u64::from(self.to_bits())
    }
}
impl Word for f64 {
    #[inline]
    fn word(self) -> u64 {
        self.to_bits()
    }
}
impl Word for isize {
    #[inline]
    fn word(self) -> u64 {
        self as i64 as u64
    }
}
impl Word for usize {
    #[inline]
    fn word(self) -> u64 {
        self as u64
    }
}

fn elem_bytes(ty: u32) -> usize {
    match ty {
        gl::BYTE | gl::UNSIGNED_BYTE => 1,
        gl::SHORT | gl::UNSIGNED_SHORT => 2,
        gl::INT | gl::UNSIGNED_INT | gl::FLOAT => 4,
        gl::DOUBLE => 8,
        _ => panic!("gl-trace: the type {ty:#x} is not traced"),
    }
}

/// Bytes of an `w` x `h` image as `format` / `type_` with rows padded to `align` (the last row is not padded).
pub fn image_bytes(w: i32, h: i32, format: u32, type_: u32, align: i32) -> usize {
    if w <= 0 || h <= 0 {
        return 0;
    }
    let comps = match format {
        gl::RGBA | gl::BGRA => 4,
        gl::RGB | gl::BGR => 3,
        gl::LUMINANCE_ALPHA => 2,
        gl::RED | gl::GREEN | gl::BLUE | gl::ALPHA | gl::LUMINANCE | gl::DEPTH_COMPONENT => 1,
        _ => panic!("gl-trace: the pixel format {format:#x} is not traced"),
    };
    let px = match type_ {
        gl::UNSIGNED_INT_8_8_8_8 | gl::UNSIGNED_INT_8_8_8_8_REV => 4,
        gl::UNSIGNED_SHORT_5_6_5 | gl::UNSIGNED_SHORT_5_6_5_REV | gl::UNSIGNED_SHORT_4_4_4_4 | gl::UNSIGNED_SHORT_5_5_5_1 => 2,
        gl::UNSIGNED_BYTE | gl::BYTE | gl::SHORT | gl::UNSIGNED_SHORT | gl::INT | gl::UNSIGNED_INT | gl::FLOAT => comps * elem_bytes(type_),
        _ => panic!("gl-trace: the pixel type {type_:#x} is not traced"),
    };
    let align = align.max(1) as usize;
    let row = (w as usize * px).div_ceil(align) * align;
    row * (h as usize - 1) + w as usize * px
}

// the lengths of the parameter arrays the commands of the sources read or write
pub fn get_len(pname: u32) -> usize {
    match pname {
        gl::MODELVIEW_MATRIX | gl::PROJECTION_MATRIX | gl::TEXTURE_MATRIX => 16,
        gl::VIEWPORT | gl::SCISSOR_BOX | gl::CURRENT_COLOR | gl::CURRENT_TEXTURE_COORDS | gl::COLOR_CLEAR_VALUE | gl::COLOR_WRITEMASK | gl::FOG_COLOR
        | gl::LIGHT_MODEL_AMBIENT => 4,
        gl::CURRENT_NORMAL => 3,
        gl::DEPTH_RANGE | gl::POLYGON_MODE => 2,
        _ => 1,
    }
}
pub fn light_len(pname: u32) -> usize {
    match pname {
        gl::AMBIENT | gl::DIFFUSE | gl::SPECULAR | gl::POSITION => 4,
        gl::SPOT_DIRECTION => 3,
        _ => 1,
    }
}
pub fn material_len(pname: u32) -> usize {
    match pname {
        gl::AMBIENT | gl::DIFFUSE | gl::SPECULAR | gl::EMISSION | gl::AMBIENT_AND_DIFFUSE => 4,
        gl::COLOR_INDEXES => 3,
        _ => 1,
    }
}
pub fn light_model_len(pname: u32) -> usize {
    if pname == gl::LIGHT_MODEL_AMBIENT {
        4
    } else {
        1
    }
}
pub fn fog_len(pname: u32) -> usize {
    if pname == gl::FOG_COLOR {
        4
    } else {
        1
    }
}
pub fn texgen_len(pname: u32) -> usize {
    if pname == gl::OBJECT_PLANE || pname == gl::EYE_PLANE {
        4
    } else {
        1
    }
}
pub fn texenv_len(pname: u32) -> usize {
    if pname == gl::TEXTURE_ENV_COLOR {
        4
    } else {
        1
    }
}

impl Tracer {

    #[inline]
    pub fn arg<W: Word>(&mut self, w: W) {
        self.words.push(w.word());
    }

    #[inline]
    pub fn word(&mut self, w: u64) {
        self.words.push(w);
    }

    /// The return value (scalar commands).
    #[inline]
    pub fn ret<W: Word>(&mut self, w: W) {
        self.words.push(w.word());
    }

    /// Hash of `n` floats (0 for a null pointer).
    ///
    /// # Safety
    /// `p` must be null or point to `n` readable floats.
    pub unsafe fn hash_f32(&mut self, p: *const f32, n: usize) -> u64 {
        if p.is_null() {
            return 0;
        }
        fnv(std::slice::from_raw_parts(p as *const u8, n * 4))
    }

    /// The bytes of an uploaded image (0 for a null pointer: the texture is only allocated).
    ///
    /// # Safety
    /// `p` must be null or point to the image the GL call read.
    pub unsafe fn hash_pixels(&mut self, p: *const c_void, w: i32, h: i32, format: u32, type_: u32) -> u64 {
        if p.is_null() {
            return 0;
        }
        let n = image_bytes(w, h, format, type_, self.unpack_align);
        fnv(std::slice::from_raw_parts(p as *const u8, n))
    }

    /// The pixels a `ReadPixels` wrote: their hash is appended to the record.
    ///
    /// # Safety
    /// `p` must point to the buffer the GL call wrote.
    pub unsafe fn out_pixels(&mut self, p: *const c_void, w: i32, h: i32, format: u32, type_: u32) {
        let n = image_bytes(w, h, format, type_, self.pack_align);
        let hash = fnv(std::slice::from_raw_parts(p as *const u8, n));
        self.words.push(hash);
    }

    /// # Safety
    /// `p` must point to `n` floats the GL call wrote.
    pub unsafe fn out_f32(&mut self, p: *const f32, n: usize) {
        for i in 0..n {
            self.words.push((*p.add(i)).word());
        }
    }

    /// # Safety
    /// `p` must point to `n` ints the GL call wrote.
    pub unsafe fn out_i32(&mut self, p: *const i32, n: usize) {
        for i in 0..n {
            self.words.push((*p.add(i)).word());
        }
    }

    /// # Safety
    /// `p` must point to `n` bytes the GL call wrote.
    pub unsafe fn out_u8(&mut self, p: *const u8, n: usize) {
        for i in 0..n {
            self.words.push((*p.add(i)).word());
        }
    }

    /// Names (textures, queries, buffers, lists): the decoder renumbers them by first appearance.
    ///
    /// # Safety
    /// `p` must point to `n` names.
    pub unsafe fn out_u32(&mut self, p: *const u32, n: usize) {
        for i in 0..n {
            self.words.push((*p.add(i)).word());
        }
    }

    /// The list names of a `CallLists`.
    ///
    /// # Safety
    /// `p` must point to `n` values of `type_`.
    pub unsafe fn out_lists(&mut self, p: *const c_void, n: usize, type_: u32) {
        for i in 0..n {
            let w = match type_ {
                gl::UNSIGNED_INT => (*(p as *const u32).add(i)).word(),
                gl::INT => (*(p as *const i32).add(i)).word(),
                gl::UNSIGNED_SHORT => (*(p as *const u16).add(i)).word(),
                gl::SHORT => (*(p as *const i16).add(i)).word(),
                gl::UNSIGNED_BYTE => (*(p as *const u8).add(i)).word(),
                gl::BYTE => (*(p as *const i8).add(i)).word(),
                _ => panic!("gl-trace: CallLists with the type {type_:#x} is not traced"),
            };
            self.words.push(w);
        }
    }

    /// The hash of the C string `GetString` returned.
    ///
    /// # Safety
    /// `p` must be null or a NUL-terminated string.
    pub unsafe fn out_cstr(&mut self, p: *const u8) {
        let h = if p.is_null() { 0 } else { fnv(std::ffi::CStr::from_ptr(p as *const std::os::raw::c_char).to_bytes()) };
        self.words.push(h);
    }

    /// `glPixelStorei`: the alignments decide how many bytes an image upload / read-back touches.
    pub fn pixel_store(&mut self, pname: u32, param: i32) {
        match pname {
            gl::UNPACK_ALIGNMENT => self.unpack_align = param,
            gl::PACK_ALIGNMENT => self.pack_align = param,
            gl::UNPACK_ROW_LENGTH | gl::UNPACK_SKIP_ROWS | gl::UNPACK_SKIP_PIXELS | gl::PACK_ROW_LENGTH | gl::PACK_SKIP_ROWS | gl::PACK_SKIP_PIXELS => {
                assert!(param == 0, "gl-trace: PixelStorei({pname:#x}, {param}) is not traced")
            }
            _ => {}
        }
    }

    fn slot_of(&mut self, cap: u32) -> usize {
        match cap {
            gl::VERTEX_ARRAY => ARR_VERTEX,
            gl::COLOR_ARRAY => ARR_COLOR,
            gl::NORMAL_ARRAY => ARR_NORMAL,
            gl::TEXTURE_COORD_ARRAY => ARR_TEXCOORD + self.client_unit,
            _ => panic!("gl-trace: the client array {cap:#x} is not traced"),
        }
    }

    /// `glEnableClientState` / `glDisableClientState`.
    pub fn client_state(&mut self, cap: u32, on: bool) {
        let slot = self.slot_of(cap);
        self.arrays[slot].enabled = on;
    }

    /// `glClientActiveTexture`.
    pub fn client_unit(&mut self, unit: u32) {
        let u = (unit - gl::TEXTURE0) as usize;
        assert!(u < UNITS, "gl-trace: client texture unit {u} is not traced");
        self.client_unit = u;
    }

    /// The `*Pointer` calls: the pointer is state; the bytes are hashed at `DrawArrays`.
    pub fn set_array(&mut self, base: usize, size: i32, ty: u32, stride: i32, ptr: *const c_void) {
        let t = &mut *self;
        let slot = if base == ARR_TEXCOORD { ARR_TEXCOORD + t.client_unit } else { base };
        let enabled = t.arrays[slot].enabled;
        t.arrays[slot] = Array { enabled, size, ty, stride, ptr: ptr as usize };
    }

    /// `glDrawArrays`: for every enabled array the slot and the hash of the bytes of the drawn vertices.
    pub fn draw_arrays(&mut self, first: i32, count: i32) {
        for slot in 0..SLOTS {
            let a = self.arrays[slot];
            if !a.enabled {
                continue;
            }
            assert!(a.ptr != 0, "gl-trace: DrawArrays with the client array {slot} enabled and no pointer");
            let elem = a.size as usize * elem_bytes(a.ty);
            let stride = if a.stride == 0 { elem } else { a.stride as usize };
            let mut h = 0xcbf2_9ce4_8422_2325u64;
            for v in 0..count.max(0) as usize {
                let at = a.ptr + (first as usize + v) * stride;
                h = fnv_extend(h, unsafe { std::slice::from_raw_parts(at as *const u8, elem) });
            }
            self.words.push(slot as u64);
            self.words.push(h);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[derive(Clone, Default)]
    struct Sink(Arc<Mutex<Vec<u8>>>);

    impl Write for Sink {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn tracer() -> (Tracer, Sink) {
        let sink = Sink::default();
        (Tracer::new(Box::new(sink.clone())), sink)
    }

    fn read_varint(b: &[u8], pos: &mut usize) -> u64 {
        let mut v = 0u64;
        let mut shift = 0;
        loop {
            let x = b[*pos];
            *pos += 1;
            v |= u64::from(x & 0x7f) << shift;
            if x < 0x80 {
                return v;
            }
            shift += 7;
        }
    }

    /// The records of a stream without a header: (id, words).
    fn records(sink: &Sink) -> Vec<(u64, Vec<u64>)> {
        let b = sink.0.lock().unwrap().clone();
        let mut pos = 0;
        let mut out = Vec::new();
        while pos < b.len() {
            let id = read_varint(&b, &mut pos);
            let n = read_varint(&b, &mut pos);
            out.push((id, (0..n).map(|_| read_varint(&b, &mut pos)).collect()));
        }
        out
    }

    fn one(f: impl FnOnce(&mut Tracer)) -> Vec<u64> {
        let (mut t, sink) = tracer();
        t.start(7);
        f(&mut t);
        t.finish();
        let r = records(&sink);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].0, 7);
        r[0].1.clone()
    }

    #[test]
    fn the_global_tracer_records_calls_and_frame_marks() {
        // the only test that touches the global tracer (the others own theirs)
        let sink = Sink::default();
        *lock() = Some(Tracer::new(Box::new(sink.clone())));
        STATE.store(ON, Ordering::Relaxed);
        assert!(on());
        frame();
        {
            let mut r = begin(4);
            r.arg(1u8);
            r.arg(2u8);
        }
        {
            let mut r = begin(5);
            r.arg(3u8);
        }
        frame();
        flush();
        assert_eq!(records(&sink), vec![(0, vec![]), (4, vec![1, 2]), (5, vec![3]), (0, vec![])]);
        *lock() = None;
        STATE.store(OFF, Ordering::Relaxed);
        assert!(!on());
    }

    #[test]
    fn varints() {
        let mut v = Vec::new();
        varint(&mut v, 0);
        varint(&mut v, 127);
        varint(&mut v, 128);
        varint(&mut v, u64::MAX);
        assert_eq!(&v[..4], &[0, 127, 0x80, 1]);
        assert_eq!(v.len(), 4 + 10);
    }

    #[test]
    fn fnv_known_values() {
        assert_eq!(fnv(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv_extend(fnv(b"a"), b"b"), fnv(b"ab"));
    }

    #[test]
    fn image_sizes() {
        // 16 x 16 BGRA bytes
        assert_eq!(image_bytes(16, 16, gl::BGRA, gl::UNSIGNED_INT_8_8_8_8_REV, 4), 1024);
        // RGB rows of 3 bytes: tight at alignment 1, padded to 4 otherwise, the last row is not padded
        assert_eq!(image_bytes(3, 2, gl::RGB, gl::UNSIGNED_BYTE, 1), 18);
        assert_eq!(image_bytes(3, 2, gl::RGB, gl::UNSIGNED_BYTE, 4), 12 + 9);
        assert_eq!(image_bytes(0, 5, gl::RGBA, gl::UNSIGNED_BYTE, 4), 0);
        assert_eq!(image_bytes(5, 0, gl::RGBA, gl::UNSIGNED_BYTE, 4), 0);
        assert_eq!(image_bytes(1, 1, gl::RGBA, gl::UNSIGNED_BYTE, 4), 4);
        assert_eq!(image_bytes(2, 2, gl::LUMINANCE_ALPHA, gl::UNSIGNED_BYTE, 1), 8);
        assert_eq!(image_bytes(2, 2, gl::RGB, gl::UNSIGNED_SHORT_5_6_5, 1), 8);
        assert_eq!(image_bytes(2, 3, gl::RGBA, gl::FLOAT, 4), 2 * 3 * 16);
        assert_eq!(image_bytes(2, 3, gl::ALPHA, gl::SHORT, 2), 12);
    }

    #[test]
    fn words() {
        assert_eq!((-1i32).word(), 0xffff_ffff);
        assert_eq!((-1i8).word(), 0xff);
        assert_eq!((-1i16).word(), 0xffff);
        assert_eq!((-1i64).word(), u64::MAX);
        assert_eq!((-1isize).word(), u64::MAX);
        assert_eq!(7usize.word(), 7);
        assert_eq!(1.0f32.word(), 0x3f80_0000);
        assert_eq!(1.0f64.word(), 0x3ff0_0000_0000_0000);
        assert_eq!(200u8.word(), 200);
        assert_eq!(65535u16.word(), 65535);
    }

    #[test]
    fn parameter_lengths() {
        assert_eq!(get_len(gl::MODELVIEW_MATRIX), 16);
        assert_eq!(get_len(gl::PROJECTION_MATRIX), 16);
        assert_eq!(get_len(gl::TEXTURE_MATRIX), 16);
        assert_eq!(get_len(gl::VIEWPORT), 4);
        assert_eq!(get_len(gl::COLOR_WRITEMASK), 4);
        assert_eq!(get_len(gl::CURRENT_NORMAL), 3);
        assert_eq!(get_len(gl::POLYGON_MODE), 2);
        assert_eq!(get_len(gl::DEPTH_FUNC), 1);
        assert_eq!(light_len(gl::POSITION), 4);
        assert_eq!(light_len(gl::SPECULAR), 4);
        assert_eq!(light_len(gl::SPOT_DIRECTION), 3);
        assert_eq!(light_len(gl::SPOT_CUTOFF), 1);
        assert_eq!(material_len(gl::EMISSION), 4);
        assert_eq!(material_len(gl::AMBIENT_AND_DIFFUSE), 4);
        assert_eq!(material_len(gl::COLOR_INDEXES), 3);
        assert_eq!(material_len(gl::SHININESS), 1);
        assert_eq!(light_model_len(gl::LIGHT_MODEL_AMBIENT), 4);
        assert_eq!(light_model_len(gl::LIGHT_MODEL_TWO_SIDE), 1);
        assert_eq!(fog_len(gl::FOG_COLOR), 4);
        assert_eq!(fog_len(gl::FOG_END), 1);
        assert_eq!(texgen_len(gl::EYE_PLANE), 4);
        assert_eq!(texgen_len(gl::OBJECT_PLANE), 4);
        assert_eq!(texgen_len(gl::TEXTURE_GEN_MODE), 1);
        assert_eq!(texenv_len(gl::TEXTURE_ENV_COLOR), 4);
        assert_eq!(texenv_len(gl::TEXTURE_ENV_MODE), 1);
    }

    #[test]
    fn the_header_lists_the_metadata_and_the_function_table() {
        let h = header(&[("vendor", b"V".to_vec()), ("renderer", b"RR".to_vec())], &[("Enable", "e>v"), ("GenLists", "i>u")]);
        let mut expect = b"GLTRACE1\n".to_vec();
        expect.extend_from_slice(&[2, 6]);
        expect.extend_from_slice(b"vendor");
        expect.extend_from_slice(&[1, b'V', 8]);
        expect.extend_from_slice(b"renderer");
        expect.extend_from_slice(&[2, b'R', b'R', 2, 6]);
        expect.extend_from_slice(b"Enable");
        expect.extend_from_slice(&[3]);
        expect.extend_from_slice(b"e>v");
        expect.extend_from_slice(&[8]);
        expect.extend_from_slice(b"GenLists");
        expect.extend_from_slice(&[3]);
        expect.extend_from_slice(b"i>u");
        assert_eq!(h, expect);
    }

    #[test]
    fn a_record_is_the_id_the_count_and_the_words() {
        assert_eq!(one(|t| {
            t.arg(5u32);
            t.arg(-1i32);
            t.word(300);
            t.ret(9u32);
        }), vec![5, 0xffff_ffff, 300, 9]);
        let (mut t, sink) = tracer();
        t.start(0);
        t.finish();
        t.start(3);
        t.arg(1u8);
        t.finish();
        assert_eq!(records(&sink), vec![(0, vec![]), (3, vec![1])]);
    }

    #[test]
    fn a_record_does_not_keep_the_words_of_the_one_before() {
        let (mut t, sink) = tracer();
        t.start(1);
        t.arg(1u8);
        t.arg(2u8);
        t.finish();
        t.start(2);
        t.arg(3u8);
        t.finish();
        assert_eq!(records(&sink)[1], (2, vec![3]));
    }

    #[test]
    fn out_values_are_words_in_order() {
        let f = [1.0f32, 2.5];
        assert_eq!(one(|t| unsafe { t.out_f32(f.as_ptr(), 2) }), vec![f[0].word(), f[1].word()]);
        let i = [-1i32, 4];
        assert_eq!(one(|t| unsafe { t.out_i32(i.as_ptr(), 2) }), vec![0xffff_ffff, 4]);
        let b = [1u8, 0, 1];
        assert_eq!(one(|t| unsafe { t.out_u8(b.as_ptr(), 3) }), vec![1, 0, 1]);
        let n = [10u32, 11, 12];
        assert_eq!(one(|t| unsafe { t.out_u32(n.as_ptr(), 2) }), vec![10, 11]);
        let l8 = [3u8, 4];
        assert_eq!(one(|t| unsafe { t.out_lists(l8.as_ptr() as *const c_void, 2, gl::UNSIGNED_BYTE) }), vec![3, 4]);
        let l16 = [300u16, 7];
        assert_eq!(one(|t| unsafe { t.out_lists(l16.as_ptr() as *const c_void, 2, gl::UNSIGNED_SHORT) }), vec![300, 7]);
        let l32 = [70000u32, 9];
        assert_eq!(one(|t| unsafe { t.out_lists(l32.as_ptr() as *const c_void, 2, gl::UNSIGNED_INT) }), vec![70000, 9]);
        let s32 = [-2i32];
        assert_eq!(one(|t| unsafe { t.out_lists(s32.as_ptr() as *const c_void, 1, gl::INT) }), vec![0xffff_fffe]);
        let s16 = [-2i16];
        assert_eq!(one(|t| unsafe { t.out_lists(s16.as_ptr() as *const c_void, 1, gl::SHORT) }), vec![0xfffe]);
        let s8 = [-2i8];
        assert_eq!(one(|t| unsafe { t.out_lists(s8.as_ptr() as *const c_void, 1, gl::BYTE) }), vec![0xfe]);
    }

    #[test]
    fn hashes_cover_the_bytes_and_null_is_zero() {
        let f = [1.0f32, 2.0, 3.0];
        let (mut t, _) = tracer();
        let bytes: Vec<u8> = f.iter().flat_map(|x| x.to_le_bytes()).collect();
        assert_eq!(unsafe { t.hash_f32(f.as_ptr(), 2) }, fnv(&bytes[..8]));
        assert_eq!(unsafe { t.hash_f32(std::ptr::null(), 2) }, 0);
        assert_ne!(unsafe { t.hash_f32(f.as_ptr(), 3) }, unsafe { t.hash_f32(f.as_ptr(), 2) });
        assert_eq!(unsafe { t.hash_pixels(std::ptr::null(), 4, 4, gl::RGBA, gl::UNSIGNED_BYTE) }, 0);
        let cstr = b"abc\0";
        assert_eq!(one(|t| unsafe { t.out_cstr(cstr.as_ptr()) }), vec![fnv(b"abc")]);
        assert_eq!(one(|t| unsafe { t.out_cstr(std::ptr::null()) }), vec![0]);
    }

    #[test]
    fn pixel_alignment_decides_how_many_bytes_are_hashed() {
        let px: Vec<u8> = (0..32).collect();
        let (mut t, _) = tracer();
        // default alignment 4: RGB 3 x 2 reads 12 + 9 bytes
        assert_eq!(unsafe { t.hash_pixels(px.as_ptr() as *const c_void, 3, 2, gl::RGB, gl::UNSIGNED_BYTE) }, fnv(&px[..21]));
        t.pixel_store(gl::UNPACK_ALIGNMENT, 1);
        assert_eq!(unsafe { t.hash_pixels(px.as_ptr() as *const c_void, 3, 2, gl::RGB, gl::UNSIGNED_BYTE) }, fnv(&px[..18]));
        // the pack alignment is the read-back's and is separate
        assert_eq!(one(|t| unsafe { t.out_pixels(px.as_ptr() as *const c_void, 3, 2, gl::RGB, gl::UNSIGNED_BYTE) }), vec![fnv(&px[..21])]);
        let (mut t2, sink) = tracer();
        t2.pixel_store(gl::PACK_ALIGNMENT, 1);
        t2.pixel_store(gl::UNPACK_ALIGNMENT, 8);
        t2.start(1);
        unsafe { t2.out_pixels(px.as_ptr() as *const c_void, 3, 2, gl::RGB, gl::UNSIGNED_BYTE) };
        t2.finish();
        assert_eq!(records(&sink)[0].1, vec![fnv(&px[..18])]);
        assert_eq!(unsafe { t2.hash_pixels(px.as_ptr() as *const c_void, 3, 2, gl::RGB, gl::UNSIGNED_BYTE) }, fnv(&px[..16 + 9]));
        t2.pixel_store(gl::UNPACK_ROW_LENGTH, 0);
    }

    #[test]
    #[should_panic(expected = "not traced")]
    fn a_row_length_is_not_traced() {
        tracer().0.pixel_store(gl::UNPACK_ROW_LENGTH, 5);
    }

    #[test]
    #[should_panic(expected = "not traced")]
    fn a_pack_skip_is_not_traced() {
        tracer().0.pixel_store(gl::PACK_SKIP_ROWS, 1);
    }

    #[test]
    fn draw_arrays_hashes_the_drawn_vertices_of_every_enabled_array() {
        // two interleaved vertices of 12 bytes: 3 f32 position at 0, 4 u8 colour at 12 (stride 16)
        let mut buf = [0u8; 16 * 3];
        for (i, b) in buf.iter_mut().enumerate() {
            *b = i as u8;
        }
        let base = buf.as_ptr() as *const c_void;
        let (mut t, sink) = tracer();
        t.start(9);
        t.set_array(ARR_VERTEX, 3, gl::FLOAT, 16, base);
        t.set_array(ARR_COLOR, 4, gl::UNSIGNED_BYTE, 16, unsafe { buf.as_ptr().add(12) } as *const c_void);
        t.client_state(gl::VERTEX_ARRAY, true);
        t.client_state(gl::COLOR_ARRAY, true);
        t.draw_arrays(1, 2);
        t.finish();
        let pos = [fnv_extend(fnv_extend(0xcbf2_9ce4_8422_2325, &buf[16..28]), &buf[32..44])];
        let col = [fnv_extend(fnv_extend(0xcbf2_9ce4_8422_2325, &buf[28..32]), &buf[44..48])];
        assert_eq!(records(&sink)[0], (9, vec![ARR_VERTEX as u64, pos[0], ARR_COLOR as u64, col[0]]));
    }

    #[test]
    fn draw_arrays_skips_disabled_arrays_and_uses_the_tight_stride() {
        let buf: Vec<u8> = (0..24).collect();
        let (mut t, sink) = tracer();
        t.set_array(ARR_NORMAL, 3, gl::BYTE, 0, buf.as_ptr() as *const c_void);
        t.set_array(ARR_VERTEX, 3, gl::FLOAT, 0, buf.as_ptr() as *const c_void);
        t.client_state(gl::NORMAL_ARRAY, true);
        t.start(1);
        t.draw_arrays(2, 3);
        t.finish();
        // normals: 3 bytes a vertex, vertices 2..5; the vertex array is disabled
        assert_eq!(records(&sink)[0].1, vec![ARR_NORMAL as u64, fnv(&buf[6..15])]);
        t.client_state(gl::NORMAL_ARRAY, false);
        t.start(1);
        t.draw_arrays(0, 3);
        t.finish();
        assert_eq!(records(&sink)[1].1, Vec::<u64>::new());
    }

    #[test]
    fn texture_coordinate_arrays_are_per_client_unit() {
        let a: Vec<u8> = (0..16).collect();
        let b: Vec<u8> = (100..116).collect();
        let (mut t, sink) = tracer();
        t.set_array(ARR_TEXCOORD, 2, gl::FLOAT, 0, a.as_ptr() as *const c_void);
        t.client_unit(gl::TEXTURE1);
        t.set_array(ARR_TEXCOORD, 2, gl::FLOAT, 0, b.as_ptr() as *const c_void);
        t.client_state(gl::TEXTURE_COORD_ARRAY, true);
        t.start(1);
        t.draw_arrays(0, 2);
        t.finish();
        assert_eq!(records(&sink)[0].1, vec![(ARR_TEXCOORD + 1) as u64, fnv(&b)]);
        t.client_unit(gl::TEXTURE0);
        t.client_state(gl::TEXTURE_COORD_ARRAY, true);
        t.start(1);
        t.draw_arrays(0, 2);
        t.finish();
        assert_eq!(records(&sink)[1].1, vec![ARR_TEXCOORD as u64, fnv(&a), (ARR_TEXCOORD + 1) as u64, fnv(&b)]);
    }

    #[test]
    fn setting_a_pointer_keeps_the_enabled_state() {
        let a = [0u8; 12];
        let (mut t, sink) = tracer();
        t.client_state(gl::VERTEX_ARRAY, true);
        t.set_array(ARR_VERTEX, 3, gl::FLOAT, 0, a.as_ptr() as *const c_void);
        t.start(1);
        t.draw_arrays(0, 1);
        t.finish();
        assert_eq!(records(&sink)[0].1, vec![ARR_VERTEX as u64, fnv(&a)]);
    }

    #[test]
    #[should_panic(expected = "no pointer")]
    fn an_enabled_array_without_a_pointer_panics() {
        let (mut t, _) = tracer();
        t.client_state(gl::VERTEX_ARRAY, true);
        t.draw_arrays(0, 1);
    }

    #[test]
    fn eight_client_units_are_traced() {
        let (mut t, _) = tracer();
        t.client_unit(gl::TEXTURE0 + 7);
    }

    #[test]
    #[should_panic(expected = "not traced")]
    fn a_ninth_client_unit_is_not() {
        tracer().0.client_unit(gl::TEXTURE0 + 8);
    }

    #[test]
    #[should_panic(expected = "not traced")]
    fn an_unknown_client_array_panics() {
        tracer().0.client_state(gl::EDGE_FLAG_ARRAY, true);
    }

    #[test]
    #[should_panic(expected = "not traced")]
    fn an_unknown_pixel_format_panics() {
        image_bytes(1, 1, gl::COLOR_INDEX, gl::UNSIGNED_BYTE, 1);
    }

    #[test]
    #[should_panic(expected = "not traced")]
    fn an_unknown_list_type_panics() {
        let a = [0u8; 8];
        one(|t| unsafe { t.out_lists(a.as_ptr() as *const c_void, 1, gl::FLOAT) });
    }
}
