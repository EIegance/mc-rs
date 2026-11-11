//! The native part-matrix stack (N1b): the `glPushMatrix` / `glTranslatef` / `glRotatef` / `glScalef` / `glPopMatrix` calls the vanilla model
//! code makes around its parts, computed on the CPU without going through the GL dispatch and the emulator's lock.
//!
//! A *region* starts from the emulator's current modelview (read once) and ends by writing the matrix back when the region changed it: every
//! op in between is this stack's, and the parts drawn in it take their modelview from [`PartMatrices::top`]. The math is the emulator's own
//! (`C = C * M` with `Mat4::translate` / `rotate` / `scale`, `f32` products summed in the same order), so a part gets the very bits the
//! emulated path gave it - including what `translate(x)` followed by `translate(-x)` leaves behind (not exactly the identity), which
//! vanilla's `ModelPart.render` relies on without knowing.
//!
//! The product is specialised for affine matrices (last row `0 0 0 1`, which every modelview of the model code is): the terms that multiply a
//! zero or a one are left out. That is bit-exact for finite entries - a dropped term is `+-0`, which changes no sum that starts from `+0.0`
//! (the same sums are made here) - and a stack that has seen a non-finite argument or started from a matrix that is not affine uses the
//! emulator's generic product instead.

use crate::emu::matrix::Mat4;

/// GL's minimum modelview stack depth (what the emulator enforces).
pub const LIMIT: usize = 32;

/// `a * b` for two affine matrices: `Mat4::mul` with the terms that are `a * 0` and `a * 1` left out.
pub fn mul_affine(a: &Mat4, b: &Mat4) -> Mat4 {
    let (a, b) = (&a.0, &b.0);
    let mut out = [0.0f32; 16];
    for c in 0..3 {
        for r in 0..3 {
            let mut s = 0.0f32;
            s += a[r] * b[c * 4];
            s += a[4 + r] * b[c * 4 + 1];
            s += a[8 + r] * b[c * 4 + 2];
            out[c * 4 + r] = s;
        }
        // (the fourth row: `0 * b + 0 * b + 0 * b + 1 * 0`)
    }
    for r in 0..3 {
        let mut s = 0.0f32;
        s += a[r] * b[12];
        s += a[4 + r] * b[13];
        s += a[8 + r] * b[14];
        s += a[12 + r] * b[15];
        out[12 + r] = s;
    }
    out[15] = 1.0;
    Mat4(out)
}

/// `a * Mat4::translate(x, y, z)` for an affine `a` and finite arguments: the three columns of the linear part come back (`+ 0.0`: the generic
/// product's sums start from `+0.0`, so a `-0.0` comes out as `+0.0`), the fourth is the same three products and the one by 1 as the generic sum.
pub fn translate_affine(a: &Mat4, x: f32, y: f32, z: f32) -> Mat4 {
    let a = &a.0;
    let mut out = [0.0f32; 16];
    for c in 0..3 {
        for r in 0..3 {
            out[c * 4 + r] = a[c * 4 + r] + 0.0;
        }
    }
    for r in 0..3 {
        let mut s = 0.0f32;
        s += a[r] * x;
        s += a[4 + r] * y;
        s += a[8 + r] * z;
        s += a[12 + r] * 1.0;
        out[12 + r] = s;
    }
    out[15] = 1.0;
    Mat4(out)
}

/// `a * Mat4::scale(x, y, z)` for an affine `a` and finite arguments (the generic sums with their zero terms left out, as above).
pub fn scale_affine(a: &Mat4, x: f32, y: f32, z: f32) -> Mat4 {
    let a = &a.0;
    let s = [x, y, z];
    let mut out = [0.0f32; 16];
    for c in 0..3 {
        for r in 0..3 {
            out[c * 4 + r] = a[c * 4 + r] * s[c] + 0.0;
        }
    }
    for r in 0..3 {
        out[12 + r] = a[12 + r] + 0.0;
    }
    out[15] = 1.0;
    Mat4(out)
}

/// Entries of the rotation cache (a power of two).
const ROT_CACHE: usize = 64;

/// A `Mat4::rotate` result with the arguments it was made for.
#[derive(Clone, Copy)]
struct Rot {
    key: [u32; 4],
    m: Mat4,
    used: bool,
}

/// The stack of one region (see the module comment).
pub struct PartMatrices {
    items: [Mat4; LIMIT],
    /// Entries in use (the top is `items[len - 1]`); 0 while no region is open.
    len: usize,
    /// Nesting of the regions open (0 = none).
    depth: u32,
    /// The matrix the outermost region started from.
    base: Mat4,
    /// Whether the fast product is exact for everything so far.
    affine: bool,
    /// `Mat4::rotate` results by their arguments (a part's rotation is asked for again by each layer drawn over it): the function is pure, so a
    /// hit gives the very bits a call would.
    rot: [Rot; ROT_CACHE],
    /// Pops that found only the base entry (GL ignores them, with an error flag).
    pub underflows: u32,
    /// Pushes beyond [`LIMIT`] (GL ignores them, with an error flag).
    pub overflows: u32,
    /// `Mat4::rotate` cache lookups and misses since [`PartMatrices::take_rot_stats`] (E2-0).
    rot_calls: u32,
    rot_misses: u32,
}

/// One op of the model code's matrix calls inside a region, as a threaded emulator queues it (`emu_thread`: the worker keeps the stack, see
/// `Inner::region_op`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RegionOp {
    Begin,
    End,
    Push,
    Pop,
    Translate(f32, f32, f32),
    Rotate(f32, f32, f32, f32),
    Scale(f32, f32, f32),
    /// A part (a registered mesh) drawn under the region's top, or under the emulator's modelview outside a region.
    Draw(u32),
}

/// The regions of a threaded emulator: the stack the GL thread keeps otherwise, and per open region whether it was taken (the emulator's
/// matrix mode was the modelview and no list was being compiled) - one that was not leaves the ops to the emulator's own matrices, as the
/// GL calls they would have been.
#[derive(Default)]
pub struct WorkerRegions {
    pub m: PartMatrices,
    pub taken: Vec<bool>,
}

impl Default for PartMatrices {
    fn default() -> Self {
        PartMatrices::new()
    }
}

impl PartMatrices {
    pub const fn new() -> PartMatrices {
        PartMatrices {
            items: [Mat4::IDENTITY; LIMIT],
            len: 0,
            depth: 0,
            base: Mat4::IDENTITY,
            affine: true,
            rot: [Rot { key: [0; 4], m: Mat4::IDENTITY, used: false }; ROT_CACHE],
            underflows: 0,
            overflows: 0,
            rot_calls: 0,
            rot_misses: 0,
        }
    }

    /// (`Mat4::rotate` lookups, misses) since the last call (E2-0's profile).
    pub fn take_rot_stats(&mut self) -> (u32, u32) {
        (std::mem::take(&mut self.rot_calls), std::mem::take(&mut self.rot_misses))
    }

    /// Whether the fast (affine, finite) products are still exact for everything so far.
    #[inline]
    pub fn is_affine(&self) -> bool {
        self.affine
    }

    /// The matrix the outermost region started from.
    pub fn base(&self) -> &Mat4 {
        &self.base
    }

    /// Entries of the stack in use (1 while no push is open).
    #[inline]
    pub fn depth_len(&self) -> usize {
        self.len
    }

    /// Replaces the stack's entries (E2-1: a region that leaves the pose tape rebuilds what the tape stood for): `mats` bottom to top, at least one,
    /// at most [`LIMIT`].
    pub fn restore(&mut self, mats: &[Mat4]) {
        assert!(!mats.is_empty() && mats.len() <= LIMIT, "a stack of {} entries", mats.len());
        self.items[..mats.len()].copy_from_slice(mats);
        self.len = mats.len();
    }

    /// The `Mat4::rotate` of the cache (or made now), as the stack's own rotation would use it.
    #[inline]
    pub fn rotation(&mut self, angle: f32, x: f32, y: f32, z: f32) -> Mat4 {
        let key = [angle.to_bits(), x.to_bits(), y.to_bits(), z.to_bits()];
        let h = (key[0] ^ key[1].rotate_left(7) ^ key[2].rotate_left(13) ^ key[3].rotate_left(21)).wrapping_mul(0x9E37_79B1) >> (32 - ROT_CACHE.trailing_zeros());
        let e = &mut self.rot[h as usize];
        self.rot_calls += 1;
        if !(e.used && e.key == key) {
            *e = Rot { key, m: Mat4::rotate(angle, x, y, z), used: true };
            self.rot_misses += 1;
        }
        e.m
    }

    /// Whether a region is open (the ops are this stack's).
    #[inline]
    pub fn is_active(&self) -> bool {
        self.depth > 0
    }

    /// Opens the outermost region on `base` (the emulator's modelview now). Panics when one is open.
    pub fn enter(&mut self, base: Mat4) {
        assert_eq!(self.depth, 0, "a native matrix region is open already");
        self.items[0] = base;
        self.len = 1;
        self.depth = 1;
        self.base = base;
        self.affine = crate::entities::instance::is_affine(&base) && base.0.iter().all(|v| v.is_finite());
    }

    /// Opens a region inside the open one (it continues the same stack).
    #[inline]
    pub fn nest(&mut self) {
        debug_assert!(self.depth > 0);
        self.depth += 1;
    }

    /// Closes the innermost region. The outermost one returns the matrix to write back to the emulator when it is not the one it started from
    /// (bit for bit), and panics when the model code left a `push` open - that would be a stack the emulator would hold deeper than before.
    pub fn leave(&mut self) -> Option<Mat4> {
        assert!(self.depth > 0, "no native matrix region is open");
        self.depth -= 1;
        if self.depth > 0 {
            return None;
        }
        assert_eq!(self.len, 1, "a native matrix region ended with {} unmatched push(es)", self.len - 1);
        self.len = 0;
        let top = self.items[0];
        (top.0.iter().map(|v| v.to_bits()).ne(self.base.0.iter().map(|v| v.to_bits()))).then_some(top)
    }

    /// The current matrix (the modelview a part drawn now has).
    #[inline]
    pub fn top(&self) -> &Mat4 {
        &self.items[self.len - 1]
    }

    /// `glPushMatrix`.
    #[inline]
    pub fn push(&mut self) {
        if self.len >= LIMIT {
            self.overflows += 1;
            return;
        }
        self.items[self.len] = self.items[self.len - 1];
        self.len += 1;
    }

    /// `glPopMatrix`.
    #[inline]
    pub fn pop(&mut self) {
        if self.len <= 1 {
            self.underflows += 1;
            return;
        }
        self.len -= 1;
    }

    #[inline]
    fn mult(&mut self, m: &Mat4, finite: bool) {
        self.affine &= finite;
        let top = &mut self.items[self.len - 1];
        *top = if self.affine { mul_affine(top, m) } else { top.mul(m) };
    }

    /// `glTranslatef`.
    #[inline]
    pub fn translate(&mut self, x: f32, y: f32, z: f32) {
        if self.affine && x.is_finite() && y.is_finite() && z.is_finite() {
            let top = &mut self.items[self.len - 1];
            *top = translate_affine(top, x, y, z);
        } else {
            self.mult(&Mat4::translate(x, y, z), x.is_finite() && y.is_finite() && z.is_finite());
        }
    }

    /// `glScalef`.
    #[inline]
    pub fn scale(&mut self, x: f32, y: f32, z: f32) {
        if self.affine && x.is_finite() && y.is_finite() && z.is_finite() {
            let top = &mut self.items[self.len - 1];
            *top = scale_affine(top, x, y, z);
        } else {
            self.mult(&Mat4::scale(x, y, z), x.is_finite() && y.is_finite() && z.is_finite());
        }
    }

    /// `glRotatef`.
    #[inline]
    pub fn rotate(&mut self, angle: f32, x: f32, y: f32, z: f32) {
        let m = self.rotation(angle, x, y, z);
        self.mult(&m, angle.is_finite() && x.is_finite() && y.is_finite() && z.is_finite());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emu::matrix::MatrixStack;

    /// A call of the model code.
    #[derive(Clone, Copy, Debug)]
    enum Op {
        Push,
        Pop,
        Translate(f32, f32, f32),
        Scale(f32, f32, f32),
        Rotate(f32, f32, f32, f32),
    }

    fn apply_emulator(s: &mut MatrixStack, op: Op) {
        match op {
            Op::Push => {
                let _ = s.push();
            }
            Op::Pop => {
                let _ = s.pop();
            }
            Op::Translate(x, y, z) => s.mult(&Mat4::translate(x, y, z)),
            Op::Scale(x, y, z) => s.mult(&Mat4::scale(x, y, z)),
            Op::Rotate(a, x, y, z) => s.mult(&Mat4::rotate(a, x, y, z)),
        }
    }

    fn apply_native(s: &mut PartMatrices, op: Op) {
        match op {
            Op::Push => s.push(),
            Op::Pop => s.pop(),
            Op::Translate(x, y, z) => s.translate(x, y, z),
            Op::Scale(x, y, z) => s.scale(x, y, z),
            Op::Rotate(a, x, y, z) => s.rotate(a, x, y, z),
        }
    }

    fn bits(m: &Mat4) -> Vec<u32> {
        m.0.iter().map(|v| v.to_bits()).collect()
    }

    /// A small deterministic generator (the tests need no `rand`).
    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self) -> u32 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 33) as u32
        }
        fn unit(&mut self) -> f32 {
            self.next() as f32 / (1u32 << 31) as f32
        }
        /// A value as the model code produces: a position times the scale, an angle, a small integer, a zero, a negative zero.
        fn value(&mut self) -> f32 {
            match self.next() % 8 {
                0 => 0.0,
                1 => -0.0,
                2 => 1.0,
                3 => -1.0,
                4 => (self.next() % 33) as f32 - 16.0,
                5 => (self.unit() - 0.5) * 2.0 * 0.0625 * 24.0,
                6 => (self.unit() - 0.5) * 720.0,
                _ => (self.unit() - 0.5) * 3.0,
            }
        }
        #[allow(clippy::approx_constant)] // (the model code's axis is the literal `0.7071F`)
        fn op(&mut self) -> Op {
            match self.next() % 8 {
                0 => Op::Push,
                1 => Op::Pop,
                2 | 3 => Op::Translate(self.value(), self.value(), self.value()),
                4 => Op::Scale(self.value(), self.value(), self.value()),
                _ => {
                    // the model code rotates about the three axes (and a few odd ones)
                    let axis = match self.next() % 5 {
                        0 => [1.0, 0.0, 0.0],
                        1 => [0.0, 1.0, 0.0],
                        2 => [0.0, 0.0, 1.0],
                        3 => [0.7071, 0.0, 0.7071],
                        _ => [self.value(), self.value(), self.value()],
                    };
                    Op::Rotate(self.value() * 1.7, axis[0], axis[1], axis[2])
                }
            }
        }
        fn base(&mut self) -> Mat4 {
            // an entity's modelview: view * translate * rotate * scale
            let mut m = Mat4::rotate(self.value(), 1.0, 0.0, 0.0).mul(&Mat4::rotate(self.value(), 0.0, 1.0, 0.0));
            m = m.mul(&Mat4::translate(self.value(), self.value(), self.value()));
            m.mul(&Mat4::scale(0.5 + self.unit(), 0.5 + self.unit(), 0.5 + self.unit()))
        }
    }

    #[test]
    fn the_affine_product_is_the_generic_product_bit_for_bit() {
        let mut g = Lcg(1);
        for _ in 0..20_000 {
            let a = g.base();
            let b = match g.next() % 3 {
                0 => Mat4::translate(g.value(), g.value(), g.value()),
                1 => Mat4::scale(g.value(), g.value(), g.value()),
                _ => Mat4::rotate(g.value(), g.value(), g.value(), g.value()),
            };
            assert_eq!(bits(&mul_affine(&a, &b)), bits(&a.mul(&b)), "{a:?} * {b:?}");
        }
    }

    #[test]
    fn the_translate_and_scale_products_are_the_generic_product_bit_for_bit() {
        let mut g = Lcg(5);
        for _ in 0..20_000 {
            let a = g.base();
            let (x, y, z) = (g.value(), g.value(), g.value());
            assert_eq!(bits(&translate_affine(&a, x, y, z)), bits(&a.mul(&Mat4::translate(x, y, z))), "translate {x} {y} {z} on {a:?}");
            assert_eq!(bits(&scale_affine(&a, x, y, z)), bits(&a.mul(&Mat4::scale(x, y, z))), "scale {x} {y} {z} on {a:?}");
        }
        // a base with negative zeros in the linear part and the translation
        let mut a = Mat4::IDENTITY;
        for k in [1, 2, 4, 6, 8, 9, 12, 13, 14] {
            a.0[k] = -0.0;
        }
        for (x, y, z) in [(0.0, 0.0, 0.0), (-0.0, 1.0, -0.0), (-1.0, -0.0, 2.0)] {
            assert_eq!(bits(&translate_affine(&a, x, y, z)), bits(&a.mul(&Mat4::translate(x, y, z))));
            assert_eq!(bits(&scale_affine(&a, x, y, z)), bits(&a.mul(&Mat4::scale(x, y, z))));
        }
    }

    #[test]
    fn a_rotation_asked_for_again_is_the_same_bits() {
        let mut s = PartMatrices::new();
        s.enter(Mat4::translate(1.0, 2.0, 3.0));
        let mut e = MatrixStack::new(LIMIT);
        e.mult(&Mat4::translate(1.0, 2.0, 3.0));
        for round in 0..3 {
            for k in 0..200 {
                let (a, ax) = (k as f32 * 7.3 - 400.0, [(k % 3 == 0) as u8 as f32, (k % 3 == 1) as u8 as f32, (k % 3 == 2) as u8 as f32]);
                s.push();
                e.push().unwrap();
                s.rotate(a, ax[0], ax[1], ax[2]);
                e.mult(&Mat4::rotate(a, ax[0], ax[1], ax[2]));
                assert_eq!(bits(s.top()), bits(e.top()), "round {round} k {k}");
                s.pop();
                e.pop().unwrap();
            }
        }
        assert!(s.leave().is_none());
    }

    #[test]
    fn negative_zero_entries_come_out_as_the_generic_product_has_them() {
        let mut a = Mat4::IDENTITY;
        a.0[4] = -0.0;
        a.0[1] = -0.0;
        a.0[13] = -0.0;
        for b in [Mat4::translate(0.0, 0.0, 0.0), Mat4::translate(-0.0, -0.0, -0.0), Mat4::scale(-1.0, 1.0, -0.0), Mat4::rotate(0.0, 0.0, 1.0, 0.0)] {
            assert_eq!(bits(&mul_affine(&a, &b)), bits(&a.mul(&b)), "{b:?}");
        }
    }

    #[test]
    fn the_stack_follows_the_emulators_on_recorded_sequences() {
        // random call sequences (pushes and pops included, unbalanced too: GL ignores the errors and so does the stack)
        let mut g = Lcg(7);
        for round in 0..400 {
            let mut emu = MatrixStack::new(LIMIT);
            emu.mult(&g.base());
            let base = *emu.top();
            let mut nat = PartMatrices::new();
            nat.enter(base);
            let n = 5 + (g.next() % 60) as usize;
            for step in 0..n {
                let op = g.op();
                apply_emulator(&mut emu, op);
                apply_native(&mut nat, op);
                assert_eq!(bits(nat.top()), bits(emu.top()), "round {round} step {step} after {op:?}");
            }
            // close every push that is still open, as a balanced region does, and compare the written-back matrix
            while emu.depth() > 1 {
                let _ = emu.pop();
                nat.pop();
            }
            let back = nat.leave();
            let top = *emu.top();
            match back {
                Some(m) => assert_eq!(bits(&m), bits(&top)),
                None => assert_eq!(bits(&top), bits(&base)),
            }
        }
    }

    #[test]
    fn a_part_translated_and_translated_back_leaves_what_the_emulator_leaves() {
        // `ModelPart.render` of a part without rotation: translate(x * s) ... translate(-x * s); the float result is not always the start
        let mut g = Lcg(99);
        let mut inexact = 0;
        for _ in 0..500 {
            let (x, y, z) = (g.value() * 0.0625, g.value() * 0.0625, g.value() * 0.0625);
            let mut emu = MatrixStack::new(LIMIT);
            emu.mult(&g.base());
            let base = *emu.top();
            emu.mult(&Mat4::translate(x, y, z));
            emu.mult(&Mat4::translate(-x, -y, -z));
            let mut nat = PartMatrices::new();
            nat.enter(base);
            nat.translate(x, y, z);
            nat.translate(-x, -y, -z);
            let back = nat.leave();
            match back {
                Some(m) => {
                    inexact += 1;
                    assert_eq!(bits(&m), bits(emu.top()));
                }
                None => assert_eq!(bits(emu.top()), bits(&base)),
            }
        }
        // (the case the write-back exists for does happen)
        assert!(inexact > 0, "never inexact in 500 tries?");
    }

    #[test]
    fn a_region_that_changes_nothing_writes_nothing_back() {
        let mut s = PartMatrices::new();
        s.enter(Mat4::translate(1.0, 2.0, 3.0));
        s.push();
        s.translate(5.0, 0.0, 0.0);
        s.rotate(30.0, 0.0, 1.0, 0.0);
        s.pop();
        assert!(s.is_active());
        assert!(s.leave().is_none());
        assert!(!s.is_active());
    }

    #[test]
    fn nested_regions_continue_one_stack_and_the_outermost_closes_it() {
        let mut s = PartMatrices::new();
        s.enter(Mat4::IDENTITY);
        s.translate(1.0, 0.0, 0.0);
        s.nest();
        s.translate(0.0, 2.0, 0.0);
        assert!(s.leave().is_none(), "the inner region writes nothing back");
        assert!(s.is_active());
        assert_eq!(s.top().0[12..15], [1.0, 2.0, 0.0]);
        let back = s.leave().expect("changed");
        assert_eq!(back.0[12..15], [1.0, 2.0, 0.0]);
        assert!(!s.is_active());
    }

    #[test]
    fn pops_and_pushes_beyond_the_stack_are_ignored_like_gls_errors() {
        let mut s = PartMatrices::new();
        s.enter(Mat4::scale(2.0, 2.0, 2.0));
        s.pop();
        assert_eq!(s.underflows, 1);
        assert_eq!(s.top().0[0], 2.0);
        for _ in 0..LIMIT + 3 {
            s.push();
        }
        assert_eq!(s.overflows, 4);
        for _ in 0..LIMIT - 1 {
            s.pop();
        }
        assert!(s.leave().is_none());
    }

    #[test]
    #[should_panic(expected = "unmatched push")]
    fn a_region_left_with_an_open_push_is_a_bug() {
        let mut s = PartMatrices::new();
        s.enter(Mat4::IDENTITY);
        s.push();
        let _ = s.leave();
    }

    #[test]
    fn a_non_finite_argument_or_a_projective_base_uses_the_generic_product() {
        let mut s = PartMatrices::new();
        s.enter(Mat4::IDENTITY);
        s.translate(f32::INFINITY, 0.0, 0.0);
        s.translate(0.0, 1.0, 0.0);
        let mut emu = MatrixStack::new(LIMIT);
        emu.mult(&Mat4::translate(f32::INFINITY, 0.0, 0.0));
        emu.mult(&Mat4::translate(0.0, 1.0, 0.0));
        let (a, b) = (s.top().0, emu.top().0);
        for i in 0..16 {
            assert!(a[i].to_bits() == b[i].to_bits() || (a[i].is_nan() && b[i].is_nan()), "element {i}: {} vs {}", a[i], b[i]);
        }
        let _ = s.leave();
        // a rotation by a NaN angle fills the matrix with NaN; what follows is the generic product's (a 0 times a NaN is a NaN there)
        let mut s = PartMatrices::new();
        s.enter(Mat4::translate(1.0, 2.0, 3.0));
        s.rotate(f32::NAN, 0.0, 0.0, 1.0);
        s.translate(1.0, 2.0, 3.0);
        let mut emu = MatrixStack::new(LIMIT);
        emu.mult(&Mat4::translate(1.0, 2.0, 3.0));
        emu.mult(&Mat4::rotate(f32::NAN, 0.0, 0.0, 1.0));
        emu.mult(&Mat4::translate(1.0, 2.0, 3.0));
        let (a, b) = (s.top().0, emu.top().0);
        for i in 0..16 {
            assert!(a[i].to_bits() == b[i].to_bits() || (a[i].is_nan() && b[i].is_nan()), "element {i}: {} vs {}", a[i], b[i]);
        }
        let _ = s.leave();
        // a perspective-like base: the fourth row is not 0 0 0 1
        let mut p = Mat4::IDENTITY;
        p.0[11] = -1.0;
        let mut s = PartMatrices::new();
        s.enter(p);
        s.translate(1.0, 2.0, 3.0);
        assert_eq!(bits(s.top()), bits(&p.mul(&Mat4::translate(1.0, 2.0, 3.0))));
        let _ = s.leave();
    }
}
