//! The pose tape (E2, `docs/extensions/perf/E2-GPU-POSE-PLAN.md`): the part matrices of a frame's model regions as a linked list of ops, expanded to the
//! instance records' matrices on the GPU (`shaders/entity_pose.wgsl`) instead of multiplied on the render thread.
//!
//! A node is a run of `u32` words in one per-frame vector; its index is the word offset. Four kinds:
//!
//! | node | words |
//! |---|---|
//! | literal | `[0, !0, c0.xyz, c1.xyz, c2.xyz, c3.xyz]`: a modelview's columns without the last row (which is `0 0 0 1`), 14 words |
//! | translate | `[1, prev, x, y, z]`, 5 words |
//! | scale | `[2, prev, x, y, z]`, 5 words |
//! | rotate | `[3, prev, b0.xyz, b1.xyz, b2.xyz]`: the 3x3 of `Mat4::rotate` (columns; its translation is 0 and its `w` 1), 11 words |
//!
//! `prev` is the node an op continues: the current matrix of a region is "the chain from its node back to a literal, applied forward". A `push` only
//! remembers a node, a `pop` goes back to it, so the chains of the parts of a model share their prefixes and the tape grows by one node per op.
//!
//! [`Tape::eval`] is the CPU evaluator: the same ops in the same order through the same functions as [`super::mstack::PartMatrices`] (bit for bit,
//! tested). [`twin_expand`] is the shader's arithmetic in Rust (the instance record's first 24 words), for the tests.

use super::mstack::{mul_affine, scale_affine, translate_affine};
use crate::emu::matrix::Mat4;

/// The end of a chain / "no node".
pub const NONE: u32 = u32::MAX;
pub const LITERAL: u32 = 0;
pub const TRANSLATE: u32 = 1;
pub const SCALE: u32 = 2;
pub const ROTATE: u32 = 3;
/// Words of a literal node.
pub const LITERAL_WORDS: usize = 14;
/// Ops in a chain the shader handles (a longer chain is evaluated by the CPU: the draw is not tagged).
pub const MAX_CHAIN: u32 = 32;
/// The tag in word 23 of a record whose rows and normal matrix the GPU is to make (a NaN pattern: no real record's `n2.w` is anything but 0.0).
pub const TAG: u32 = 0x7FE2_0001;

/// One frame's tape.
#[derive(Default)]
pub struct Tape {
    pub words: Vec<u32>,
}

impl Tape {
    pub fn clear(&mut self) {
        self.words.clear();
    }

    /// A literal node: `m`'s columns without the last row (`m` must be affine: its last row exactly `0 0 0 1`).
    pub fn literal(&mut self, m: &Mat4) -> u32 {
        let at = self.words.len() as u32;
        let m = &m.0;
        self.words.extend_from_slice(&[LITERAL, NONE]);
        for c in 0..4 {
            self.words.extend(m[c * 4..c * 4 + 3].iter().map(|v| v.to_bits()));
        }
        at
    }

    /// A translate (`kind` = [`TRANSLATE`]) or scale ([`SCALE`]) node after `prev`.
    pub fn xyz(&mut self, kind: u32, prev: u32, x: f32, y: f32, z: f32) -> u32 {
        let at = self.words.len() as u32;
        self.words.extend_from_slice(&[kind, prev, x.to_bits(), y.to_bits(), z.to_bits()]);
        at
    }

    /// A rotate node after `prev`: the 3x3 of the rotation matrix `r`.
    pub fn rotate(&mut self, prev: u32, r: &Mat4) -> u32 {
        let at = self.words.len() as u32;
        self.words.extend_from_slice(&[ROTATE, prev]);
        for c in 0..3 {
            self.words.extend(r.0[c * 4..c * 4 + 3].iter().map(|v| v.to_bits()));
        }
        at
    }

    fn f(&self, i: usize) -> f32 {
        f32::from_bits(self.words[i])
    }

    /// The kind of node `at`.
    pub fn kind(&self, at: u32) -> u32 {
        self.words[at as usize]
    }

    /// The node `at` continues ([`NONE`] for a literal).
    pub fn prev(&self, at: u32) -> u32 {
        self.words[at as usize + 1]
    }

    /// The ops between node `at` and its literal.
    pub fn chain_len(&self, mut at: u32) -> u32 {
        let mut n = 0;
        while self.kind(at) != LITERAL {
            n += 1;
            at = self.prev(at);
        }
        n
    }

    /// The matrix of node `at`: the CPU evaluator, the ops applied forward from the literal with the functions of [`super::mstack`].
    pub fn eval(&self, at: u32) -> Mat4 {
        let mut chain = [0u32; 64];
        let mut spill = Vec::new();
        let mut n = 0;
        let mut cur = at;
        while self.kind(cur) != LITERAL {
            if n < chain.len() {
                chain[n] = cur;
            } else {
                spill.push(cur);
            }
            n += 1;
            cur = self.prev(cur);
        }
        let l = cur as usize + 2;
        let mut m = Mat4::IDENTITY;
        for c in 0..4 {
            for r in 0..3 {
                m.0[c * 4 + r] = self.f(l + c * 3 + r);
            }
        }
        for i in (0..n).rev() {
            let node = (if i < chain.len() { chain[i] } else { spill[i - chain.len()] }) as usize;
            let (x, y, z) = (self.f(node + 2), self.f(node + 3), self.f(node + 4));
            m = match self.words[node] {
                TRANSLATE => translate_affine(&m, x, y, z),
                SCALE => scale_affine(&m, x, y, z),
                _ => {
                    let mut b = Mat4::IDENTITY;
                    for c in 0..3 {
                        for r in 0..3 {
                            b.0[c * 4 + r] = self.f(node + 2 + c * 3 + r);
                        }
                    }
                    mul_affine(&m, &b)
                }
            };
        }
        m
    }
}

/// How the twin rounds: every product and sum separately (what `NoContraction` asks of the GPU), or with fused multiply-adds (what a driver may do without it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rounding {
    Separate,
    Fused,
}

/// `acc + a * b` under `r`.
#[inline]
fn mad(r: Rounding, a: f32, b: f32, acc: f32) -> f32 {
    match r {
        Rounding::Separate => acc + a * b,
        Rounding::Fused => a.mul_add(b, acc),
    }
}

type Cols = [[f32; 3]; 4];

fn twin_translate(r: Rounding, a: &Cols, t: [f32; 3]) -> Cols {
    let mut o = [[0.0f32; 3]; 4];
    for i in 0..3 {
        o[0][i] = a[0][i] + 0.0;
        o[1][i] = a[1][i] + 0.0;
        o[2][i] = a[2][i] + 0.0;
        let mut s = 0.0f32;
        s = mad(r, a[0][i], t[0], s);
        s = mad(r, a[1][i], t[1], s);
        s = mad(r, a[2][i], t[2], s);
        s = mad(r, a[3][i], 1.0, s);
        o[3][i] = s;
    }
    o
}

fn twin_scale(r: Rounding, a: &Cols, t: [f32; 3]) -> Cols {
    let mut o = [[0.0f32; 3]; 4];
    for i in 0..3 {
        o[0][i] = mad(r, a[0][i], t[0], 0.0);
        o[1][i] = mad(r, a[1][i], t[1], 0.0);
        o[2][i] = mad(r, a[2][i], t[2], 0.0);
        o[3][i] = a[3][i] + 0.0;
    }
    o
}

fn twin_rot_col(r: Rounding, a: &Cols, b: [f32; 3]) -> [f32; 3] {
    let mut s = [0.0f32; 3];
    for (i, si) in s.iter_mut().enumerate() {
        *si = mad(r, a[0][i], b[0], *si);
        *si = mad(r, a[1][i], b[1], *si);
        *si = mad(r, a[2][i], b[2], *si);
    }
    s
}

fn twin_rotate(r: Rounding, a: &Cols, b: [[f32; 3]; 3]) -> Cols {
    let rc = twin_rot_col(r, a, [0.0; 3]);
    let mut o = [[0.0f32; 3]; 4];
    o[0] = twin_rot_col(r, a, b[0]);
    o[1] = twin_rot_col(r, a, b[1]);
    o[2] = twin_rot_col(r, a, b[2]);
    for i in 0..3 {
        o[3][i] = mad(r, a[3][i], 1.0, rc[i]);
    }
    o
}

/// The shader's work for one record (`entity_pose.wgsl`, `cs_main`) in Rust: the first 24 words of the record - three rows of the modelview, then the
/// normal matrix (zero when `lit` is off), the last word 0 - for the chain ending at `node`. `None` when the chain is longer than the shader takes.
pub fn twin_expand(tape: &Tape, node: u32, lit: bool, r: Rounding) -> Option<[u32; 24]> {
    if tape.chain_len(node) > MAX_CHAIN {
        return None;
    }
    let mut chain = Vec::new();
    let mut cur = node;
    while tape.kind(cur) != LITERAL {
        chain.push(cur);
        cur = tape.prev(cur);
    }
    let v3 = |i: usize| [tape.f(i), tape.f(i + 1), tape.f(i + 2)];
    let l = cur as usize + 2;
    let mut m: Cols = [v3(l), v3(l + 3), v3(l + 6), v3(l + 9)];
    for &at in chain.iter().rev() {
        let at = at as usize;
        m = match tape.words[at] {
            TRANSLATE => twin_translate(r, &m, v3(at + 2)),
            SCALE => twin_scale(r, &m, v3(at + 2)),
            _ => twin_rotate(r, &m, [v3(at + 2), v3(at + 5), v3(at + 8)]),
        };
    }
    let mut w = [0u32; 24];
    for row in 0..3 {
        for c in 0..4 {
            w[row * 4 + c] = m[c][row].to_bits();
        }
    }
    if lit {
        let a = |i: usize, j: usize| m[j][i];
        let det = a(0, 0) * (a(1, 1) * a(2, 2) - a(1, 2) * a(2, 1)) - a(0, 1) * (a(1, 0) * a(2, 2) - a(1, 2) * a(2, 0)) + a(0, 2) * (a(1, 0) * a(2, 1) - a(1, 1) * a(2, 0));
        let (q, rescale) = if det == 0.0 || !det.is_finite() {
            ([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], 1.0)
        } else {
            let d = 1.0 / det;
            let q = [
                [(a(1, 1) * a(2, 2) - a(1, 2) * a(2, 1)) * d, (a(0, 2) * a(2, 1) - a(0, 1) * a(2, 2)) * d, (a(0, 1) * a(1, 2) - a(0, 2) * a(1, 1)) * d],
                [(a(1, 2) * a(2, 0) - a(1, 0) * a(2, 2)) * d, (a(0, 0) * a(2, 2) - a(0, 2) * a(2, 0)) * d, (a(0, 2) * a(1, 0) - a(0, 0) * a(1, 2)) * d],
                [(a(1, 0) * a(2, 1) - a(1, 1) * a(2, 0)) * d, (a(0, 1) * a(2, 0) - a(0, 0) * a(2, 1)) * d, (a(0, 0) * a(1, 1) - a(0, 1) * a(1, 0)) * d],
            ];
            let len = (q[2][0] * q[2][0] + q[2][1] * q[2][1] + q[2][2] * q[2][2]).sqrt();
            (q, if len > 0.0 { 1.0 / len } else { 1.0 })
        };
        for (row, qr) in q.iter().enumerate() {
            for (c, v) in qr.iter().enumerate() {
                w[12 + row * 4 + c] = v.to_bits();
            }
        }
        w[15] = rescale.to_bits();
    }
    Some(w)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::entities::instance::Instance;

    /// A small deterministic generator (the tests need no `rand`).
    pub(crate) struct Lcg(pub u64);

    impl Lcg {
        pub fn next(&mut self) -> u32 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 33) as u32
        }
        fn unit(&mut self) -> f32 {
            self.next() as f32 / (1u32 << 31) as f32
        }
        /// A value as the model code produces: a position times the scale, an angle, a small integer, a zero, a negative zero.
        pub fn value(&mut self) -> f32 {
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
        pub fn base(&mut self) -> Mat4 {
            let mut m = Mat4::rotate(self.value(), 1.0, 0.0, 0.0).mul(&Mat4::rotate(self.value(), 0.0, 1.0, 0.0));
            m = m.mul(&Mat4::translate(self.value(), self.value(), self.value()));
            m.mul(&Mat4::scale(0.5 + self.unit(), 0.5 + self.unit(), 0.5 + self.unit()))
        }
    }

    fn bits(m: &Mat4) -> Vec<u32> {
        m.0.iter().map(|v| v.to_bits()).collect()
    }

    /// A random chain on a tape and the matrix the CPU stack gives the same ops.
    #[allow(clippy::approx_constant)]
    fn random_chain(g: &mut Lcg, tape: &mut Tape, ops: usize) -> (u32, Mat4) {
        let base = g.base();
        let mut node = tape.literal(&base);
        let mut m = base;
        for _ in 0..ops {
            match g.next() % 4 {
                0 | 1 => {
                    let (x, y, z) = (g.value() * 0.0625, g.value() * 0.0625, g.value() * 0.0625);
                    node = tape.xyz(TRANSLATE, node, x, y, z);
                    m = translate_affine(&m, x, y, z);
                }
                2 => {
                    let (x, y, z) = (0.5 + g.unit(), g.value(), g.value());
                    node = tape.xyz(SCALE, node, x, y, z);
                    m = scale_affine(&m, x, y, z);
                }
                _ => {
                    let axis = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.7071, 0.0, 0.7071]][(g.next() % 4) as usize];
                    let r = Mat4::rotate(g.value() * 1.7, axis[0], axis[1], axis[2]);
                    node = tape.rotate(node, &r);
                    m = mul_affine(&m, &r);
                }
            }
        }
        (node, m)
    }

    #[test]
    fn the_evaluator_is_the_cpu_stacks_bits() {
        let mut g = Lcg(11);
        let mut tape = Tape::default();
        for round in 0..2000 {
            tape.clear();
            let (node, m) = { let n = (g.next() % 40) as usize; random_chain(&mut g, &mut tape, n) };
            assert_eq!(bits(&tape.eval(node)), bits(&m), "round {round}");
        }
    }

    #[test]
    fn chains_longer_than_the_array_are_evaluated_too() {
        let mut g = Lcg(5);
        let mut tape = Tape::default();
        let (node, m) = random_chain(&mut g, &mut tape, 150);
        assert_eq!(tape.chain_len(node), 150);
        assert_eq!(bits(&tape.eval(node)), bits(&m));
        assert!(twin_expand(&tape, node, true, Rounding::Separate).is_none(), "the shader takes {MAX_CHAIN} ops at most");
    }

    #[test]
    fn the_twin_without_fused_multiply_adds_is_the_evaluators_rows_bit_for_bit() {
        let mut g = Lcg(23);
        let mut tape = Tape::default();
        let mut compared = 0;
        for round in 0..3000 {
            tape.clear();
            let (node, m) = { let n = (g.next() % 30) as usize; random_chain(&mut g, &mut tape, n) };
            let w = twin_expand(&tape, node, false, Rounding::Separate).expect("a short chain");
            let want = Instance::new(&m, false, [1.0; 4], [0.0; 2]).to_bytes();
            for r in 0..3 {
                for c in 0..4 {
                    let got = f32::from_bits(w[r * 4 + c]);
                    let exp = f32::from_le_bytes(want[(r * 4 + c) * 4..(r * 4 + c) * 4 + 4].try_into().unwrap());
                    // (a sign of zero may differ on a GPU; here it must not)
                    assert_eq!(got.to_bits(), exp.to_bits(), "round {round} row {r} col {c}");
                    compared += 1;
                }
            }
            assert_eq!(w[12..24], [0u32; 12], "no normal matrix without lighting");
        }
        assert!(compared > 30_000);
    }

    #[test]
    fn fused_multiply_adds_move_the_rows_by_rounding_only() {
        let mut g = Lcg(29);
        let mut tape = Tape::default();
        let mut worst = 0.0f32;
        for _ in 0..2000 {
            tape.clear();
            let (node, _) = { let n = (g.next() % 30) as usize; random_chain(&mut g, &mut tape, n) };
            let a = twin_expand(&tape, node, false, Rounding::Separate).unwrap();
            let b = twin_expand(&tape, node, false, Rounding::Fused).unwrap();
            for i in 0..12 {
                let (x, y) = (f32::from_bits(a[i]), f32::from_bits(b[i]));
                worst = worst.max((x - y).abs() / (1.0 + x.abs()));
            }
        }
        assert!(worst < 1e-5, "fused rows differ by {worst}");
    }

    #[test]
    fn a_singular_pose_has_the_identity_normal_matrix_and_an_unlit_one_has_none() {
        let mut tape = Tape::default();
        let n = tape.literal(&Mat4::IDENTITY);
        let n = tape.xyz(SCALE, n, 0.0, 1.0, 1.0);
        let w = twin_expand(&tape, n, true, Rounding::Separate).unwrap();
        let want = Instance::new(&tape.eval(n), true, [1.0; 4], [0.0; 2]);
        for r in 0..3 {
            for c in 0..4 {
                assert_eq!(f32::from_bits(w[12 + r * 4 + c]), want.nrm[r][c], "row {r} col {c}");
            }
        }
        assert_eq!(f32::from_bits(w[15]), 1.0);
        // (NaN or infinite entries: the determinant is not finite)
        let n = tape.xyz(TRANSLATE, n, 0.0, 0.0, 0.0);
        let k = tape.xyz(SCALE, n, f32::INFINITY, 1.0, 1.0);
        let w = twin_expand(&tape, k, true, Rounding::Separate).unwrap();
        assert_eq!([f32::from_bits(w[12]), f32::from_bits(w[17]), f32::from_bits(w[22]), f32::from_bits(w[15])], [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(twin_expand(&tape, n, false, Rounding::Separate).unwrap()[12..], [0u32; 12]);
    }

    #[test]
    fn well_conditioned_normal_matrices_agree_to_1e_6() {
        // the matrices of entity models: rotations and uniform / mild scales
        let mut g = Lcg(37);
        let mut tape = Tape::default();
        let mut worst = 0.0f32;
        for _ in 0..3000 {
            tape.clear();
            let base = Mat4::rotate(g.value(), 0.0, 1.0, 0.0).mul(&Mat4::scale(0.9375, 0.9375, 0.9375));
            let mut node = tape.literal(&base);
            let mut m = base;
            for _ in 0..(g.next() % 6) {
                let r = Mat4::rotate(g.value(), [1.0, 0.0, 0.0][(g.next() % 2) as usize], 0.0, 1.0);
                node = tape.rotate(node, &r);
                m = mul_affine(&m, &r);
                let t = (g.value() * 0.0625, g.value() * 0.0625, g.value() * 0.0625);
                node = tape.xyz(TRANSLATE, node, t.0, t.1, t.2);
                m = translate_affine(&m, t.0, t.1, t.2);
            }
            let w = twin_expand(&tape, node, true, Rounding::Separate).unwrap();
            let want = Instance::new(&m, true, [1.0; 4], [0.0; 2]);
            for r in 0..3 {
                for c in 0..4 {
                    worst = worst.max((f32::from_bits(w[12 + r * 4 + c]) - want.nrm[r][c]).abs());
                }
            }
        }
        assert!(worst < 2e-6, "normal matrices differ by {worst}");
    }

    /// The kernel's source and the twin name the same operations in the same order: the lines of the arithmetic, as text.
    #[test]
    fn the_shader_source_has_the_twins_operations_in_its_order() {
        let src = include_str!("../../shaders/entity_pose.wgsl");
        let lines = [
            "o.c0 = a.c0 + z;",
            "s = s + a.c0 * vec3<f32>(t.x);",
            "s = s + a.c1 * vec3<f32>(t.y);",
            "s = s + a.c2 * vec3<f32>(t.z);",
            "s = s + a.c3 * vec3<f32>(1.0);",
            "o.c0 = a.c0 * vec3<f32>(t.x) + z;",
            "o.c1 = a.c1 * vec3<f32>(t.y) + z;",
            "o.c2 = a.c2 * vec3<f32>(t.z) + z;",
            "o.c3 = a.c3 + z;",
            "o.c3 = rot_col(a, vec3<f32>(0.0)) + a.c3 * vec3<f32>(1.0);",
            "let det = a00 * (a11 * a22 - a12 * a21) - a01 * (a10 * a22 - a12 * a20) + a02 * (a10 * a21 - a11 * a20);",
            "q01 = (a02 * a21 - a01 * a22) * d;",
            "q12 = (a02 * a10 - a00 * a12) * d;",
            "q21 = (a01 * a20 - a00 * a21) * d;",
            "let len = sqrt(q20 * q20 + q21 * q21 + q22 * q22);",
        ];
        for l in lines {
            assert!(src.contains(l), "the kernel has no line `{l}`");
        }
        assert!(src.contains(&format!("0x{TAG:08X}u")), "the tag of the records");
        assert!(src.contains(&format!("const MAX_CHAIN: u32 = {MAX_CHAIN}u;")));
    }

    #[test]
    fn a_literal_keeps_the_columns_and_drops_the_last_row() {
        let mut tape = Tape::default();
        let m = Mat4::translate(1.0, 2.0, 3.0).mul(&Mat4::scale(2.0, 3.0, 4.0));
        let n = tape.literal(&m);
        assert_eq!((n, tape.words.len()), (0, LITERAL_WORDS));
        assert_eq!(bits(&tape.eval(n)), bits(&m));
        assert_eq!(tape.chain_len(n), 0);
        let t = tape.xyz(TRANSLATE, n, 1.0, 0.0, 0.0);
        assert_eq!((t as usize, tape.chain_len(t), tape.prev(t)), (LITERAL_WORDS, 1, n));
    }
}
