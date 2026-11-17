//! SECTION-UNIFORM (not vanilla, no setting: every read returns what the dense array returned): the 2048-byte nibble arrays of a
//! section (metadata, block light, sky light) hold one value in most sections (all 0 under ground and for metadata, all 15 in the
//! open sky). A uniform array costs no heap: it reads through a shared static slice, and the dense `Vec` is made on the first write
//! that changes a nibble (copy-on-write). Only the two values 0 and 15 (bytes `0x00` and `0xFF`) are stored uniform. Saved / sent
//! bytes are those of the dense array (`Deref` to `[u8]` expands on read: the static slice has the same bytes).

use std::ops::{Deref, DerefMut};

/// Bytes of a section's nibble array made by the game.
pub const NIBBLE_BYTES: usize = 2048;

static ZEROS: [u8; NIBBLE_BYTES] = [0; NIBBLE_BYTES];
static FULLS: [u8; NIBBLE_BYTES] = [0xFF; NIBBLE_BYTES];

/// A section nibble array: every nibble 0 or every nibble 15 (`Uniform(0)` / `Uniform(15)`), or dense (as stored: a loaded array may
/// have another length). Two variants, so a read is one branch.
#[derive(Clone)]
pub enum Nibbles {
    Uniform(u8),
    Dense(Vec<u8>),
}

impl Default for Nibbles {
    fn default() -> Self {
        Self::ZERO
    }
}

impl Nibbles {
    /// Slice M0 (`MC_MEMSTAT`): the heap bytes the array holds (uniform: none).
    pub fn heap_bytes(&self) -> usize {
        match self {
            Nibbles::Dense(v) => v.capacity(),
            Nibbles::Uniform(_) => 0,
        }
    }

    /// Every nibble 0.
    pub const ZERO: Nibbles = Nibbles::Uniform(0);
    /// Every nibble 15 (bytes 0xFF).
    pub const FULL: Nibbles = Nibbles::Uniform(15);

    /// Nibble `i` (`y << 8 | z << 4 | x`), `None` past the end of a short dense array.
    #[inline(always)]
    pub fn get_at(&self, i: usize) -> Option<i32> {
        match self {
            Nibbles::Uniform(n) => Some(*n as i32),
            Nibbles::Dense(v) => {
                let b = *v.get(i >> 1)? as i32;
                Some(if i & 1 == 0 { b & 15 } else { b >> 4 & 15 })
            }
        }
    }

    /// Collapses an array of 2048 equal 0x00 / 0xFF bytes; every other array stays dense.
    pub fn from_vec(v: Vec<u8>) -> Self {
        if v.len() == NIBBLE_BYTES {
            if v.iter().all(|&b| b == 0) {
                return Nibbles::ZERO;
            }
            if v.iter().all(|&b| b == 0xFF) {
                return Nibbles::FULL;
            }
        }
        Nibbles::Dense(v)
    }

    /// The array as bytes (what `Deref` gives).
    #[inline(always)]
    pub fn as_slice(&self) -> &[u8] {
        match self {
            Nibbles::Dense(v) => v,
            Nibbles::Uniform(0) => &ZEROS,
            Nibbles::Uniform(_) => &FULLS,
        }
    }

    #[inline(always)]
    pub fn is_dense(&self) -> bool {
        matches!(self, Nibbles::Dense(_))
    }

    /// The one byte every position holds (0x00 or 0xFF), when uniform.
    #[inline]
    pub fn uniform_byte(&self) -> Option<u8> {
        match self {
            Nibbles::Uniform(0) => Some(0),
            Nibbles::Uniform(_) => Some(0xFF),
            Nibbles::Dense(_) => None,
        }
    }

    /// Heap bytes held (0 when uniform).
    pub fn heap_bytes(&self) -> usize {
        match self {
            Nibbles::Dense(v) => v.capacity(),
            _ => 0,
        }
    }

    /// The dense `Vec`, made from the uniform value when needed.
    #[inline]
    pub fn make_dense(&mut self) -> &mut Vec<u8> {
        if !self.is_dense() {
            self.densify();
        }
        match self {
            Nibbles::Dense(v) => v,
            _ => unreachable!(),
        }
    }

    #[cold]
    fn densify(&mut self) {
        let b = if matches!(self, Nibbles::Uniform(0)) { 0 } else { 0xFF };
        *self = Nibbles::Dense(vec![b; NIBBLE_BYTES]);
    }

    /// Writes nibble `i` (`y << 8 | z << 4 | x`); a write that leaves a uniform array as it is allocates nothing.
    #[inline]
    pub fn set_at(&mut self, i: usize, value: i32) {
        let v = (value & 15) as u8;
        match self {
            Nibbles::Dense(d) => put(d, i, v),
            Nibbles::Uniform(n) if *n == v => {}
            _ => put(self.make_dense(), i, v),
        }
    }

    /// `fill`: every byte `b`; 0x00 and 0xFF make the array uniform (an array of another length is filled where it is).
    pub fn fill(&mut self, b: u8) {
        match self {
            Nibbles::Dense(v) if v.len() != NIBBLE_BYTES => v.fill(b),
            _ if b == 0 => *self = Nibbles::ZERO,
            _ if b == 0xFF => *self = Nibbles::FULL,
            _ => self.make_dense().fill(b),
        }
    }

    /// `copy_from_slice` (same length required): uniform input makes a uniform array.
    pub fn copy_from_slice(&mut self, src: &[u8]) {
        assert_eq!(src.len(), self.len(), "source slice length does not match destination slice length");
        if src.len() == NIBBLE_BYTES {
            if src.iter().all(|&b| b == 0) {
                *self = Nibbles::ZERO;
                return;
            }
            if src.iter().all(|&b| b == 0xFF) {
                *self = Nibbles::FULL;
                return;
            }
        }
        self.make_dense().copy_from_slice(src);
    }

    /// Makes the array uniform again when all its bytes are equal (0x00 / 0xFF), freeing the heap. True when it is uniform afterwards.
    pub fn compact(&mut self) -> bool {
        if let Nibbles::Dense(v) = self {
            if v.len() != NIBBLE_BYTES {
                return false;
            }
            if v.iter().all(|&b| b == 0) {
                *self = Nibbles::ZERO;
            } else if v.iter().all(|&b| b == 0xFF) {
                *self = Nibbles::FULL;
            } else {
                return false;
            }
        }
        true
    }
}

#[inline(always)]
fn put(d: &mut [u8], i: usize, v: u8) {
    let b = &mut d[i >> 1];
    *b = if i & 1 == 0 { *b & 0xF0 | v } else { *b & 0x0F | v << 4 };
}

impl Deref for Nibbles {
    type Target = [u8];
    #[inline(always)]
    fn deref(&self) -> &[u8] {
        self.as_slice()
    }
}

/// Mutable access makes the array dense (use [`Nibbles::set_at`] / [`Nibbles::fill`] / [`Nibbles::copy_from_slice`] to keep a uniform array uniform).
impl DerefMut for Nibbles {
    #[inline]
    fn deref_mut(&mut self) -> &mut [u8] {
        self.make_dense()
    }
}

impl From<Vec<u8>> for Nibbles {
    fn from(v: Vec<u8>) -> Self {
        Nibbles::from_vec(v)
    }
}

impl std::fmt::Debug for Nibbles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Nibbles::Uniform(n) => write!(f, "Nibbles::Uniform({n})"),
            Nibbles::Dense(v) => f.debug_tuple("Nibbles::Dense").field(&v.len()).finish(),
        }
    }
}

impl PartialEq for Nibbles {
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}
impl Eq for Nibbles {}
impl PartialEq<Vec<u8>> for Nibbles {
    fn eq(&self, other: &Vec<u8>) -> bool {
        self.as_slice() == other.as_slice()
    }
}
impl PartialEq<Nibbles> for Vec<u8> {
    fn eq(&self, other: &Nibbles) -> bool {
        self.as_slice() == other.as_slice()
    }
}
impl PartialEq<[u8]> for Nibbles {
    fn eq(&self, other: &[u8]) -> bool {
        self.as_slice() == other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nib(a: &[u8], i: usize) -> u8 {
        let b = a[i >> 1];
        if i & 1 == 0 { b & 15 } else { b >> 4 }
    }

    #[test]
    fn uniform_reads_like_the_dense_array() {
        for (n, byte) in [(Nibbles::ZERO, 0u8), (Nibbles::FULL, 0xFF)] {
            assert_eq!(n.len(), NIBBLE_BYTES);
            assert!(!n.is_dense());
            assert_eq!(n.as_slice(), &vec![byte; NIBBLE_BYTES][..]);
            assert!((0..4096).all(|i| nib(&n, i) == byte & 15));
            assert_eq!(n.iter().filter(|&&b| b == byte).count(), NIBBLE_BYTES);
            assert_eq!(n, vec![byte; NIBBLE_BYTES]);
            assert_eq!(n.heap_bytes(), 0);
        }
    }

    #[test]
    fn from_vec_collapses_only_uniform_2048() {
        assert!(matches!(Nibbles::from_vec(vec![0; 2048]), Nibbles::Uniform(0)));
        assert!(matches!(Nibbles::from_vec(vec![0xFF; 2048]), Nibbles::Uniform(15)));
        assert!(matches!(Nibbles::from_vec(vec![0x77; 2048]), Nibbles::Dense(_)));
        assert!(matches!(Nibbles::from_vec(vec![0; 100]), Nibbles::Dense(_)), "a short array stays as stored");
        let mut v = vec![0; 2048];
        v[2047] = 1;
        assert!(matches!(Nibbles::from_vec(v), Nibbles::Dense(_)));
    }

    #[test]
    fn same_value_write_keeps_it_uniform_and_a_different_one_densifies() {
        let mut n = Nibbles::ZERO;
        n.set_at(10, 0);
        n.set_at(11, 16); // & 15 = 0
        assert!(!n.is_dense());
        n.set_at(11, 5);
        assert!(n.is_dense());
        assert_eq!(nib(&n, 11), 5);
        assert_eq!(nib(&n, 10), 0);
        assert_eq!(n.iter().filter(|&&b| b != 0).count(), 1);
        let mut f = Nibbles::FULL;
        f.set_at(3, 15);
        assert!(!f.is_dense());
        f.set_at(3, 2);
        assert_eq!(nib(&f, 3), 2);
        assert_eq!(nib(&f, 2), 15);
        assert_eq!(f[0], 0xFF);
        assert!(!f.compact());
        f.set_at(3, 15);
        assert!(f.compact() && f.uniform_byte() == Some(0xFF));
    }

    #[test]
    fn fill_copy_and_deref_mut() {
        let mut n = Nibbles::FULL;
        n.fill(0);
        assert!(matches!(n, Nibbles::Uniform(0)));
        n.fill(0x33);
        assert!(n.is_dense() && n.iter().all(|&b| b == 0x33));
        n.copy_from_slice(&[0xFF; 2048]);
        assert!(matches!(n, Nibbles::Uniform(15)));
        let mut src = vec![0u8; 2048];
        src[5] = 9;
        n.copy_from_slice(&src);
        assert_eq!(n, src);
        let mut z = Nibbles::ZERO;
        z[7] = 1; // DerefMut
        assert!(z.is_dense() && z[7] == 1);
        let mut short = Nibbles::Dense(vec![1; 10]);
        short.fill(0);
        assert_eq!(short.len(), 10, "a short array keeps its length");
    }
}
