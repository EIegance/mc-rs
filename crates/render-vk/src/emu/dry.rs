//! SOD-17: the dry sink. An entity (or block entity) that the occlusion culling hides is drawn *dry*: its renderer runs as always (the poses it
//! keeps, the textures it loads, the GL state it sets) and only the model parts' draws are left out. Every GL call of that renderer still went to
//! the emulator, though: `occl_caves` made 17 601 calls for 6 draws. While the client holds the sink open ([`Emu::dry_begin`] .. [`Emu::dry_end`]),
//! the calls of this thread that are in the list below are not queued; they are collected here, and only what outlives the entity is handed to the
//! emulator, as one command, when the sink closes or the next call that is not in the list needs the emulator's state.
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

use std::cell::{Cell, RefCell};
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

impl Slots {
    /// The commands the slots stand for, each with the epoch rule of its `GlApi` method (`api.rs`: a state that moves what a draw looks like
    /// moves the epoch unless it sets what is set; the colour, normal and texture coordinate never do).
    fn apply(&self, i: &mut Inner) -> u32 {
        let mut n = 0;
        for (slot, v) in self.caps.iter().enumerate() {
            if *v == 0 {
                continue;
            }
            let (cap, on) = (CAP_OF[slot], *v == 2);
            if i.comp.is_some() || !i.enable_is_noop(cap, on) {
                i.epoch += 1;
            }
            i.c_enable(cap, on);
            n += 1;
        }
        if let Some([s, d]) = self.blend {
            if i.comp.is_some() || !(i.st.blend_src == s && i.st.blend_dst == d) {
                i.epoch += 1;
            }
            i.c_blend_func(s, d);
            n += 1;
        }
        if let Some(f) = self.depth_func {
            if i.comp.is_some() || i.st.depth_func != f {
                i.epoch += 1;
            }
            i.c_depth_func(f);
            n += 1;
        }
        if let Some(m) = self.depth_mask {
            if i.comp.is_some() || i.st.depth_mask != m {
                i.epoch += 1;
            }
            i.c_depth_mask(u8::from(m));
            n += 1;
        }
        if let Some([r, gr, b, a]) = self.color_mask {
            i.epoch += 1;
            i.c_color_mask(r, gr, b, a);
            n += 1;
        }
        if let Some(m) = self.cull {
            i.epoch += 1;
            i.c_cull_face(m);
            n += 1;
        }
        if let Some((f, r)) = self.alpha {
            if i.comp.is_some() || !(i.st.alpha_func == f && i.st.alpha_ref.to_bits() == r.clamp(0.0, 1.0).to_bits()) {
                i.epoch += 1;
            }
            i.c_alpha_func(f, r);
            n += 1;
        }
        if let Some(m) = self.shade {
            i.epoch += 1;
            i.c_shade_model(m);
            n += 1;
        }
        if let Some(c) = self.color {
            match c {
                Color::F([r, gr, b, a]) => i.c_color4f(r, gr, b, a),
                Color::Ub([r, gr, b, a]) => i.c_color4ub(r, gr, b, a),
            }
            n += 1;
        }
        if let Some(v) = self.normal {
            match v {
                Normal::F([x, y, z]) => i.c_normal3f(x, y, z),
                Normal::B([x, y, z]) => i.c_normal3b(x, y, z),
            }
            n += 1;
        }
        for (u, tc) in self.tex_coord.iter().enumerate() {
            if let Some([s, t]) = *tc {
                i.c_multi_tex_coord2f(g::TEXTURE0 + u as u32, s, t);
                n += 1;
            }
        }
        n
    }
}

/// What a run leaves behind, handed to the emulator as one command.
pub(super) struct Batch {
    mats: Vec<Mat>,
    /// Ranges `[from, to]` of `mats` (inclusive, outermost first) that are a balanced push .. pop and everything between.
    skips: Vec<(u32, u32)>,
    /// The deepest nesting of the pushes that were not popped yet.
    max_open: u32,
    uops: Vec<UOp>,
    /// The unit the run left active.
    unit: Sym,
    slots: Slots,
    /// GL calls the run absorbed (the profile).
    calls: u32,
}

/// The active texture unit while a batch is applied.
struct Unit {
    /// What `glActiveTexture` last set in this batch.
    now: Sym,
    /// The unit the emulator had when the batch began.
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

impl Batch {
    /// Applies the batch to the emulator's state (on the worker, or under the lock). Returns the number of commands it ran.
    pub(super) fn apply(&self, i: &mut Inner) -> u32 {
        let mut n = self.slots.apply(i);
        let mut unit = Unit { now: Sym::Entry, entry: i.st.active_unit };
        // (the skipped pairs are only skipped when no push of the stream could overflow the stack the commands go to, and the stack does not
        // depend on the unit)
        let skip = !self.skips.is_empty() && i.st.matrix_mode != g::TEXTURE && i.st.stack().is_some_and(|s| s.depth() + self.max_open as usize <= s.limit());
        if skip {
            let mut from = 0usize;
            for &(a, b) in &self.skips {
                n += self.run_mats(i, &mut unit, from..a as usize, true);
                from = b as usize + 1;
            }
            n += self.run_mats(i, &mut unit, from..self.mats.len(), true);
        } else {
            n += self.run_mats(i, &mut unit, 0..self.mats.len(), false);
        }
        for op in &self.uops {
            unit.goto(i, op.unit());
            match *op {
                UOp::Cap { cap, on, .. } => {
                    if i.comp.is_some() || !i.enable_is_noop(cap, on) {
                        i.epoch += 1;
                    }
                    i.c_enable(cap, on);
                }
                UOp::Bind { target, name, .. } => {
                    // (BindTexture: moves the epoch unless it binds what is bound)
                    if i.comp.is_some() || target != g::TEXTURE_2D || i.st.bound.get(i.st.active_unit) != Some(&name) {
                        i.epoch += 1;
                    }
                    i.c_bind_texture(target, name);
                }
            }
            n += 1;
        }
        unit.goto(i, self.unit);
        n
    }

    /// `mats[range]`; `skip_units`: the unit switches are not made here (the batch makes its own).
    fn run_mats(&self, i: &mut Inner, unit: &mut Unit, range: std::ops::Range<usize>, skip_units: bool) -> u32 {
        let mut n = 0;
        for m in &self.mats[range] {
            match *m {
                Mat::SetUnit(to) => {
                    if !skip_units {
                        unit.goto(i, to);
                        n += 1;
                    }
                }
                _ => {
                    apply_mat(i, m);
                    n += 1;
                }
            }
        }
        n
    }
}

/// A matrix command as `GlApi` runs it (`call_mv`: pure for the modelview matrix, a state change for the others).
fn apply_mat(i: &mut Inner, m: &Mat) {
    if i.st.matrix_mode != g::MODELVIEW {
        i.epoch += 1;
    }
    match *m {
        Mat::Push => i.c_push_matrix(),
        Mat::Pop => i.c_pop_matrix(),
        Mat::Translate([x, y, z]) => i.c_translate(x, y, z),
        Mat::Scale([x, y, z]) => i.c_scale(x, y, z),
        Mat::Rotate([a, x, y, z]) => i.c_rotate(a, x, y, z),
        Mat::LoadIdentity => i.c_load_identity(),
        Mat::SetUnit(_) => unreachable!("a unit switch is not a matrix command"),
    }
}

const NONE: u32 = u32::MAX;

/// The run being collected.
struct Sink {
    mats: Vec<Mat>,
    open: Vec<u32>,
    skips: Vec<(u32, u32)>,
    max_open: u32,
    /// The per-unit operations in the order of the stream; a dead one was overwritten by a later one of the same capability and unit name.
    uops: Vec<(UOp, bool)>,
    /// The index in `uops` of the last operation of each per-unit capability ([`unit_cap`]) under each unit name ([`Sym::index`]).
    last: [[u32; 3]; 5],
    /// The unit the run has made active so far.
    unit: Sym,
    slots: Slots,
    calls: u32,
}

impl Default for Sink {
    fn default() -> Sink {
        Sink {
            mats: Vec::new(),
            open: Vec::new(),
            skips: Vec::new(),
            max_open: 0,
            uops: Vec::new(),
            last: [[NONE; 3]; 5],
            unit: Sym::Entry,
            slots: Slots::default(),
            calls: 0,
        }
    }
}

impl Sink {
    fn take(&mut self) -> Option<Batch> {
        if self.calls == 0 {
            return None;
        }
        self.open.clear();
        self.last = [[NONE; 3]; 5];
        let unit = std::mem::replace(&mut self.unit, Sym::Entry);
        Some(Batch {
            mats: std::mem::take(&mut self.mats),
            skips: std::mem::take(&mut self.skips),
            max_open: std::mem::take(&mut self.max_open),
            uops: std::mem::take(&mut self.uops).into_iter().filter(|(_, dead)| !dead).map(|(op, _)| op).collect(),
            unit,
            slots: std::mem::take(&mut self.slots),
            calls: std::mem::take(&mut self.calls),
        })
    }
}

thread_local! {
    /// The emulator (its address) whose calls this thread collects now; 0: none.
    static OWNER: Cell<usize> = const { Cell::new(0) };
    /// The emulator the collected run belongs to when there is one (0: nothing is pending).
    static DIRTY: Cell<usize> = const { Cell::new(0) };
    /// How many [`Emu::dry_begin`] are open.
    static DEPTH: Cell<u32> = const { Cell::new(0) };
    /// Between `glNewList` and `glEndList` the commands are recorded into the list, not run: nothing is collected then.
    static LIST_OPEN: Cell<bool> = const { Cell::new(false) };
    static SINK: RefCell<Sink> = RefCell::new(Sink::default());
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
    v.sort_by(|a, b| b.1.cmp(&a.1));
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
    OWNER.with(|o| o.get() == me(emu)) && !LIST_OPEN.with(|l| l.get())
}

/// A run for `emu` is pending.
#[inline(always)]
pub(super) fn pending(emu: &Emu) -> bool {
    DIRTY.with(|d| d.get() == me(emu))
}

/// The client is inside a dry entity with the sink open (the native matrix regions are plain GL calls then).
pub fn active() -> bool {
    OWNER.with(|o| o.get() != 0)
}

pub(super) fn set_list_open(open: bool) {
    LIST_OPEN.with(|l| l.set(open));
}

fn with_sink(emu: &Emu, f: impl FnOnce(&mut Sink)) {
    SINK.with(|s| f(&mut s.borrow_mut()));
    DIRTY.with(|d| d.set(me(emu)));
}

impl Emu {
    /// Opens the dry sink for the calls of this thread (nested opens count; the sink is not opened when `vk_dry_entities_sink` is off or a display
    /// list is being compiled). Returns whether the calls are collected from now on.
    pub fn dry_begin(&self) -> bool {
        let depth = DEPTH.with(|d| {
            d.set(d.get() + 1);
            d.get()
        });
        if depth != 1 || !enabled() || LIST_OPEN.with(|l| l.get()) || OWNER.with(|o| o.get() != 0) {
            return false;
        }
        OWNER.with(|o| o.set(me(self)));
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
            OWNER.with(|o| o.set(0));
            self.dry_flush();
        }
    }

    /// Hands the pending run to the emulator as one command (a no-op when nothing is pending).
    #[track_caller]
    pub(super) fn dry_flush(&self) {
        if !pending(self) {
            return;
        }
        DIRTY.with(|d| d.set(0));
        let Some(batch) = SINK.with(|s| s.borrow_mut().take()) else { return };
        RUNS.fetch_add(1, Ordering::Relaxed);
        ABSORBED.fetch_add(u64::from(batch.calls), Ordering::Relaxed);
        if self.profiling {
            // (`MC_EMU_PROFILE`: which call ended the run, by the line in `api.rs` / `mod.rs` that made it)
            let at = std::panic::Location::caller();
            *WHY.lock().unwrap_or_else(|e| e.into_inner()).entry((at.file(), at.line())).or_insert(0) += 1;
        }
        self.post_unchecked(tag_now, move |i| {
            let absorbed = u64::from(batch.calls);
            let ran = batch.apply(i);
            if i.prof.enabled {
                let t = i.prof.totals_mut();
                t.dry_batches += 1;
                t.dry_absorbed += absorbed;
                t.dry_ran += u64::from(ran);
            }
        });
    }
}

// ---- the calls the sink collects (each returns false when it does not take the call) ----

/// `glEnable` / `glDisable` of `cap`; false for a capability the usual path handles.
#[inline]
pub(super) fn enable(emu: &Emu, cap: u32, on: bool) -> bool {
    let Some(slot) = cap_slot(cap) else { return false };
    with_sink(emu, |s| {
        s.calls += 1;
        match unit_cap(slot) {
            None => s.slots.caps[slot] = 1 + u8::from(on),
            Some(k) => {
                let unit = s.unit;
                s.push_unit_op(Some(k), UOp::Cap { cap, on, unit });
            }
        }
    });
    true
}

impl Sink {
    /// Appends a per-unit operation; one that sets a capability replaces the earlier one for the same unit name.
    fn push_unit_op(&mut self, cap: Option<usize>, op: UOp) {
        let at = self.uops.len() as u32;
        if let Some(k) = cap {
            let slot = &mut self.last[k][op.unit().index()];
            if *slot != NONE {
                self.uops[*slot as usize].1 = true;
            }
            *slot = at;
        }
        self.uops.push((op, false));
    }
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
        s.mats.push(Mat::SetUnit(s.unit));
        s.calls += 1;
    });
    true
}

#[inline]
pub(super) fn color(emu: &Emu, c: Color) {
    with_sink(emu, |s| {
        s.slots.color = Some(c);
        s.calls += 1;
    });
}

#[inline]
pub(super) fn normal_f(emu: &Emu, n: [f32; 3]) {
    with_sink(emu, |s| {
        s.slots.normal = Some(Normal::F(n));
        s.calls += 1;
    });
}

#[inline]
pub(super) fn normal_b(emu: &Emu, n: [i8; 3]) {
    with_sink(emu, |s| {
        s.slots.normal = Some(Normal::B(n));
        s.calls += 1;
    });
}

/// `glTexCoord2f` (unit 0) or `glMultiTexCoord2f`: false for a unit above 1 (the usual path counts it as unsupported).
#[inline]
pub(super) fn tex_coord(emu: &Emu, unit: u32, st: [f32; 2]) -> bool {
    if unit > 1 {
        return false;
    }
    with_sink(emu, |s| {
        s.slots.tex_coord[unit as usize] = Some(st);
        s.calls += 1;
    });
    true
}

#[inline]
pub(super) fn blend_func(emu: &Emu, src: u32, dst: u32) {
    with_sink(emu, |s| {
        s.slots.blend = Some([src, dst]);
        s.calls += 1;
    });
}

#[inline]
pub(super) fn depth_func(emu: &Emu, f: u32) {
    with_sink(emu, |s| {
        s.slots.depth_func = Some(f);
        s.calls += 1;
    });
}

#[inline]
pub(super) fn depth_mask(emu: &Emu, flag: u8) {
    with_sink(emu, |s| {
        s.slots.depth_mask = Some(flag != 0);
        s.calls += 1;
    });
}

#[inline]
pub(super) fn color_mask(emu: &Emu, m: [u8; 4]) {
    with_sink(emu, |s| {
        s.slots.color_mask = Some(m);
        s.calls += 1;
    });
}

#[inline]
pub(super) fn cull_face(emu: &Emu, mode: u32) {
    with_sink(emu, |s| {
        s.slots.cull = Some(mode);
        s.calls += 1;
    });
}

#[inline]
pub(super) fn alpha_func(emu: &Emu, func: u32, r: f32) {
    with_sink(emu, |s| {
        s.slots.alpha = Some((func, r));
        s.calls += 1;
    });
}

#[inline]
pub(super) fn shade_model(emu: &Emu, mode: u32) {
    with_sink(emu, |s| {
        s.slots.shade = Some(mode);
        s.calls += 1;
    });
}

#[inline]
pub(super) fn bind_texture(emu: &Emu, target: u32, name: u32) {
    with_sink(emu, |s| {
        let unit = s.unit;
        s.push_unit_op(None, UOp::Bind { target, name, unit });
        s.calls += 1;
    });
}

#[inline]
pub(super) fn push_matrix(emu: &Emu) {
    with_sink(emu, |s| {
        s.open.push(s.mats.len() as u32);
        s.max_open = s.max_open.max(s.open.len() as u32);
        s.mats.push(Mat::Push);
        s.calls += 1;
    });
}

#[inline]
pub(super) fn pop_matrix(emu: &Emu) {
    with_sink(emu, |s| {
        let end = s.mats.len() as u32;
        s.mats.push(Mat::Pop);
        s.calls += 1;
        if let Some(from) = s.open.pop() {
            // (a pair inside this one is skipped with it)
            while s.skips.last().is_some_and(|&(a, _)| a > from) {
                s.skips.pop();
            }
            s.skips.push((from, end));
        }
    });
}

/// A matrix command other than push and pop.
#[inline]
pub(super) fn matrix(emu: &Emu, op: Mat) {
    with_sink(emu, |s| {
        s.mats.push(op);
        s.calls += 1;
    });
}

#[cfg(test)]
#[path = "dry_tests.rs"]
mod tests;
