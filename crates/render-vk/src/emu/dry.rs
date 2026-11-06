//! SOD-17: the dry sink. An entity (or block entity) that the occlusion culling hides is drawn *dry*: its renderer runs as always (the poses it
//! keeps, the textures it loads, the GL state it sets) and only the model parts' draws are left out. Every GL call of that renderer still went to
//! the emulator, though: `occl_caves` made 17 601 calls for 6 draws. While the client holds the sink open ([`Emu::dry_begin`] .. [`Emu::dry_end`]),
//! the calls of this thread that are in the list below are not queued; they are collected here (on the game's thread, in buffers nobody else touches),
//! and only what outlives the entity is encoded into the emulator's queue as one command ([`Batch::encode`], [`apply_bytes`]), when the sink closes or
//! the next call that is not in the list needs the emulator's state. The worker then runs a handful of commands instead of 20-40 per entity.
//!
//! **Exact by construction.** The state the emulator ends in after the batch is the state the full call stream leaves (`dry_tests.rs` runs random
//! call streams both ways and compares the whole [`super::state::GlState`], with a threaded and an unthreaded emulator):
//! - A call that is not in the list ends the run first (the pending commands are queued, then the call goes the usual way), so every command that
//!   reads or depends on something (a draw, `glLight` with its modelview, `glGet`, `glMatrixMode`, `glNewList`, `glColorMaterial`, the native entity
//!   regions ...) sees the state the stream would have left. Inside a run the matrix mode, whether `GL_COLOR_MATERIAL` is on and whether a display
//!   list is compiled cannot change, which is what makes the rest simple.
//! - *Slots* (a capability, the current colour, normal, texture coordinate, a blend function, the depth function and mask, the colour mask, the cull
//!   mode, the alpha function, the shade model): independent of each other and of the matrices, and the last value is the whole effect of a
//!   sequence (the colour also feeds the tracked material while `GL_COLOR_MATERIAL` is on, which stays what it is for the run), so only the last
//!   value is kept.
//! - What depends on the active texture unit (`GL_TEXTURE_2D`, the texture-coordinate generation, `glBindTexture`) is kept per unit *as the run
//!   names it*: the unit the run began with (unknown here) or `GL_TEXTURE0 + n`. The last value of each is kept, in the order of the stream (two
//!   names may be one unit, and then the later one wins, as it did), and the unit is switched only where an operation needs another one; the run
//!   ends on the unit it left. `glBindTexture` is kept whole and in order (a bind also makes the texture's table entry).
//! - The matrix stack: a `glPopMatrix` restores exactly what its `glPushMatrix` saved, so a balanced pair and every matrix command between them
//!   leave no trace. The pairs are skipped when the batch is applied, unless the stack could overflow on the way or the matrix mode is
//!   `GL_TEXTURE` (the stack then depends on the unit): the whole stream is replayed as it was.
//!
//! The epoch (what the native entity batches compare, see [`super::Inner::epoch`]) moves on as the commands would have moved it, per surviving command.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use super::glenum as g;
use super::state::{cap_bit, cap_not_drawn};
use super::{Emu, Inner};

/// The subsystem tag in force (only the client's GL stub knows it).
fn tag_now() -> usize {
    #[cfg(feature = "gl-stub")]
    {
        render_gl::emu_tag::get() as usize
    }
    #[cfg(not(feature = "gl-stub"))]
    {
        0
    }
}

/// The capabilities by their slot (`cap_bit`; slot 0 is `GL_TEXTURE_2D`, which is per texture unit and not a bit).
const CAP_OF: [u32; 26] = [
    g::TEXTURE_2D,
    g::BLEND,
    g::ALPHA_TEST,
    g::DEPTH_TEST,
    g::CULL_FACE,
    g::LIGHTING,
    g::FOG,
    g::COLOR_MATERIAL,
    g::NORMALIZE,
    g::RESCALE_NORMAL,
    g::POLYGON_OFFSET_FILL,
    g::SCISSOR_TEST,
    g::STENCIL_TEST,
    g::COLOR_LOGIC_OP,
    g::TEXTURE_GEN_S,
    g::TEXTURE_GEN_T,
    g::TEXTURE_GEN_R,
    g::TEXTURE_GEN_Q,
    g::LIGHT0,
    g::LIGHT0 + 1,
    g::LIGHT0 + 2,
    g::LIGHT0 + 3,
    g::LIGHT0 + 4,
    g::LIGHT0 + 5,
    g::LIGHT0 + 6,
    g::LIGHT0 + 7,
];

/// The slot of a capability the sink takes (`None`: `GL_COLOR_MATERIAL` copies the colour into the material when it is turned on, so it ends a run;
/// the capabilities that are counted as not drawn and the ones the emulator does not track go the usual way).
fn cap_slot(cap: u32) -> Option<usize> {
    if cap == g::TEXTURE_2D {
        return Some(0);
    }
    if cap == g::COLOR_MATERIAL || cap_not_drawn(cap).is_some() {
        return None;
    }
    cap_bit(cap).map(|b| b as usize)
}

/// The capabilities that are per texture unit (`GlState::set_cap`, and the texture-coordinate generation, which only unit 0 has): index of the
/// slot among them.
fn unit_cap(slot: usize) -> Option<usize> {
    match slot {
        0 => Some(0),
        14..=17 => Some(slot - 13),
        _ => None,
    }
}

/// A texture unit as the run names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Sym {
    /// The unit the run began with.
    Entry,
    /// `GL_TEXTURE0 + n`.
    Unit(u8),
}

impl Sym {
    fn index(self) -> usize {
        match self {
            Sym::Entry => 0,
            Sym::Unit(n) => 1 + n as usize,
        }
    }
}

/// A matrix command of the run (on the stack the run's matrix mode, and with `GL_TEXTURE` its unit, name).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Mat {
    Push,
    Pop,
    Translate([f32; 3]),
    Scale([f32; 3]),
    Rotate([f32; 4]),
    LoadIdentity,
    /// `glActiveTexture` (kept in the list for the replay of the whole stream; the batch switches units by itself otherwise).
    SetUnit(Sym),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Color {
    F([f32; 4]),
    Ub([u8; 4]),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Normal {
    F([f32; 3]),
    B([i8; 3]),
}

/// An operation that depends on the active texture unit.
#[derive(Clone, Copy, Debug, PartialEq)]
enum UOp {
    Cap { cap: u32, on: bool, unit: Sym },
    Bind { target: u32, name: u32, unit: Sym },
}

impl UOp {
    fn unit(&self) -> Sym {
        match *self {
            UOp::Cap { unit, .. } | UOp::Bind { unit, .. } => unit,
        }
    }
}

/// The last value of each independent piece of state a run set.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Slots {
    /// By [`CAP_OF`]: 0 not set, 1 turned off, 2 turned on (the per-unit capabilities are in the [`UOp`]s).
    caps: [u8; 26],
    color: Option<Color>,
    normal: Option<Normal>,
    tex_coord: [Option<[f32; 2]>; 2],
    blend: Option<[u32; 2]>,
    depth_func: Option<u32>,
    depth_mask: Option<bool>,
    color_mask: Option<[u8; 4]>,
    cull: Option<u32>,
    alpha: Option<(u32, f32)>,
    shade: Option<u32>,
}

// the entries of the encoded slots
const T_CAP: u8 = 0;
const T_BLEND: u8 = 1;
const T_DEPTH_FUNC: u8 = 2;
const T_DEPTH_MASK: u8 = 3;
const T_COLOR_MASK: u8 = 4;
const T_CULL: u8 = 5;
const T_ALPHA: u8 = 6;
const T_SHADE: u8 = 7;
const T_COLOR_F: u8 = 8;
const T_COLOR_UB: u8 = 9;
const T_NORMAL_F: u8 = 10;
const T_NORMAL_B: u8 = 11;
const T_TEX_COORD: u8 = 12;

fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_ne_bytes());
}

fn put_f32(out: &mut Vec<u8>, v: f32) {
    out.extend_from_slice(&v.to_ne_bytes());
}

impl Slots {
    /// Appends the slots that were set: a count, then the entries.
    fn write(&self, out: &mut Vec<u8>) {
        let count_at = out.len();
        out.push(0);
        let mut n = 0u8;
        for (slot, v) in self.caps.iter().enumerate() {
            if *v != 0 {
                out.extend_from_slice(&[T_CAP, slot as u8, *v]);
                n += 1;
            }
        }
        if let Some([s, d]) = self.blend {
            out.push(T_BLEND);
            put_u32(out, s);
            put_u32(out, d);
            n += 1;
        }
        if let Some(f) = self.depth_func {
            out.push(T_DEPTH_FUNC);
            put_u32(out, f);
            n += 1;
        }
        if let Some(m) = self.depth_mask {
            out.extend_from_slice(&[T_DEPTH_MASK, u8::from(m)]);
            n += 1;
        }
        if let Some(m) = self.color_mask {
            out.push(T_COLOR_MASK);
            out.extend_from_slice(&m);
            n += 1;
        }
        if let Some(m) = self.cull {
            out.push(T_CULL);
            put_u32(out, m);
            n += 1;
        }
        if let Some((f, r)) = self.alpha {
            out.push(T_ALPHA);
            put_u32(out, f);
            put_f32(out, r);
            n += 1;
        }
        if let Some(m) = self.shade {
            out.push(T_SHADE);
            put_u32(out, m);
            n += 1;
        }
        match self.color {
            Some(Color::F(c)) => {
                out.push(T_COLOR_F);
                c.iter().for_each(|v| put_f32(out, *v));
                n += 1;
            }
            Some(Color::Ub(c)) => {
                out.push(T_COLOR_UB);
                out.extend_from_slice(&c);
                n += 1;
            }
            None => {}
        }
        match self.normal {
            Some(Normal::F(v)) => {
                out.push(T_NORMAL_F);
                v.iter().for_each(|x| put_f32(out, *x));
                n += 1;
            }
            Some(Normal::B(v)) => {
                out.push(T_NORMAL_B);
                out.extend_from_slice(&v.map(|b| b as u8));
                n += 1;
            }
            None => {}
        }
        for (u, tc) in self.tex_coord.iter().enumerate() {
            if let Some([s, tt]) = *tc {
                out.extend_from_slice(&[T_TEX_COORD, u as u8]);
                put_f32(out, s);
                put_f32(out, tt);
                n += 1;
            }
        }
        out[count_at] = n;
    }
}

/// A cursor over an encoded run.
struct Reader<'a> {
    p: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn u8(&mut self) -> u8 {
        self.at += 1;
        self.p[self.at - 1]
    }

    fn bytes<const N: usize>(&mut self) -> [u8; N] {
        self.at += N;
        self.p[self.at - N..self.at].try_into().expect("an encoded run is as long as its entries say")
    }

    fn u32(&mut self) -> u32 {
        u32::from_ne_bytes(self.bytes())
    }

    fn f32(&mut self) -> f32 {
        f32::from_ne_bytes(self.bytes())
    }
}

/// Runs the slots of an encoded run: the commands they stand for, each with the epoch rule of its `GlApi` method (`api.rs`: a state that moves what
/// a draw looks like moves the epoch unless it sets what is set; the colour, normal and texture coordinate never do). Returns how many ran.
fn apply_slots(i: &mut Inner, r: &mut Reader) -> u32 {
    let mut n = 0;
    for _ in 0..r.u8() {
        match r.u8() {
            T_CAP => {
                let (slot, v) = (r.u8() as usize, r.u8());
                let (cap, on) = (CAP_OF[slot], v == 2);
                // (a capability that sets what is set does nothing else either, see `enable_is_noop`)
                if i.comp.is_none() && i.enable_is_noop(cap, on) {
                    continue;
                }
                i.epoch += 1;
                i.c_enable(cap, on);
            }
            T_BLEND => {
                let (s, d) = (r.u32(), r.u32());
                if i.comp.is_some() || !(i.st.blend_src == s && i.st.blend_dst == d) {
                    i.epoch += 1;
                }
                i.c_blend_func(s, d);
            }
            T_DEPTH_FUNC => {
                let f = r.u32();
                if i.comp.is_some() || i.st.depth_func != f {
                    i.epoch += 1;
                }
                i.c_depth_func(f);
            }
            T_DEPTH_MASK => {
                let m = r.u8() != 0;
                if i.comp.is_some() || i.st.depth_mask != m {
                    i.epoch += 1;
                }
                i.c_depth_mask(u8::from(m));
            }
            T_COLOR_MASK => {
                let [a, b, c, d] = r.bytes();
                i.epoch += 1;
                i.c_color_mask(a, b, c, d);
            }
            T_CULL => {
                let m = r.u32();
                i.epoch += 1;
                i.c_cull_face(m);
            }
            T_ALPHA => {
                let (f, rf) = (r.u32(), r.f32());
                if i.comp.is_some() || !(i.st.alpha_func == f && i.st.alpha_ref.to_bits() == rf.clamp(0.0, 1.0).to_bits()) {
                    i.epoch += 1;
                }
                i.c_alpha_func(f, rf);
            }
            T_SHADE => {
                let m = r.u32();
                i.epoch += 1;
                i.c_shade_model(m);
            }
            T_COLOR_F => {
                let (a, b, c, d) = (r.f32(), r.f32(), r.f32(), r.f32());
                i.c_color4f(a, b, c, d);
            }
            T_COLOR_UB => {
                let [a, b, c, d] = r.bytes();
                i.c_color4ub(a, b, c, d);
            }
            T_NORMAL_F => {
                let (a, b, c) = (r.f32(), r.f32(), r.f32());
                i.c_normal3f(a, b, c);
            }
            T_NORMAL_B => {
                let [a, b, c] = r.bytes();
                i.c_normal3b(a as i8, b as i8, c as i8);
            }
            T_TEX_COORD => {
                let u = r.u8();
                let (s, tt) = (r.f32(), r.f32());
                i.c_multi_tex_coord2f(g::TEXTURE0 + u32::from(u), s, tt);
            }
            other => unreachable!("an encoded slot of kind {other}"),
        }
        n += 1;
    }
    n
}

/// The run being collected, as the game's thread keeps it (it is encoded into the emulator's queue when the run ends).
struct Batch {
    mats: Vec<Mat>,
    /// Ranges `[from, to]` of `mats` (inclusive, outermost first) that are a balanced push .. pop and everything between.
    skips: Vec<(u32, u32)>,
    /// The deepest nesting of the pushes that were not popped yet.
    max_open: u32,
    /// The per-unit operations in the order of the stream; a dead one was overwritten by a later one of the same capability and unit name.
    uops: Vec<(UOp, bool)>,
    /// How many of `uops` are alive.
    live_uops: u32,
    slots: Slots,
    /// GL calls the run absorbed (the profile).
    calls: u32,
}

impl Batch {
    fn new() -> Batch {
        Batch { mats: Vec::new(), skips: Vec::new(), max_open: 0, uops: Vec::new(), live_uops: 0, slots: Slots::default(), calls: 0 }
    }

    fn clear(&mut self) {
        self.mats.clear();
        self.skips.clear();
        self.max_open = 0;
        self.uops.clear();
        self.live_uops = 0;
        self.slots = Slots::default();
        self.calls = 0;
    }

    /// The run as the emulator's command reads it: header (calls, deepest nesting, the unit left active), slots, per-unit operations, matrix
    /// commands (17 bytes each), skipped ranges. Only the work that is left: the slots that were set, the operations that were not overwritten.
    fn encode(&self, unit: Sym, out: &mut Vec<u8>) {
        out.clear();
        // (room for the whole run at once: the entries below are written without growing the buffer)
        out.reserve(48 + 240 + self.uops.len() * UOP_BYTES + self.mats.len() * MAT_BYTES + self.skips.len() * 8);
        put_u32(out, self.calls);
        put_u32(out, self.max_open);
        out.push(sym_byte(unit));
        self.slots.write(out);
        put_u32(out, self.live_uops);
        for (op, dead) in &self.uops {
            if *dead {
                continue;
            }
            let mut rec = [0u8; UOP_BYTES];
            let (tag, unit, a, b) = match *op {
                UOp::Cap { cap, on, unit } => (0, unit, cap, u32::from(on)),
                UOp::Bind { target, name, unit } => (1, unit, target, name),
            };
            rec[0] = tag;
            rec[1] = sym_byte(unit);
            rec[2..6].copy_from_slice(&a.to_ne_bytes());
            rec[6..10].copy_from_slice(&b.to_ne_bytes());
            out.extend_from_slice(&rec);
        }
        put_u32(out, self.mats.len() as u32);
        for m in &self.mats {
            let (tag, v) = match *m {
                Mat::Push => (M_PUSH, [0.0; 4]),
                Mat::Pop => (M_POP, [0.0; 4]),
                Mat::Translate([x, y, z]) => (M_TRANSLATE, [x, y, z, 0.0]),
                Mat::Scale([x, y, z]) => (M_SCALE, [x, y, z, 0.0]),
                Mat::Rotate(v) => (M_ROTATE, v),
                Mat::LoadIdentity => (M_IDENTITY, [0.0; 4]),
                Mat::SetUnit(u) => (M_SET_UNIT, [f32::from(sym_byte(u)), 0.0, 0.0, 0.0]),
            };
            let mut rec = [0u8; MAT_BYTES];
            rec[0] = tag;
            for (k, x) in v.iter().enumerate() {
                rec[1 + k * 4..5 + k * 4].copy_from_slice(&x.to_ne_bytes());
            }
            out.extend_from_slice(&rec);
        }
        put_u32(out, self.skips.len() as u32);
        for &(a, b) in &self.skips {
            put_u32(out, a);
            put_u32(out, b);
        }
    }
}

const M_PUSH: u8 = 0;
const M_POP: u8 = 1;
const M_TRANSLATE: u8 = 2;
const M_SCALE: u8 = 3;
const M_ROTATE: u8 = 4;
const M_IDENTITY: u8 = 5;
const M_SET_UNIT: u8 = 6;
/// The bytes of an encoded matrix command and of a per-unit operation.
const MAT_BYTES: usize = 17;
const UOP_BYTES: usize = 10;

fn sym_byte(s: Sym) -> u8 {
    match s {
        Sym::Entry => 0,
        Sym::Unit(n) => 1 + n,
    }
}

fn sym_of(b: u8) -> Sym {
    if b == 0 {
        Sym::Entry
    } else {
        Sym::Unit(b - 1)
    }
}

/// The active texture unit while a run is applied.
struct Unit {
    /// What `glActiveTexture` last set in this run.
    now: Sym,
    /// The unit the emulator had when the run began.
    entry: usize,
}

impl Unit {
    fn goto(&mut self, i: &mut Inner, to: Sym) {
        if self.now == to {
            return;
        }
        let u = match to {
            Sym::Entry => self.entry,
            Sym::Unit(n) => n as usize,
        };
        i.c_active_texture(g::TEXTURE0 + u as u32);
        self.now = to;
    }
}

/// Applies an encoded run to the emulator's state (on the worker, or under the lock). Returns (GL calls the run absorbed, commands it ran).
pub(super) fn apply_bytes(i: &mut Inner, p: &[u8]) -> (u32, u32) {
    let mut r = Reader { p, at: 0 };
    let calls = r.u32();
    let max_open = r.u32() as usize;
    let final_unit = sym_of(r.u8());
    let mut n = apply_slots(i, &mut r);
    let uops_n = r.u32() as usize;
    let uops_at = r.at;
    r.at += uops_n * UOP_BYTES;
    let mats_n = r.u32() as usize;
    let mats_at = r.at;
    r.at += mats_n * MAT_BYTES;
    let skips_n = r.u32() as usize;
    let skips_at = r.at;
    let mut unit = Unit { now: Sym::Entry, entry: i.st.active_unit };
    // (the skipped pairs are only skipped when no push of the stream could overflow the stack the commands go to, and the stack does not depend on
    // the unit)
    let skip = skips_n > 0 && i.st.matrix_mode != g::TEXTURE && i.st.stack().is_some_and(|s| s.depth() + max_open <= s.limit());
    if skip {
        let mut from = 0usize;
        let mut sr = Reader { p, at: skips_at };
        for _ in 0..skips_n {
            let (a, b) = (sr.u32() as usize, sr.u32() as usize);
            n += run_mats(i, p, mats_at, from..a, &mut unit, true);
            from = b + 1;
        }
        n += run_mats(i, p, mats_at, from..mats_n, &mut unit, true);
    } else {
        n += run_mats(i, p, mats_at, 0..mats_n, &mut unit, false);
    }
    let mut ur = Reader { p, at: uops_at };
    for _ in 0..uops_n {
        let (tag, to) = (ur.u8(), sym_of(ur.u8()));
        let (a, b) = (ur.u32(), ur.u32());
        unit.goto(i, to);
        if tag == 0 {
            let (cap, on) = (a, b != 0);
            if i.comp.is_none() && i.enable_is_noop(cap, on) {
                continue;
            }
            i.epoch += 1;
            i.c_enable(cap, on);
        } else {
            // (BindTexture: moves the epoch unless it binds what is bound)
            if i.comp.is_some() || a != g::TEXTURE_2D || i.st.bound.get(i.st.active_unit) != Some(&b) {
                i.epoch += 1;
            }
            i.c_bind_texture(a, b);
        }
        n += 1;
    }
    unit.goto(i, final_unit);
    (calls, n)
}

/// The matrix commands `range` of the encoded ones; `skip_units`: the unit switches are not made here (the run makes its own).
fn run_mats(i: &mut Inner, p: &[u8], mats_at: usize, range: std::ops::Range<usize>, unit: &mut Unit, skip_units: bool) -> u32 {
    let mut r = Reader { p, at: mats_at + range.start * MAT_BYTES };
    let mut n = 0;
    for _ in range {
        let tag = r.u8();
        let [a, b, c, d] = [r.f32(), r.f32(), r.f32(), r.f32()];
        if tag == M_SET_UNIT {
            if !skip_units {
                unit.goto(i, sym_of(a as u8));
                n += 1;
            }
            continue;
        }
        // (`call_mv`: pure for the modelview matrix, a state change for the others)
        if i.st.matrix_mode != g::MODELVIEW {
            i.epoch += 1;
        }
        match tag {
            M_PUSH => i.c_push_matrix(),
            M_POP => i.c_pop_matrix(),
            M_TRANSLATE => i.c_translate(a, b, c),
            M_SCALE => i.c_scale(a, b, c),
            M_ROTATE => i.c_rotate(a, b, c, d),
            M_IDENTITY => i.c_load_identity(),
            other => unreachable!("an encoded matrix command of kind {other}"),
        }
        n += 1;
    }
    n
}

const NONE: u32 = u32::MAX;

/// The run being collected: one per thread that holds the sink open (the game's), made at its first run.
struct Sink {
    /// The emulator the run belongs to (its address).
    emu: usize,
    b: Batch,
    /// The encoded run on its way into the queue.
    scratch: Vec<u8>,
    /// The indices in `b.mats` of the pushes that were not popped yet.
    open: Vec<u32>,
    /// The index in `b.uops` of the last operation of each per-unit capability ([`unit_cap`]) under each unit name ([`Sym::index`]).
    last: [[u32; 3]; 5],
    /// The unit the run has made active so far.
    unit: Sym,
}

impl Sink {
    fn new() -> Sink {
        Sink { emu: 0, b: Batch::new(), scratch: Vec::new(), open: Vec::new(), last: [[NONE; 3]; 5], unit: Sym::Entry }
    }

    /// Encodes the collected run into `scratch` and starts the next one; false when nothing was collected.
    fn finish(&mut self) -> bool {
        if self.b.calls == 0 {
            return false;
        }
        self.b.encode(self.unit, &mut self.scratch);
        self.b.clear();
        self.open.clear();
        self.last = [[NONE; 3]; 5];
        self.unit = Sym::Entry;
        true
    }

    /// Appends a per-unit operation; one that sets a capability replaces the earlier one for the same unit name.
    fn push_unit_op(&mut self, cap: Option<usize>, op: UOp) {
        let at = self.b.uops.len() as u32;
        if let Some(k) = cap {
            let slot = &mut self.last[k][op.unit().index()];
            if *slot != NONE {
                self.b.uops[*slot as usize].1 = true;
                self.b.live_uops -= 1;
            }
            *slot = at;
        }
        self.b.uops.push((op, false));
        self.b.live_uops += 1;
    }
}

thread_local! {
    /// The sink of this thread while it collects calls (null: it does not, or a display list is being compiled, which records its commands instead
    /// of running them). Its `emu` says whose calls.
    static REC: Cell<*mut Sink> = const { Cell::new(std::ptr::null_mut()) };
    /// This thread's sink (made at the first run; lives as long as the process).
    static MINE: Cell<*mut Sink> = const { Cell::new(std::ptr::null_mut()) };
    /// The emulator whose sink this thread holds open; 0: none.
    static OWNER: Cell<usize> = const { Cell::new(0) };
    /// How many [`Emu::dry_begin`] are open.
    static DEPTH: Cell<u32> = const { Cell::new(0) };
    /// Between `glNewList` and `glEndList` the commands are recorded into the list, not run.
    static LIST_OPEN: Cell<bool> = const { Cell::new(false) };
}

/// This thread's sink.
fn mine() -> *mut Sink {
    MINE.with(|m| {
        if m.get().is_null() {
            m.set(Box::into_raw(Box::new(Sink::new())));
        }
        m.get()
    })
}

fn refresh_rec() {
    let rec = if LIST_OPEN.with(|l| l.get()) || OWNER.with(|o| o.get()) == 0 { std::ptr::null_mut() } else { MINE.with(|m| m.get()) };
    REC.with(|r| r.set(rec));
}

/// `vk_dry_entities_sink` (the client sets it at start and live).
static ENABLED: AtomicBool = AtomicBool::new(false);

/// Sets the switch (read at every [`Emu::dry_begin`]: a sink already open finishes as it began).
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

/// What the client chose for `vk_dry_entities_sink`, at start and live; `MC_EMU_DRY_SINK=0|1` (the bench tools' variable) wins.
pub fn set_request(on: bool) {
    let env = match std::env::var("MC_EMU_DRY_SINK").ok().as_deref().map(str::trim) {
        Some("0") => Some(false),
        Some("1") => Some(true),
        _ => None,
    };
    set_enabled(env.unwrap_or(on));
}

/// (GL calls the sink collected, runs it handed to the emulator) since the start (`MC_GFX_DIFF=vk_dry_entities_sink` proves the sink did something).
pub fn counts() -> (u64, u64) {
    (ABSORBED.load(Ordering::Relaxed), RUNS.load(Ordering::Relaxed))
}

/// What ended the runs, by call site (only counted with `MC_EMU_PROFILE`).
static WHY: std::sync::Mutex<std::collections::BTreeMap<(&'static str, u32), u64>> = std::sync::Mutex::new(std::collections::BTreeMap::new());

/// The call sites that ended runs, most frequent first (the profile's exit summary).
pub fn why_report() -> Vec<(String, u64)> {
    let mut v: Vec<(String, u64)> = WHY.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|((f, l), n)| (format!("{f}:{l}"), *n)).collect();
    v.sort_by_key(|a| std::cmp::Reverse(a.1));
    v
}

static RUNS: AtomicU64 = AtomicU64::new(0);
static ABSORBED: AtomicU64 = AtomicU64::new(0);

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

#[inline(always)]
fn me(emu: &Emu) -> usize {
    emu as *const Emu as usize
}

/// This thread collects the calls made to `emu`.
#[inline(always)]
pub(super) fn recording(emu: &Emu) -> bool {
    let p = REC.with(|r| r.get());
    // SAFETY: a non-null `REC` is this thread's sink, which is never freed
    !p.is_null() && unsafe { (*p).emu } == me(emu)
}

/// This thread holds the sink open for `emu`, so a run may be pending (the flush finds out; nothing in the sink is quick to ask).
#[inline(always)]
pub(super) fn pending(emu: &Emu) -> bool {
    OWNER.with(|o| o.get()) == me(emu)
}

/// The client is inside a dry entity with the sink open (the native matrix regions are plain GL calls then).
pub fn active() -> bool {
    OWNER.with(|o| o.get() != 0)
}

pub(super) fn set_list_open(open: bool) {
    LIST_OPEN.with(|l| l.set(open));
    refresh_rec();
}

/// Runs `f` on the sink of this thread (only called while [`recording`] said so).
#[inline(always)]
fn with_sink(_emu: &Emu, f: impl FnOnce(&mut Sink)) {
    let p = REC.with(|r| r.get());
    // SAFETY: `recording` said this thread collects the calls: `REC` is its sink; `f` is one of the short closures below, which call nothing that
    // reaches the sink again
    f(unsafe { &mut *p });
}

impl Emu {
    /// Opens the dry sink for the calls of this thread (nested opens count; the sink is not opened when `vk_dry_entities_sink` is off or the
    /// thread holds one for another emulator). Returns whether the calls are collected from now on.
    pub fn dry_begin(&self) -> bool {
        let depth = DEPTH.with(|d| {
            d.set(d.get() + 1);
            d.get()
        });
        if depth != 1 || !enabled() || OWNER.with(|o| o.get() != 0) {
            return false;
        }
        // SAFETY: this thread's sink, made by `mine` (never freed)
        unsafe { (*mine()).emu = me(self) };
        OWNER.with(|o| o.set(me(self)));
        refresh_rec();
        true
    }

    /// Closes what [`Emu::dry_begin`] opened: the net state change of the run goes to the emulator.
    pub fn dry_end(&self) {
        let depth = DEPTH.with(|d| {
            let v = d.get().saturating_sub(1);
            d.set(v);
            v
        });
        if depth == 0 && OWNER.with(|o| o.get() == me(self)) {
            self.dry_flush();
            OWNER.with(|o| o.set(0));
            refresh_rec();
        }
    }

    /// Hands the pending run to the emulator as one command (a no-op when nothing is pending).
    #[inline(always)]
    #[track_caller]
    pub(super) fn dry_flush(&self) {
        // (the common case, a command with nothing waiting before it, is two thread-local reads)
        if crate::entities::walk::pending(self) || pending(self) {
            self.dry_flush_slow();
        }
    }

    #[inline(never)]
    #[track_caller]
    fn dry_flush_slow(&self) {
        // (SOD-18: the model walk's ops that wait on this thread come first; they were made before anything the sink collected)
        if crate::entities::walk::pending(self) {
            self.walk_flush();
        }
        if !pending(self) {
            return;
        }
        // SAFETY: `pending` says this thread holds the sink open for this emulator: its sink
        let sink = unsafe { &mut *mine() };
        if !sink.finish() {
            return;
        }
        // (C10: a hidden entity's run is not part of a stream that can be queued twice)
        self.stream_taint();
        // (one writer: the game's thread)
        RUNS.store(RUNS.load(Ordering::Relaxed) + 1, Ordering::Relaxed);
        if self.profiling {
            // (`MC_EMU_PROFILE`: which call ended the run, by the line in `api.rs` / `mod.rs` that made it)
            let at = std::panic::Location::caller();
            *WHY.lock().unwrap_or_else(|e| e.into_inner()).entry((at.file(), at.line())).or_insert(0) += 1;
        }
        let calls = u32::from_ne_bytes(sink.scratch[..4].try_into().expect("a header"));
        ABSORBED.store(ABSORBED.load(Ordering::Relaxed) + u64::from(calls), Ordering::Relaxed);
        self.post_with_unchecked(tag_now, &sink.scratch, |i, p| {
            let (absorbed, ran) = apply_bytes(i, p);
            if i.prof.enabled {
                let t = i.prof.totals_mut();
                t.dry_batches += 1;
                t.dry_absorbed += u64::from(absorbed);
                t.dry_ran += u64::from(ran);
            }
        });
    }

    /// The run collected so far, dropped (the timing test).
    #[cfg(test)]
    fn dry_discard(&self) {
        // SAFETY: this thread's sink
        let sink = unsafe { &mut *mine() };
        sink.b.clear();
        sink.open.clear();
        sink.last = [[NONE; 3]; 5];
        sink.unit = Sym::Entry;
    }

    /// The run collected so far, encoded, with its number of skipped ranges (tests).
    #[cfg(test)]
    fn dry_take(&self) -> Option<(Vec<u8>, usize)> {
        // SAFETY: this thread's sink
        let sink = unsafe { &mut *mine() };
        let skips = sink.b.skips.len();
        sink.finish().then(|| (std::mem::take(&mut sink.scratch), skips))
    }
}

// ---- the calls the sink collects (each returns false when it does not take the call) ----

/// `glEnable` / `glDisable` of `cap`; false for a capability the usual path handles.
#[inline]
pub(super) fn enable(emu: &Emu, cap: u32, on: bool) -> bool {
    let Some(slot) = cap_slot(cap) else { return false };
    with_sink(emu, |s| {
        s.b.calls += 1;
        match unit_cap(slot) {
            None => s.b.slots.caps[slot] = 1 + u8::from(on),
            Some(k) => {
                let unit = s.unit;
                s.push_unit_op(Some(k), UOp::Cap { cap, on, unit });
            }
        }
    });
    true
}

/// `glActiveTexture`; false for a unit above 1 (the usual path counts it as unsupported).
#[inline]
pub(super) fn active_texture(emu: &Emu, target: u32) -> bool {
    let unit = target.wrapping_sub(g::TEXTURE0);
    if unit > 1 {
        return false;
    }
    with_sink(emu, |s| {
        s.unit = Sym::Unit(unit as u8);
        s.b.mats.push(Mat::SetUnit(s.unit));
        s.b.calls += 1;
    });
    true
}

#[inline]
pub(super) fn color(emu: &Emu, c: Color) {
    with_sink(emu, |s| {
        s.b.slots.color = Some(c);
        s.b.calls += 1;
    });
}

#[inline]
pub(super) fn normal_f(emu: &Emu, n: [f32; 3]) {
    with_sink(emu, |s| {
        s.b.slots.normal = Some(Normal::F(n));
        s.b.calls += 1;
    });
}

#[inline]
pub(super) fn normal_b(emu: &Emu, n: [i8; 3]) {
    with_sink(emu, |s| {
        s.b.slots.normal = Some(Normal::B(n));
        s.b.calls += 1;
    });
}

/// `glTexCoord2f` (unit 0) or `glMultiTexCoord2f`: false for a unit above 1 (the usual path counts it as unsupported).
#[inline]
pub(super) fn tex_coord(emu: &Emu, unit: u32, st: [f32; 2]) -> bool {
    if unit > 1 {
        return false;
    }
    with_sink(emu, |s| {
        s.b.slots.tex_coord[unit as usize] = Some(st);
        s.b.calls += 1;
    });
    true
}

#[inline]
pub(super) fn blend_func(emu: &Emu, src: u32, dst: u32) {
    with_sink(emu, |s| {
        s.b.slots.blend = Some([src, dst]);
        s.b.calls += 1;
    });
}

#[inline]
pub(super) fn depth_func(emu: &Emu, f: u32) {
    with_sink(emu, |s| {
        s.b.slots.depth_func = Some(f);
        s.b.calls += 1;
    });
}

#[inline]
pub(super) fn depth_mask(emu: &Emu, flag: u8) {
    with_sink(emu, |s| {
        s.b.slots.depth_mask = Some(flag != 0);
        s.b.calls += 1;
    });
}

#[inline]
pub(super) fn color_mask(emu: &Emu, m: [u8; 4]) {
    with_sink(emu, |s| {
        s.b.slots.color_mask = Some(m);
        s.b.calls += 1;
    });
}

#[inline]
pub(super) fn cull_face(emu: &Emu, mode: u32) {
    with_sink(emu, |s| {
        s.b.slots.cull = Some(mode);
        s.b.calls += 1;
    });
}

#[inline]
pub(super) fn alpha_func(emu: &Emu, func: u32, r: f32) {
    with_sink(emu, |s| {
        s.b.slots.alpha = Some((func, r));
        s.b.calls += 1;
    });
}

#[inline]
pub(super) fn shade_model(emu: &Emu, mode: u32) {
    with_sink(emu, |s| {
        s.b.slots.shade = Some(mode);
        s.b.calls += 1;
    });
}

#[inline]
pub(super) fn bind_texture(emu: &Emu, target: u32, name: u32) {
    with_sink(emu, |s| {
        let unit = s.unit;
        s.push_unit_op(None, UOp::Bind { target, name, unit });
        s.b.calls += 1;
    });
}

#[inline]
pub(super) fn push_matrix(emu: &Emu) {
    with_sink(emu, |s| {
        s.open.push(s.b.mats.len() as u32);
        s.b.max_open = s.b.max_open.max(s.open.len() as u32);
        s.b.mats.push(Mat::Push);
        s.b.calls += 1;
    });
}

#[inline]
pub(super) fn pop_matrix(emu: &Emu) {
    with_sink(emu, |s| {
        let end = s.b.mats.len() as u32;
        s.b.mats.push(Mat::Pop);
        s.b.calls += 1;
        if let Some(from) = s.open.pop() {
            // (a pair inside this one is skipped with it)
            while s.b.skips.last().is_some_and(|&(a, _)| a > from) {
                s.b.skips.pop();
            }
            s.b.skips.push((from, end));
        }
    });
}

/// A matrix command other than push and pop.
#[inline]
pub(super) fn matrix(emu: &Emu, op: Mat) {
    with_sink(emu, |s| {
        s.b.mats.push(op);
        s.b.calls += 1;
    });
}

#[cfg(test)]
#[path = "dry_tests.rs"]
mod tests;
