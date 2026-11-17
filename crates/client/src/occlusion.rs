//! Occlusion culling that changes no pixel (slice C1): an entity or block entity whose model parts are certainly behind terrain that
//! this frame draws is drawn *dry* (`entity_model::with_dry`): its renderer runs as always, only the model parts' lists are not called.
//!
//! **Not vanilla, invisible by construction.** The terrain is drawn first and fills the depth buffer; model parts that lie wholly behind
//! drawn, opaque, front-facing terrain quads fail the depth test in every fragment, so leaving their draw calls out changes no pixel. The
//! test is *sufficient only*: whenever it cannot prove the bounds hidden the object is drawn whole. Why "dry" and not "skipped": the
//! renderers keep state between draws (poses in shared model structs, GL state), which a skipped draw would not update.
//!
//! # Where the idea comes from (read for ideas; the algorithm below is written from scratch for this port, no code taken)
//! - `tr7zw/EntityCulling` (mod; "tr7zw Protective License": its jars may not be redistributed) and its library
//!   `LogisticsCraft/OcclusionCulling` (MIT; master b3b6fdd73e05b179b8579b0a6205463c26f4285c; `OcclusionCullingInstance.java`):
//!   rays from the camera through a voxel grid of opaque blocks to sample points of the target's box, a per-cell cache, a thread. That
//!   test is *approximate* (sample points at 5 % / 95 % of the boundary voxels, a ray may start inside walls, `float` casts), so it can
//!   hide a visible sliver. Here it is replaced by a proof over the whole view pyramid (below).
//! - `FxMorin/MoreCulling` (GPL-3.0; its features only, no code): block-face culls that change what is drawn are rejected, see
//!   `docs/decisions/pending/c1-occlusion-culling.md`.
//!
//! # The proof
//! For a box `B` (the model parts' bounds) and the eye `E` (the origin of the inverse model-view matrix of the pass: the real camera,
//! third person, bobbing and the portal wobble included) the parts are seen along the segments `E -> q`, `q` in `B`. Take an integer
//! plane `a = p` (one of the three axes) with `E` on one side and all of `B` on the other, at least 0.5 from the eye (the near plane)
//! and a depth-buffer margin from `B`. Every segment crosses the plane inside the *footprint*: the hull of the images of the eight
//! corners of `B` from `E` onto the plane. If each unit cell of the footprint (taken generously) has a quad drawn on that plane, facing
//! the eye, covering the whole cell, with an opaque texture, then every fragment of `B` lies behind a drawn fragment and is hidden.
//! The quads come from the meshes themselves: `FaceMasks::scan` reads the finished layer-0 vertex buffer of a section (the geometry in
//! the display list), so a stale section, a section that is not drawn, a cut-out texture or a partial block can never count. Faces
//! on both sides of a 1024-block render-region seam (where the translate differs) are not trusted. A box that no plane covers is cut
//! where the best plane's coverage ends (a few levels) so that terrain at different depths can still cover its parts.

use crate::atlas::Atlas;
use render_gl::TessBuffer;
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

static ENABLED: AtomicBool = AtomicBool::new(false);

/// `be_cheap_culling` (the client sets it at start and live; the Vulkan renderer's): a block entity's line-of-sight proof costs at most [`BE_BUDGET`]
/// probes, and its answer is kept while eye and terrain stay as they were.
static BE_CHEAP_ON: AtomicBool = AtomicBool::new(false);

pub fn set_be_cheap(on: bool) {
    BE_CHEAP_ON.store(on, Ordering::Relaxed);
}

pub fn be_cheap_enabled() -> bool {
    BE_CHEAP_ON.load(Ordering::Relaxed)
}

/// Verdicts served from the memo and made by a proof since the start (the bench and the check read them).
pub static BE_MEMO_HITS: AtomicU64 = AtomicU64::new(0);
pub static BE_MEMO_MISSES: AtomicU64 = AtomicU64::new(0);

/// `be_cheap_culling` for the entities (the same setting, the client sets it with the block entities'): the mobs' line-of-sight proofs cost at most
/// [`ENT_BUDGET`] probes, and an answer is kept for the exact box it was made for while the eye and terrain stay as they were.
static ENT_CHEAP_ON: AtomicBool = AtomicBool::new(false);

pub fn set_ent_cheap(on: bool) {
    ENT_CHEAP_ON.store(on, Ordering::Relaxed);
}

pub fn ent_cheap_enabled() -> bool {
    ENT_CHEAP_ON.load(Ordering::Relaxed)
}

/// Entity verdicts served from the memo and made by a proof since the start.
pub static ENT_MEMO_HITS: AtomicU64 = AtomicU64::new(0);
pub static ENT_MEMO_MISSES: AtomicU64 = AtomicU64::new(0);

/// `MC_BE_MEMO_CHECK=1`: every memo hit is proven again and a difference panics (the picture gate of the memo).
pub(crate) fn memo_check() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("MC_BE_MEMO_CHECK").is_ok_and(|v| v.trim() == "1"))
}

/// Plane probes and footprint cells a block entity's proof may cost under `be_cheap_culling` (an object's own is [`BUDGET`]). A proof that runs out
/// says "not hidden", and a block entity that is drawn although it is hidden costs its draw (0.3 us for a chest on the Vulkan emulator thread) and
/// no pixel; a proof that fails costs a thousand times that at the full budget (10 us on average in a farm of 500 chests and signs in view). The proof
/// is monotone in its budget: what a small budget proves hidden the full one proves hidden too (`the_cheap_proof_hides_only_what_the_full_proof_hides`).
pub const BE_BUDGET: i32 = 150;

/// Plane probes and footprint cells a mob's proofs may cost under `be_cheap_culling` (same rule as [`BE_BUDGET`]: a proof that runs out says "not hidden", the mob is
/// drawn although hidden, which costs its draw and no pixel; monotone in the budget, so nothing in view is ever hidden).
pub const ENT_BUDGET: i32 = 150;

/// The most verdicts the memo keeps (a world of chests that changes under a still eye starts it over).
const MEMO_CAP: usize = 1 << 16;

/// A kept verdict and what it stands on (CULL-FARM): the sections whose faces the proof read, each with the version it had then. A section remeshed
/// anywhere else in the window (a farm's water, a chunk streaming in, another player's build) moves `Source::mask_epoch` but not these versions, so the
/// verdict is still the proof's answer; only a change in one of its own sections (or a move of the window) makes it a new proof.
pub(crate) struct Kept {
    pub(crate) hidden: bool,
    /// `Source::mask_epoch` at the proof, or when the deps were last checked and held.
    pub(crate) any: u64,
    pub(crate) deps: Box<[Dep]>,
}

/// A section the proof read and its [`Source::section_version`] then.
pub(crate) type Dep = ((i32, i32, i32), u64);

/// The block entities' line-of-sight verdicts for one eye and one window ([`Source::window_epoch`], or [`Source::mask_epoch`] for a source without one).
struct BeMemo {
    eye: [u64; 3],
    epoch: u64,
    map: std::collections::HashMap<(i32, i32, i32), Kept>,
}

thread_local! {
    static BE_MEMO: std::cell::RefCell<BeMemo> = std::cell::RefCell::new(BeMemo { eye: [0; 3], epoch: u64::MAX, map: Default::default() });
    static ENT_MEMO: std::cell::RefCell<EntMemo> = std::cell::RefCell::new(EntMemo { eye: [0; 3], epoch: u64::MAX, cur: Default::default(), prev: Default::default() });
}

/// What a mob's proof was made for: the exact bits of the box and the budget (a proof is a function of the box, the budget, the eye and the faces only).
pub(crate) type EntKey = ([u64; 6], i32);

/// The mobs' line-of-sight verdicts for one eye and one window, by the exact bits of the box that was proven (a proof is a function of the box,
/// the eye and the sections' faces only, so the same bits give the same answer; a mob that moved has other bits and is proven again, unless its coarse
/// box is the one asked, see [`Query::mover_proof`]). A mover's exact boxes are rarely asked twice, so the table keeps the verdicts of the frame before as
/// well as this frame's, and a verdict asked in the frame after is carried into this frame's.
struct EntMemo {
    eye: [u64; 3],
    epoch: u64,
    cur: std::collections::HashMap<EntKey, Kept>,
    prev: std::collections::HashMap<EntKey, Kept>,
}

impl EntMemo {
    /// A new frame's query for this eye and window: the tables start over for another eye or window, else this frame's verdicts become the previous ones.
    fn begin(&mut self, eye: [u64; 3], epoch: u64) {
        if self.eye != eye || self.epoch != epoch {
            self.eye = eye;
            self.epoch = epoch;
            self.cur.clear();
            self.prev.clear();
        } else {
            std::mem::swap(&mut self.cur, &mut self.prev);
            self.cur.clear();
        }
    }

    /// The verdict kept for `key` if `valid` says its entry still stands (it is then carried into this frame's table).
    fn get(&mut self, key: &EntKey, valid: &dyn Fn(&mut Kept) -> bool) -> Option<bool> {
        if let Some(k) = self.cur.get_mut(key) {
            if valid(k) {
                return Some(k.hidden);
            }
            self.cur.remove(key);
            return None;
        }
        let mut k = self.prev.remove(key)?;
        if !valid(&mut k) {
            return None;
        }
        let h = k.hidden;
        self.cur.insert(*key, k);
        Some(h)
    }
}

/// A box grown outwards to the grid of `step` (a power of two: the arithmetic is exact). Every box inside the result lies inside what the proof of the
/// result covers, so a verdict "hidden" for the result holds for each of them.
pub(crate) fn quantize_out(b: [f64; 6], step: f64) -> [f64; 6] {
    if b.iter().any(|v| !v.is_finite()) {
        return b;
    }
    let mut r = b;
    for a in 0..3 {
        r[a] = (b[a] / step).floor() * step;
        r[a + 3] = (b[a + 3] / step).ceil() * step;
    }
    r
}

/// `MC_CULL_KEPT=off` (an A/B aid): the kept verdicts stand for one epoch only and a mob's box is proven as it is, as before CULL-FARM.
pub fn kept_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| !std::env::var("MC_CULL_KEPT").is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "off" | "0" | "false" | "no")))
}

/// The edge of the cell of eye positions a kept proof holds for (`Query::with_eye_cell`), blocks.
pub const EYE_CELL: f64 = 1.0;

/// The grid a mob's box is grown to for the kept proof (blocks).
pub(crate) const QUANT_STEP: f64 = 0.5;
/// Plane probes and cells a coarse (kept) proof of a mob may cost: it is made once and read for as long as the mob stays within the box, so it can afford
/// more than the exact one ([`ENT_BUDGET`]).
pub const QUANT_BUDGET: i32 = 400;
/// The exact proofs of mobs whose coarse box was not proven hidden that one frame may make (the rest are drawn: a mob drawn although hidden costs its
/// draw and no pixel; a failing proof costs its whole budget, every frame).
pub(crate) const EXACT_PER_FRAME: u32 = 12;

/// The differential test draws a frame with the culling held back and one without (the faces stay collected).
static SUSPENDED: AtomicBool = AtomicBool::new(false);

/// Objects tested and culled since the start (the differential test and the benchmark read them).
pub static TESTED: AtomicU64 = AtomicU64::new(0);
pub static CULLED: AtomicU64 = AtomicU64::new(0);


/// SOD-9 (`entity_graph_cull`): the entities and block entities C1 judges are also hidden when every section their bounds touch is one the section
/// graph's walk did not reach (`Source::unreached`). On for this run / held back by the differential test.
static GRAPH_ENABLED: AtomicBool = AtomicBool::new(false);
static GRAPH_SUSPENDED: AtomicBool = AtomicBool::new(false);
/// Objects the graph rule tested and hid since the start (the differential test and the benchmark read them).
pub static GRAPH_TESTED: AtomicU64 = AtomicU64::new(0);
pub static GRAPH_CULLED: AtomicU64 = AtomicU64::new(0);

pub fn set_graph_enabled(on: bool) {
    GRAPH_ENABLED.store(on, Ordering::Relaxed);
}

/// Whether the graph rule is on and not held back (it also needs the section graph itself, which `WorldRenderer::unreached` asks).
pub fn graph_active() -> bool {
    GRAPH_ENABLED.load(Ordering::Relaxed) && !GRAPH_SUSPENDED.load(Ordering::Relaxed) && crate::section_graph::active()
}

/// Holds the graph rule back (true) or lets it work again; for the differential test only.
pub fn set_graph_suspended(on: bool) {
    GRAPH_SUSPENDED.store(on, Ordering::Relaxed);
}

/// SOD-9: whether every section a box touches is one `reached` says the section graph did not reach. `reached(key)` is true for a section the
/// walk touched and for any the caller cannot tell (outside the render window); a box that leaves the world's height (sections 0..16) or has no
/// finite or small extent is never unreached.
pub fn bounds_unreached(b: [f64; 6], reached: impl Fn((i32, i32, i32)) -> bool) -> bool {
    if b.iter().any(|v| !v.is_finite()) || (0..3).any(|a| b[a] > b[a + 3]) {
        return false;
    }
    // (both ends inclusive: a box that ends exactly on a section's face still touches the next section)
    let sec = |v: f64| (v.floor() as i64) >> 4;
    let (lo, hi) = ((sec(b[0]), sec(b[1]), sec(b[2])), (sec(b[3]), sec(b[4]), sec(b[5])));
    if lo.1 < 0 || hi.1 > 15 || hi.0 - lo.0 > 8 || hi.2 - lo.2 > 8 || lo.0.abs().max(hi.0.abs()).max(lo.2.abs()).max(hi.2.abs()) > i32::MAX as i64 / 2 {
        return false;
    }
    for x in lo.0..=hi.0 {
        for y in lo.1..=hi.1 {
            for z in lo.2..=hi.2 {
                if reached((x as i32, y as i32, z as i32)) {
                    return false;
                }
            }
        }
    }
    true
}

/// CULL-FARM: [`bounds_unreached`] at the grain of cells: `reached(key, lo, hi)` says whether the walk may have reached a cell of the box in the section `key`
/// (`lo..=hi`, section-local cell coordinates, the part of the box inside the section; true for a section the caller cannot tell). The box is unreached when
/// it is in every section it touches, so a room sealed in rock that shares a section with the surface is hidden although the section is touched.
pub fn bounds_unreached_cells(b: [f64; 6], reached: impl Fn((i32, i32, i32), [i32; 3], [i32; 3]) -> bool) -> bool {
    if b.iter().any(|v| !v.is_finite()) || (0..3).any(|a| b[a] > b[a + 3]) {
        return false;
    }
    let cellc = |v: f64| v.floor() as i64;
    let (lo, hi) = ((cellc(b[0]), cellc(b[1]), cellc(b[2])), (cellc(b[3]), cellc(b[4]), cellc(b[5])));
    let sec = |c: i64| c >> 4;
    if sec(lo.1) < 0 || sec(hi.1) > 15 || sec(hi.0) - sec(lo.0) > 8 || sec(hi.2) - sec(lo.2) > 8 || lo.0.abs().max(hi.0.abs()).max(lo.2.abs()).max(hi.2.abs()) > i32::MAX as i64 / 2 {
        return false;
    }
    for sx in sec(lo.0)..=sec(hi.0) {
        for sy in sec(lo.1)..=sec(hi.1) {
            for sz in sec(lo.2)..=sec(hi.2) {
                let l = [(lo.0.max(sx * 16) - sx * 16) as i32, (lo.1.max(sy * 16) - sy * 16) as i32, (lo.2.max(sz * 16) - sz * 16) as i32];
                let h = [(hi.0.min(sx * 16 + 15) - sx * 16) as i32, (hi.1.min(sy * 16 + 15) - sy * 16) as i32, (hi.2.min(sz * 16 + 15) - sz * 16) as i32];
                if reached((sx as i32, sy as i32, sz as i32), l, h) {
                    return false;
                }
            }
        }
    }
    true
}

/// Whether the culling is on for this run.
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Sets the switch for the whole run (the command line / environment, once at start; the differential test toggles it).
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

/// Whether the culling is on and not held back: what the frame asks.
pub fn active() -> bool {
    enabled() && !SUSPENDED.load(Ordering::Relaxed)
}

/// Holds the culling back (true) or lets it work again; for the differential test only.
pub fn set_suspended(on: bool) {
    SUSPENDED.store(on, Ordering::Relaxed);
}

/// `--occlusion-culling on|off` (wins) or `MC_OCCLUSION_CULLING`: `on`/`1`/`true`/`yes`, `off`/`0`/`false`/`no`. Anything else
/// (missing, garbage) is the default: on in a performance-layer build (the player's), off in the faithful build.
pub fn parse(arg: Option<&str>, env: Option<&str>) -> bool {
    let default = cfg!(feature = "perf-layer");
    let Some(text) = arg.or(env) else { return default };
    match text.trim().to_ascii_lowercase().as_str() {
        "on" | "1" | "true" | "yes" => true,
        "off" | "0" | "false" | "no" => false,
        _ => default,
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// which texels are opaque

/// A summed-area table over the block atlas of the pixels whose sprite is opaque in every frame.
pub struct OpaqueMap {
    w: i32,
    h: i32,
    /// `(w + 1) * (h + 1)`: the number of NOT opaque pixels above and left of each corner.
    holes: Vec<u32>,
}

/// The sprites of the atlas that are fully opaque in every animation frame, as `[x, y, width, height]` in texels (the occlusion culling's opaque
/// pixels, and SOD-10's solid quads).
pub fn opaque_rects(atlas: &Atlas) -> Vec<[i32; 4]> {
    atlas
        .sprites
        .iter()
        .filter(|s| !s.frames.is_empty() && s.width > 0 && s.height > 0)
        .filter(|s| s.frames.iter().all(|f| f.iter().all(|&p| p >> 24 == 0xFF)))
        .map(|s| [s.x, s.y, s.width, s.height])
        .collect()
}

impl OpaqueMap {
    /// Tests of other modules: every texel opaque.
    #[cfg(test)]
    pub fn all_opaque() -> Self {
        Self { w: 4, h: 4, holes: vec![0; 25] }
    }

    pub fn from_atlas(atlas: &Atlas) -> Self {
        let (w, h) = (atlas.width.max(1), atlas.height.max(1));
        // pixels start as not opaque; a sprite whose every frame is fully opaque makes its rectangle opaque
        let mut opaque = vec![false; (w * h) as usize];
        for [sx, sy, sw, sh] in opaque_rects(atlas) {
            for y in sy.max(0)..(sy + sh).min(h) {
                for x in sx.max(0)..(sx + sw).min(w) {
                    opaque[(y * w + x) as usize] = true;
                }
            }
        }
        let stride = (w + 1) as usize;
        let mut holes = vec![0u32; stride * (h + 1) as usize];
        for y in 0..h as usize {
            let mut row = 0u32;
            for x in 0..w as usize {
                row += u32::from(!opaque[y * w as usize + x]);
                holes[(y + 1) * stride + x + 1] = holes[y * stride + x + 1] + row;
            }
        }
        Self { w, h, holes }
    }

    /// Whether every texel the texture rectangle `[umin, umax] x [vmin, vmax]` can sample is opaque (the rectangle is widened to
    /// whole texels).
    pub fn rect_opaque(&self, umin: f32, umax: f32, vmin: f32, vmax: f32) -> bool {
        if !(umin.is_finite() && umax.is_finite() && vmin.is_finite() && vmax.is_finite()) {
            return false;
        }
        let x0 = (umin as f64 * self.w as f64).floor() as i64;
        let x1 = (umax as f64 * self.w as f64).ceil() as i64;
        let y0 = (vmin as f64 * self.h as f64).floor() as i64;
        let y1 = (vmax as f64 * self.h as f64).ceil() as i64;
        if x0 < 0 || y0 < 0 || x1 > self.w as i64 || y1 > self.h as i64 || x1 <= x0 || y1 <= y0 {
            return false;
        }
        let at = |x: i64, y: i64| self.holes[y as usize * (self.w + 1) as usize + x as usize];
        at(x1, y1) + at(x0, y0) == at(x0, y1) + at(x1, y0)
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// the drawn faces of a section

/// One bit per cell and face direction: a quad covering the whole face of the cell (a unit square on a cell boundary plane,
/// opaque texture), drawn in the opaque terrain pass, whose front side looks away from the cell. Directions are
/// `axis * 2 + positive` (x: 0 / 1 for the -x / +x face, y: 2 / 3, z: 4 / 5). Cell index `(y * 16 + z) * 16 + x`.
#[derive(Clone, PartialEq)]
pub struct FaceMasks {
    /// A direction without a drawn face has no table (most sections have faces in two or three directions: 1.5 KB instead of 3 KB).
    bits: [Option<Box<[u64; 64]>>; 6],
}

/// `GL_QUADS`.
const GL_QUADS: u32 = 7;

impl FaceMasks {
    /// Slice M0 (`MC_MEMSTAT`): the bytes of one `Arc<FaceMasks>` (the Arc's counts, the six slots, a 512 byte table per direction with a face).
    pub fn heap_bytes(&self) -> usize {
        16 + std::mem::size_of::<Self>() + self.bits.iter().flatten().count() * 512
    }

    fn new() -> Box<Self> {
        Box::new(Self { bits: Default::default() })
    }

    /// No face drawn (SOD-6's tests build their own).
    #[cfg(test)]
    pub fn empty() -> Box<Self> {
        Self::new()
    }

    /// The cells with a face in direction `dir` (None: none), cell index `(y * 16 + z) * 16 + x` (SOD-6's graph reads them whole).
    pub fn dir_bits(&self, dir: usize) -> Option<&[u64; 64]> {
        self.bits[dir].as_deref()
    }

    #[inline]
    pub fn get(&self, dir: usize, x: i32, y: i32, z: i32) -> bool {
        let i = ((y << 4 | z) << 4 | x) as usize;
        self.bits[dir].as_ref().is_some_and(|t| t[i >> 6] >> (i & 63) & 1 != 0)
    }

    #[cfg(test)]
    pub fn set_bit(&mut self, dir: usize, x: i32, y: i32, z: i32) {
        self.set(dir, x, y, z);
    }

    fn set(&mut self, dir: usize, x: i32, y: i32, z: i32) {
        let i = ((y << 4 | z) << 4 | x) as usize;
        self.bits[dir].get_or_insert_with(|| Box::new([0; 64]))[i >> 6] |= 1 << (i & 63);
    }

    /// Reads the quads of a section's layer-0 buffer (`RenderChunk.compile`'s tesselator output, section-local coordinates).
    /// None when nothing qualifies.
    pub fn scan(buf: &TessBuffer, opaque: &OpaqueMap) -> Option<Box<Self>> {
        if buf.mode != GL_QUADS || !buf.textured || buf.vertex_count < 4 || buf.vertex_count % 4 != 0 || buf.data.len() != buf.vertex_count as usize * 8 {
            return None;
        }
        let mut out = Self::new();
        let mut any = false;
        let f = |w: u32| f32::from_bits(w);
        for q in buf.data.as_chunks::<32>().0 {
            let v: [[f32; 3]; 4] = [0, 1, 2, 3].map(|i| [f(q[i * 8]), f(q[i * 8 + 1]), f(q[i * 8 + 2])]);
            // the axis the four vertices share, at an integer plane in 0 ..= 16
            let Some(a) = (0..3).find(|&a| v[1][a] == v[0][a] && v[2][a] == v[0][a] && v[3][a] == v[0][a]) else { continue };
            let plane = v[0][a];
            if plane.fract() != 0.0 || !(0.0..=16.0).contains(&plane) {
                continue;
            }
            // a unit square: the other two coordinates take both of two consecutive integers, each corner once
            let (b, c) = ((a + 1) % 3, (a + 2) % 3);
            let (b0, c0) = (v.iter().map(|p| p[b]).fold(f32::INFINITY, f32::min), v.iter().map(|p| p[c]).fold(f32::INFINITY, f32::min));
            if b0.fract() != 0.0 || c0.fract() != 0.0 || b0 < 0.0 || c0 < 0.0 || b0 > 15.0 || c0 > 15.0 {
                continue;
            }
            let mut corners = 0u8;
            let mut ok = true;
            for p in &v {
                let (db, dc) = (p[b] - b0, p[c] - c0);
                if !(db == 0.0 || db == 1.0) || !(dc == 0.0 || dc == 1.0) {
                    ok = false;
                    break;
                }
                corners |= 1 << (db as u8 * 2 + dc as u8);
            }
            if !ok || corners != 0b1111 {
                continue;
            }
            // which way the front side looks: (p1 - p0) x (p2 - p0), counter-clockwise seen from its tip
            let (e1, e2) = ([v[1][0] - v[0][0], v[1][1] - v[0][1], v[1][2] - v[0][2]], [v[2][0] - v[0][0], v[2][1] - v[0][1], v[2][2] - v[0][2]]);
            let n = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]][a];
            if n == 0.0 {
                continue;
            }
            let positive = n > 0.0;
            // the texture rectangle must be opaque
            // (arrays: two vectors per quad were allocated here)
            let u: [f32; 4] = [0, 1, 2, 3].map(|i| f(q[i * 8 + 3]));
            let tv: [f32; 4] = [0, 1, 2, 3].map(|i| f(q[i * 8 + 4]));
            let min = |s: &[f32]| s.iter().copied().fold(f32::INFINITY, f32::min);
            let max = |s: &[f32]| s.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            if !opaque.rect_opaque(min(&u), max(&u), min(&tv), max(&tv)) {
                continue;
            }
            // the cell the face belongs to: the one behind the face
            let mut cell = [0i32; 3];
            cell[a] = plane as i32 - i32::from(positive);
            cell[b] = b0 as i32;
            cell[c] = c0 as i32;
            if !(0..16).contains(&cell[a]) {
                continue;
            }
            out.set(a * 2 + usize::from(positive), cell[0], cell[1], cell[2]);
            any = true;
        }
        any.then_some(out)
    }
}

/// Where the drawn faces of a section are found: None for a section that is not drawn (not compiled, nothing opaque, outside the
/// render window).
pub trait Source {
    fn masks(&self, sx: i32, sy: i32, sz: i32) -> Option<&FaceMasks>;

    /// A number that changes whenever [`Source::masks`] may answer differently for some section (a section remeshed or dropped, the window moved,
    /// the world replaced); two frames with the same number and the same eye have the same lines of sight. None: no such promise (no memo).
    fn mask_epoch(&self) -> Option<u64> {
        None
    }

    /// CULL-FARM: a number that changes when the window moves or is made again, the world is replaced or a section's slot is given another section: what
    /// can change [`Source::masks`] of a section *without* [`Source::section_version`] of that section changing. Some together with `section_version`
    /// (Some for every key) lets a kept verdict outlive the remeshing of the sections its proof never read; None: a kept verdict stands for one
    /// `mask_epoch` only.
    fn window_epoch(&self) -> Option<u64> {
        None
    }

    /// CULL-FARM: a number that changes whenever the faces `masks` answers for this section change (its lists made, replaced or dropped).
    fn section_version(&self, _key: (i32, i32, i32)) -> Option<u64> {
        None
    }

    /// SOD-9: whether this frame's walk of the section graph left every section the box touches untouched (false when there is no walk).
    fn unreached(&self, _b: [f64; 6]) -> bool {
        false
    }

    /// CULL-ASYNC: the worker that makes the proofs of the Cheap Culling option off the main thread (None: the proofs are made here, as before).
    fn async_cull(&self) -> Option<&crate::cull_async::Handle> {
        None
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// the query

/// The closest a plane may be to the eye along its axis (the near plane is 0.05; any view ray's depth at the plane is at least a
/// third of that distance).
const NEAR_GAP: f64 = 0.5;
/// Planes tried per axis, nearest to the eye first.
const MAX_PLANES: i64 = 192;
/// Plane probes and footprint cells one object may cost before it is simply drawn.
const BUDGET: i32 = 3000;
/// How often a box is split in two when no single plane covers it.
const MAX_SPLITS: u32 = 6;
/// The footprint is widened by this much (blocks) on every side.
const FOOT_MARGIN: f64 = 0.02;
/// Footprints larger than this (cells) are not tried: splitting makes them smaller.
const MAX_FOOT_CELLS: i64 = 100;

/// `x.floor() as i32` (the same value for every `f64`, saturation and NaN included) without the library call: the baseline x86-64 target has
/// no `roundsd`, so `f64::floor` is a function call, and a line of sight makes two of them per plane.
#[inline(always)]
fn floor_i32(x: f64) -> i32 {
    let i = x as i32;
    if f64::from(i) > x {
        i.saturating_sub(1)
    } else {
        i
    }
}

/// [`floor_i32`] for `i64` (`x.floor() as i64`).
#[inline(always)]
fn floor_i64(x: f64) -> i64 {
    let i = x as i64;
    if (i as f64) > x {
        i.saturating_sub(1)
    } else {
        i
    }
}

/// The section looked at last and its drawn faces.
type Cache<'a> = ((i32, i32, i32), Option<&'a FaceMasks>);

/// A cut of a box along an axis, at a coordinate, after which one part (the low one if `covered_low`) is covered by a plane that
/// covers `score` cells of the whole footprint.
struct Cut {
    axis: usize,
    at: f64,
    covered_low: bool,
    score: usize,
}

enum Cover {
    Yes,
    No(Option<Cut>),
}

/// One eye position, one frame: `is_hidden` answers whether a box cannot be seen.
pub struct Query<'a> {
    src: &'a dyn Source,
    /// The eye: the point of the frame, or (with [`Query::with_eye_cell`]) the middle of the cell of [`EYE_CELL`] it is in.
    eye: [f64; 3],
    /// The box of eye positions every proof holds for (`eye` twice for the exact eye), and the cell's index with the cell option (None: the exact eye).
    elo: [f64; 3],
    ehi: [f64; 3],
    cell: Option<[i64; 3]>,
    /// Objects tested and culled this frame (for the frame log).
    pub tested: Cell<u32>,
    pub culled: Cell<u32>,
    /// C1's line-of-sight test is used (`occlusion_culling`).
    ray: bool,
    /// SOD-9: the section graph's walk is asked first (`entity_graph_cull`), and what it tested and hid this frame.
    graph: bool,
    pub graph_tested: Cell<u32>,
    pub graph_culled: Cell<u32>,
    /// PERF-ENT-FARM: entities judged for a skip this frame, and skipped (not drawn at all).
    pub skip_tested: Cell<u32>,
    pub skipped: Cell<u32>,
    /// C3: block entities proven hidden this frame, and of those the ones skipped (not drawn at all, see [`Query::block_entity_verdict`]).
    pub be_hidden: Cell<u32>,
    pub be_skipped: Cell<u32>,
    /// PERF-ENT-FARM: the frame's skip-safe entities grouped by the section of their bounds' centre ([`Query::group_entities`]): one proof of
    /// the union of a crowded section's bounds answers for all of them (a farm: one line of sight instead of hundreds).
    groups: std::cell::RefCell<std::collections::HashMap<(i32, i32, i32), Group>>,
    /// The section lookups of this frame (`Source::masks` is two hash lookups in the renderer, and a line of sight changes section every few planes):
    /// a direct-mapped table by section, valid for the query's life (the source is borrowed for it, so it cannot change).
    mcache: Box<[Cell<MSlot>]>,
    /// `be_cheap_culling`: the block entities' proofs have the small budget ([`Query::with_be_cheap`]).
    cheap: bool,
    /// ... and the source's epoch when their verdicts may be kept.
    memo: Option<u64>,
    /// `be_cheap_culling` for the entities ([`Query::with_ent_cheap`]): their proofs have [`ENT_BUDGET`] ...
    ent_cheap: bool,
    /// ... and the source's epoch when their verdicts may be kept, and whether this query has started the table's frame.
    ent_memo: Option<u64>,
    ent_begun: Cell<bool>,
    /// CULL-FARM: the source's window epoch when it has versions per section (a kept verdict then stands on the sections its proof read), and the
    /// sections the proof being made reads (`face` notes them while `recording`).
    win: Option<u64>,
    recording: Cell<bool>,
    rec: std::cell::RefCell<Vec<(i32, i32, i32)>>,
    /// The exact proofs of mobs this frame may still make ([`EXACT_PER_FRAME`]), and the proofs this query made (for the flight recorder).
    exact_left: Cell<u32>,
    pub proofs: Cell<u32>,
    /// CULL-ASYNC: the exact eye of the frame (`eye` is the middle of its cell with the eye cell), and the worker that makes the proofs ([`Query::with_async`]):
    /// the query then only looks verdicts up and an object without one is drawn.
    eye0: [f64; 3],
    asy: Option<&'a crate::cull_async::Handle>,
    /// ... the answers it read from the worker this frame, and the objects drawn for want of one.
    pub asy_ready: Cell<u32>,
    pub asy_pending: Cell<u32>,
}

/// An entry of [`Query::mcache`]: the section, and what `Source::masks` said of it (null: none; `i32::MIN` in x: empty). A pointer, not a
/// reference: the table must not make `Query<'a>` invariant in `'a`; every pointer in it came from `Source::masks` of `Query::src`, which lives for `'a`.
type MSlot = ((i32, i32, i32), *const FaceMasks);

/// Entries of the section lookup table (a power of two).
const MCACHE: usize = 512;

/// The union of the skip bounds of the entities of one section, how many, and the proof's answer once asked.
struct Group {
    b: [f64; 6],
    n: u32,
    hidden: Option<bool>,
}

/// What the frame does with an entity ([`Query::verdict`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Drawn as always.
    Draw,
    /// Its model parts are hidden: the renderer runs without them (`entity_model::with_dry`).
    Dry,
    /// Hidden with all it draws, and its renderer leaves nothing behind: not drawn at all.
    Skip,
}

impl<'a> Query<'a> {
    pub fn new(src: &'a dyn Source, eye: [f64; 3]) -> Self {
        Self {
            src,
            eye,
            elo: eye,
            ehi: eye,
            cell: None,
            tested: Cell::new(0),
            culled: Cell::new(0),
            ray: true,
            graph: false,
            graph_tested: Cell::new(0),
            graph_culled: Cell::new(0),
            skip_tested: Cell::new(0),
            skipped: Cell::new(0),
            be_hidden: Cell::new(0),
            be_skipped: Cell::new(0),
            groups: Default::default(),
            mcache: (0..MCACHE).map(|_| Cell::new(((i32::MIN, 0, 0), std::ptr::null()))).collect(),
            cheap: false,
            memo: None,
            ent_cheap: false,
            ent_memo: None,
            ent_begun: Cell::new(false),
            win: src.window_epoch().filter(|_| kept_on()),
            recording: Cell::new(false),
            rec: Default::default(),
            exact_left: Cell::new(EXACT_PER_FRAME),
            proofs: Cell::new(0),
            eye0: eye,
            asy: None,
            asy_ready: Cell::new(0),
            asy_pending: Cell::new(0),
        }
    }

    /// CULL-ASYNC: a query for the eye cell `cell` (the worker's: every proof holds for the whole cell, as with [`Query::with_eye_cell`]).
    pub(crate) fn for_cell(src: &'a dyn Source, cell: [i64; 3]) -> Self {
        Self::new(src, cell.map(|i| (i as f64 + 0.5) * EYE_CELL)).with_eye_cell(true)
    }

    /// CULL-ASYNC: the proof the worker makes (a function of the box, the budget, the eye cell and the faces it reads, with the sections it read and their versions).
    pub(crate) fn prove(&self, b: [f64; 6], budget: i32, epoch: u64) -> Kept {
        self.proof_kept(b, budget, epoch)
    }

    /// CULL-ASYNC (`MC_CULL_ASYNC`, needs `be_cheap_culling`'s eye cell, kept verdicts and a source with a worker): the proofs are made by the source's worker
    /// thread. This query never proves and never waits: a verdict that is ready is read (it stands on the eye cell, the window and the versions of the sections
    /// it read, as a kept one always did), an object without one is asked for and drawn as it would be if it could not be proven hidden (the picture is the same).
    /// Must be asked after the `with_*` options.
    pub fn with_async(mut self) -> Self {
        if !crate::cull_async::enabled() || !kept_on() || (self.memo.is_none() && self.ent_memo.is_none()) {
            return self;
        }
        let (Some(cell), Some(win)) = (self.cell, self.win) else { return self };
        if let Some(h) = self.src.async_cull() {
            if h.begin(cell, win, self.eye0) {
                self.asy = Some(h);
            }
        }
        self
    }

    /// CULL-FARM: every proof holds for all eye positions of the cell of [`EYE_CELL`] blocks the eye is in (a target is hidden only if it is hidden from
    /// the whole cell), and the kept verdicts are keyed on that cell, not on the exact eye: strafing, bobbing and turning the head leave them standing until
    /// the eye leaves its cell. Must be asked before the first proof. A non-finite eye keeps the exact one.
    pub fn with_eye_cell(mut self, on: bool) -> Self {
        if on && self.eye.iter().all(|v| v.is_finite() && v.abs() < 1.0e9) {
            let idx = self.eye.map(|v| (v / EYE_CELL).floor());
            self.cell = Some(idx.map(|i| i as i64));
            self.eye0 = self.eye;
            self.elo = idx.map(|i| i * EYE_CELL);
            self.ehi = idx.map(|i| (i + 1.0) * EYE_CELL);
            self.eye = idx.map(|i| (i + 0.5) * EYE_CELL);
        }
        self
    }

    /// What the memo tables are keyed on: the exact bits of the eye, or the index of its cell.
    fn eye_key(&self) -> [u64; 3] {
        match self.cell {
            Some(c) => c.map(|i| i as u64),
            None => self.eye.map(f64::to_bits),
        }
    }

    /// `be_cheap_culling` for the entities: with `on` a mob's line-of-sight proofs (its model parts, its skip bounds, the union of a crowded section) cost at
    /// most [`ENT_BUDGET`], and with a source that has an epoch an answer is kept for the exact box, the eye bits and the epoch it was made for.
    pub fn with_ent_cheap(mut self, on: bool) -> Self {
        self.ent_cheap = on;
        self.ent_memo = if on { self.src.mask_epoch() } else { None };
        self
    }

    /// `be_cheap_culling`: with `on` a block entity's line-of-sight proof costs at most [`BE_BUDGET`], and with a source that has an epoch it is made once
    /// for an eye and a terrain: the next frame with the same eye bits and epoch reads its answer instead. The proof is a function of the box, the eye
    /// and the sections' faces only, so the answer is the one it would make.
    pub fn with_be_cheap(mut self, on: bool) -> Self {
        self.cheap = on;
        self.memo = if on { self.src.mask_epoch() } else { None };
        self
    }

    /// `Source::masks` of the section `key`, remembered for this query.
    #[inline]
    fn masks_of(&self, key: (i32, i32, i32)) -> Option<&'a FaceMasks> {
        let h = (key.0.wrapping_mul(73856093) ^ key.1.wrapping_mul(19349663) ^ key.2.wrapping_mul(83492791)) as u32;
        let slot = &self.mcache[(h ^ h >> 15) as usize & (MCACHE - 1)];
        let (k, m) = slot.get();
        if k == key {
            // SAFETY: stored below from `self.src.masks(..)`, a reference that is valid for `'a` (the source is borrowed for it)
            return unsafe { m.as_ref() };
        }
        let m = self.src.masks(key.0, key.1, key.2);
        slot.set((key, m.map_or(std::ptr::null(), |r| r as *const FaceMasks)));
        m
    }

    /// SOD-9: which of the two rules decide (C1's line of sight, the section graph's walk); both false hides nothing.
    pub fn with_rules(mut self, ray: bool, graph: bool) -> Self {
        self.ray = ray;
        self.graph = graph;
        self
    }

    /// SOD-9: the box is hidden by the section graph's walk (counted).
    fn graph_hides(&self, b: [f64; 6]) -> bool {
        if self.graph {
            self.graph_tested.set(self.graph_tested.get() + 1);
            if self.src.unreached(b) {
                self.graph_culled.set(self.graph_culled.get() + 1);
                return true;
            }
        }
        false
    }

    /// A box the objects' own tests found: hidden by the section graph's walk, or by C1's line of sight.
    fn hidden_object(&self, b: [f64; 6]) -> bool {
        self.graph_hides(b) || (self.ray && self.is_hidden(b))
    }

    /// [`Query::hidden_object`] for a mob under `be_cheap_culling`: the same two rules, counted the same, with the cheap, kept proof.
    fn hidden_entity(&self, b: [f64; 6]) -> bool {
        if !self.ent_cheap {
            return self.hidden_object(b);
        }
        if self.graph_hides(b) {
            return true;
        }
        if !self.ray {
            return false;
        }
        // (what `is_hidden` counts)
        self.tested.set(self.tested.get() + 1);
        let hidden = self.mover_proof(b);
        if hidden {
            self.culled.set(self.culled.get() + 1);
        }
        hidden
    }

    /// A kept entry still stands: the source's epoch is the one it was made or last checked at, or (a source with versions per section) the window is as it was
    /// (the tables are made for one) and every section its proof read has the version it had then. An entry that stands is marked with the epoch.
    fn kept_stands(&self, k: &mut Kept, epoch: u64) -> bool {
        if k.any == epoch {
            return true;
        }
        if self.win.is_none() || !k.deps.iter().all(|&(key, v)| self.src.section_version(key) == Some(v)) {
            return false;
        }
        k.any = epoch;
        true
    }

    /// `proof_with`, and the sections it read with their versions (empty for a source without versions: such a verdict stands for one epoch only).
    fn proof_kept(&self, b: [f64; 6], budget: i32, epoch: u64) -> Kept {
        self.proofs.set(self.proofs.get() + 1);
        if self.win.is_none() {
            return Kept { hidden: self.proof_with(b, budget), any: epoch, deps: Box::new([]) };
        }
        self.rec.borrow_mut().clear();
        self.recording.set(true);
        let hidden = self.proof_with(b, budget);
        self.recording.set(false);
        let mut keys = std::mem::take(&mut *self.rec.borrow_mut());
        keys.sort_unstable();
        keys.dedup();
        let deps = keys.iter().map(|&k| (k, self.src.section_version(k).unwrap_or(0))).collect();
        *self.rec.borrow_mut() = keys;
        Kept { hidden, any: epoch, deps }
    }

    /// The table epoch of the memos: the window's when the source has versions per section, else the source's.
    fn table_epoch(&self, epoch: u64) -> u64 {
        self.win.unwrap_or(epoch)
    }

    /// The proof of a mob's box (not counted): `proof` as it was with `be_cheap_culling` off; else at most `budget` probes, from the memo when the box bits, the
    /// eye and the terrain it read are those it was made for.
    fn entity_proof_with(&self, b: [f64; 6], budget: i32) -> bool {
        let Some(epoch) = self.ent_memo else {
            return self.proof_with(b, budget);
        };
        let (eye, key): ([u64; 3], EntKey) = (self.eye_key(), (b.map(f64::to_bits), budget));
        let kept = ENT_MEMO.with(|m| {
            let mut m = m.borrow_mut();
            if !self.ent_begun.replace(true) {
                m.begin(eye, self.table_epoch(epoch));
            }
            m.get(&key, &|k| self.kept_stands(k, epoch))
        });
        if let Some(hidden) = kept {
            ENT_MEMO_HITS.fetch_add(1, Ordering::Relaxed);
            if memo_check() {
                assert_eq!(hidden, self.proof_with(b, budget), "be_cheap_culling: the kept verdict of the box {b:?} differs from a proof (eye {:?}, epoch {epoch})", self.eye);
            }
            return hidden;
        }
        ENT_MEMO_MISSES.fetch_add(1, Ordering::Relaxed);
        let k = self.proof_kept(b, budget, epoch);
        let hidden = k.hidden;
        ENT_MEMO.with(|m| m.borrow_mut().cur.insert(key, k));
        hidden
    }

    /// [`Query::entity_proof_with`] at the budget of a mob's proof (`ENT_BUDGET`; the full one with `be_cheap_culling` off).
    fn entity_proof(&self, b: [f64; 6]) -> bool {
        if !self.ent_cheap {
            return self.proof(b);
        }
        if let (Some(h), Some(epoch)) = (self.asy, self.ent_memo) {
            return self.async_ent(h, epoch, b);
        }
        self.entity_proof_with(b, ENT_BUDGET)
    }

    /// The proof of a mob's (or a crowd's) box, for a thing that moves (CULL-FARM): a mob in a farm moves a little every frame, so its exact box is never the
    /// one proven before. The box is grown to the grid of [`QUANT_STEP`] and *that* is proven (kept for the eye and the terrain it read, so it is read again
    /// for as long as the mob stays in its cell of the grid); what is hidden as a larger box is hidden as a smaller one. A mob whose coarse box cannot be proven
    /// gets its exact proof only for [`EXACT_PER_FRAME`] of them a frame, the rest are drawn. Without a memo (a source without an epoch, or `be_cheap_culling`
    /// off) it is [`Query::entity_proof`].
    fn mover_proof(&self, b: [f64; 6]) -> bool {
        if !self.ent_cheap || self.ent_memo.is_none() || !kept_on() {
            return self.entity_proof(b);
        }
        if let (Some(h), Some(epoch)) = (self.asy, self.ent_memo) {
            return self.async_mover(h, epoch, b);
        }
        if self.entity_proof_with(quantize_out(b, QUANT_STEP), QUANT_BUDGET) {
            return true;
        }
        let left = self.exact_left.get();
        if left == 0 {
            return false;
        }
        self.exact_left.set(left - 1);
        self.entity_proof(b)
    }

    /// [`Query::hidden_object`] for the block entity at `pos` under `be_cheap_culling`: the small budget, and the memo when there is one.
    fn hidden_block_entity(&self, b: [f64; 6], pos: (i32, i32, i32)) -> bool {
        if !self.cheap {
            return self.hidden_object(b);
        }
        if self.graph_hides(b) {
            return true;
        }
        if !self.ray {
            return false;
        }
        // (what `is_hidden` counts)
        self.tested.set(self.tested.get() + 1);
        let hidden = match self.memo {
            Some(epoch) if self.asy.is_some() => self.async_be(b, pos, epoch),
            Some(epoch) => self.kept_proof(b, pos, epoch),
            None => self.proof_with(b, BE_BUDGET),
        };
        if hidden {
            self.culled.set(self.culled.get() + 1);
        }
        hidden
    }

    /// The cheap proof of the block entity at `pos`, from the memo when the eye and the terrain its proof read are those it was made for.
    fn kept_proof(&self, b: [f64; 6], pos: (i32, i32, i32), epoch: u64) -> bool {
        let eye: [u64; 3] = self.eye_key();
        let table = self.table_epoch(epoch);
        let kept = BE_MEMO.with(|m| {
            let mut m = m.borrow_mut();
            if m.eye != eye || m.epoch != table || m.map.len() >= MEMO_CAP {
                m.eye = eye;
                m.epoch = table;
                m.map.clear();
            }
            let k = m.map.get_mut(&pos)?;
            if self.kept_stands(k, epoch) {
                Some(k.hidden)
            } else {
                None
            }
        });
        if let Some(hidden) = kept {
            BE_MEMO_HITS.fetch_add(1, Ordering::Relaxed);
            if memo_check() {
                assert_eq!(hidden, self.proof_with(b, BE_BUDGET), "be_cheap_culling: the kept verdict of the block entity at {pos:?} differs from a proof (eye {:?}, epoch {epoch})", self.eye);
            }
            return hidden;
        }
        BE_MEMO_MISSES.fetch_add(1, Ordering::Relaxed);
        let k = self.proof_kept(b, BE_BUDGET, epoch);
        let hidden = k.hidden;
        BE_MEMO.with(|m| m.borrow_mut().map.insert(pos, k));
        hidden
    }

    /// CULL-ASYNC: the verdict of the block entity at `pos` the worker has made for this eye cell, window and terrain; none ready: asked for, and "not hidden".
    fn async_be(&self, b: [f64; 6], pos: (i32, i32, i32), epoch: u64) -> bool {
        use crate::cull_async::{Class, Job};
        let h = self.asy.expect("async query");
        let job = Job::Be { pos, b };
        for round in 0..2 {
            if let Some(hidden) = h.be_get(pos, &|k| self.kept_stands(k, epoch)) {
                self.asy_ready.set(self.asy_ready.get() + 1);
                BE_MEMO_HITS.fetch_add(1, Ordering::Relaxed);
                if memo_check() {
                    assert_eq!(hidden, self.proof_with(b, BE_BUDGET), "cull_async: the verdict of the block entity at {pos:?} differs from a proof (eye {:?}, epoch {epoch})", self.eye);
                }
                h.note(Class::Be, job);
                return hidden;
            }
            if round == 0 {
                BE_MEMO_MISSES.fetch_add(1, Ordering::Relaxed);
                h.ask(Class::Be, job);
                if !h.wait_mode() {
                    break;
                }
                h.wait();
            }
        }
        self.asy_pending.set(self.asy_pending.get() + 1);
        false
    }

    /// CULL-ASYNC: the worker's verdict of a mob's exact box (hanging frames and paintings); none ready: asked for, "not hidden".
    fn async_ent(&self, h: &crate::cull_async::Handle, epoch: u64, b: [f64; 6]) -> bool {
        use crate::cull_async::{Class, Job};
        let key: EntKey = (b.map(f64::to_bits), ENT_BUDGET);
        for round in 0..2 {
            if let Some(hidden) = h.ent_get(key, &|k| self.kept_stands(k, epoch)) {
                self.asy_ready.set(self.asy_ready.get() + 1);
                ENT_MEMO_HITS.fetch_add(1, Ordering::Relaxed);
                if memo_check() {
                    assert_eq!(hidden, self.proof_with(b, ENT_BUDGET), "cull_async: the verdict of the box {b:?} differs from a proof (eye {:?}, epoch {epoch})", self.eye);
                }
                h.note(Class::Ent, Job::Ent { b });
                return hidden;
            }
            if round == 0 {
                ENT_MEMO_MISSES.fetch_add(1, Ordering::Relaxed);
                h.ask(Class::Ent, Job::Ent { b });
                if !h.wait_mode() {
                    break;
                }
                h.wait();
            }
        }
        self.asy_pending.set(self.asy_pending.get() + 1);
        false
    }

    /// CULL-ASYNC: [`Query::mover_proof`] from the worker's verdicts: the coarse box, then (when that one is not hidden) the exact box. The worker proves the coarse
    /// box of an object it was asked about and, for a few of them a frame, the exact box ([`EXACT_PER_FRAME`], its own budget: it does not depend on the order of the questions).
    fn async_mover(&self, h: &crate::cull_async::Handle, epoch: u64, b: [f64; 6]) -> bool {
        use crate::cull_async::{Class, Job};
        let ckey: EntKey = (quantize_out(b, QUANT_STEP).map(f64::to_bits), QUANT_BUDGET);
        let ekey: EntKey = (b.map(f64::to_bits), ENT_BUDGET);
        for round in 0..2 {
            let coarse = h.ent_get(ckey, &|k| self.kept_stands(k, epoch));
            let verdict = match coarse {
                Some(true) => Some(true),
                Some(false) => h.ent_get(ekey, &|k| self.kept_stands(k, epoch)),
                None => None,
            };
            if let Some(hidden) = verdict {
                self.asy_ready.set(self.asy_ready.get() + 1);
                ENT_MEMO_HITS.fetch_add(1, Ordering::Relaxed);
                if memo_check() {
                    let (k, budget) = if coarse == Some(true) { (quantize_out(b, QUANT_STEP), QUANT_BUDGET) } else { (b, ENT_BUDGET) };
                    assert_eq!(hidden, self.proof_with(k, budget), "cull_async: the verdict of the box {b:?} differs from a proof (eye {:?}, epoch {epoch})", self.eye);
                }
                h.note(Class::Ent, Job::Mover { b });
                return hidden;
            }
            if round == 0 {
                ENT_MEMO_MISSES.fetch_add(1, Ordering::Relaxed);
                // (the coarse box is proven, the exact one only when that is not hidden: a job for the exact box alone when the coarse verdict is here)
                h.ask(Class::Ent, if coarse.is_some() { Job::Ent { b } } else { Job::Mover { b } });
                if !h.wait_mode() {
                    break;
                }
                h.wait();
            }
        }
        self.asy_pending.set(self.asy_pending.get() + 1);
        false
    }

    /// The face `dir` of cell `(x, y, z)` is a drawn, opaque, whole-cell quad.
    fn face(&self, cache: &mut Cache<'a>, dir: usize, x: i32, y: i32, z: i32) -> bool {
        // (WG-D6: a section outside the world has no masks)
        let key = (x >> 4, y >> 4, z >> 4);
        if cache.0 != key {
            *cache = (key, self.masks_of(key));
            if self.recording.get() {
                self.rec.borrow_mut().push(key);
            }
        }
        cache.1.is_some_and(|m| m.get(dir, x & 15, y & 15, z & 15))
    }

    /// Whether the box `b` (min x y z, max x y z) is certainly not visible from the eye.
    pub fn is_hidden(&self, b: [f64; 6]) -> bool {
        self.tested.set(self.tested.get() + 1);
        let hidden = self.proof(b);
        if hidden {
            self.culled.set(self.culled.get() + 1);
        }
        hidden
    }

    /// The proof of [`Query::is_hidden`], not counted.
    fn proof(&self, b: [f64; 6]) -> bool {
        self.proof_with(b, BUDGET)
    }

    fn proof_with(&self, b: [f64; 6], mut budget: i32) -> bool {
        // (the section looked at last: the cells of one line of sight mostly share one)
        let mut cache: Cache<'a> = ((i32::MIN, 0, 0), None);
        self.hidden_box(&mut cache, b, 0, &mut budget)
    }

    fn hidden_box(&self, cache: &mut Cache<'a>, b: [f64; 6], depth: u32, budget: &mut i32) -> bool {
        let e = self.eye;
        if b.iter().any(|v| !v.is_finite()) {
            return false;
        }
        let c = [(b[0] + b[3]) * 0.5, (b[1] + b[4]) * 0.5, (b[2] + b[5]) * 0.5];
        let d2 = (0..3).map(|i| (c[i] - e[i]) * (c[i] - e[i])).sum::<f64>();
        // (the depth buffer's resolution falls with the square of the distance)
        let gap = 0.02 + d2 * 2e-6;
        let mut candidate = false;
        let mut best: Option<Cut> = None;
        for a in 0..3 {
            let (lo, hi) = (b[a], b[a + 3]);
            // the planes between the eye and the box, nearest to the eye first, and the face that looks at the eye
            let (from, to, step, positive, cell_off): (i64, i64, i64, bool, i64);
            if self.elo[a] - hi >= gap + NEAR_GAP {
                let top = (self.elo[a] - NEAR_GAP).floor() as i64;
                let bottom = (hi + gap).ceil() as i64;
                if top < bottom {
                    continue;
                }
                (from, to, step, positive, cell_off) = (top, top.saturating_sub(MAX_PLANES - 1).max(bottom), -1, true, -1);
            } else if lo - self.ehi[a] >= gap + NEAR_GAP {
                let bottom = (self.ehi[a] + NEAR_GAP).ceil() as i64;
                let top = (lo - gap).floor() as i64;
                if top < bottom {
                    continue;
                }
                (from, to, step, positive, cell_off) = (bottom, (bottom + MAX_PLANES - 1).min(top), 1, false, 0);
            } else {
                continue;
            }
            let (o1, o2) = ((a + 1) % 3, (a + 2) % 3);
            let dir = a * 2 + usize::from(positive);
            let denom = c[a] - e[a];
            let mut p = from;
            loop {
                *budget -= 1;
                if *budget <= 0 {
                    return false;
                }
                // where the line of sight to the centre crosses the plane
                let t = (p as f64 - e[a]) / denom;
                let (u, v) = (e[o1] + t * (c[o1] - e[o1]), e[o2] + t * (c[o2] - e[o2]));
                let mut cell = [0i32; 3];
                cell[a] = (p + cell_off) as i32;
                cell[o1] = floor_i32(u);
                cell[o2] = floor_i32(v);
                if self.face(cache, dir, cell[0], cell[1], cell[2]) {
                    candidate = true;
                    match self.covered(cache, a, p, dir, cell_off, &b, budget) {
                        Cover::Yes => return true,
                        Cover::No(cut) => {
                            if let Some(cut) = cut {
                                if best.as_ref().is_none_or(|x| cut.score > x.score) {
                                    best = Some(cut);
                                }
                            }
                        }
                    }
                    if *budget <= 0 {
                        return false;
                    }
                }
                if p == to {
                    break;
                }
                p += step;
            }
        }
        // no plane holds the line of sight to the centre: the centre is in view (or no proof exists); otherwise cut the box where
        // the best plane's coverage ends (what lies beyond that cut is left to the other planes), or in the middle
        if !candidate || depth >= MAX_SPLITS {
            return false;
        }
        let (mut b1, mut b2) = (b, b);
        let cut = best.filter(|k| k.at.is_finite() && k.at > b[k.axis] + 0.05 && k.at < b[k.axis + 3] - 0.05);
        let pieces = match cut {
            Some(k) => {
                b1[k.axis + 3] = k.at;
                b2[k.axis] = k.at;
                // (the covered part first: it is the one that succeeds)
                if k.covered_low {
                    [b1, b2]
                } else {
                    [b2, b1]
                }
            }
            None => {
                let axis = (0..3).max_by(|&i, &j| (b[i + 3] - b[i]).total_cmp(&(b[j + 3] - b[j]))).unwrap();
                if b[axis + 3] - b[axis] < 0.25 {
                    return false;
                }
                b1[axis + 3] = c[axis];
                b2[axis] = c[axis];
                [b1, b2]
            }
        };
        self.hidden_box(cache, pieces[0], depth + 1, budget) && self.hidden_box(cache, pieces[1], depth + 1, budget)
    }

    /// Whether every cell of the footprint of `b` on the plane `a = p` has its face `dir` drawn; if not, where the box could be cut so
    /// that this plane covers one part.
    #[allow(clippy::too_many_arguments)]
    fn covered(&self, cache: &mut Cache<'a>, a: usize, p: i64, dir: usize, cell_off: i64, b: &[f64; 6], budget: &mut i32) -> Cover {
        let e = self.eye;
        let (o1, o2) = ((a + 1) % 3, (a + 2) % 3);
        let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        // (the point where the line of sight from `E` to `q` crosses the plane is monotone in every coordinate of `E` and of `q` while the plane lies between
        // them, so over the eye box and the box its extremes are at the corners of both; the exact eye is one corner)
        let eye_corners = if self.cell.is_some() { 8 } else { 1 };
        for ec in 0..eye_corners {
            let pick = |i: usize| if (ec >> i) & 1 == 0 { self.elo[i] } else { self.ehi[i] };
            let ee = [pick(0), pick(1), pick(2)];
            for corner in 0..8 {
                let q = [b[(corner & 1) * 3], b[1 + ((corner >> 1) & 1) * 3], b[2 + ((corner >> 2) & 1) * 3]];
                let t = (p as f64 - ee[a]) / (q[a] - ee[a]);
                for (k, o) in [o1, o2].into_iter().enumerate() {
                    let w = ee[o] + t * (q[o] - ee[o]);
                    lo[k] = lo[k].min(w);
                    hi[k] = hi[k].max(w);
                }
            }
        }
        let (i0, i1) = (floor_i64(lo[0] - FOOT_MARGIN), floor_i64(hi[0] + FOOT_MARGIN));
        let (j0, j1) = (floor_i64(lo[1] - FOOT_MARGIN), floor_i64(hi[1] + FOOT_MARGIN));
        let cells = (i1 - i0 + 1) * (j1 - j0 + 1);
        if cells > MAX_FOOT_CELLS || i0 < -30_000_000 || i1 > 30_000_000 || j0 < -30_000_000 || j1 > 30_000_000 {
            return Cover::No(None);
        }
        // (the terrain lists of the 1024-block render regions are translated separately: the seam between two may leave a crack)
        for (k, o) in [o1, o2].into_iter().enumerate() {
            let (s0, s1) = if k == 0 { (i0, i1) } else { (j0, j1) };
            if o != 1 && (s0 >> 10) != (s1 >> 10) {
                return Cover::No(None);
            }
        }
        *budget -= cells as i32;
        if *budget <= 0 {
            return Cover::No(None);
        }
        let (ni, nj) = ((i1 - i0 + 1) as usize, (j1 - j0 + 1) as usize);
        // (`cells <= MAX_FOOT_CELLS` above)
        let mut ok = [false; MAX_FOOT_CELLS as usize];
        let ok = &mut ok[..ni * nj];
        let mut good = 0usize;
        for i in 0..ni {
            for j in 0..nj {
                let mut cell = [0i32; 3];
                cell[a] = (p + cell_off) as i32;
                cell[o1] = (i0 + i as i64) as i32;
                cell[o2] = (j0 + j as i64) as i32;
                if self.face(cache, dir, cell[0], cell[1], cell[2]) {
                    ok[i * nj + j] = true;
                    good += 1;
                }
            }
        }
        if good == ok.len() {
            return Cover::Yes;
        }
        // an edge between a drawn and an undrawn cell, nearest to the middle of the footprint, as a cut of the box: the box
        // points whose line of sight crosses the plane at that edge (a hair on the drawn side), taking the depth of the box that
        // keeps the drawn part drawn. When the blur the box's depth gives the footprint is wider than the box's own width across,
        // the box is cut in depth instead (in the middle).
        let t_of = |qa: f64| (p as f64 - e[a]) / (qa - e[a]);
        let (t_lo, t_hi) = (t_of(b[a]).min(t_of(b[a + 3])), t_of(b[a]).max(t_of(b[a + 3])));
        let mid = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5];
        let mut best: Option<(f64, usize, f64, bool)> = None; // (distance to the middle, box axis, edge, drawn side is the low one)
        for i in 0..ni {
            for j in 0..nj {
                if i + 1 < ni && ok[i * nj + j] != ok[(i + 1) * nj + j] {
                    let w = (i0 + i as i64 + 1) as f64;
                    let d = (w - mid[0]).abs();
                    if best.is_none_or(|x| d < x.0) {
                        best = Some((d, o1, w, ok[i * nj + j]));
                    }
                }
                if j + 1 < nj && ok[i * nj + j] != ok[i * nj + j + 1] {
                    let w = (j0 + j as i64 + 1) as f64;
                    let d = (w - mid[1]).abs();
                    if best.is_none_or(|x| d < x.0) {
                        best = Some((d, o2, w, ok[i * nj + j]));
                    }
                }
            }
        }
        let cut = best.map(|(_, axis, w, covered_low)| {
            let m = FOOT_MARGIN + 0.01;
            let w = if covered_low { w - m } else { w + m };
            let k = usize::from(axis == o2);
            // the image of a box point is `e + t (q - e)`: with the depth t between t_lo and t_hi it moves by `|q - e| (t_hi - t_lo)`
            let across = (hi[k] - lo[k]).max(0.0);
            let blur = (w - e[axis]).abs() / t_hi.max(1e-9) * (t_hi - t_lo);
            if blur > across {
                return Cut { axis: a, at: (b[a] + b[a + 3]) * 0.5, covered_low: false, score: good };
            }
            // the worst case for the drawn part: the largest image of the low part (the largest t if the point is right of the eye), the
            // smallest of the high part
            let right = w > e[axis];
            let t = if covered_low == right { t_hi } else { t_lo };
            Cut { axis, at: e[axis] + (w - e[axis]) / t.max(1e-9), covered_low, score: good }
        });
        Cover::No(cut)
    }

    // -----------------------------------------------------------------------------------------------------------------
    // what is tested

    /// Whether the model parts of the entity, as `render_entity` would draw them, are certainly hidden (`entity_bounds` for the kinds).
    pub fn hides_entity(&self, e: &mc_core::entity::Entity, partial: f32) -> bool {
        // (bisecting a difference: `MC_OCC_ONLY_IDS=3,7` dries only those entities)
        if let Some(ids) = only_ids() {
            if !ids.contains(&e.base().id) {
                return false;
            }
        }
        // (`MC_OCC_FORCE_DRY=1`, the dry sink's stress test: every entity the culling can judge is drawn dry, hidden or not)
        if force_dry() {
            return entity_bounds(e, partial).is_some();
        }
        match entity_bounds(e, partial) {
            Some(b) => self.hidden_entity(b),
            None => false,
        }
    }

    /// PERF-ENT-FARM: what the frame does with the entity. Skipped when it is certainly hidden together with everything its renderer could
    /// draw (model parts, shadow, fire: [`skip_bounds`]) and its renderer leaves nothing a later draw reads ([`skip_safe`]); else dry when its
    /// model parts are hidden ([`Query::hides_entity`]); else drawn. The order keeps the cheap answers first: the section graph's walk for the
    /// skip bounds (a few slot reads), the proof of the entity's crowded section ([`Query::group_entities`]), the model parts' rules, and only
    /// for an entity whose model parts were proven hidden the proof of its skip bounds (a visible entity pays no more than before).
    pub fn verdict(&self, e: &mc_core::entity::Entity, partial: f32, target: Option<u64>) -> Verdict {
        let sb = if skip_active() && skip_safe(e, target) { skip_bounds(e, partial) } else { None };
        if let Some(b) = sb {
            self.skip_tested.set(self.skip_tested.get() + 1);
            if (self.graph && self.src.unreached(b)) || (self.ray && self.group_hidden(b)) {
                self.skipped.set(self.skipped.get() + 1);
                return Verdict::Skip;
            }
        }
        if !self.hides_entity(e, partial) {
            // C4: a hanging entity has no model parts to judge: its own bounds are proven (the graph's walk and the section's group were
            // asked above); so are those of a dropped item, an orb and a cart (CULL-FARM: they move, so as the coarse box)
            if let (Some(b), true) = (sb, self.ray) {
                let hidden = match e {
                    mc_core::entity::Entity::Hanging(_) => self.entity_proof(b),
                    mc_core::entity::Entity::Item(_) | mc_core::entity::Entity::XpOrb(_) | mc_core::entity::Entity::Minecart(_) => self.mover_proof(b),
                    _ => false,
                };
                if hidden {
                    self.skipped.set(self.skipped.get() + 1);
                    return Verdict::Skip;
                }
            }
            return Verdict::Draw;
        }
        if let Some(b) = sb {
            if self.ray && self.mover_proof(b) {
                self.skipped.set(self.skipped.get() + 1);
                return Verdict::Skip;
            }
        }
        Verdict::Dry
    }

    /// PERF-ENT-FARM: the frame's entities that will be asked about ([`Query::verdict`], same `partial` and `target`), before the first is: the
    /// skip-safe ones are grouped by the section of their skip bounds' centre. A group of three or more is proven once, as the union of their
    /// bounds, with the budget of one object (a union that fails costs no more than one entity's proof); a hidden union hides each of them.
    /// Optional: without it each entity is proven alone.
    pub fn group_entities<'e>(&self, entities: impl Iterator<Item = &'e mc_core::entity::Entity>, partial: f32, target: Option<u64>) {
        if !self.ray || !skip_active() {
            return;
        }
        let mut groups = self.groups.borrow_mut();
        groups.clear();
        for e in entities {
            if !skip_safe(e, target) {
                continue;
            }
            let Some(b) = skip_bounds(e, partial) else { continue };
            let Some(key) = group_key(b) else { continue };
            let g = groups.entry(key).or_insert(Group { b, n: 0, hidden: None });
            for a in 0..3 {
                g.b[a] = g.b[a].min(b[a]);
                g.b[a + 3] = g.b[a + 3].max(b[a + 3]);
            }
            g.n += 1;
        }
    }

    /// Whether the group of the box's section holds the box and its union is proven hidden (proven on the first ask, kept for the frame).
    fn group_hidden(&self, b: [f64; 6]) -> bool {
        let Some(key) = group_key(b) else { return false };
        let mut groups = self.groups.borrow_mut();
        let Some(g) = groups.get_mut(&key) else { return false };
        if g.n < 3 || !(0..3).all(|a| g.b[a] <= b[a] && g.b[a + 3] >= b[a + 3]) {
            return false;
        }
        if g.hidden.is_none() {
            let (u, budget) = (g.b, BUDGET);
            g.hidden = Some(if self.ent_cheap { self.mover_proof(u) } else { self.proof_with(u, budget) });
        }
        g.hidden == Some(true)
    }

    /// Whether the block entity at `pos` is certainly hidden (chests, ender chests, signs, skulls).
    pub fn hides_block_entity(&self, e: &mc_core::block_entity::BlockEntity, pos: (i32, i32, i32)) -> bool {
        if !block_entity_eligible(e) {
            return false;
        }
        if force_dry() {
            return true;
        }
        // (a double chest is one model over two blocks; the inflation covers the neighbour)
        let m = 1.25;
        let (x, y, z) = (pos.0 as f64, pos.1 as f64, pos.2 as f64);
        self.hidden_block_entity([x - m, y - m, z - m, x + 1.0 + m, y + 1.0 + m, z + 1.0 + m], pos)
    }

    /// C3: what the frame does with the block entity at `pos`: [`Verdict::Dry`] when it is certainly hidden ([`Query::hides_block_entity`]),
    /// and [`Verdict::Skip`] instead when its renderer also leaves nothing a later draw reads ([`block_entity_skip_safe`], the
    /// entity skip's switch); else drawn.
    pub fn block_entity_verdict(&self, e: &mc_core::block_entity::BlockEntity, pos: (i32, i32, i32)) -> Verdict {
        if !self.hides_block_entity(e, pos) {
            return Verdict::Draw;
        }
        self.be_hidden.set(self.be_hidden.get() + 1);
        if block_entity_skip_safe(e) && skip_active() {
            self.be_skipped.set(self.be_skipped.get() + 1);
            return Verdict::Skip;
        }
        Verdict::Dry
    }
}

/// `MC_OCC_FORCE_DRY=1` (a debugging aid for the dry sink, `MC_GFX_DIFF=vk_dry_entities_sink`): every entity and block entity the culling can judge
/// is drawn dry. The pictures lack their models, but the dry sink on and off must still draw the same one.
fn force_dry() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("MC_OCC_FORCE_DRY").is_ok_and(|v| v.trim() == "1"))
}

/// `MC_OCC_ONLY_IDS` (a debugging aid): the entity ids that may be dried; None when it is not set.
fn only_ids() -> Option<&'static Vec<u64>> {
    static IDS: std::sync::OnceLock<Option<Vec<u64>>> = std::sync::OnceLock::new();
    IDS.get_or_init(|| std::env::var("MC_OCC_ONLY_IDS").ok().map(|v| v.split(',').filter_map(|i| i.trim().parse().ok()).collect())).as_ref()
}

impl Drop for Query<'_> {
    fn drop(&mut self) {
        if let Some(h) = self.asy {
            h.end();
        }
        TESTED.fetch_add(self.tested.get() as u64, Ordering::Relaxed);
        CULLED.fetch_add(self.culled.get() as u64, Ordering::Relaxed);
        GRAPH_TESTED.fetch_add(self.graph_tested.get() as u64, Ordering::Relaxed);
        GRAPH_CULLED.fetch_add(self.graph_culled.get() as u64, Ordering::Relaxed);
        // (C3: the hidden block entities count as judged, the skipped ones as skipped, for the differential test's report)
        SKIP_TESTED.fetch_add((self.skip_tested.get() + self.be_hidden.get()) as u64, Ordering::Relaxed);
        SKIPPED.fetch_add((self.skipped.get() + self.be_skipped.get()) as u64, Ordering::Relaxed);
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// PERF-ENT-FARM: hidden entities that are not drawn at all

/// Held back by the differential test (`MC_GFX_DIFF=entity_skip`): the entities are drawn dry instead (C1 / SOD-9 as before).
static SKIP_SUSPENDED: AtomicBool = AtomicBool::new(false);
/// Entities judged for a skip and skipped since the start (the differential test and the benchmark read them).
pub static SKIP_TESTED: AtomicU64 = AtomicU64::new(0);
pub static SKIPPED: AtomicU64 = AtomicU64::new(0);

/// Holds the skip back (true) or lets it work again; for the differential test only.
pub fn set_skip_suspended(on: bool) {
    SKIP_SUSPENDED.store(on, Ordering::Relaxed);
}

/// `MC_ENTITY_SKIP` (`on` / `off`; anything else: the default): whether hidden entities are skipped. On in a performance-layer build, off
/// in the faithful build (whose occlusion culling is off too). The debugging aids of the dry draw (`MC_OCC_FORCE_DRY`, `MC_OCC_ONLY_IDS`,
/// `MC_OCC_AUDIT`) turn it off: they look at dry draws.
pub fn skip_parse(env: Option<&str>) -> bool {
    let default = cfg!(feature = "perf-layer");
    match env.map(|v| v.trim().to_ascii_lowercase()) {
        Some(v) if matches!(v.as_str(), "on" | "1" | "true" | "yes") => true,
        Some(v) if matches!(v.as_str(), "off" | "0" | "false" | "no") => false,
        _ => default,
    }
}

fn skip_active() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let on = *ON.get_or_init(|| {
        skip_parse(std::env::var("MC_ENTITY_SKIP").ok().as_deref()) && !force_dry() && only_ids().is_none() && !crate::occlusion_audit::enabled()
    });
    on && !SKIP_SUSPENDED.load(Ordering::Relaxed)
}

/// Whether the entity's renderer, run dry, leaves nothing that a later draw of the frame reads, so that not running it at all draws the same
/// frame (what a hidden entity changes is then only its own pixels, which are hidden). The kinds are those whose renderer sets every pose of
/// its model from the entity and restores the GL state it changes, with nothing kept across draws; left out: the enderman (its renderer's
/// shared `Random`), the slimes and magma cubes (the translucent pass leaves `GL_NORMALIZE` on), the horse (its animation progresses and
/// layered textures are kept by the renderer), the wither and the dragon (they set the boss bar), players, items and every other kind.
/// Left out too: a mob with a custom name (its tag can show through walls), a leashed one (the lead), a rider or a vehicle (the other's
/// pose), stuck arrows, and the entity the view ray points at (its name tag).
pub fn skip_safe(e: &mc_core::entity::Entity, target: Option<u64>) -> bool {
    use mc_core::entity::{Entity, MobKind as K};
    let (b, l) = match e {
        Entity::PathMob(m)
            if matches!(
                m.kind,
                K::Zombie
                    | K::ZombiePigman
                    | K::Skeleton
                    | K::Creeper
                    | K::Spider
                    | K::CaveSpider
                    | K::Cow
                    | K::MushroomCow
                    | K::Pig
                    | K::Sheep
                    | K::Chicken
                    | K::Squid
                    | K::Witch
                    | K::Blaze
                    | K::Silverfish
                    | K::Villager
                    | K::Wolf
                    | K::Ocelot
                    | K::IronGolem
                    | K::SnowGolem
                    | K::Ghast
            ) =>
        {
            (&m.base, &m.living)
        }
        // (a roosting bat sets the wings' `rotateAngleX` and the flying pose never resets it: the bats drawn after it keep it, so a skipped roosting bat would change
        // them; a flying one sets everything it draws with and leaves that angle alone)
        Entity::Bat(m) if !m.roosting => (&m.base, &m.living),
        // C4: item frames and paintings (nothing on fire, no shadow, no name: only the model draws)
        Entity::Hanging(h) => return !h.base.removed && !crate::entity_render::is_on_fire(e) && hanging_skip_safe(&h.kind),
        // CULL-FARM: a dropped item (its renderer is the item frame's: a map, a glint and a translucent block keep their draw), an experience orb and a plain
        // rideable minecart without a rider (nothing on fire; no name tag: they have no living renderer)
        Entity::Item(i) => return !i.base.removed && i.base.rider.is_none() && i.base.vehicle.is_none() && !crate::entity_render::is_on_fire(e) && item_skip_safe(&i.stack),
        Entity::XpOrb(o) => return !o.base.removed && o.base.rider.is_none() && o.base.vehicle.is_none() && !crate::entity_render::is_on_fire(e),
        Entity::Minecart(m) => {
            return !m.base.removed && m.variant == 0 && m.display_block().is_none() && m.base.rider.is_none() && m.base.vehicle.is_none() && m.custom_name.is_none() && !crate::entity_render::is_on_fire(e)
        }
        _ => return false,
    };
    !b.removed && b.rider.is_none() && b.vehicle.is_none() && !l.leashed && l.custom_name.is_empty() && l.stuck_arrows == 0 && target != Some(b.id)
}

/// C4: whether the renderer of a hanging entity, run dry, leaves nothing a later draw reads. A painting's (and a custom painting's) only
/// binds its texture and restores `GL_RESCALE_NORMAL`; an item frame's frame boxes likewise. The item in it is checked: a filled map (its
/// renderer draws the map sheet and decorations), anything with the enchantment glint (it leaves the glint's blend function and texture
/// matrix) and the translucent blocks (blend state) keep their draw, as does the lead knot (it leaves face culling off).
fn hanging_skip_safe(kind: &mc_core::entity::HangingKind) -> bool {
    use mc_core::entity::HangingKind as H;
    match kind {
        H::Painting { .. } | H::CustomPainting { .. } => true,
        H::ItemFrame { item: None, .. } => true,
        H::ItemFrame { item: Some(s), .. } => item_skip_safe(s),
        H::LeashKnot => false,
    }
}

/// Whether the item renderer (the item frame's and the dropped item's), run dry, leaves nothing a later draw reads: not a filled map (its renderer draws the
/// map sheet and decorations), not anything with the enchantment glint (the glint's blend function and texture matrix stay behind), not a translucent block.
fn item_skip_safe(s: &mc_core::item::ItemStack) -> bool {
    s.id != 358 && crate::backport_blocks::item_render_pass(s.id) == 0 && !crate::item_render::has_enchantment_glint(s)
}

/// CULL-FARM: the bounds of everything the renderer of a dropped item, an experience orb or a rideable minecart draws, round the interpolated position: the
/// item's spin and bob (up to 0.2 up), its copies (0.2 apart) and its extruded sprite or block; the orb's billboard; the cart's model, turned and set on its
/// rail (up to a block off the position), with a margin. The shadow is added by [`skip_bounds`].
fn other_bounds(e: &mc_core::entity::Entity, partial: f32) -> Option<[f64; 6]> {
    use mc_core::entity::Entity;
    let b = e.base();
    if b.removed {
        return None;
    }
    let (side, down, up) = match e {
        Entity::Item(_) => (0.8, 0.4, 1.0),
        Entity::XpOrb(_) => (0.5, 0.4, 0.6),
        Entity::Minecart(_) => (1.7, 1.0, 1.7),
        _ => return None,
    };
    let p = crate::entity_render::position(e, partial);
    let s = &b.shape;
    let r = [s.min_x.min(p.0 - side), p.1 - down, s.min_z.min(p.2 - side), s.max_x.max(p.0 + side), p.1 + up, s.max_z.max(p.2 + side)];
    r.iter().all(|v| v.is_finite()).then_some(r)
}

/// C4: the bounds of everything a hanging entity's renderer draws. A painting is drawn inside its box (the sections of its motive, one
/// sixteenth thick); an item frame inside the block cell it hangs in (the boards and the sprite, the 3D block, the map) plus the
/// item's depth. Both are the entity's box and the cell round its position, inflated by 0.6 for the item (a block item is scaled
/// 1.25 * 0.25 and sits 0.45 from the cell's middle; a sprite is 0.51 wide, a map sheet 0.55; the box's middle is the cell's middle).
fn hanging_bounds(h: &mc_core::entity::HangingEntity) -> Option<[f64; 6]> {
    if h.base.removed {
        return None;
    }
    let (b, s) = (&h.base, &h.base.shape);
    let m = 0.6;
    // (the draw is at the interpolated position, `entity_render::position`: the previous one counts once the entity has ticked)
    let pv = if b.ticks > 0 { [b.prev_x, b.prev_y, b.prev_z] } else { [b.x, b.y, b.z] };
    let r = [
        s.min_x.min(b.x).min(pv[0]) - m,
        s.min_y.min(b.y).min(pv[1]) - m,
        s.min_z.min(b.z).min(pv[2]) - m,
        s.max_x.max(b.x).max(pv[0]) + m,
        s.max_y.max(b.y).max(pv[1]) + m,
        s.max_z.max(b.z).max(pv[2]) + m,
    ];
    r.iter().all(|v| v.is_finite()).then_some(r)
}

/// The section of a box's centre (None for a box that is not finite).
fn group_key(b: [f64; 6]) -> Option<(i32, i32, i32)> {
    if b.iter().any(|v| !v.is_finite()) {
        return None;
    }
    let c = |a: usize| (((b[a] + b[a + 3]) * 0.5).floor() as i64 >> 4).clamp(i32::MIN as i64, i32::MAX as i64) as i32;
    Some((c(0), c(1), c(2)))
}

/// The bounds of everything a skipped entity's renderer could draw: the model parts' bounds ([`entity_bounds`]) and its shadow (the top faces
/// of the blocks under it that `render_shadow` darkens: the cells within the shadow's size round the interpolated position, from the floor
/// of `y + height / 2 - size` up). The fire is inside the model's bounds.
pub fn skip_bounds(e: &mc_core::entity::Entity, partial: f32) -> Option<[f64; 6]> {
    if let mc_core::entity::Entity::Hanging(h) = e {
        return hanging_bounds(h);
    }
    let mut r = match e {
        mc_core::entity::Entity::Item(_) | mc_core::entity::Entity::XpOrb(_) | mc_core::entity::Entity::Minecart(_) => other_bounds(e, partial)?,
        _ => entity_bounds(e, partial)?,
    };
    let (size, _) = crate::entity_render::shadow_of(e);
    if size > 0.0 {
        let p = crate::entity_render::position(e, partial);
        let s = size as f64;
        let py = p.1 + e.base().height as f64 / 2.0;
        let shadow = [p.0 - s - 1.0, (py - s).floor() - 0.05, p.2 - s - 1.0, p.0 + s + 1.0, py.floor() + 0.1, p.2 + s + 1.0];
        for a in 0..3 {
            r[a] = r[a].min(shadow[a]);
            r[a + 3] = r[a + 3].max(shadow[a + 3]);
        }
    }
    Some(r)
}

/// C3: the block entities whose renderer, run dry, leaves nothing a later draw reads, so a hidden one is not drawn at all: chests and
/// ender chests (every GL change is undone before the renderer returns; the lid shape is `update_chest_shapes`' state, which runs
/// for all of them) and signs (the one thing left is the current normal, which the caller sets). Not the skull: its renderer leaves
/// culling off and alpha test on.
pub fn block_entity_skip_safe(e: &mc_core::block_entity::BlockEntity) -> bool {
    use mc_core::block_entity::BlockEntity as B;
    matches!(e, B::Chest(_) | B::EnderChest(_) | B::Sign { .. })
}

/// The block entities whose model parts are tested: chests, ender chests, signs and skulls.
pub fn block_entity_eligible(e: &mc_core::block_entity::BlockEntity) -> bool {
    use mc_core::block_entity::BlockEntity as B;
    matches!(e, B::Chest(_) | B::EnderChest(_) | B::Sign { .. } | B::Skull { .. })
}

pub fn describe_block_entity(e: &mc_core::block_entity::BlockEntity) -> String {
    use mc_core::block_entity::BlockEntity as B;
    match e {
        B::Chest(_) => "chest".into(),
        B::EnderChest(_) => "ender chest".into(),
        B::Sign { .. } => "sign".into(),
        B::Skull { skull_type, .. } => format!("skull {skull_type}"),
        _ => "other".into(),
    }
}

/// A short name of an entity for the audit.
pub fn describe(e: &mc_core::entity::Entity) -> String {
    use mc_core::entity::Entity;
    match e {
        Entity::PathMob(m) => format!("{:?}", m.kind),
        Entity::Item(_) => "Item".into(),
        Entity::XpOrb(_) => "XpOrb".into(),
        Entity::Bat(_) => "Bat".into(),
        _ => "other".into(),
    }
}

/// The bounds of the model parts of an entity that may be dried, or None (the kinds that are not drawn from model parts, or whose parts
/// the bounds below do not hold: items and orbs, players, vehicles, projectiles, frames and paintings, the ender dragon). The hull of the
/// entity's box and its box at the interpolated position, inflated by 0.75 + 0.75 of its longest side sideways (limbs, the fall of a
/// dead mob, a slime's squash) and by less up and down (a squid's tentacles and a ghast's hang below the box). The shadow, the fire, the
/// name tag, the lead and the held items are not model parts: a dried entity still draws them.
pub fn entity_bounds(e: &mc_core::entity::Entity, partial: f32) -> Option<[f64; 6]> {
    use mc_core::entity::{Entity, MobKind};
    let b = e.base();
    if b.removed {
        return None;
    }
    match e {
        Entity::PathMob(m) if m.kind != MobKind::EnderDragon => {}
        Entity::Bat(_) => {}
        _ => return None,
    }
    let p = crate::entity_render::position(e, partial);
    let (w, h) = (b.width as f64, b.height as f64);
    let s = &b.shape;
    let mut r = [
        s.min_x.min(p.0 - w / 2.0),
        s.min_y.min(p.1),
        s.min_z.min(p.2 - w / 2.0),
        s.max_x.max(p.0 + w / 2.0),
        s.max_y.max(p.1 + h),
        s.max_z.max(p.2 + w / 2.0),
    ];
    let side = (r[3] - r[0]).max(r[4] - r[1]).max(r[5] - r[2]);
    let below = match e {
        Entity::PathMob(m) if m.kind == MobKind::Squid => 1.2,
        Entity::PathMob(m) if m.kind == MobKind::Ghast => 2.5,
        _ => 0.0,
    };
    let (m, up, down) = (0.75 + 0.75 * side, 0.5 + 0.35 * side, 0.3 + 0.2 * side + below);
    r[0] -= m;
    r[2] -= m;
    r[3] += m;
    r[5] += m;
    r[1] -= down;
    r[4] += up;
    Some(r)
}

/// The eye of the current model-view matrix, in world coordinates: `cam + M^-1 * 0`. None when the matrix cannot be inverted.
pub fn eye_from_matrix(model: &[f32; 16], cam: (f64, f64, f64)) -> Option<[f64; 3]> {
    let m = |i: usize| model[i] as f64;
    // column-major: element (row r, column c) is model[c * 4 + r]
    let a = [[m(0), m(4), m(8)], [m(1), m(5), m(9)], [m(2), m(6), m(10)]];
    let t = [m(12), m(13), m(14)];
    let det = a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1]) - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0]) + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0]);
    if !det.is_finite() || det.abs() < 1e-9 {
        return None;
    }
    let inv = [
        [a[1][1] * a[2][2] - a[1][2] * a[2][1], a[0][2] * a[2][1] - a[0][1] * a[2][2], a[0][1] * a[1][2] - a[0][2] * a[1][1]],
        [a[1][2] * a[2][0] - a[1][0] * a[2][2], a[0][0] * a[2][2] - a[0][2] * a[2][0], a[0][2] * a[1][0] - a[0][0] * a[1][2]],
        [a[1][0] * a[2][1] - a[1][1] * a[2][0], a[0][1] * a[2][0] - a[0][0] * a[2][1], a[0][0] * a[1][1] - a[0][1] * a[1][0]],
    ];
    let rel = |r: usize| -(inv[r][0] * t[0] + inv[r][1] * t[1] + inv[r][2] * t[2]) / det;
    Some([cam.0 + rel(0), cam.1 + rel(1), cam.2 + rel(2)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// The library-free floors give exactly `floor() as iN`: every kind of value (integers, halves, tiny fractions either side of an integer,
    /// the ends of both integer types, infinities, NaN, signed zeros) and a pseudo-random sweep.
    #[test]
    fn the_floors_without_a_library_call_equal_floor() {
        let mut v: Vec<f64> = vec![0.0, -0.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY, f64::MAX, f64::MIN, 1e300, -1e300];
        for base in [0.0, 1.0, -1.0, 15.0, 16.0, -16.0, 2147483647.0, -2147483648.0, 2147483648.0, -2147483649.0, 4294967296.5, 9.2e18, -9.2e18, 9223372036854775807.0] {
            for d in [0.0, 1e-12, -1e-12, 0.25, -0.25, 0.5, -0.5, 0.999999, -0.999999, 1.0, -1.0, 0.5000000001] {
                v.push(base + d);
            }
        }
        let mut s = 0x9E3779B97F4A7C15u64;
        for _ in 0..200_000 {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            let f = (s >> 11) as f64 / (1u64 << 53) as f64;
            v.push((f - 0.5) * 2.0 * [1.0, 64.0, 1e4, 3e7, 3e9, 1e19][(s % 6) as usize]);
        }
        for x in v {
            assert_eq!(floor_i32(x), x.floor() as i32, "floor_i32({x:e})");
            assert_eq!(floor_i64(x), x.floor() as i64, "floor_i64({x:e})");
        }
    }

    #[test]
    fn a_box_is_unreached_only_when_every_section_it_touches_is() {
        use std::collections::HashSet;
        let reached: HashSet<(i32, i32, i32)> = [(0, 0, 0), (-1, 3, 5)].into_iter().collect();
        let r = |k: (i32, i32, i32)| reached.contains(&k);
        // one section, not reached
        assert!(bounds_unreached([20.0, 5.0, 20.0, 25.0, 9.0, 25.0], r));
        // one section, reached
        assert!(!bounds_unreached([2.0, 5.0, 2.0, 5.0, 9.0, 5.0], r));
        // spanning two sections, one reached
        assert!(!bounds_unreached([14.0, 5.0, 2.0, 18.0, 9.0, 5.0], |k| k == (0, 0, 0)));
        assert!(bounds_unreached([14.0, 5.0, 2.0, 18.0, 9.0, 5.0], |k| k == (2, 0, 0)));
        // negative coordinates floor: x -0.5 is section -1
        assert!(!bounds_unreached([-0.5, 50.0, 80.0, -0.1, 51.0, 81.0], r));
        assert!(bounds_unreached([-0.5, 50.0, 80.0, -0.1, 51.0, 81.0], |k| k == (0, 0, 0)));
        // a box that ends exactly on a section face touches the next one
        assert!(!bounds_unreached([4.0, 5.0, 4.0, 16.0, 9.0, 8.0], |k| k == (1, 0, 0)));
        // outside the world's height, not finite, upside down, huge: never unreached
        assert!(!bounds_unreached([4.0, -3.0, 4.0, 6.0, 2.0, 6.0], |_| false));
        assert!(!bounds_unreached([4.0, 250.0, 4.0, 6.0, 260.0, 6.0], |_| false));
        assert!(!bounds_unreached([4.0, f64::NAN, 4.0, 6.0, 9.0, 6.0], |_| false));
        assert!(!bounds_unreached([6.0, 5.0, 4.0, 4.0, 9.0, 6.0], |_| false));
        assert!(!bounds_unreached([0.0, 5.0, 0.0, 4000.0, 9.0, 6.0], |_| false));
    }

    /// A source whose walk reached exactly the sections it lists.
    struct Walked(Grid, Vec<(i32, i32, i32)>);

    impl Source for Walked {
        fn masks(&self, sx: i32, sy: i32, sz: i32) -> Option<&FaceMasks> {
            self.0.masks(sx, sy, sz)
        }

        fn unreached(&self, b: [f64; 6]) -> bool {
            bounds_unreached(b, |k| self.1.contains(&k))
        }
    }

    #[test]
    fn the_graph_rule_hides_a_chest_in_an_unreached_section_and_the_rules_switch_independently() {
        use mc_core::block_entity::BlockEntity;
        let chest = BlockEntity::Chest(Default::default());
        let src = Walked(Grid::new(), vec![(0, 0, 0)]);
        let eye = [8.0, 8.0, 8.0];
        // the chest in the walk's section is drawn; one two sections off is not
        let q = Query::new(&src, eye).with_rules(false, true);
        assert!(!q.hides_block_entity(&chest, (8, 8, 8)));
        assert!(q.hides_block_entity(&chest, (40, 8, 8)));
        assert_eq!((q.graph_tested.get(), q.graph_culled.get(), q.tested.get()), (2, 1, 0), "the ray test did not run");
        // the graph rule off, the ray rule on: nothing between the eye and the chest, nothing hidden
        let q = Query::new(&src, eye).with_rules(true, false);
        assert!(!q.hides_block_entity(&chest, (40, 8, 8)));
        // both off: nothing is hidden
        let q = Query::new(&src, eye).with_rules(false, false);
        assert!(!q.hides_block_entity(&chest, (40, 8, 8)));
        // a block entity C1 does not judge keeps drawing
        let q = Query::new(&src, eye).with_rules(false, true);
        assert!(!q.hides_block_entity(&BlockEntity::DaylightDetector, (40, 8, 8)));
    }

    /// C3: a hidden chest, ender chest or sign is skipped, a hidden skull (its renderer leaves GL state) is dried, a visible one is drawn.
    #[test]
    fn a_hidden_block_entity_is_skipped_only_when_its_renderer_leaves_nothing() {
        use mc_core::block_entity::BlockEntity;
        let eye = [8.0, 8.0, 8.0];
        let src = Walked(Grid::new(), vec![(0, 0, 0)]);
        let chest = BlockEntity::Chest(Default::default());
        let ender = BlockEntity::EnderChest(Default::default());
        let sign = BlockEntity::create(63).unwrap();
        let skull = BlockEntity::create(144).unwrap();
        let beacon = BlockEntity::Beacon { levels: 0, primary: 0, secondary: 0, active: true, inventory: None, custom_name: None };
        set_skip_suspended(false);
        let q = Query::new(&src, eye).with_rules(false, true);
        let far = (40, 8, 8);
        // the drawn set is the old path's: Draw exactly when `hides_block_entity` says no
        for (e, pos) in [(&chest, far), (&ender, far), (&sign, far), (&skull, far), (&beacon, far), (&chest, (8, 8, 8)), (&sign, (8, 8, 8)), (&skull, (8, 8, 8))] {
            assert_eq!(q.block_entity_verdict(e, pos) == Verdict::Draw, !q.hides_block_entity(e, pos));
        }
        assert_eq!(q.block_entity_verdict(&chest, (8, 8, 8)), Verdict::Draw);
        assert_eq!(q.block_entity_verdict(&beacon, far), Verdict::Draw, "a beacon is never judged");
        assert_eq!(q.block_entity_verdict(&skull, far), Verdict::Dry);
        if skip_active() {
            assert_eq!(q.block_entity_verdict(&chest, far), Verdict::Skip);
            assert_eq!(q.block_entity_verdict(&ender, far), Verdict::Skip);
            assert_eq!(q.block_entity_verdict(&sign, far), Verdict::Skip);
            // (the loop above judged the far ones once: 4 hidden, 3 skipped; with the three just now and the skull, 8 and 6)
            assert_eq!((q.be_hidden.get(), q.be_skipped.get()), (8, 6));
            // held back (the differential test): dried instead
            set_skip_suspended(true);
            assert_eq!(q.block_entity_verdict(&chest, far), Verdict::Dry);
            set_skip_suspended(false);
        } else {
            assert_eq!(q.block_entity_verdict(&chest, far), Verdict::Dry);
        }
    }

    struct Grid(HashMap<(i32, i32, i32), Box<FaceMasks>>);

    impl Source for Grid {
        fn masks(&self, sx: i32, sy: i32, sz: i32) -> Option<&FaceMasks> {
            self.0.get(&(sx, sy, sz)).map(|b| &**b)
        }
    }

    impl Grid {
        fn new() -> Self {
            Grid(HashMap::new())
        }

        /// A drawn face `dir` of the cell at the world position.
        fn face(&mut self, dir: usize, x: i32, y: i32, z: i32) {
            self.0.entry((x >> 4, y >> 4, z >> 4)).or_insert_with(FaceMasks::new).set(dir, x & 15, y & 15, z & 15);
        }

        /// A floor of top faces (+y) at the top of cells with y = `y`, x and z in the ranges.
        fn floor(&mut self, y: i32, xs: std::ops::Range<i32>, zs: std::ops::Range<i32>) {
            for x in xs {
                for z in zs.clone() {
                    self.face(3, x, y, z);
                }
            }
        }
    }

    /// A source that counts its lookups and has an epoch of its own (`be_cheap_culling`).
    struct Epoch {
        grid: Grid,
        epoch: Cell<u64>,
        lookups: Cell<u32>,
    }

    impl Source for Epoch {
        fn masks(&self, sx: i32, sy: i32, sz: i32) -> Option<&FaceMasks> {
            self.lookups.set(self.lookups.get() + 1);
            self.grid.masks(sx, sy, sz)
        }

        fn mask_epoch(&self) -> Option<u64> {
            Some(self.epoch.get())
        }
    }

    /// The same terrain with no epoch: the cheap proof is made again every time.
    struct NoEpoch<'a>(&'a Epoch);

    impl Source for NoEpoch<'_> {
        fn masks(&self, sx: i32, sy: i32, sz: i32) -> Option<&FaceMasks> {
            self.0.grid.masks(sx, sy, sz)
        }
    }

    fn epoch_source(floor: bool) -> Epoch {
        let mut grid = Grid::new();
        if floor {
            grid.floor(10, -40..60, -40..60);
        }
        Epoch { grid, epoch: Cell::new(1), lookups: Cell::new(0) }
    }

    /// `be_cheap_culling`: the second frame with the same eye and the same epoch reads the first one's verdicts and proves nothing; a new eye or
    /// a new epoch proves again, and the answers follow the terrain.
    #[test]
    fn the_block_entity_memo_serves_the_same_eye_and_epoch_and_nothing_else() {
        use mc_core::block_entity::BlockEntity;
        let chest = BlockEntity::Chest(Default::default());
        let (under, above) = ((12, 5, 14), (12, 15, 14));
        let mut src = epoch_source(true);
        let hides = |src: &Epoch, eye: [f64; 3], pos| Query::new(src, eye).with_be_cheap(true).hides_block_entity(&chest, pos);
        assert!(hides(&src, EYE, under) && !hides(&src, EYE, above));
        let proven = src.lookups.get();
        assert!(proven > 0);
        // the next frame: same eye bits, same epoch
        assert!(hides(&src, EYE, under) && !hides(&src, EYE, above));
        assert_eq!(src.lookups.get(), proven, "the verdicts were read, nothing was proven");
        // another eye is proven again
        let eye2 = [8.5, 20.5000001, 8.5];
        assert!(hides(&src, eye2, under));
        assert!(src.lookups.get() > proven);
        let seen = src.lookups.get();
        assert!(hides(&src, eye2, under));
        assert_eq!(src.lookups.get(), seen);
        // the terrain changes under the same epoch: the kept verdict (the epoch is the source's promise that it did not)
        src.grid = epoch_source(false).grid;
        assert!(hides(&src, eye2, under));
        // a new epoch is a new proof: with the floor gone the chest under it is in view
        src.epoch.set(2);
        assert!(!hides(&src, eye2, under));
        // switched off: the full proof, every ask
        let before = src.lookups.get();
        let q = Query::new(&src, eye2).with_be_cheap(false);
        assert!(!q.hides_block_entity(&chest, under) && src.lookups.get() > before);
        // a source without an epoch never keeps anything, but its proofs are cheap all the same
        let plain = Walked(Grid::new(), vec![]);
        let q = Query::new(&plain, EYE).with_be_cheap(true);
        assert!(q.memo.is_none() && q.cheap);
    }

    /// Random eyes, block entities and terrain: the memo gives what the cheap proof gives (every question asked twice: the second answer is a hit), and
    /// the cheap proof hides only what the full proof hides (a block entity drawn although hidden costs a draw and no pixel; one hidden although in view
    /// would be a hole in the picture).
    #[test]
    fn the_cheap_proof_hides_only_what_the_full_proof_hides() {
        use mc_core::block_entity::BlockEntity;
        let chest = BlockEntity::Chest(Default::default());
        let mut s = 0x1234_5678_9ABC_DEF1u64;
        let mut rnd = |n: u64| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s % n
        };
        let (mut full_hidden, mut cheap_hidden, mut asked) = (0, 0, 0);
        for scene in 0..40 {
            let mut src = epoch_source(false);
            // a few sheets (floors, walls along x and along z; both sides drawn) with a hole now and then
            for _ in 0..(3 + rnd(6)) {
                let (a, b, c) = (rnd(30) as i32 - 10, rnd(30) as i32 - 10, 2 + rnd(24) as i32);
                let (w, h, kind) = (4 + rnd(24) as i32, 4 + rnd(24) as i32, rnd(3));
                for i in 0..w {
                    for j in 0..h {
                        if rnd(30) == 0 {
                            continue;
                        }
                        let (x, y, z, dirs) = match kind {
                            0 => (a + i, c, b + j, [2, 3]),
                            1 => (a + i, c + j, b, [4, 5]),
                            _ => (a, c + j, b + i, [0, 1]),
                        };
                        for d in dirs {
                            src.grid.face(d, x, y, z);
                        }
                    }
                }
            }
            src.epoch.set(100 + scene);
            for _ in 0..12 {
                let eye = [rnd(40) as f64 * 0.7 - 5.0, 8.0 + rnd(20) as f64, rnd(40) as f64 * 0.7 - 5.0];
                let positions: Vec<(i32, i32, i32)> = (0..25).map(|_| (rnd(50) as i32 - 15, rnd(24) as i32, rnd(50) as i32 - 15)).collect();
                let full: Vec<bool> = positions.iter().map(|&p| Query::new(&src, eye).with_be_cheap(false).hides_block_entity(&chest, p)).collect();
                let cheap_plain = NoEpoch(&src);
                let cheap: Vec<bool> = positions.iter().map(|&p| Query::new(&cheap_plain, eye).with_be_cheap(true).hides_block_entity(&chest, p)).collect();
                for round in 0..2 {
                    let q = Query::new(&src, eye).with_be_cheap(true);
                    let memo: Vec<bool> = positions.iter().map(|&p| q.hides_block_entity(&chest, p)).collect();
                    assert_eq!(memo, cheap, "scene {scene} eye {eye:?} round {round}: the memo differs from the cheap proof");
                }
                for (k, (&c, &f)) in cheap.iter().zip(&full).enumerate() {
                    assert!(!c || f, "scene {scene} eye {eye:?} block entity {:?}: hidden by the cheap proof, in view by the full one", positions[k]);
                    full_hidden += usize::from(f);
                    cheap_hidden += usize::from(c);
                    asked += 1;
                }
            }
        }
        // (the scenes hide some of the block entities, and the cheap proof finds some of them: the test proves something)
        assert!(full_hidden >= 50, "{full_hidden} of {asked} hidden by the full proof: the scenes prove nothing");
        assert!(cheap_hidden > 0, "the cheap proof hid none of the full proof's {full_hidden}");
    }

    /// One frame's query of the mobs' proofs: the verdicts of `boxes` (`be_cheap_culling`), from the memo when there is one.
    fn ent_frame(src: &dyn Source, eye: [f64; 3], boxes: &[[f64; 6]]) -> Vec<bool> {
        let q = Query::new(src, eye).with_ent_cheap(true);
        boxes.iter().map(|&b| q.entity_proof(b)).collect()
    }

    /// `be_cheap_culling` for the mobs: a box proven in this frame or the one before is read again for the same eye bits and epoch; a box that moved, another eye
    /// and another epoch are proven again (a mob that stands still costs no proof, one that walks costs the capped one); switched off it is the full proof every ask.
    #[test]
    fn the_entity_memo_serves_the_same_box_eye_and_epoch_and_nothing_else() {
        let mut src = epoch_source(true);
        src.epoch.set(5001);
        let (under, above) = (bx(12.0, 5.0, 14.0, 1.5), bx(12.0, 15.0, 14.0, 1.5));
        let moved = bx(12.0 + 1e-9, 5.0, 14.0, 1.5);
        let eye2 = [8.5, 20.5000001, 8.5];
        assert_eq!(ent_frame(&src, EYE, &[under, above]), [true, false]);
        let proven = src.lookups.get();
        assert!(proven > 0);
        // the next frame: the same boxes, the same eye bits, the same epoch
        assert_eq!(ent_frame(&src, EYE, &[under, above]), [true, false]);
        assert_eq!(src.lookups.get(), proven, "the verdicts were read, nothing was proven");
        // a box that moved by a hair is another box: proven; the one that stood still is carried over from the frame before
        assert_eq!(ent_frame(&src, EYE, &[moved, under]), [true, true]);
        let after_move = src.lookups.get();
        assert!(after_move > proven);
        assert_eq!(ent_frame(&src, EYE, &[moved, under]), [true, true]);
        assert_eq!(src.lookups.get(), after_move);
        // another eye is proven again, and so is the first one after it
        assert_eq!(ent_frame(&src, eye2, &[under, above]), [true, false]);
        assert!(src.lookups.get() > after_move);
        let seen = src.lookups.get();
        assert_eq!(ent_frame(&src, eye2, &[under, above]), [true, false]);
        assert_eq!(src.lookups.get(), seen);
        assert_eq!(ent_frame(&src, EYE, &[under]), [true]);
        assert!(src.lookups.get() > seen);
        // the terrain changes (a new epoch): the answers follow it
        src.grid = epoch_source(false).grid;
        src.epoch.set(5002);
        assert_eq!(ent_frame(&src, EYE, &[under, above]), [false, false]);
        // switched off: the full proof, every ask
        let before = src.lookups.get();
        assert!(!Query::new(&src, EYE).with_ent_cheap(false).entity_proof(under) && src.lookups.get() > before);
        let before = src.lookups.get();
        assert!(!Query::new(&src, EYE).with_ent_cheap(false).entity_proof(under) && src.lookups.get() > before);
        // a source without an epoch never keeps anything, but its proofs are cheap all the same
        let plain = Walked(Grid::new(), vec![]);
        let q = Query::new(&plain, EYE).with_ent_cheap(true);
        assert!(q.ent_memo.is_none() && q.ent_cheap);
    }

    /// Random eyes, mob-sized boxes and terrain: the memo gives what the cheap proof gives (every frame asked twice, and again with some of the boxes moved:
    /// the movers are proven, the others read), and the cheap proof hides only what the full proof hides (a mob drawn although hidden costs a draw and
    /// no pixel; one hidden although in view would be a hole in the picture).
    #[test]
    fn the_cheap_entity_proof_hides_only_what_the_full_proof_hides() {
        let mut s = 0x0DDB_1A5E_5BAD_5EEDu64;
        let mut rnd = |n: u64| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s % n
        };
        let (mut full_hidden, mut cheap_hidden, mut asked) = (0, 0, 0);
        for scene in 0..40 {
            let mut src = epoch_source(false);
            for _ in 0..(3 + rnd(6)) {
                let (a, b, c) = (rnd(30) as i32 - 10, rnd(30) as i32 - 10, 2 + rnd(24) as i32);
                let (w, h, kind) = (4 + rnd(24) as i32, 4 + rnd(24) as i32, rnd(3));
                for i in 0..w {
                    for j in 0..h {
                        if rnd(30) == 0 {
                            continue;
                        }
                        let (x, y, z, dirs) = match kind {
                            0 => (a + i, c, b + j, [2, 3]),
                            1 => (a + i, c + j, b, [4, 5]),
                            _ => (a, c + j, b + i, [0, 1]),
                        };
                        for d in dirs {
                            src.grid.face(d, x, y, z);
                        }
                    }
                }
            }
            src.epoch.set(6000 + scene);
            for _ in 0..12 {
                let eye = [rnd(40) as f64 * 0.7 - 5.0, 8.0 + rnd(20) as f64, rnd(40) as f64 * 0.7 - 5.0];
                let mut boxes: Vec<[f64; 6]> = (0..25)
                    .map(|_| {
                        let (x, y, z) = (rnd(500) as f64 * 0.1 - 15.0, rnd(240) as f64 * 0.1, rnd(500) as f64 * 0.1 - 15.0);
                        [x - 1.4, y - 0.6, z - 1.4, x + 1.4, y + 2.4, z + 1.4]
                    })
                    .collect();
                for round in 0..3 {
                    if round == 2 {
                        // some mobs walked
                        for b in boxes.iter_mut() {
                            if rnd(2) == 0 {
                                let (dx, dz) = (rnd(100) as f64 * 0.01 - 0.5, rnd(100) as f64 * 0.01 - 0.5);
                                *b = [b[0] + dx, b[1], b[2] + dz, b[3] + dx, b[4], b[5] + dz];
                            }
                        }
                    }
                    let full: Vec<bool> = {
                        let q = Query::new(&src, eye).with_ent_cheap(false);
                        boxes.iter().map(|&b| q.entity_proof(b)).collect()
                    };
                    let cheap_plain = NoEpoch(&src);
                    let cheap = ent_frame(&cheap_plain, eye, &boxes);
                    let memo = ent_frame(&src, eye, &boxes);
                    assert_eq!(memo, cheap, "scene {scene} eye {eye:?} round {round}: the memo differs from the cheap proof");
                    if round < 2 {
                        assert_eq!(ent_frame(&src, eye, &boxes), cheap, "scene {scene} eye {eye:?} round {round}: the kept verdicts differ from the cheap proof");
                    }
                    for (k, (&c, &f)) in cheap.iter().zip(&full).enumerate() {
                        assert!(!c || f, "scene {scene} eye {eye:?} box {:?}: hidden by the cheap proof, in view by the full one", boxes[k]);
                        full_hidden += usize::from(f);
                        cheap_hidden += usize::from(c);
                        asked += 1;
                    }
                }
            }
        }
        assert!(full_hidden >= 50, "{full_hidden} of {asked} hidden by the full proof: the scenes prove nothing");
        assert!(cheap_hidden > 0, "the cheap proof hid none of the full proof's {full_hidden}");
    }

    /// The verdicts of a crowd of mobs (grouped, as the frame does) with `be_cheap_culling`: never more hidden than the full proof's (Draw < Dry < Skip), the
    /// mobs the full proof leaves in the open are drawn, and a mob that walks between two frames of the same eye gets the verdict of its new place.
    #[test]
    fn the_cheap_entity_verdicts_are_never_more_hidden_than_the_full_ones() {
        set_skip_suspended(false);
        if !skip_active() {
            return;
        }
        let rank = |v: Verdict| match v {
            Verdict::Draw => 0,
            Verdict::Dry => 1,
            Verdict::Skip => 2,
        };
        let mut s = 0x5EED_CAFE_1234_8765u64;
        let mut rnd = |n: u64| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s % n
        };
        let (mut full_hidden, mut cheap_hidden) = (0, 0);
        for scene in 0..12 {
            let mut src = epoch_source(false);
            // a floor at y = 70 with a few holes
            let holes: Vec<(i32, i32)> = (0..rnd(4)).map(|_| (rnd(40) as i32, rnd(40) as i32)).collect();
            for x in -10..60 {
                for z in -10..60 {
                    if !holes.iter().any(|&(hx, hz)| (hx..hx + 3).contains(&x) && (hz..hz + 3).contains(&z)) {
                        src.grid.face(3, x, 70, z);
                    }
                }
            }
            src.epoch.set(7000 + scene);
            let eye = [20.0 + rnd(10) as f64, 75.0 + rnd(10) as f64, 20.0 + rnd(10) as f64];
            let mut mobs: Vec<_> = (0..14).map(|_| entity(&format!("zombie {} 64 {}", 5.0 + rnd(400) as f64 * 0.1, 5.0 + rnd(400) as f64 * 0.1))).collect();
            for round in 0..3 {
                if round == 2 {
                    for m in mobs.iter_mut() {
                        if rnd(2) != 0 {
                            continue;
                        }
                        let b = m.base_mut();
                        b.set_position(b.x + 0.4, b.y, b.z - 0.3);
                        b.prev_x += 0.4;
                        b.prev_z -= 0.3;
                    }
                }
                let plain = NoEpoch(&src);
                let verdicts = |src: &dyn Source, cheap: bool| -> Vec<Verdict> {
                    let q = Query::new(src, eye).with_rules(true, false).with_ent_cheap(cheap);
                    q.group_entities(mobs.iter(), 0.5, None);
                    mobs.iter().map(|m| q.verdict(m, 0.5, None)).collect()
                };
                let full = verdicts(&plain, false);
                let memo = verdicts(&src, true);
                // (CULL-FARM: with a memo a mob's box is proven as the coarse box round it, so the memo's answers are no longer the cheap proofs': they are never
                // more hidden than the full proof's either, and a second frame reads what the first one made)
                assert_eq!(verdicts(&src, true), memo, "scene {scene} round {round}: the kept verdicts differ from the proofs they were made from");
                for (k, (&c, &f)) in memo.iter().zip(&full).enumerate() {
                    assert!(rank(c) <= rank(f), "scene {scene} round {round} mob {k}: {c:?} with the cheap proofs, {f:?} with the full ones");
                    full_hidden += usize::from(f != Verdict::Draw);
                    cheap_hidden += usize::from(c != Verdict::Draw);
                }
            }
        }
        assert!(full_hidden >= 20, "{full_hidden} hidden by the full proofs: the scenes prove nothing");
        assert!(cheap_hidden > 0);
    }

    /// A source with versions per section (CULL-FARM): the faces of `grid`, a number for any change, one for the window, one per section.
    struct Versioned {
        grid: Grid,
        any: Cell<u64>,
        win: Cell<u64>,
        ver: std::cell::RefCell<HashMap<(i32, i32, i32), u64>>,
        lookups: Cell<u32>,
    }

    impl Source for Versioned {
        fn masks(&self, sx: i32, sy: i32, sz: i32) -> Option<&FaceMasks> {
            self.lookups.set(self.lookups.get() + 1);
            self.grid.masks(sx, sy, sz)
        }

        fn mask_epoch(&self) -> Option<u64> {
            Some(self.any.get())
        }

        fn window_epoch(&self) -> Option<u64> {
            Some(self.win.get())
        }

        fn section_version(&self, key: (i32, i32, i32)) -> Option<u64> {
            Some(self.ver.borrow().get(&key).copied().unwrap_or(0))
        }
    }

    impl Versioned {
        /// (`base`: the epochs this source starts from; the memos are per thread, so every test takes numbers of its own)
        fn new(floor: bool, base: u64) -> Self {
            let mut grid = Grid::new();
            if floor {
                grid.floor(10, -40..60, -40..60);
            }
            Versioned { grid, any: Cell::new(base), win: Cell::new(base), ver: Default::default(), lookups: Cell::new(0) }
        }

        /// What the renderer does when the section is remeshed: the epoch moves and, if its faces changed, its version.
        fn remesh(&self, key: (i32, i32, i32), faces_changed: bool) {
            self.any.set(self.any.get() + 1);
            if faces_changed {
                self.ver.borrow_mut().insert(key, self.any.get());
            }
        }
    }

    /// CULL-FARM: a kept verdict stands on the sections its proof read. Another section remeshed (the epoch moves) or the same one with the same faces: read, not
    /// proven; a section it read with other faces, or the window moved: proven again, and the answer follows the terrain.
    #[test]
    fn a_kept_verdict_survives_the_remeshing_of_sections_it_never_read() {
        use mc_core::block_entity::BlockEntity;
        let chest = BlockEntity::Chest(Default::default());
        let (under, above) = ((12, 5, 14), (12, 15, 14));
        let mut src = Versioned::new(true, 91_000);
        let hides = |src: &Versioned, pos| Query::new(src, EYE).with_be_cheap(true).hides_block_entity(&chest, pos);
        assert!(hides(&src, under) && !hides(&src, above));
        let proven = src.lookups.get();
        assert!(proven > 0);
        // a section far away is remeshed, with other faces: the epoch moved, the verdicts stand
        src.remesh((40, 0, 40), true);
        assert!(hides(&src, under) && !hides(&src, above));
        assert_eq!(src.lookups.get(), proven, "read, not proven");
        // a section the proof read is remeshed with the same faces: stands
        src.remesh((0, 0, 0), false);
        assert!(hides(&src, under));
        assert_eq!(src.lookups.get(), proven);
        // ... with its floor gone: a new proof, and the chest is in view
        src.grid.0.remove(&(0, 0, 0));
        src.remesh((0, 0, 0), true);
        assert!(!hides(&src, under));
        assert!(src.lookups.get() > proven);
        // the window moved: every verdict is proven again (the sections' lookups may answer another way), the floor of (0, 0, 0) is still gone
        let seen = src.lookups.get();
        src.any.set(src.any.get() + 1);
        src.win.set(src.win.get() + 1);
        assert!(!hides(&src, under));
        assert!(src.lookups.get() > seen);
        // the mobs' proofs are kept the same way (one query is one frame: a verdict not asked for two frames is dropped)
        let mut src = Versioned::new(true, 92_000);
        let (b, far) = (bx(12.0, 5.0, 14.0, 1.0), bx(12.0, 15.0, 14.0, 1.0));
        let ent = |src: &Versioned| {
            let q = Query::new(src, EYE).with_ent_cheap(true);
            (q.entity_proof(b), q.entity_proof(far))
        };
        assert_eq!(ent(&src), (true, false));
        let proven = src.lookups.get();
        src.remesh((-3, 0, 2), true);
        assert_eq!(ent(&src), (true, false));
        assert_eq!(src.lookups.get(), proven, "read, not proven");
        src.grid.0.remove(&(0, 0, 0));
        src.remesh((0, 0, 0), true);
        assert_eq!(ent(&src), (false, false));
        assert!(src.lookups.get() > proven);
    }

    /// Whether the segment from the eye to `q` crosses a drawn, opaque quad that faces it (the brute force of the proof: cell by cell along the segment).
    fn segment_blocked(g: &Grid, eye: [f64; 3], q: [f64; 3]) -> bool {
        let d = [q[0] - eye[0], q[1] - eye[1], q[2] - eye[2]];
        let mut hits: Vec<(f64, usize, i32, i32, i32)> = Vec::new();
        for a in 0..3 {
            if d[a] == 0.0 {
                continue;
            }
            let (lo, hi) = (eye[a].min(q[a]), eye[a].max(q[a]));
            for p in (lo.floor() as i64 + 1)..=(hi.ceil() as i64) {
                let t = (p as f64 - eye[a]) / d[a];
                if t <= 0.0 || t >= 1.0 {
                    continue;
                }
                // the cell entered through the plane `a = p`, and the direction from it back to the cell before
                let mut cell = [0i32; 3];
                for o in 0..3 {
                    cell[o] = (eye[o] + t * d[o]).floor() as i32;
                }
                let dir = if d[a] > 0.0 {
                    cell[a] = p as i32;
                    a * 2
                } else {
                    cell[a] = p as i32 - 1;
                    a * 2 + 1
                };
                hits.push((t, dir, cell[0], cell[1], cell[2]));
            }
        }
        hits.iter().any(|&(_, dir, x, y, z)| g.masks(x >> 4, y >> 4, z >> 4).is_some_and(|m| m.get(dir, x & 15, y & 15, z & 15)))
    }

    /// CULL-FARM: a mob's box is proven as the coarse box round it. A mob that walks inside its cell of the grid costs no proof, a box in the open is not
    /// hidden, and (random terrain, eyes and boxes) whatever is hidden is hidden for real: every sampled point of the exact box has a drawn quad in front of it.
    #[test]
    fn a_mover_is_proven_as_its_coarse_box_and_what_is_hidden_is_hidden() {
        let src = Versioned::new(true, 93_000);
        let mover = |src: &Versioned, b| Query::new(src, EYE).with_ent_cheap(true).mover_proof(b);
        assert!(mover(&src, bx(12.3, 5.2, 14.4, 1.0)));
        let proven = src.lookups.get();
        assert!(proven > 0);
        for k in 1..10 {
            let (dx, dz) = (0.01 * k as f64, -0.01 * k as f64);
            assert!(mover(&src, bx(12.3 + dx, 5.2, 14.4 + dz, 1.0)), "step {k}");
        }
        assert_eq!(src.lookups.get(), proven, "a mob inside its cell of the grid is read, not proven");
        assert!(!mover(&src, bx(12.3, 15.2, 14.4, 1.0)), "above the floor: in view");
        // the quantized box contains the box, and its corners are on the grid
        let b = [11.37, 4.1, 13.9, 12.8, 6.2, 15.01];
        let q = quantize_out(b, QUANT_STEP);
        assert!((0..3).all(|a| q[a] <= b[a] && q[a + 3] >= b[a + 3] && (q[a] / QUANT_STEP).fract() == 0.0 && (q[a + 3] / QUANT_STEP).fract() == 0.0));
        assert!((0..3).all(|a| b[a] - q[a] < QUANT_STEP && q[a + 3] - b[a + 3] < QUANT_STEP));
        // random scenes
        let mut s = 0xC0DE_FA12_0000_0007u64;
        let mut rnd = |n: u64| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s % n
        };
        let (mut hidden, mut asked) = (0, 0);
        for scene in 0..30u64 {
            let mut src = Versioned::new(false, 94_000 + scene * 10);
            for _ in 0..(3 + rnd(5)) {
                let (a, b, c) = (rnd(30) as i32 - 10, rnd(30) as i32 - 10, 2 + rnd(24) as i32);
                let (w, h, kind) = (4 + rnd(24) as i32, 4 + rnd(24) as i32, rnd(3));
                for i in 0..w {
                    for j in 0..h {
                        if rnd(25) == 0 {
                            continue;
                        }
                        let (x, y, z, dirs) = match kind {
                            0 => (a + i, c, b + j, [2, 3]),
                            1 => (a + i, c + j, b, [4, 5]),
                            _ => (a, c + j, b + i, [0, 1]),
                        };
                        for d in dirs {
                            src.grid.face(d, x, y, z);
                        }
                    }
                }
            }
            for _ in 0..8 {
                let eye = [rnd(40) as f64 * 0.7 - 5.0, 8.0 + rnd(20) as f64, rnd(40) as f64 * 0.7 - 5.0];
                for _ in 0..12 {
                    let c = [rnd(500) as f64 * 0.1 - 15.0, rnd(240) as f64 * 0.1, rnd(500) as f64 * 0.1 - 15.0];
                    let r = [0.3 + rnd(10) as f64 * 0.1, 0.5 + rnd(15) as f64 * 0.1, 0.3 + rnd(10) as f64 * 0.1];
                    let b = [c[0] - r[0], c[1] - r[1], c[2] - r[2], c[0] + r[0], c[1] + r[1], c[2] + r[2]];
                    let q = Query::new(&src, eye).with_ent_cheap(true);
                    asked += 1;
                    if !q.mover_proof(b) {
                        continue;
                    }
                    hidden += 1;
                    for k in 0..40 {
                        let p = if k < 8 {
                            [b[(k & 1) * 3], b[1 + ((k >> 1) & 1) * 3], b[2 + ((k >> 2) & 1) * 3]]
                        } else {
                            [b[0] + (b[3] - b[0]) * rnd(1001) as f64 / 1000.0, b[1] + (b[4] - b[1]) * rnd(1001) as f64 / 1000.0, b[2] + (b[5] - b[2]) * rnd(1001) as f64 / 1000.0]
                        };
                        assert!(segment_blocked(&src.grid, eye, p), "scene {scene} eye {eye:?} box {b:?}: hidden by the proof, in view at {p:?}");
                    }
                }
            }
        }
        assert!(hidden >= 40, "{hidden} of {asked} hidden: the scenes prove nothing");
    }

    /// CULL-FARM: a frame makes at most [`EXACT_PER_FRAME`] exact proofs of mobs whose coarse box is not proven hidden; the other mobs are drawn.
    #[test]
    fn a_frame_makes_a_few_exact_proofs_of_mobs_whose_coarse_box_fails() {
        let src = Versioned::new(true, 95_000);
        let q = Query::new(&src, EYE).with_ent_cheap(true);
        // thirty mobs above the floor, each in a grid cell of its own: nothing is hidden, thirty coarse proofs and the capped exact ones
        let boxes: Vec<[f64; 6]> = (0..30).map(|k| bx(12.0 + k as f64, 15.0, 14.0, 0.75)).collect();
        assert!(boxes.iter().all(|&b| !q.mover_proof(b)));
        assert_eq!(q.proofs.get(), 30 + EXACT_PER_FRAME, "one coarse proof for each, the exact proof for the first {EXACT_PER_FRAME}");
    }

    /// The terrain of a [`Grid`] with no epoch and no versions (the fresh proof every ask).
    struct Plain<'a>(&'a Grid);

    impl Source for Plain<'_> {
        fn masks(&self, sx: i32, sy: i32, sz: i32) -> Option<&FaceMasks> {
            self.0.masks(sx, sy, sz)
        }
    }

    /// CULL-FARM: random terrain that is remeshed again and again (sections with other faces and sections with the same faces, now and then the window
    /// moving), a still eye: every kept verdict (block entities, the coarse boxes of mobs) is what a proof made now gives.
    #[test]
    fn kept_verdicts_equal_fresh_proofs_through_random_remeshes() {
        use mc_core::block_entity::BlockEntity;
        let chest = BlockEntity::Chest(Default::default());
        let mut s = 0xFA12_3456_789A_BCDEu64;
        let mut rnd = |n: u64| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s % n
        };
        let (mut hidden_be, mut hidden_ent, mut asked) = (0, 0, 0);
        for scene in 0..8u64 {
            let mut src = Versioned::new(false, 97_000 + scene * 1000);
            for _ in 0..4 {
                let (a, b, c) = (rnd(30) as i32 - 10, rnd(30) as i32 - 10, 2 + rnd(22) as i32);
                for i in 0..22 {
                    for j in 0..22 {
                        if rnd(25) != 0 {
                            src.grid.face(3, a + i, c, b + j);
                        }
                    }
                }
            }
            let eye = [rnd(40) as f64 * 0.7 - 5.0, 26.0 + rnd(6) as f64, rnd(40) as f64 * 0.7 - 5.0];
            let positions: Vec<(i32, i32, i32)> = (0..24).map(|_| (rnd(50) as i32 - 15, rnd(22) as i32, rnd(50) as i32 - 15)).collect();
            let boxes: Vec<[f64; 6]> = (0..24)
                .map(|_| {
                    let c = [rnd(500) as f64 * 0.1 - 15.0, rnd(220) as f64 * 0.1, rnd(500) as f64 * 0.1 - 15.0];
                    [c[0] - 0.5, c[1] - 0.5, c[2] - 0.5, c[0] + 0.5, c[1] + 0.9, c[2] + 0.5]
                })
                .collect();
            for frame in 0..40 {
                match rnd(5) {
                    // a section remeshed with other faces (gone, or a patch of floor in it) ...
                    0 | 1 => {
                        let key = (rnd(5) as i32 - 1, rnd(2) as i32, rnd(5) as i32 - 1);
                        if rnd(2) == 0 {
                            src.grid.0.remove(&key);
                        } else {
                            for dx in 0..8 {
                                for dz in 0..8 {
                                    src.grid.face(3, key.0 * 16 + 4 + dx, key.1 * 16 + 7, key.2 * 16 + 4 + dz);
                                }
                            }
                        }
                        src.remesh(key, true);
                    }
                    // ... or with the same faces
                    2 => src.remesh((rnd(5) as i32 - 1, rnd(2) as i32, rnd(5) as i32 - 1), false),
                    // the window moves
                    3 if rnd(4) == 0 => {
                        src.any.set(src.any.get() + 1);
                        src.win.set(src.win.get() + 1);
                    }
                    _ => {}
                }
                let kept = Query::new(&src, eye).with_be_cheap(true).with_ent_cheap(true);
                let plain = Plain(&src.grid);
                let fresh = Query::new(&plain, eye).with_be_cheap(true).with_ent_cheap(true);
                for &p in &positions {
                    let (k, f) = (kept.hides_block_entity(&chest, p), fresh.hides_block_entity(&chest, p));
                    assert_eq!(k, f, "scene {scene} frame {frame} chest {p:?}");
                    hidden_be += usize::from(k);
                    asked += 1;
                }
                for &b in &boxes {
                    let q = quantize_out(b, QUANT_STEP);
                    let (k, f) = (kept.entity_proof_with(q, QUANT_BUDGET), fresh.entity_proof_with(q, QUANT_BUDGET));
                    assert_eq!(k, f, "scene {scene} frame {frame} box {b:?}");
                    hidden_ent += usize::from(k);
                    asked += 1;
                }
            }
        }
        assert!(hidden_be >= 200 && hidden_ent >= 200, "{hidden_be} chests and {hidden_ent} boxes hidden of {asked} asked: the scenes prove little");
    }

    /// CULL-FARM: with the eye cell the verdicts are kept for every eye of the cell (a strafing, bobbing eye reads them), and a new cell is proven again.
    #[test]
    fn kept_verdicts_stand_for_every_eye_of_the_cell() {
        use mc_core::block_entity::BlockEntity;
        let chest = BlockEntity::Chest(Default::default());
        let (under, above) = ((12, 5, 14), (12, 15, 14));
        let src = Versioned::new(true, 98_000);
        let hides = |eye: [f64; 3], pos| Query::new(&src, eye).with_eye_cell(true).with_be_cheap(true).hides_block_entity(&chest, pos);
        assert!(hides([8.1, 20.2, 8.9], under) && !hides([8.1, 20.2, 8.9], above));
        let proven = src.lookups.get();
        assert!(proven > 0);
        for k in 0..10 {
            let eye = [8.1 + 0.08 * k as f64, 20.2 + 0.05 * k as f64, 8.9 - 0.08 * k as f64];
            assert!(hides(eye, under) && !hides(eye, above), "eye {eye:?}");
        }
        assert_eq!(src.lookups.get(), proven, "the same cell: read, not proven");
        assert!(hides([9.2, 20.2, 8.9], under));
        assert!(src.lookups.get() > proven, "another cell is proven");
        // a mob that moves a little under a strafing eye is read as well
        let ent = |eye: [f64; 3], b| Query::new(&src, eye).with_eye_cell(true).with_ent_cheap(true).mover_proof(b);
        assert!(ent([8.1, 20.2, 8.9], bx(12.3, 5.2, 14.4, 1.0)));
        let seen = src.lookups.get();
        assert!(ent([8.6, 20.4, 8.4], bx(12.31, 5.2, 14.39, 1.0)));
        assert_eq!(src.lookups.get(), seen);
    }

    /// CULL-FARM: whatever the proof from an eye cell hides, no eye of the cell sees: random terrain, cells and boxes, every box the cell proof hides is blocked
    /// for sampled points of the box from sampled eyes of the cell (the exact-eye proof is not the reference here: it proves less or more by its own heuristics);
    /// and the cell proof hides a good part of what the exact one hides.
    #[test]
    fn what_the_eye_cell_proof_hides_is_hidden_from_every_eye_of_the_cell() {
        let mut s = 0xE1E1_CE11_0000_0003u64;
        let mut rnd = |n: u64| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s % n
        };
        let (mut cell_hidden, mut exact_hidden, mut asked) = (0, 0, 0);
        for scene in 0..30u64 {
            let mut g = Grid::new();
            for _ in 0..(3 + rnd(5)) {
                let (a, b, c) = (rnd(30) as i32 - 10, rnd(30) as i32 - 10, 2 + rnd(24) as i32);
                let (w, h, kind) = (4 + rnd(24) as i32, 4 + rnd(24) as i32, rnd(3));
                for i in 0..w {
                    for j in 0..h {
                        if rnd(25) == 0 {
                            continue;
                        }
                        let (x, y, z, dirs) = match kind {
                            0 => (a + i, c, b + j, [2, 3]),
                            1 => (a + i, c + j, b, [4, 5]),
                            _ => (a, c + j, b + i, [0, 1]),
                        };
                        for d in dirs {
                            g.face(d, x, y, z);
                        }
                    }
                }
            }
            for _ in 0..8 {
                let eye = [rnd(40) as f64 * 0.7 - 5.0, 8.0 + rnd(20) as f64, rnd(40) as f64 * 0.7 - 5.0];
                for _ in 0..12 {
                    let c = [rnd(500) as f64 * 0.1 - 15.0, rnd(240) as f64 * 0.1, rnd(500) as f64 * 0.1 - 15.0];
                    let r = [0.3 + rnd(10) as f64 * 0.1, 0.5 + rnd(15) as f64 * 0.1, 0.3 + rnd(10) as f64 * 0.1];
                    let b = [c[0] - r[0], c[1] - r[1], c[2] - r[2], c[0] + r[0], c[1] + r[1], c[2] + r[2]];
                    let q = Query::new(&g, eye).with_eye_cell(true);
                    asked += 1;
                    exact_hidden += usize::from(Query::new(&g, eye).is_hidden(b));
                    if !q.is_hidden(b) {
                        continue;
                    }
                    cell_hidden += 1;
                    let cell_lo = eye.map(|v| (v / EYE_CELL).floor() * EYE_CELL);
                    for _ in 0..6 {
                        let e = [cell_lo[0] + EYE_CELL * rnd(1001) as f64 / 1000.0, cell_lo[1] + EYE_CELL * rnd(1001) as f64 / 1000.0, cell_lo[2] + EYE_CELL * rnd(1001) as f64 / 1000.0];
                        for k in 0..16 {
                            let p = if k < 8 {
                                [b[(k & 1) * 3], b[1 + ((k >> 1) & 1) * 3], b[2 + ((k >> 2) & 1) * 3]]
                            } else {
                                [b[0] + (b[3] - b[0]) * rnd(1001) as f64 / 1000.0, b[1] + (b[4] - b[1]) * rnd(1001) as f64 / 1000.0, b[2] + (b[5] - b[2]) * rnd(1001) as f64 / 1000.0]
                            };
                            assert!(segment_blocked(&g, e, p), "scene {scene} eye cell of {eye:?} box {b:?}: hidden by the cell proof, in view from {e:?} at {p:?}");
                        }
                    }
                }
            }
        }
        assert!(cell_hidden >= 30, "{cell_hidden} of {asked} hidden: the scenes prove nothing");
        assert!(cell_hidden * 2 >= exact_hidden, "the eye cell proof hides {cell_hidden}, the exact eye's {exact_hidden}: too little left");
    }

    /// CULL-FARM: the cell rule asks every section the box touches for its own part of the box (section-local cells, both ends inclusive), and the box is
    /// unreached only when none of them says reached.
    #[test]
    fn the_cell_rule_asks_each_section_for_its_part_of_the_box() {
        let asked = std::cell::RefCell::new(Vec::new());
        let b = [14.5, 3.2, -0.5, 17.5, 3.9, 0.5];
        assert!(bounds_unreached_cells(b, |k, lo, hi| {
            asked.borrow_mut().push((k, lo, hi));
            false
        }));
        let mut got = asked.into_inner();
        got.sort();
        assert_eq!(
            got,
            vec![
                ((0, 0, -1), [14, 3, 15], [15, 3, 15]),
                ((0, 0, 0), [14, 3, 0], [15, 3, 0]),
                ((1, 0, -1), [0, 3, 15], [1, 3, 15]),
                ((1, 0, 0), [0, 3, 0], [1, 3, 0]),
            ]
        );
        assert!(!bounds_unreached_cells(b, |k, _, _| k == (1, 0, 0)), "one section that may be reached is enough");
        assert!(!bounds_unreached_cells([f64::NAN, 0.0, 0.0, 1.0, 1.0, 1.0], |_, _, _| false));
        assert!(!bounds_unreached_cells([0.0, -20.0, 0.0, 1.0, -19.0, 1.0], |_, _, _| false), "below the world is never unreached");
    }

    const EYE: [f64; 3] = [8.5, 20.5, 8.5];

    fn bx(x: f64, y: f64, z: f64, r: f64) -> [f64; 6] {
        [x - r, y - r, z - r, x + r, y + r, z + r]
    }

    #[test]
    fn a_box_under_a_whole_floor_is_hidden_and_one_in_the_open_is_not() {
        let mut g = Grid::new();
        g.floor(10, -40..60, -40..60);
        let q = Query::new(&g, EYE);
        assert!(q.is_hidden(bx(12.0, 5.0, 14.0, 1.5)));
        assert!(!q.is_hidden(bx(12.0, 15.0, 14.0, 1.5)), "above the floor: in view");
        // beside the floor
        assert!(!q.is_hidden(bx(100.0, 5.0, 14.0, 1.5)));
    }

    #[test]
    fn a_hole_in_the_floor_shows_what_is_under_it() {
        let mut g = Grid::new();
        g.floor(10, -40..60, -40..60);
        // knock out the cell under the box's line of sight
        for key in [(0, 0, 0), (1, 0, 0), (0, 0, 1), (1, 0, 1)] {
            g.0.get_mut(&key).unwrap().bits[3] = None;
        }
        let q = Query::new(&g, EYE);
        assert!(!q.is_hidden(bx(12.0, 5.0, 14.0, 1.5)));
    }

    #[test]
    fn a_box_that_touches_the_plane_or_sits_in_front_of_it_is_not_hidden() {
        let mut g = Grid::new();
        g.floor(10, -40..60, -40..60);
        let q = Query::new(&g, EYE);
        // the plane y = 11 is the top of the cells at y = 10; a box reaching 11.0 is not wholly behind it
        assert!(!q.is_hidden([10.0, 8.0, 10.0, 14.0, 11.0, 14.0]));
        assert!(q.is_hidden([10.0, 8.0, 10.0, 14.0, 10.5, 14.0]));
    }

    #[test]
    fn terrain_at_two_depths_covers_a_box_after_a_split() {
        let mut g = Grid::new();
        // the near half of the footprint is covered at y 10, the far half at y 9 (a step)
        for x in -40..60 {
            for z in -40..60 {
                if x < 12 {
                    g.face(3, x, 10, z);
                } else {
                    g.face(3, x, 9, z);
                }
            }
        }
        let q = Query::new(&g, EYE);
        // (a thin box: its depth blurs the footprint little, the cut at the edge of the high part leaves two parts one plane covers each)
        assert!(q.is_hidden([9.0, 4.8, 8.0, 15.0, 5.2, 12.0]));
    }

    #[test]
    fn a_wall_hides_sideways_and_the_eye_side_matters() {
        let mut g = Grid::new();
        // a wall at x = 20 .. 21 (the -x faces of the cells at x = 20 face the eye at x < 20)
        for y in -10..40 {
            for z in -20..40 {
                g.face(0, 20, y, z);
            }
        }
        let q = Query::new(&g, EYE);
        assert!(q.is_hidden(bx(26.0, 20.5, 10.0, 1.5)));
        // the eye on the other side sees the back of the wall: not an occluder
        let q2 = Query::new(&g, [30.5, 20.5, 8.5]);
        assert!(!q2.is_hidden(bx(12.0, 20.5, 10.0, 1.5)), "a +x face is needed from this side");
    }

    #[test]
    fn a_render_region_seam_is_not_trusted() {
        let mut g = Grid::new();
        g.floor(10, 1010..1040, -40..60);
        let q = Query::new(&g, [1024.5, 20.5, 8.5]);
        assert!(!q.is_hidden(bx(1024.0, 5.0, 14.0, 1.5)), "the footprint spans x 1023 | 1024");
        let q = Query::new(&g, [1030.5, 20.5, 8.5]);
        assert!(q.is_hidden(bx(1030.0, 5.0, 14.0, 1.5)));
    }

    #[test]
    fn the_eye_inside_the_box_and_very_near_planes_are_never_hidden() {
        let mut g = Grid::new();
        g.floor(10, -40..60, -40..60);
        // the eye 0.3 above the floor plane: too close to trust
        let q = Query::new(&g, [8.5, 11.3, 8.5]);
        assert!(!q.is_hidden(bx(12.0, 5.0, 14.0, 1.5)));
        let q = Query::new(&g, EYE);
        assert!(!q.is_hidden(bx(8.5, 20.5, 8.5, 1.0)));
    }

    #[test]
    fn the_eye_comes_from_the_matrix() {
        // M = translate(0, 0, -5) * rotate: the eye is 5 behind the camera along the view's z
        let mut m = [0f32; 16];
        m[0] = 1.0;
        m[5] = 1.0;
        m[10] = 1.0;
        m[15] = 1.0;
        m[14] = -5.0;
        let e = eye_from_matrix(&m, (10.0, 20.0, 30.0)).unwrap();
        assert_eq!(e, [10.0, 20.0, 35.0]);
        // a 90 degree turn about y: rotated(0,0,-5) = (-5,0,0)?  M = [0 0 -1; 0 1 0; 1 0 0] (column-major), t = (0,0,-5): eye = -M^-1 t
        let mut r = [0f32; 16];
        r[2] = 1.0; // row 2, column 0
        r[5] = 1.0;
        r[8] = -1.0; // row 0, column 2
        r[15] = 1.0;
        r[14] = -5.0;
        let e = eye_from_matrix(&r, (0.0, 0.0, 0.0)).unwrap();
        assert!((e[0] - 5.0).abs() < 1e-9 && e[1].abs() < 1e-9 && e[2].abs() < 1e-9, "{e:?}");
    }

    #[test]
    fn switch_values_parse() {
        let d = cfg!(feature = "perf-layer");
        assert_eq!(parse(None, None), d);
        assert!(parse(Some("on"), None));
        assert!(!parse(Some("off"), Some("on")));
        assert!(parse(None, Some("1")));
        assert_eq!(parse(Some("maybe"), None), d);
    }

    fn entity(line: &str) -> mc_core::entity::Entity {
        use crate::scene_entities::{make, pin, Spec};
        let mut w = mc_core::world::World::new(true);
        for cx in 0..4 {
            for cz in 0..4 {
                w.insert_chunk(mc_core::chunk::Chunk::empty(cx, cz));
            }
        }
        let s = Spec::parse(1, line);
        let mut e = make(&mut w, &s);
        pin(&mut e, &s);
        e
    }

    #[test]
    fn only_the_mobs_drawn_from_model_parts_are_dried() {
        for line in [
            "pig 10 64 10",
            "zombie 10 64 10",
            "spider 10 64 10",
            "slime 10 64 10 size=2",
            "enderman 10 64 10 block=2",
            "bat 10 64 10",
            "horse 10 64 10",
            "wither 10 64 10",
            // (the name tag, the lead, the fire and the shadow are drawn by a dried mob as by any other)
            "pig 10 64 10 cname=Wilbur cnamevisible=1",
            "zombie 10 64 10 invisible=1",
        ] {
            assert!(entity_bounds(&entity(line), 0.5).is_some(), "{line} is dried when hidden");
        }
        for line in [
            "item 10 64 10 id=1 count=1", // not model parts
            "xporb 10 64 10 xp=3",
            "player 10 64 10", // skins, capes, the name tag
            "arrow 10 64 10",
            "painting 10 64 10",
            "tnt 10 64 10",
        ] {
            assert!(entity_bounds(&entity(line), 0.5).is_none(), "{line} is always drawn whole");
        }
    }

    #[test]
    fn the_bounds_hold_the_box_and_the_interpolated_box() {
        let pig = entity("pig 10 64 10");
        let b = entity_bounds(&pig, 0.5).unwrap();
        let s = pig.base().shape;
        assert!(b[0] < s.min_x && b[1] < s.min_y && b[2] < s.min_z && b[3] > s.max_x && b[4] > s.max_y && b[5] > s.max_z);
        // sideways more than up
        assert!(s.min_x - b[0] > b[4] - s.max_y);
        // a squid's tentacles hang below the box
        let squid = entity("squid 10 64 10");
        let sb = entity_bounds(&squid, 0.5).unwrap();
        assert!(squid.base().shape.min_y - sb[1] > 1.2);
    }

    /// A quad list for the scan: a vertex is `x y z u v` and 3 more words.
    fn quad_buffer(quads: &[[[f32; 5]; 4]]) -> TessBuffer {
        let mut data = Vec::new();
        for q in quads {
            for v in q {
                data.extend_from_slice(&[v[0].to_bits(), v[1].to_bits(), v[2].to_bits(), v[3].to_bits(), v[4].to_bits(), 0, 0, 0]);
            }
        }
        TessBuffer { data, vertex_count: quads.len() as i32 * 4, mode: GL_QUADS, textured: true, colored: false, has_brightness: false, has_normals: false }
    }

    fn opaque_everywhere() -> OpaqueMap {
        OpaqueMap { w: 4, h: 4, holes: vec![0; 25] }
    }

    #[test]
    fn the_scan_finds_whole_cell_faces_by_winding() {
        // the top face of the cell (3, 4, 5) as `face_quad(1, ...)` writes it, counter-clockwise seen from above
        let top = [[4.0, 5.0, 6.0, 0.1, 0.1], [4.0, 5.0, 5.0, 0.1, 0.2], [3.0, 5.0, 5.0, 0.2, 0.2], [3.0, 5.0, 6.0, 0.2, 0.1]];
        // the bottom face of the cell (7, 2, 1): the other winding
        let bottom = [[7.0, 2.0, 2.0, 0.1, 0.1], [7.0, 2.0, 1.0, 0.1, 0.2], [8.0, 2.0, 1.0, 0.2, 0.2], [8.0, 2.0, 2.0, 0.2, 0.1]];
        // a half-size quad does not count
        let half = [[1.0, 5.0, 1.0, 0.1, 0.1], [1.5, 5.0, 1.0, 0.1, 0.2], [1.5, 5.0, 2.0, 0.2, 0.2], [1.0, 5.0, 2.0, 0.2, 0.1]];
        let m = FaceMasks::scan(&quad_buffer(&[top, bottom, half]), &opaque_everywhere()).unwrap();
        assert!(m.get(3, 3, 4, 5), "+y face of the cell below the plane y = 5");
        assert!(!m.get(2, 3, 4, 5));
        assert!(m.get(2, 7, 2, 1), "-y face of the cell above the plane y = 2");
        assert!(!m.get(3, 7, 2, 1));
        assert!(!m.get(3, 1, 4, 1) && !m.get(2, 1, 5, 1) && !m.get(3, 1, 5, 1));
    }

    #[test]
    fn a_cut_out_texture_is_not_an_occluder() {
        let top = [[4.0, 5.0, 6.0, 0.1, 0.1], [4.0, 5.0, 5.0, 0.1, 0.2], [3.0, 5.0, 5.0, 0.2, 0.2], [3.0, 5.0, 6.0, 0.2, 0.1]];
        // a 4 x 4 atlas whose pixel (0, 0) is transparent: the rectangle (0.1 .. 0.2) x (0.1 .. 0.2) samples pixel (0, 0)
        let mut holes = vec![0u32; 25];
        for y in 1..5 {
            for x in 1..5 {
                holes[y * 5 + x] = 1;
            }
        }
        let map = OpaqueMap { w: 4, h: 4, holes };
        assert!(FaceMasks::scan(&quad_buffer(&[top]), &map).is_none());
    }

    // PERF-ENT-FARM

    #[test]
    fn only_mobs_whose_renderer_leaves_nothing_behind_may_be_skipped() {
        for line in ["zombie 10 64 10", "skeleton 10 64 10", "creeper 10 64 10", "spider 10 64 10", "pig 10 64 10", "sheep 10 64 10", "bat 10 64 10", "villager 10 64 10"] {
            assert!(skip_safe(&entity(line), None), "{line} may be skipped");
        }
        for line in [
            "enderman 10 64 10 block=2", // the renderer's shared Random
            "slime 10 64 10 size=2",     // leaves GL_NORMALIZE on
            "horse 10 64 10",            // keeps animation tracks
            "wither 10 64 10",           // the boss bar
            "player 10 64 10",
            "item 10 64 10 id=358 count=1", // a filled map
            "minecart 10 64 10 variant=1",  // a chest cart: its block
            "pig 10 64 10 cname=Wilbur", // a name that may show through walls
            "bat 10 64 10 roosting=1",   // leaves the wings' angle to the bats drawn after it (the occl_zoo screen)
        ] {
            assert!(!skip_safe(&entity(line), None), "{line} is never skipped");
        }
        for line in ["item 10 64 10 id=1 count=1", "item 10 64 10 id=263 count=5", "xporb 10 64 10 xp=3", "minecart 10 64 10"] {
            assert!(skip_safe(&entity(line), None), "{line} may be skipped");
        }
        let z = entity("zombie 10 64 10");
        let id = z.base().id;
        assert!(!skip_safe(&z, Some(id)), "the entity the view ray points at keeps its name tag");
        assert!(skip_safe(&z, Some(id + 1)));
        let with = |f: &dyn Fn(&mut mc_core::entity::PathMob)| {
            let mut e = entity("zombie 10 64 10");
            if let mc_core::entity::Entity::PathMob(m) = &mut e {
                f(m);
            }
            skip_safe(&e, None)
        };
        assert!(!with(&|m| m.living.leashed = true));
        assert!(!with(&|m| m.base.rider = Some(99)));
        assert!(!with(&|m| m.base.vehicle = Some(99)));
        assert!(!with(&|m| m.living.stuck_arrows = 2));
        assert!(!with(&|m| m.base.removed = true));
    }

    #[test]
    fn the_skip_bounds_hold_the_model_bounds_and_the_shadow_under_the_mob() {
        for line in ["zombie 10.3 64 10.7", "spider 10.5 64.5 10.5", "chicken 3.9 70 -4.2", "bat 10 64 10", "cow 0.2 63.9 -0.1"] {
            let e = entity(line);
            let (m, s) = (entity_bounds(&e, 0.5).unwrap(), skip_bounds(&e, 0.5).unwrap());
            for a in 0..3 {
                assert!(s[a] <= m[a] && s[a + 3] >= m[a + 3], "{line}: {s:?} holds {m:?}");
            }
            // every top face the shadow can darken: the cells round the position, from the floor of y + height / 2 - size up to y + height / 2
            let (size, _) = crate::entity_render::shadow_of(&e);
            if size > 0.0 {
                let p = crate::entity_render::position(&e, 0.5);
                let py = p.1 + e.base().height as f64 / 2.0;
                let size = size as f64;
                let (x0, x1) = ((p.0 - size).floor(), (p.0 + size).floor() + 1.0);
                let (z0, z1) = ((p.2 - size).floor(), (p.2 + size).floor() + 1.0);
                let (y0, y1) = ((py - size).floor(), py.floor() + 0.015625);
                assert!(s[0] <= x0 && s[3] >= x1 && s[2] <= z0 && s[5] >= z1 && s[1] <= y0 && s[4] >= y1, "{line}: the shadow in {s:?}");
            }
        }
    }

    #[test]
    fn a_hidden_mob_is_skipped_only_when_its_shadow_is_hidden_too() {
        let eye = [8.0, 80.0, 8.0];
        set_skip_suspended(false);
        if !skip_active() {
            // (a faithful build: nothing is skipped)
            assert_eq!(Query::new(&Walked(Grid::new(), vec![]), eye).with_rules(false, true).verdict(&entity("zombie 40.5 64 8.5"), 0.5, None), Verdict::Dry);
            return;
        }
        // a zombie on the floor of section y 4 (y 64), 32 blocks off: the walk reached only the eye's section; it is skipped
        let zombie = entity("zombie 40.5 64 8.5");
        let src = Walked(Grid::new(), vec![(0, 5, 0)]);
        let q = Query::new(&src, eye).with_rules(false, true);
        assert_eq!(q.verdict(&zombie, 0.5, None), Verdict::Skip);
        assert_eq!((q.skip_tested.get(), q.skipped.get(), q.graph_tested.get()), (1, 1, 0), "the model parts' rules did not run");
        // a spider whose model is in section y 4 and whose shadow falls on the floor of section y 3: with that section reached it is not skipped,
        // but its model parts are still hidden (drawn dry)
        let spider = entity("spider 40.5 64.9 8.5");
        let src = Walked(Grid::new(), vec![(0, 5, 0), (2, 3, 0)]);
        let q = Query::new(&src, eye).with_rules(false, true);
        assert_eq!(q.verdict(&spider, 0.5, None), Verdict::Dry);
        let src = Walked(Grid::new(), vec![(0, 5, 0)]);
        assert_eq!(Query::new(&src, eye).with_rules(false, true).verdict(&spider, 0.5, None), Verdict::Skip);
        // a kind that is never skipped is not judged for it: dried as before
        let q = Query::new(&src, eye).with_rules(false, true);
        assert_eq!(q.verdict(&entity("enderman 40.5 64 8.5 block=2"), 0.5, None), Verdict::Dry);
        assert_eq!(q.skip_tested.get(), 0);
        // the ray rule: a whole floor between the eye and the mob hides it and its shadow; with no rule on, nothing is hidden
        let mut g = Grid::new();
        g.floor(70, -40..80, -40..60);
        assert_eq!(Query::new(&g, eye).with_rules(true, false).verdict(&zombie, 0.5, None), Verdict::Skip);
        assert_eq!(Query::new(&g, eye).with_rules(false, false).verdict(&zombie, 0.5, None), Verdict::Draw);
        // in the open: drawn
        assert_eq!(Query::new(&Grid::new(), eye).with_rules(true, false).verdict(&zombie, 0.5, None), Verdict::Draw);
        // held back (the differential test): never skipped, dried instead
        set_skip_suspended(true);
        assert_eq!(Query::new(&g, eye).with_rules(true, false).verdict(&zombie, 0.5, None), Verdict::Dry);
        set_skip_suspended(false);
    }

    /// C4: item frames and paintings are skipped when hidden, except those whose item's renderer leaves state behind.
    #[test]
    fn hanging_entities_are_skip_safe_unless_their_item_leaves_state_behind() {
        for line in [
            "painting 10 64 10 dir=2 motive=Kebab",
            "painting 10 64 10 dir=1 motive=Fighters",
            "itemframe 10 64 10 dir=2",
            "itemframe 10 64 10 dir=3 id=1",
            "itemframe 10 64 10 dir=0 id=276 rot=1",
            "itemframe 10 64 10 dir=2 id=47 rot=2",
            "itemframe 10 64 10 dir=2 id=262 rot=3",
        ] {
            assert!(skip_safe(&entity(line), None), "{line} may be skipped");
            assert!(entity_bounds(&entity(line), 0.5).is_none(), "{line} is never drawn dry");
        }
        // a filled map, the translucent glass, an enchanted item: drawn
        for line in ["itemframe 10 64 10 dir=2 id=358", "itemframe 10 64 10 dir=2 id=201", "itemframe 10 64 10 dir=2 id=322 dmg=1"] {
            assert!(!skip_safe(&entity(line), None), "{line} is never skipped");
        }
        let mut burning = entity("itemframe 10 64 10 dir=2");
        if let mc_core::entity::Entity::Hanging(h) = &mut burning {
            h.base.on_fire_timer = 40;
        }
        assert!(!skip_safe(&burning, None));
        let mut gone = entity("painting 10 64 10 dir=2 motive=Kebab");
        if let mc_core::entity::Entity::Hanging(h) = &mut gone {
            h.base.removed = true;
        }
        assert!(!skip_safe(&gone, None) && skip_bounds(&gone, 0.5).is_none());
    }

    /// C4: the bounds hold the entity's box and what a frame draws: the cell's width and height round its middle (the renderer's origin), and in
    /// depth the wall plane out to 0.35 (the boards are a sixteenth thick, the item sits 0.05 off the wall and is at most 0.3 deep).
    #[test]
    fn the_hanging_bounds_hold_the_box_and_the_cell_of_a_frame() {
        for dir in 0..4 {
            for line in [format!("itemframe 10 64 10 dir={dir} id=1"), format!("painting 10 64 10 dir={dir} motive=Kebab"), format!("painting 10 64 10 dir={dir} motive=Skeleton")] {
                let e = entity(&line);
                let b = skip_bounds(&e, 0.5).expect("bounds");
                let s = e.base().shape;
                assert!(b[0] <= s.min_x && b[1] <= s.min_y && b[2] <= s.min_z && b[3] >= s.max_x && b[4] >= s.max_y && b[5] >= s.max_z, "{line}: {b:?} holds {s:?}");
                if let mc_core::entity::Entity::Hanging(h) = &e {
                    if matches!(h.kind, mc_core::entity::HangingKind::ItemFrame { .. }) {
                        // the cell the frame is drawn in (`ItemFrameRenderer`): the block it hangs on moved one step out
                        let (dx, dz) = ([0, -1, 0, 1][(h.dir & 3) as usize], [1, 0, -1, 0][(h.dir & 3) as usize]);
                        let c = [(h.block_x + dx) as f64 + 0.5, h.block_y as f64 + 0.5, (h.block_z + dz) as f64 + 0.5];
                        // the axis the frame stands on, and the wall's plane on it (half a block from the cell's middle, towards the block)
                        let (axis, sign) = if dx != 0 { (0, dx as f64) } else { (2, dz as f64) };
                        let wall = c[axis] - sign * 0.5;
                        for a in 0..3 {
                            let (lo, hi) = if a == axis { (wall.min(wall + sign * 0.35), wall.max(wall + sign * 0.35)) } else { (c[a] - 0.45, c[a] + 0.45) };
                            assert!(b[a] <= lo && b[a + 3] >= hi, "{line}: {b:?} holds [{lo}, {hi}] on axis {a}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_hidden_hanging_entity_is_skipped_and_never_drawn_dry() {
        let eye = [8.0, 80.0, 8.0];
        set_skip_suspended(false);
        let frame = entity("itemframe 40 64 8 dir=2 id=1");
        let mut g = Grid::new();
        g.floor(70, -40..80, -40..60);
        if skip_active() {
            assert_eq!(Query::new(&g, eye).with_rules(true, false).verdict(&frame, 0.5, None), Verdict::Skip);
            // a map in the frame keeps its draw
            let map = entity("itemframe 40 64 8 dir=2 id=358");
            assert_eq!(Query::new(&g, eye).with_rules(true, false).verdict(&map, 0.5, None), Verdict::Draw);
        }
        // in the open: drawn whole; held back by the differential test: drawn whole (a frame has no dry draw)
        assert_eq!(Query::new(&Grid::new(), eye).with_rules(true, false).verdict(&frame, 0.5, None), Verdict::Draw);
        set_skip_suspended(true);
        assert_eq!(Query::new(&g, eye).with_rules(true, false).verdict(&frame, 0.5, None), Verdict::Draw);
        set_skip_suspended(false);
    }

    #[test]
    fn a_crowded_section_is_proven_once_for_all_its_mobs() {
        let eye = [8.0, 80.0, 8.0];
        set_skip_suspended(false);
        if !skip_active() {
            return;
        }
        let mut g = Grid::new();
        g.floor(70, -40..120, -40..100);
        let mobs: Vec<_> = (0..12).map(|i| entity(&format!("zombie {} 64 {}", 33.5 + (i % 4) as f64 * 3.0, 34.5 + (i / 4) as f64 * 3.0))).collect();
        let q = Query::new(&g, eye).with_rules(true, false);
        q.group_entities(mobs.iter(), 0.5, None);
        for m in &mobs {
            assert_eq!(q.verdict(m, 0.5, None), Verdict::Skip);
        }
        // one proof answered for all of them: no model parts' proof ran
        assert_eq!((q.skipped.get(), q.tested.get()), (12, 0));
        // a lone mob of a section is proven alone; a box the group does not hold is too
        let lone = entity("zombie 90.5 64 70.5");
        assert_eq!(q.verdict(&lone, 0.5, None), Verdict::Skip);
        // in the open nothing is hidden, grouped or not
        let open = Grid::new();
        let q = Query::new(&open, eye).with_rules(true, false);
        q.group_entities(mobs.iter(), 0.5, None);
        assert!(mobs.iter().all(|m| q.verdict(m, 0.5, None) == Verdict::Draw));
    }

    #[test]
    fn the_skip_switch_parses() {
        let d = cfg!(feature = "perf-layer");
        assert_eq!(skip_parse(None), d);
        assert!(skip_parse(Some("on")) && !skip_parse(Some(" OFF ")));
        assert_eq!(skip_parse(Some("maybe")), d);
    }

    // -----------------------------------------------------------------------------------------------------------------
    // CULL-ASYNC: the proofs on the worker thread

    /// A source with a worker (`cull_async`): the faces of a [`Grid`] and their versions, mirrored to the worker the way the renderer does it.
    struct Asy {
        grid: Grid,
        any: Cell<u64>,
        win: Cell<u64>,
        ver: std::cell::RefCell<HashMap<(i32, i32, i32), u64>>,
        h: crate::cull_async::Handle,
    }

    impl Source for Asy {
        fn masks(&self, sx: i32, sy: i32, sz: i32) -> Option<&FaceMasks> {
            self.grid.masks(sx, sy, sz)
        }

        fn mask_epoch(&self) -> Option<u64> {
            Some(self.any.get())
        }

        fn window_epoch(&self) -> Option<u64> {
            Some(self.win.get())
        }

        fn section_version(&self, key: (i32, i32, i32)) -> Option<u64> {
            Some(self.ver.borrow().get(&key).copied().unwrap_or(0))
        }

        fn async_cull(&self) -> Option<&crate::cull_async::Handle> {
            Some(&self.h).filter(|h| h.is_active())
        }
    }

    const RECT: crate::cull_async::Rect = (-3, 3, -3, 3);

    impl Asy {
        /// A floor of top faces at y = 10 over the window (sections -3..=3 in x and z).
        fn new(floor: bool) -> Self {
            let mut grid = Grid::new();
            if floor {
                grid.floor(10, -48..64, -48..64);
            }
            let s = Asy { grid, any: Cell::new(1), win: Cell::new(1), ver: Default::default(), h: crate::cull_async::Handle::new() };
            s.h.activate();
            for (k, m) in &s.grid.0 {
                s.h.section(*k, Some(std::sync::Arc::new((**m).clone())), 0);
            }
            s.h.window(1, Some(RECT));
            s
        }

        /// What the renderer does when a section is remeshed with other faces (None: it has none).
        fn set_section(&mut self, key: (i32, i32, i32), m: Option<Box<FaceMasks>>) {
            self.any.set(self.any.get() + 1);
            let v = self.any.get();
            self.ver.borrow_mut().insert(key, v);
            let arc = m.map(std::sync::Arc::<FaceMasks>::from);
            match &arc {
                Some(a) => {
                    self.grid.0.insert(key, Box::new((**a).clone()));
                }
                None => {
                    self.grid.0.remove(&key);
                }
            }
            self.h.section(key, arc, v);
        }

        /// One frame's query (the Vulkan renderer's: the eye cell, both cheap options, the worker).
        fn query(&self, eye: [f64; 3]) -> Query<'_> {
            let q = Query::new(self, eye).with_eye_cell(true).with_be_cheap(true).with_ent_cheap(true).with_async();
            assert!(q.asy.is_some(), "the query has the worker");
            q
        }
    }

    /// Frames until `done` (a frame is a query that is dropped at its end, which sends what it asked for); false after 10 s.
    fn frames_until(mut done: impl FnMut() -> bool) -> bool {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while std::time::Instant::now() < end {
            if done() {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        false
    }

    /// CULL-ASYNC: a frame never proves: the first frame draws what it has no verdict for, the worker's verdict is read some frames later, and the answers are
    /// those of the proofs (a chest under the floor is hidden, one above it is not).
    #[test]
    fn the_worker_makes_the_proofs_and_a_later_frame_reads_them() {
        use mc_core::block_entity::BlockEntity;
        let chest = BlockEntity::Chest(Default::default());
        let (under, above) = ((12, 5, 14), (12, 15, 14));
        let src = Asy::new(true);
        let first = {
            let q = src.query(EYE);
            let r = (q.hides_block_entity(&chest, under), q.hides_block_entity(&chest, above));
            assert_eq!((q.proofs.get(), q.asy_ready.get(), q.asy_pending.get()), (0, 0, 2), "nothing ready, nothing proven here");
            r
        };
        assert_eq!(first, (false, false), "no verdict: drawn");
        let mut last = (false, false, 0);
        assert!(frames_until(|| {
            let q = src.query(EYE);
            last = (q.hides_block_entity(&chest, under), q.hides_block_entity(&chest, above), q.asy_ready.get());
            assert_eq!(q.proofs.get(), 0);
            last.2 == 2
        }));
        assert_eq!((last.0, last.1), (true, false));
        // (every eye of the cell reads the same verdicts)
        let q = src.query([8.9, 20.1, 8.2]);
        assert!(q.hides_block_entity(&chest, under) && !q.hides_block_entity(&chest, above));
        assert_eq!((q.asy_ready.get(), q.asy_pending.get()), (2, 0));
    }

    /// CULL-ASYNC: a verdict stands on the versions of the sections the proof read, as the kept ones do: a change there and the verdict is not used (the object is
    /// drawn) until the worker has proven it again; a section the proof never read leaves it alone; the window moving drops everything.
    #[test]
    fn a_verdict_is_used_only_while_the_sections_it_read_are_as_they_were() {
        use mc_core::block_entity::BlockEntity;
        let chest = BlockEntity::Chest(Default::default());
        let under = (12, 5, 14);
        let mut src = Asy::new(true);
        let hidden = |src: &Asy| {
            let q = src.query(EYE);
            (q.hides_block_entity(&chest, under), q.asy_ready.get())
        };
        assert!(frames_until(|| hidden(&src) == (true, 1)));
        // a far section remeshed: the verdict stands
        let mut far = FaceMasks::new();
        far.set(3, 1, 1, 1);
        src.set_section((3, 0, 3), Some(far));
        assert_eq!(hidden(&src), (true, 1));
        // the floor under the eye's line of sight goes: the old verdict must not be used, not even once
        src.set_section((0, 0, 0), None);
        assert_eq!(hidden(&src), (false, 0), "stale: drawn");
        assert!(frames_until(|| hidden(&src) == (false, 1)), "the worker proves it again: now in view");
        // the floor comes back
        let mut floor = Grid::new();
        floor.floor(10, 0..16, 0..16);
        src.set_section((0, 0, 0), floor.0.remove(&(0, 0, 0)));
        assert_eq!(hidden(&src), (false, 0));
        assert!(frames_until(|| hidden(&src) == (true, 1)));
        // the window moves: all verdicts go, the worker is told the new window
        src.any.set(src.any.get() + 1);
        src.win.set(src.win.get() + 1);
        src.h.window(src.win.get(), Some(RECT));
        assert_eq!(hidden(&src), (false, 0));
        assert!(frames_until(|| hidden(&src) == (true, 1)));
        // a window that holds nothing hides nothing
        src.win.set(src.win.get() + 1);
        src.h.window(src.win.get(), None);
        assert!(frames_until(|| hidden(&src) == (false, 1)));
    }

    /// CULL-ASYNC: whatever the worker answers is what a proof on this thread answers: random terrain and objects, every verdict that is ready is compared with the
    /// fresh proof (block entities: the same budget, so equal; mobs: the verdict of the coarse box is never more hidden than the full proof of the exact box).
    #[test]
    fn the_worker_answers_what_a_proof_here_answers() {
        use mc_core::block_entity::BlockEntity;
        let chest = BlockEntity::Chest(Default::default());
        let mut s = 0xC011_A51C_0FFE_E123u64;
        let mut rnd = |n: u64| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s % n
        };
        let (mut be_hidden, mut ent_hidden, mut compared) = (0, 0, 0);
        for scene in 0..12 {
            let mut src = Asy::new(false);
            for _ in 0..4 {
                let (a, b, c) = (rnd(30) as i32 - 10, rnd(30) as i32 - 10, 2 + rnd(22) as i32);
                let mut g = Grid::new();
                for i in 0..22 {
                    for j in 0..22 {
                        if rnd(25) != 0 {
                            g.face(3, a + i, c, b + j);
                        }
                    }
                }
                for (k, m) in g.0 {
                    let mut merged = src.grid.0.remove(&k).unwrap_or_else(FaceMasks::new);
                    for d in 0..6 {
                        if let Some(bits) = m.dir_bits(d) {
                            for i in 0..4096usize {
                                if bits[i >> 6] >> (i & 63) & 1 != 0 {
                                    merged.set(d, (i & 15) as i32, (i >> 8) as i32, ((i >> 4) & 15) as i32);
                                }
                            }
                        }
                    }
                    src.set_section(k, Some(merged));
                }
            }
            let eye = [rnd(40) as f64 * 0.7 - 5.0, 26.0 + rnd(6) as f64, rnd(40) as f64 * 0.7 - 5.0];
            let positions: Vec<(i32, i32, i32)> = (0..24).map(|_| (rnd(50) as i32 - 15, rnd(22) as i32, rnd(50) as i32 - 15)).collect();
            let boxes: Vec<[f64; 6]> = (0..24)
                .map(|_| {
                    let c = [rnd(500) as f64 * 0.1 - 15.0, rnd(220) as f64 * 0.1, rnd(500) as f64 * 0.1 - 15.0];
                    [c[0] - 0.5, c[1] - 0.5, c[2] - 0.5, c[0] + 0.5, c[1] + 0.9, c[2] + 0.5]
                })
                .collect();
            let plain = Plain(&src.grid);
            let fresh = Query::new(&plain, eye).with_eye_cell(true).with_be_cheap(true).with_ent_cheap(true);
            let full = Query::new(&plain, eye).with_eye_cell(true);
            let want = (positions.len() + boxes.len()) as u32;
            let mut ready = (0, 0);
            assert!(
                frames_until(|| {
                    let q = src.query(eye);
                    for &p in &positions {
                        q.hides_block_entity(&chest, p);
                    }
                    for &b in &boxes {
                        q.mover_proof(b);
                    }
                    ready = (q.asy_ready.get(), q.asy_pending.get());
                    // (the exact boxes of the movers whose coarse box is not hidden are the worker's budget's: a few may stay without)
                    q.asy_pending.get() <= EXACT_PER_FRAME && q.asy_ready.get() + EXACT_PER_FRAME >= want
                }),
                "scene {scene}: {ready:?}"
            );
            let q = src.query(eye);
            for &p in &positions {
                let (a, f) = (q.hides_block_entity(&chest, p), fresh.hides_block_entity(&chest, p));
                assert_eq!(a, f, "scene {scene} chest {p:?}");
                be_hidden += usize::from(a);
                compared += 1;
            }
            for &b in &boxes {
                if q.mover_proof(b) {
                    assert!(full.is_hidden(b), "scene {scene}: the box {b:?} is hidden by the worker's verdict but not by the full proof");
                    ent_hidden += 1;
                }
                compared += 1;
            }
            assert_eq!(q.proofs.get(), 0, "this thread proved nothing");
        }
        assert!(be_hidden >= 40 && ent_hidden >= 20, "{be_hidden} chests and {ent_hidden} boxes hidden of {compared}: the scenes prove little");
    }

    /// CULL-ASYNC: an eye that moves along an axis has the verdicts of the next cell ready (the worker proves the frame's objects for the cell ahead) when it gets there.
    #[test]
    fn the_cell_ahead_is_proven_while_the_eye_strafes() {
        use mc_core::block_entity::BlockEntity;
        let chest = BlockEntity::Chest(Default::default());
        let positions: Vec<(i32, i32, i32)> = (0..12).map(|i| (10 + i % 6, 5, 12 + i / 6)).collect();
        let src = Asy::new(true);
        let ask = |eye: [f64; 3]| {
            let q = src.query(eye);
            let n = positions.iter().filter(|&&p| q.hides_block_entity(&chest, p)).count();
            (n, q.asy_ready.get(), q.asy_pending.get())
        };
        assert!(frames_until(|| ask([8.1, 20.5, 8.5]).2 == 0));
        // strafing in +x inside the cell: each frame a new query with a growing x
        let mut x = 8.1;
        assert!(frames_until(|| {
            x = (x + 0.02_f64).min(8.9);
            ask([x, 20.5, 8.5]);
            src.h.ready_in([9, 20, 8]) >= positions.len()
        }));
        // the first frame in the next cell: everything is read, nothing is drawn for want of a verdict, nothing is proven here
        let q = src.query([9.05, 20.5, 8.5]);
        let hidden = positions.iter().filter(|&&p| q.hides_block_entity(&chest, p)).count();
        assert_eq!((q.asy_pending.get(), q.asy_ready.get(), q.proofs.get()), (0, positions.len() as u32, 0));
        assert_eq!(hidden, positions.len(), "every chest is under the floor");
    }
}
