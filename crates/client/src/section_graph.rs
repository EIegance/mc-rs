//! Exact visibility-graph culling of terrain sections (slice SOD-6, `docs/research/SODIUM_PLAN.md` 4.2; **not vanilla**, invisible by
//! construction). A section is left out of the terrain passes only when no straight line from the eye to any point of its geometry
//! gets there without first crossing a drawn, opaque, whole-cell quad that faces the eye. Such a section cannot win a single depth
//! test, so leaving its draws out changes no pixel; the game's `visible` flags, the F3 counts and the compile order stay as they are.
//!
//! # The rule a ray follows (all of it read from the meshes, nothing from a block table)
//! The world is the grid of unit cells. A straight segment from the eye passes from cell to cell through their shared faces. Crossing
//! from cell `a` into cell `b` is *blocked* when the drawn layer-0 list of `b`'s section has a quad on that face, covering the whole
//! face, with an opaque texture in every animation frame, whose front looks out of `b` (towards `a`): the segment hits that quad
//! from its front side, so everything behind it along the segment loses the depth test. These are exactly C1's `FaceMasks`
//! (`occlusion.rs`): `FaceMasks::get(dir, b)` with `dir` the direction from `b` to `a`. Every other crossing is open, whatever is in the
//! cells: stone with its faces culled against stone, a section that is not meshed or not drawn, a cut-out, a partial block. A segment
//! that is never blocked before a point *sees* it. This is why a block table is not needed (the plan's "wall cells"): stone that is
//! entered through a face nobody draws (an unmeshed neighbour, the eye inside a block) is open, as the GPU sees it.
//!
//! **Cracks at the section seams.** Every section is drawn through its own matrix (`ModelView * T(region - camera) * T(origin & 1023) *
//! T(-8) * S(1.000001) * T(8)` in `f32`, the original's chain that the Vulkan pass replays), so two quads of neighbouring sections that
//! meet at an edge on the sections' shared box face do not meet exactly: now and then a pixel centre falls into the sliver between them
//! and the pixel shows what lies behind (found by `MC_GFX_DIFF`: a cave floor seen through the ground). Inside a section all quads share
//! one matrix and their corners are integers, so their edges are shared exactly and the rasteriser leaves no gap. Hence a quad with
//! an edge (or all of it) on its section's box never blocks; only the other quads do.
//!
//! # Per section ([`SectionVis`], made when a section's lists are made)
//! The 4096 cells split into components: cells joined by crossings that are open both ways (air with air, stone with stone). Between
//! components the open one-way crossings (out of stone into air: the quad there looks into the air, the segment sees its back) are
//! edges, closed transitively (`reach`). For each component and section face, the cells of the component on that face (256 bits),
//! and per face the cells whose outward quad blocks an entry.
//!
//! # Per frame ([`walk`])
//! - **The start.** Every cell that the eye's box `eye +- radius` touches is a source; `radius` covers the near plane (a quad closer
//!   than it may be clipped and occlude nothing) with the frustum's corners and the model-view's scale. A crossing from a source cell
//!   into a cell outside the box is on a face outside the box, so it can block. The sections the box touches are flooded cell by cell
//!   (directed, from the sources).
//! - **Outwards only.** A segment is monotone on every axis: it moves `+x` only in sections whose x is at least the eye's section's,
//!   and `-x` only where it is at most that. The walk follows the same rule.
//! - **Cell exact at the section faces.** A section hands its neighbour the 256-bit set of its cells on their shared face that the
//!   walk reached; the neighbour enters the cells opposite them whose outward quad does not block, and so reaches their components.
//! - **Touched, not only entered.** A section is drawn when some reached cell lies on one of its faces (a blocked crossing hits the
//!   section's own quad), or the box touches it. A section whose geometry leaves its box (fire's flames, crops sunk by 1/16, a piston
//!   rod) is also drawn when one of the sections its geometry reaches into is.
//! - **The frustum.** A segment to a visible point lies inside the view frustum beyond the near plane, so the walk does not enter a
//!   section whose box (widened by a margin) is outside the frustum; the start box covers the part before the near plane.
//! - **What is drawn.** Only sections in the render window with a drawn layer-0 list can block (`Slot::vis`); a section without one is
//!   open everywhere. A section the game does not draw this frame (its `visible` flag is off) is outside the frustum (the flag is tested
//!   again every frame while it is off), so no visible segment passes through it and its quads need not exist.
//!
//! Left to measure: two quads meeting at an edge, one in front of the other by less than the depth buffer's resolution, can tie in
//! the depth test (a corner seen exactly edge-on); `MC_GFX_DIFF=section_graph` checks random cameras for such pixels.

use crate::occlusion::FaceMasks;
use render_gl::TessBuffer;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

/// 4096 cells, index `(y * 16 + z) * 16 + x` (as `FaceMasks`).
pub type Bits = [u64; 64];
/// The 256 cells of a section face: x faces `y * 16 + z`, y faces `z * 16 + x`, z faces `y * 16 + x`.
pub type Layer = [u64; 4];

const FULL: Layer = [!0; 4];
const NONE: Layer = [0; 4];

/// Components a section keeps apart (the rest of its cells form the last one: merging only adds crossings).
const MAX_COMPONENTS: usize = 64;

// ---------------------------------------------------------------------------------------------------------------------
// the switches

/// The graph is used by the renderer that runs (the options' `section_graph` with Vulkan, `section_graph_gl` with OpenGL).
static ENABLED: AtomicBool = AtomicBool::new(false);
/// The differential test draws a frame with the graph held back and one with it.
static SUSPENDED: AtomicBool = AtomicBool::new(false);
/// The sections' graph data is made (it stays made once wanted: a later switch-on then has data for every section meshed since).
static WANTED: AtomicBool = AtomicBool::new(false);

/// The faces on a section's box block too (SOD-6b: the vertices are seam-exact, `vk_watertight_seams`), and how often that switch changed.
static SEAMS_BLOCK: AtomicBool = AtomicBool::new(false);
static SEAMS_GEN: AtomicU64 = AtomicU64::new(0);

/// Sections with a drawn list looked at, and those left out, since the start (the differential test and the benchmark read them).
pub static TESTED: AtomicU64 = AtomicU64::new(0);
pub static CULLED: AtomicU64 = AtomicU64::new(0);

/// Switches the graph on or off for the renderer that runs (start-up and the in-game settings).
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
    if on {
        WANTED.store(true, Ordering::Relaxed);
    }
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Lets the faces with an edge on a section's box block (true: the renderer places the vertices seam-exact, so no crack can show what lies behind
/// them) or not (false: the original's per-section matrices, the exact rule). The sections' data made under the other rule must be made again:
/// see [`seams_generation`].
pub fn set_seams_block(on: bool) {
    if SEAMS_BLOCK.swap(on, Ordering::Relaxed) != on {
        SEAMS_GEN.fetch_add(1, Ordering::Relaxed);
    }
}

/// How many times the seam rule changed since the start (the owner of the sections' data makes it again when its copy of the number is old).
pub fn seams_generation() -> u64 {
    SEAMS_GEN.load(Ordering::Relaxed)
}

/// Whether the sections' graph data is made when their lists are.
pub fn wanted() -> bool {
    WANTED.load(Ordering::Relaxed)
}

/// Holds the graph back (true) or lets it work again; for the differential test only.
pub fn set_suspended(on: bool) {
    SUSPENDED.store(on, Ordering::Relaxed);
}

/// Whether the frame uses the graph.
pub fn active() -> bool {
    enabled() && !SUSPENDED.load(Ordering::Relaxed)
}

// ---------------------------------------------------------------------------------------------------------------------
// bit sets of the 4096 cells

const X0: u64 = 0x0001_0001_0001_0001;
const X15: u64 = 0x8000_8000_8000_8000;

#[inline]
fn shl(b: &Bits, k: u32) -> Bits {
    let mut out = [0u64; 64];
    if k >= 64 {
        let w = (k / 64) as usize;
        out[w..].copy_from_slice(&b[..64 - w]);
        return out;
    }
    out[0] = b[0] << k;
    for i in 1..64 {
        out[i] = b[i] << k | b[i - 1] >> (64 - k);
    }
    out
}

#[inline]
fn shr(b: &Bits, k: u32) -> Bits {
    let mut out = [0u64; 64];
    if k >= 64 {
        let w = (k / 64) as usize;
        out[..64 - w].copy_from_slice(&b[w..]);
        return out;
    }
    for i in 0..63 {
        out[i] = b[i] >> k | b[i + 1] << (64 - k);
    }
    out[63] = b[63] >> k;
    out
}

/// The cells whose coordinate on `axis` is 0 (`hi` false) or 15.
fn plane_mask(axis: usize, hi: bool) -> Bits {
    let mut m = [0u64; 64];
    for (w, slot) in m.iter_mut().enumerate() {
        *slot = match axis {
            0 => {
                if hi {
                    X15
                } else {
                    X0
                }
            }
            // z = (w * 4 + r) & 15 for the 4 rows r of word w
            2 => match (w % 4, hi) {
                (0, false) => 0xFFFF,
                (3, true) => 0xFFFF << 48,
                _ => 0,
            },
            _ => {
                if (!hi && w < 4) || (hi && w >= 60) {
                    !0
                } else {
                    0
                }
            }
        };
    }
    m
}

fn and(a: &Bits, b: &Bits) -> Bits {
    std::array::from_fn(|i| a[i] & b[i])
}

fn andn(a: &Bits, b: &Bits) -> Bits {
    std::array::from_fn(|i| a[i] & !b[i])
}

fn or_into(a: &mut Bits, b: &Bits) {
    for i in 0..64 {
        a[i] |= b[i];
    }
}

fn is_empty(a: &Bits) -> bool {
    a.iter().all(|&w| w == 0)
}

fn intersects(a: &Bits, b: &Bits) -> bool {
    a.iter().zip(b).any(|(x, y)| x & y != 0)
}

#[inline]
fn cell(x: i32, y: i32, z: i32) -> usize {
    ((y << 4 | z) << 4 | x) as usize
}

#[inline]
fn get(b: &Bits, i: usize) -> bool {
    b[i >> 6] >> (i & 63) & 1 != 0
}

#[inline]
fn set(b: &mut Bits, i: usize) {
    b[i >> 6] |= 1 << (i & 63);
}

/// The step of a face direction (`axis * 2 + positive`) in cell-index bits.
const STEP: [u32; 3] = [1, 256, 16];

/// The cell of layer index `l` on the face `dir`.
#[inline]
fn layer_cell(dir: usize, l: usize) -> usize {
    let (a, b) = ((l >> 4) as i32, (l & 15) as i32);
    let fixed = if dir & 1 == 1 { 15 } else { 0 };
    match dir >> 1 {
        0 => cell(fixed, a, b),
        1 => cell(b, fixed, a),
        _ => cell(b, a, fixed),
    }
}

/// The cells of `b` on the face `dir`, as a layer.
fn layer_of(b: &Bits, dir: usize) -> Layer {
    let mut out = NONE;
    for l in 0..256 {
        if get(b, layer_cell(dir, l)) {
            out[l >> 6] |= 1 << (l & 63);
        }
    }
    out
}

/// The cells of a layer on the face `dir`, as a cell set.
fn cells_of(layer: &Layer, dir: usize) -> Bits {
    let mut out = [0u64; 64];
    for l in 0..256 {
        if layer[l >> 6] >> (l & 63) & 1 != 0 {
            set(&mut out, layer_cell(dir, l));
        }
    }
    out
}

fn layer_any(l: &Layer) -> bool {
    l.iter().any(|&w| w != 0)
}

/// The quads of each direction as cell sets (none: no quad).
/// Whether the quads with an edge on a section's box are left out: always, but where the renderer places the vertices seam-exact
/// ([`set_seams_block`], the Vulkan renderer's `vk_watertight_seams`), and with `MC_SECTION_GRAPH_SEAMS=block` (a bench of what the graph would
/// leave out if the seams could not crack; that picture is not exact with the original's matrices).
pub fn seams_open() -> bool {
    static S: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let env_block = *S.get_or_init(|| std::env::var("MC_SECTION_GRAPH_SEAMS").is_ok_and(|v| v == "block"));
    !env_block && !SEAMS_BLOCK.load(Ordering::Relaxed)
}

/// The quads that block, per direction: the drawn whole-cell opaque quads, without those with an edge on the section's box when `seams` (the
/// cracks, see the module comment).
fn quads(m: Option<&FaceMasks>, seams: bool) -> [Bits; 6] {
    std::array::from_fn(|d| {
        let q = m.and_then(|m| m.dir_bits(d)).copied().unwrap_or([0; 64]);
        if seams {
            andn(&q, &seam_faces(d))
        } else {
            q
        }
    })
}

/// The cells whose face `d` has an edge (or all of it) on the section's box.
fn seam_faces(d: usize) -> Bits {
    let a = d >> 1;
    let mut m = plane_mask(a, d & 1 == 1);
    for other in 0..3 {
        if other != a {
            or_into(&mut m, &plane_mask(other, false));
            or_into(&mut m, &plane_mask(other, true));
        }
    }
    m
}

/// Per direction of motion (`axis * 2 + positive`): the cells that may be entered moving that way (the crossing into them is open).
fn entry_masks(q: &[Bits; 6]) -> [Bits; 6] {
    std::array::from_fn(|d| {
        let axis = d >> 1;
        // moving +axis into b from b - step: b's quad on its -axis face (direction `axis * 2`) looks back at the mover
        let blocking = if d & 1 == 1 { &q[axis * 2] } else { &q[axis * 2 + 1] };
        // (and b must have its neighbour inside the section)
        andn(&andn(&[!0; 64], blocking), &plane_mask(axis, d & 1 == 0))
    })
}

/// One step of motion in direction `d` from the cells `s`, kept to those the entry masks let in.
fn step(s: &Bits, d: usize, entry: &[Bits; 6]) -> Bits {
    let k = STEP[d >> 1];
    let moved = if d & 1 == 1 { shl(s, k) } else { shr(s, k) };
    and(&moved, &entry[d])
}

/// Every cell reachable from `seed` by open crossings inside the section.
fn flood(seed: &Bits, entry: &[Bits; 6]) -> Bits {
    let mut s = *seed;
    loop {
        let mut grown = s;
        for d in 0..6 {
            or_into(&mut grown, &step(&s, d, entry));
        }
        if grown == s {
            return s;
        }
        s = grown;
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// one section

/// What the walk needs of one section (see the module comment). Made from the quads of its drawn layer-0 list.
#[derive(Debug, PartialEq)]
pub struct SectionVis {
    /// Per component: the components it reaches (itself included).
    reach: Vec<u64>,
    /// Per component and face (`component * 6 + face`): its cells on that face.
    faces: Vec<Layer>,
    /// Per face: the cells whose quad on that face (looking out of the section) blocks an entry.
    blocked: [Layer; 6],
    /// Per component: its cells (CULL-FARM: which cells a walk that reached the component reached).
    comps: Vec<Bits>,
}

impl SectionVis {
    /// The open section: one component everywhere, nothing blocks.
    pub fn open() -> Self {
        Self { reach: vec![1], faces: vec![FULL; 6], blocked: [NONE; 6], comps: vec![[!0u64; 64]] }
    }

    /// Slice M0 (`MC_MEMSTAT`): the bytes of one `Arc<SectionVis>`, and of them the part `comps` holds: `(all, comps)`.
    pub fn heap_bytes(&self) -> (usize, usize) {
        let comps = self.comps.capacity() * 512;
        (16 + std::mem::size_of::<Self>() + self.reach.capacity() * 8 + self.faces.capacity() * std::mem::size_of::<Layer>() + comps, comps)
    }

    /// Slice M1: the same section without its `comps` (RD80-MEM-1): for a far section, whose cells no entity box is ever tested against.
    /// [`cells_of_components`](Self::cells_of_components) answers every cell for it, so the walk's reach of it stays the conservative "reached".
    pub fn without_comps(&self) -> Self {
        Self { reach: self.reach.clone(), faces: self.faces.clone(), blocked: self.blocked, comps: Vec::new() }
    }

    /// Slice M1: the `comps` were dropped ([`without_comps`](Self::without_comps)).
    pub fn is_stripped(&self) -> bool {
        self.comps.is_empty()
    }

    /// The cells of the components `mask` names.
    fn cells_of_components(&self, mask: u64) -> Bits {
        if self.comps.is_empty() && mask != 0 {
            // (dropped: every cell of a component the walk reached may have been reached)
            return [!0u64; 64];
        }
        let mut out = [0u64; 64];
        let mut bits = mask;
        while bits != 0 {
            let k = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            if let Some(c) = self.comps.get(k) {
                or_into(&mut out, c);
            }
        }
        out
    }

    /// Builds the components of a section from its drawn quads (None when it has none).
    pub fn build(m: Option<&FaceMasks>) -> Self {
        Self::build_with(m, seams_open())
    }

    /// [`build`](Self::build), with the quads on the section's box blocking too when `seams` is false (the tests of the walk's own logic).
    fn build_with(m: Option<&FaceMasks>, seams: bool) -> Self {
        let q = quads(m, seams);
        if q.iter().all(is_empty) {
            return Self::open();
        }
        let entry = entry_masks(&q);
        // crossings open both ways: moving +axis into b (entry[+]) and back out of b into b - step (entry[-] of b - step, i.e. shifted)
        let mutual: [Bits; 3] = std::array::from_fn(|axis| {
            let k = STEP[axis];
            let back = shl(&entry[axis * 2], k);
            and(&entry[axis * 2 + 1], &back)
        });
        let mut left = [!0u64; 64];
        let mut comps: Vec<Bits> = Vec::new();
        while !is_empty(&left) {
            let comp = if comps.len() == MAX_COMPONENTS - 1 {
                left
            } else {
                let first = left.iter().position(|&w| w != 0).unwrap();
                let mut c = [0u64; 64];
                c[first] = left[first] & left[first].wrapping_neg();
                loop {
                    let mut grown = c;
                    for (axis, mu) in mutual.iter().enumerate() {
                        let k = STEP[axis];
                        or_into(&mut grown, &and(&shl(&c, k), mu));
                        or_into(&mut grown, &shr(&and(&c, mu), k));
                    }
                    if grown == c {
                        break;
                    }
                    c = grown;
                }
                c
            };
            left = andn(&left, &comp);
            comps.push(comp);
        }
        let n = comps.len();
        let mut reach: Vec<u64> = (0..n).map(|i| 1u64 << i).collect();
        for (i, c) in comps.iter().enumerate() {
            let mut next = [0u64; 64];
            for d in 0..6 {
                or_into(&mut next, &step(c, d, &entry));
            }
            for (j, other) in comps.iter().enumerate() {
                if j != i && intersects(&next, other) {
                    reach[i] |= 1 << j;
                }
            }
        }
        loop {
            let mut changed = false;
            for i in 0..n {
                let mut r = reach[i];
                let mut bits = reach[i];
                while bits != 0 {
                    let j = bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    r |= reach[j];
                }
                if r != reach[i] {
                    reach[i] = r;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        let faces = comps.iter().flat_map(|c| (0..6).map(move |d| layer_of(c, d))).collect();
        let blocked = std::array::from_fn(|d| layer_of(&q[d], d));
        Self { reach, faces, blocked, comps }
    }

    #[cfg(test)]
    pub fn components(&self) -> usize {
        self.reach.len()
    }

    /// The components the cells of `entered` on face `dir` belong to, with all they reach.
    fn entered(&self, dir: usize, entered: &Layer) -> u64 {
        let mut r = 0u64;
        for k in 0..self.reach.len() {
            if r >> k & 1 == 0 {
                let f = &self.faces[k * 6 + dir];
                if (0..4).any(|i| f[i] & entered[i] != 0) {
                    r |= self.reach[k];
                }
            }
        }
        r
    }

    /// The cells on face `dir` of the components `comps`.
    fn out(&self, comps: u64, dir: usize) -> Layer {
        let mut l = NONE;
        let mut bits = comps;
        while bits != 0 {
            let k = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            let f = &self.faces[k * 6 + dir];
            for i in 0..4 {
                l[i] |= f[i];
            }
        }
        l
    }
}

/// Which sides of its box a section's geometry leaves (`axis * 2 + positive` bits): the vertex positions of both layers outside
/// `0 ..= 16` (section-local). A batch in a layout this does not read counts as leaving every side.
pub fn spill(layers: &[Option<&TessBuffer>]) -> u8 {
    let mut out = 0u8;
    for b in layers.iter().flatten() {
        if b.data.len() != b.vertex_count as usize * 8 {
            return 0x3F;
        }
        for v in b.data.as_chunks::<8>().0 {
            for (a, &w) in v[..3].iter().enumerate() {
                let p = f32::from_bits(w);
                if p.is_nan() {
                    return 0x3F;
                }
                if p < 0.0 {
                    out |= 1 << (a * 2);
                } else if p > 16.0 {
                    out |= 1 << (a * 2 + 1);
                }
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------------
// the walk

/// The section a [`walk`] may look at.
pub struct Section<'a> {
    /// Dense index for the walk's state (< `slots` of the walk).
    pub slot: usize,
    /// The section's components; None: it blocks nothing (no drawn list, no data).
    pub vis: Option<&'a SectionVis>,
}

/// The near plane's reach from the eye in world units, from the camera's matrices (column-major): the largest distance from the eye of a
/// point of the near rectangle, times the largest stretch the inverse model-view gives a length. None for a projection that is not a
/// perspective one, or a model-view without an inverse (the graph is then not used).
pub fn near_radius(proj: &[f32; 16], model: &[f32; 16]) -> Option<f64> {
    let p = |i: usize| proj[i] as f64;
    if p(3) != 0.0 || p(7) != 0.0 || p(11) != -1.0 || p(15) != 0.0 || p(0) == 0.0 || p(5) == 0.0 || p(10) == 1.0 {
        return None;
    }
    let near = p(14) / (p(10) - 1.0);
    if !(near.is_finite() && near > 0.0) {
        return None;
    }
    let tx = (1.0 + p(8).abs()) / p(0).abs();
    let ty = (1.0 + p(9).abs()) / p(5).abs();
    let r_eye = near * (1.0 + tx * tx + ty * ty).sqrt();
    // the inverse of the model-view's linear part; its Frobenius norm bounds the stretch of a length
    let m = |i: usize| model[i] as f64;
    let a = [[m(0), m(4), m(8)], [m(1), m(5), m(9)], [m(2), m(6), m(10)]];
    let det = a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1]) - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0]) + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0]);
    if !det.is_finite() || det.abs() < 1e-9 {
        return None;
    }
    let cof = [
        a[1][1] * a[2][2] - a[1][2] * a[2][1],
        a[0][2] * a[2][1] - a[0][1] * a[2][2],
        a[0][1] * a[1][2] - a[0][2] * a[1][1],
        a[1][2] * a[2][0] - a[1][0] * a[2][2],
        a[0][0] * a[2][2] - a[0][2] * a[2][0],
        a[0][2] * a[1][0] - a[0][0] * a[1][2],
        a[1][0] * a[2][1] - a[1][1] * a[2][0],
        a[0][1] * a[2][0] - a[0][0] * a[2][1],
        a[0][0] * a[1][1] - a[0][1] * a[1][0],
    ];
    let frob = cof.iter().map(|c| c * c).sum::<f64>().sqrt() / det.abs();
    let r = r_eye * frob * 1.01 + 0.01;
    r.is_finite().then_some(r)
}

/// The state of one walk, kept between frames to spare the allocations.
pub struct Walk {
    /// The quads with an edge on a section's box do not block (always, but in the tests of the walk's own logic).
    seams: bool,
    /// Per slot: the components reached, the ones already handed on, touched.
    reached: Vec<u64>,
    sent: Vec<u64>,
    touched: Vec<bool>,
    queued: Vec<bool>,
    enter: Vec<u8>,
    queue: std::collections::VecDeque<(i32, i32, i32)>,
    /// The start sections: key, reached cells, cells handed on.
    starts: Vec<((i32, i32, i32), Bits, Bits)>,
    /// Sections visited by the last walk (for the frame log).
    pub visited: u32,
    /// The last walk's source cells, sorted.
    pub sources: Vec<[i32; 3]>,
}

impl Default for Walk {
    fn default() -> Self {
        Self { seams: seams_open(), reached: Vec::new(), sent: Vec::new(), touched: Vec::new(), queued: Vec::new(), enter: Vec::new(), queue: Default::default(), starts: Vec::new(), visited: 0, sources: Vec::new() }
    }
}

impl Walk {
    /// Whether the last walk touched the slot.
    pub fn touched(&self, slot: usize) -> bool {
        self.touched.get(slot).copied().unwrap_or(false)
    }

    /// The walk from the eye: `lookup` gives a section of the render window (None: outside it, or above / below the world), `enter` whether
    /// the walk may go into a section (the frustum). Returns false (nothing touched) when the eye's own section is not in the window.
    /// `masks` gives the quads of a section with components (the start sections are flooded cell by cell from them).
    ///
    /// The sources: the cells that the box `eye +- core` touches (the near plane's reach, where nothing blocks), and the cells of the box
    /// `eye +- radius` that they reach by crossings open both ways inside that box (`sources`: a later eye whose near cells are all among them
    /// sees nothing more, see [`Done::holds`]). Rock beside an eye in a cave is not a source, so the walk does not see through it.
    #[allow(clippy::too_many_arguments)]
    pub fn run<'a>(
        &mut self,
        eye: [f64; 3],
        core: f64,
        radius: f64,
        slots: usize,
        lookup: impl Fn((i32, i32, i32)) -> Option<Section<'a>>,
        masks: impl Fn((i32, i32, i32)) -> Option<&'a FaceMasks>,
        enter: impl Fn((i32, i32, i32)) -> bool,
    ) -> bool {
        for v in [&mut self.reached, &mut self.sent] {
            v.clear();
            v.resize(slots, 0);
        }
        for v in [&mut self.touched, &mut self.queued] {
            v.clear();
            v.resize(slots, false);
        }
        // (whether the walk may go into a slot's section: 0 not asked yet, 1 yes, 2 no; the frustum test is asked once per section)
        self.enter.clear();
        self.enter.resize(slots, 0);
        self.queue.clear();
        self.starts.clear();
        self.sources.clear();
        self.visited = 0;
        if !eye.iter().all(|v| v.is_finite()) || !(radius.is_finite() && core.is_finite() && radius >= core && core >= 0.0) {
            return false;
        }
        let es = eye.map(|v| (v.floor() as i64 >> 4) as i32);
        if lookup((es[0], es[1], es[2])).is_none() {
            return false;
        }
        // the cells the eye's box touches (a closed box: a cell that only touches it counts)
        let lo = eye.map(|v| (v - radius).floor() as i32);
        let hi = eye.map(|v| (v + radius).floor() as i32);
        // (outwards from the box's sections: a segment from any eye in the box moves +x only where x is at least the box's lowest section's)
        let (slo, shi) = (lo.map(|v| v >> 4), hi.map(|v| v >> 4));
        // the sources: the core's cells, and the box's cells they reach by crossings open both ways
        let seams = self.seams;
        let blocks = |b: [i32; 3], dir: usize| -> bool {
            let k = (b[0] >> 4, b[1] >> 4, b[2] >> 4);
            if lookup(k).is_none_or(|s| s.vis.is_none()) {
                return false;
            }
            let l = [b[0] & 15, b[1] & 15, b[2] & 15];
            let a = dir >> 1;
            if seams && (l[a] == if dir & 1 == 1 { 15 } else { 0 } || (0..3).any(|o| o != a && (l[o] == 0 || l[o] == 15))) {
                return false;
            }
            masks(k).is_some_and(|m| m.get(dir, l[0], l[1], l[2]))
        };
        let (clo, chi) = (eye.map(|v| (v - core).floor() as i32), eye.map(|v| (v + core).floor() as i32));
        for x in clo[0]..=chi[0] {
            for y in clo[1]..=chi[1] {
                for z in clo[2]..=chi[2] {
                    self.sources.push([x, y, z]);
                }
            }
        }
        let mut next = 0;
        while next < self.sources.len() {
            let a = self.sources[next];
            next += 1;
            for d in 0..6 {
                let mut b = a;
                b[d >> 1] += if d & 1 == 1 { 1 } else { -1 };
                if (0..3).any(|i| b[i] < lo[i] || b[i] > hi[i]) || self.sources.contains(&b) {
                    continue;
                }
                // (moving `d` from a into b: b's quad that looks back at a; and back: a's quad that looks at b)
                if !blocks(b, d ^ 1) && !blocks(a, d) {
                    self.sources.push(b);
                }
            }
        }
        self.sources.sort_unstable();
        for sx in lo[0] >> 4..=hi[0] >> 4 {
            for sy in lo[1] >> 4..=hi[1] >> 4 {
                for sz in lo[2] >> 4..=hi[2] >> 4 {
                    let key = (sx, sy, sz);
                    let Some(sec) = lookup(key) else { continue };
                    let mut seed = [0u64; 64];
                    let o = [sx * 16, sy * 16, sz * 16];
                    for c in &self.sources {
                        if (0..3).all(|i| c[i] >> 4 == o[i] >> 4) {
                            set(&mut seed, cell(c[0] & 15, c[1] & 15, c[2] & 15));
                        }
                    }
                    if is_empty(&seed) {
                        continue;
                    }
                    let cells = match sec.vis {
                        Some(_) => flood(&seed, &entry_masks(&quads(masks(key), self.seams))),
                        None => [!0; 64],
                    };
                    self.touched[sec.slot] = true;
                    self.starts.push((key, cells, [0; 64]));
                    self.queued[sec.slot] = true;
                    self.queue.push_back(key);
                }
            }
        }
        while let Some(key) = self.queue.pop_front() {
            let Some(sec) = lookup(key) else { continue };
            self.queued[sec.slot] = false;
            self.visited += 1;
            let start = self.starts.iter().position(|s| s.0 == key);
            // what this section hands on, per face
            let mut out = [NONE; 6];
            match start {
                Some(i) => {
                    let (_, cells, sent) = &mut self.starts[i];
                    let new = andn(cells, sent);
                    *sent = *cells;
                    for (d, o) in out.iter_mut().enumerate() {
                        *o = layer_of(&new, d);
                    }
                }
                None => {
                    let new = self.reached[sec.slot] & !self.sent[sec.slot];
                    self.sent[sec.slot] |= new;
                    match sec.vis {
                        Some(v) => {
                            for (d, o) in out.iter_mut().enumerate() {
                                *o = v.out(new, d);
                            }
                        }
                        None => out = [FULL; 6],
                    }
                }
            }
            let k = [key.0, key.1, key.2];
            for (d, layer) in out.iter().enumerate() {
                let axis = d >> 1;
                // outwards only
                let ok = if d & 1 == 1 { k[axis] >= slo[axis] } else { k[axis] <= shi[axis] };
                if !ok || !layer_any(layer) {
                    continue;
                }
                let mut n = k;
                n[axis] += if d & 1 == 1 { 1 } else { -1 };
                let nkey = (n[0], n[1], n[2]);
                let face = d ^ 1;
                let Some(nsec) = lookup(nkey) else { continue };
                if !self.touched[nsec.slot] {
                    let e = &mut self.enter[nsec.slot];
                    if *e == 0 {
                        *e = if enter(nkey) { 1 } else { 2 };
                    }
                    if *e == 2 {
                        continue;
                    }
                }
                self.touched[nsec.slot] = true;
                let grew = if let Some(i) = self.starts.iter().position(|s| s.0 == nkey) {
                    let (_, cells, _) = &mut self.starts[i];
                    let blocked = nsec.vis.map_or(NONE, |v| v.blocked[face]);
                    let entered: Layer = std::array::from_fn(|w| layer[w] & !blocked[w]);
                    let seed = andn(&cells_of(&entered, face), cells);
                    if is_empty(&seed) {
                        false
                    } else {
                        let mut s = *cells;
                        or_into(&mut s, &seed);
                        *cells = match nsec.vis {
                            Some(_) => flood(&s, &entry_masks(&quads(masks(nkey), self.seams))),
                            None => [!0; 64],
                        };
                        true
                    }
                } else {
                    let add = match nsec.vis {
                        Some(v) => {
                            let entered: Layer = std::array::from_fn(|w| layer[w] & !v.blocked[face][w]);
                            v.entered(face, &entered)
                        }
                        None => 1,
                    };
                    let r = &mut self.reached[nsec.slot];
                    let grew = add & !*r != 0;
                    *r |= add;
                    grew
                };
                if grew && !self.queued[nsec.slot] {
                    self.queued[nsec.slot] = true;
                    self.queue.push_back(nkey);
                }
            }
        }
        true
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// the audit (RENDER-AUDIT)

/// Walks the segment from `a` to `b` cell by cell (exact in `f64`): whether it gets to the closed box `[lo, hi]` without a crossing outside the eye box
/// `[eye_lo, eye_hi]` being blocked (`quad(dir, x, y, z)`: the quad on face `dir` of the cell blocks, see [`Walk::run`]). The brute force of the
/// walk's tests, kept for the audit that checks the walk of a real world while it runs.
#[allow(clippy::too_many_arguments)]
pub fn segment_reaches(a: [f64; 3], b: [f64; 3], eye_lo: [f64; 3], eye_hi: [f64; 3], lo: [f64; 3], hi: [f64; 3], quad: &dyn Fn(usize, i32, i32, i32) -> bool) -> bool {
    let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let mut c = a.map(|v| v.floor() as i32);
    let mut t_max = [0f64; 3];
    let mut t_delta = [0f64; 3];
    let mut stp = [0i32; 3];
    for i in 0..3 {
        if d[i] > 0.0 {
            stp[i] = 1;
            t_max[i] = ((c[i] + 1) as f64 - a[i]) / d[i];
            t_delta[i] = 1.0 / d[i];
        } else if d[i] < 0.0 {
            stp[i] = -1;
            t_max[i] = (c[i] as f64 - a[i]) / d[i];
            t_delta[i] = -1.0 / d[i];
        } else {
            t_max[i] = f64::INFINITY;
            t_delta[i] = f64::INFINITY;
        }
    }
    let inside = |p: [f64; 3]| (0..3).all(|i| p[i] >= lo[i] && p[i] <= hi[i]);
    if inside(a) {
        return true;
    }
    // (a segment crosses at most this many cells: the audit never loops on a NaN)
    for _ in 0..4096 {
        let i = if t_max[0] <= t_max[1] && t_max[0] <= t_max[2] {
            0
        } else if t_max[1] <= t_max[2] {
            1
        } else {
            2
        };
        let t = t_max[i];
        if t.partial_cmp(&1.0) != Some(std::cmp::Ordering::Less) && t != 1.0 {
            return false;
        }
        let p = [a[0] + d[0] * t, a[1] + d[1] * t, a[2] + d[2] * t];
        if inside(p) {
            return true;
        }
        c[i] += stp[i];
        let dir = i * 2 + usize::from(stp[i] < 0);
        let in_eye_box = (0..3).all(|k| p[k] >= eye_lo[k] && p[k] <= eye_hi[k]);
        if !in_eye_box && quad(dir, c[0], c[1], c[2]) {
            return false;
        }
        t_max[i] += t_delta[i];
    }
    false
}

/// A point of the section `key`'s box (or of one of its faces, the side the eye is on) that a segment from the eye reaches without being blocked, found
/// among `rays` random points of each kind; `visible(p)` keeps the points the frame can see (a section left out may well be reached at points that
/// are outside the view). None: the section is rightly left out as far as these rays can tell. `state` is the xorshift state of the sampling.
pub fn audit_section(eye: [f64; 3], core: f64, key: (i32, i32, i32), rays: usize, state: &mut u64, visible: &dyn Fn([f64; 3]) -> bool, quad: &dyn Fn(usize, i32, i32, i32) -> bool) -> Option<[f64; 3]> {
    let mut next = || {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        (*state >> 11) as f64 / (1u64 << 53) as f64
    };
    let lo = [key.0 as f64 * 16.0, key.1 as f64 * 16.0, key.2 as f64 * 16.0];
    let hi = lo.map(|v| v + 16.0);
    let (eye_lo, eye_hi) = (eye.map(|v| v - core), eye.map(|v| v + core));
    for k in 0..rays * 2 {
        let mut p = [lo[0] + next() * 16.0, lo[1] + next() * 16.0, lo[2] + next() * 16.0];
        if k >= rays {
            // (the near side is what a segment meets first)
            let a = (next() * 3.0) as usize % 3;
            p[a] = if eye[a] < lo[a] { lo[a] } else { hi[a] };
        }
        if visible(p) && segment_reaches(eye, p, eye_lo, eye_hi, lo, hi, quad) {
            return Some(p);
        }
    }
    None
}

#[cfg(test)]
mod audit_tests {
    use super::*;

    #[test]
    fn a_wall_between_the_eye_and_a_section_hides_it_and_a_gap_does_not() {
        let eye = [2.5, 8.5, 8.5];
        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        let all = |_: [f64; 3]| true;
        // a wall of quads on the -x face of every cell of the plane x = 10: a segment moving +x into it is blocked
        let wall = |dir: usize, x: i32, _y: i32, _z: i32| dir == 0 && x == 10;
        assert_eq!(audit_section(eye, 0.5, (1, 0, 0), 24, &mut state, &all, &wall), None, "everything beyond the wall is hidden");
        let open = |_: usize, _: i32, _: i32, _: i32| false;
        assert!(audit_section(eye, 0.5, (1, 0, 0), 24, &mut state, &all, &open).is_some(), "no quads: the section is reached");
        // a hole in the wall: only the segments through it get by
        let holed = |dir: usize, x: i32, y: i32, z: i32| dir == 0 && x == 10 && !(y == 8 && z == 8);
        let found = audit_section(eye, 0.5, (1, 0, 0), 4000, &mut state, &all, &holed);
        assert!(found.is_some(), "the segments through the one open cell reach the section");
        // points the frame cannot see do not count
        assert_eq!(audit_section(eye, 0.5, (1, 0, 0), 24, &mut state, &|_| false, &open), None);
    }

    #[test]
    fn the_eye_box_is_not_blocked_and_a_section_holding_the_eye_is_reached() {
        let mut state = 7u64;
        let all = |_: [f64; 3]| true;
        // a quad right beside the eye (inside the eye box) blocks nothing
        let near = |dir: usize, x: i32, _y: i32, _z: i32| dir == 0 && x == 3;
        assert!(audit_section([2.9, 8.5, 8.5], 1.0, (0, 0, 0), 8, &mut state, &all, &near).is_some(), "the eye's own section");
        assert!(audit_section([2.5, 8.5, 8.5], 1.5, (1, 0, 0), 24, &mut state, &all, &near).is_some(), "the quad lies in the eye box");
        assert_eq!(audit_section([2.5, 8.5, 8.5], 0.3, (1, 0, 0), 24, &mut state, &all, &near), None, "outside a small eye box it blocks");
    }

    #[test]
    fn a_segment_that_never_comes_back_from_nan_ends() {
        let r = segment_reaches([f64::NAN; 3], [1.0; 3], [0.0; 3], [0.0; 3], [5.0; 3], [6.0; 3], &|_, _, _, _| false);
        assert!(!r);
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// the walk on a worker (the plan's "wide" form, made conservative)

/// The eye box's half size beyond the near plane's reach: a walk holds while the eye stays within this of where it was made from.
pub const EYE_MARGIN: f64 = 1.0;
/// The view cone's widening beyond the frustum's corners (radians): a walk holds while the view turns less than this.
pub const TURN_MARGIN: f64 = 10.0 * std::f64::consts::PI / 180.0;

/// The margins in use: [`EYE_MARGIN`] and [`TURN_MARGIN`], or `MC_SECTION_GRAPH_MARGINS=<blocks>,<degrees>` (benches).
pub fn margins() -> (f64, f64) {
    static M: std::sync::OnceLock<(f64, f64)> = std::sync::OnceLock::new();
    *M.get_or_init(|| {
        std::env::var("MC_SECTION_GRAPH_MARGINS")
            .ok()
            .and_then(|v| {
                let (a, b) = v.split_once(',')?;
                Some((a.trim().parse::<f64>().ok()?.max(0.0), b.trim().parse::<f64>().ok()?.max(0.0).to_radians()))
            })
            .unwrap_or((EYE_MARGIN, TURN_MARGIN))
    })
}

/// `MC_SECTION_GRAPH_SYNC=1` (benches): the walk on the main thread every frame.
pub fn sync_from_env() -> bool {
    std::env::var("MC_SECTION_GRAPH_SYNC").is_ok_and(|v| v == "1")
}

/// The view the walk is made for: the frustum's four corner rays turned [`TURN_MARGIN`] further from its axis, and the four planes through
/// the eye between neighbouring ones. The walk enters only what lies inside all four half-spaces; a frame may use the walk while its own
/// corner rays are inside them (the half-spaces' intersection being convex, the whole frustum then is). `all` when a widened corner is 89
/// degrees or more off the axis: then the walk is not limited by the view.
#[derive(Clone, Copy, Debug)]
pub struct Cone {
    corners: [[f64; 3]; 4],
    normals: [[f64; 3]; 4],
    all: bool,
}

fn norm(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(v: [f64; 3]) -> Option<[f64; 3]> {
    let n = norm(v);
    (n.is_finite() && n > 1e-12).then(|| v.map(|x| x / n))
}

impl Cone {
    const ALL: Cone = Cone { corners: [[0.0; 3]; 4], normals: [[0.0; 3]; 4], all: true };

    /// The view round the frustum's corner rays (`corner_dirs`' order: bottom left, bottom right, top left, top right), widened by `widen`.
    pub fn around(corners: &[[f64; 3]; 4], widen: f64) -> Cone {
        // (round the rectangle: bottom left, bottom right, top right, top left)
        let mut cyc = [[0f64; 3]; 4];
        for (k, i) in [0, 1, 3, 2].into_iter().enumerate() {
            let Some(c) = unit(corners[i]) else { return Cone::ALL };
            cyc[k] = c;
        }
        let Some(axis) = unit([0, 1, 2].map(|i| cyc.iter().map(|c| c[i]).sum::<f64>())) else { return Cone::ALL };
        let limit = 89f64.to_radians();
        let mut wide = [[0f64; 3]; 4];
        for (w, c) in wide.iter_mut().zip(&cyc) {
            let t = dot(*c, axis).clamp(-1.0, 1.0).acos() + widen;
            if t.is_nan() || t >= limit {
                return Cone::ALL;
            }
            let Some(perp) = unit([0, 1, 2].map(|i| c[i] - axis[i] * dot(*c, axis))) else { return Cone::ALL };
            *w = [0, 1, 2].map(|i| axis[i] * t.cos() + perp[i] * t.sin());
        }
        let mut normals = [[0f64; 3]; 4];
        for i in 0..4 {
            let Some(n) = unit(cross(wide[i], wide[(i + 1) % 4])) else { return Cone::ALL };
            normals[i] = if dot(n, axis) < 0.0 { n.map(|x| -x) } else { n };
        }
        Cone { corners: wide, normals, all: false }
    }

    /// Whether this view's widened corners all lie inside `outer` (then all of this view does).
    pub fn within(&self, outer: &Cone) -> bool {
        outer.all || (!self.all && self.corners.iter().all(|c| outer.holds(*c)))
    }

    /// Whether the direction `d` is inside all four half-spaces.
    pub fn holds(&self, d: [f64; 3]) -> bool {
        // (a margin of 1e-9 of the length: a corner the view was made from lies on two planes)
        self.all || self.normals.iter().all(|n| dot(*n, d) >= -1e-9 * norm(d))
    }

    /// Whether a ray inside the view from an eye within `margin` (on every axis) of `apex` can meet the box `[lo, hi]`.
    pub fn admits_box(&self, apex: [f64; 3], lo: [f64; 3], hi: [f64; 3], margin: f64) -> bool {
        self.all
            || self.normals.iter().all(|n| {
                let far: [f64; 3] = std::array::from_fn(|i| if n[i] >= 0.0 { hi[i] } else { lo[i] });
                dot(*n, [far[0] - apex[0], far[1] - apex[1], far[2] - apex[2]]) + margin * (n[0].abs() + n[1].abs() + n[2].abs()) >= 0.0
            })
    }
}

/// The directions of the frustum's four corner rays (world axes, from the eye), from the camera's matrices (column-major). None for matrices
/// without an inverse.
pub fn corner_dirs(proj: &[f32; 16], model: &[f32; 16]) -> Option<[[f64; 3]; 4]> {
    let f = |m: &[f32; 16]| -> crate::rod_fix::Mat { std::array::from_fn(|k| m[k] as f64) };
    let inv = crate::rod_fix::invert(&crate::rod_fix::mul(&f(proj), &f(model)))?;
    let at = |x: f64, y: f64, z: f64| -> Option<[f64; 3]> {
        let n = [x, y, z, 1.0];
        let v: [f64; 4] = std::array::from_fn(|r| (0..4).map(|k| inv[k * 4 + r] * n[k]).sum());
        (v[3].abs() > 1e-12).then(|| [v[0] / v[3], v[1] / v[3], v[2] / v[3]])
    };
    let mut out = [[0f64; 3]; 4];
    for (i, (x, y)) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)].into_iter().enumerate() {
        let (near, far) = (at(x, y, -1.0)?, at(x, y, 0.99)?);
        out[i] = [far[0] - near[0], far[1] - near[1], far[2] - near[2]];
        if !out[i].iter().all(|v| v.is_finite()) || norm(out[i]) == 0.0 {
            return None;
        }
    }
    Some(out)
}

/// What a walk needs, copied from the renderer: the window's slots (their sections' origins and components) and the quads of the sections the
/// eye box touches.
pub struct Job {
    /// The seam rule the sections' data was made under ([`seams_open`]).
    pub seams: bool,
    /// The renderer's count of changes when the job was made (see [`Done::seq`]).
    pub seq: u64,
    /// The window's layout number (a slot holds another section after the window moved).
    pub epoch: u64,
    /// The eye, its near plane's reach and the eye box's half size (the reach plus [`EYE_MARGIN`]).
    pub eye: [f64; 3],
    pub core: f64,
    pub radius: f64,
    pub cone: Cone,
    /// The camera the frame is drawn at and the window's size (slots `count_x * rows.1 * count_z`).
    pub count: (i32, i32),
    /// WG-D6: the lowest section index of a slot column and how many it has (vanilla 0 and 16).
    pub rows: (i32, i32),
    /// CPU-2: what changed in the window's slots since the last job (the worker keeps its own copy, see [`WindowMirror`]).
    pub window: WindowDelta,
    pub masks: Vec<((i32, i32, i32), FaceMasks)>,
}

/// Slots per chunk of [`VisTable`].
const VIS_CHUNK: usize = 1024;

/// The slots' graph data as a table in chunks of [`VIS_CHUNK`] behind `Arc`s: a finished walk keeps the table it was made from ([`Done::vis`]) for
/// as long as it is used, and the worker changes the next one in place except for the chunks the old one still holds (`Arc::make_mut`), so keeping
/// it costs one `Arc` per chunk and not one per slot.
#[derive(Clone, Default)]
pub struct VisTable {
    chunks: Vec<Arc<Vec<Option<Arc<SectionVis>>>>>,
}

impl VisTable {
    pub fn from_vec(v: Vec<Option<Arc<SectionVis>>>) -> VisTable {
        let mut chunks = Vec::with_capacity(v.len().div_ceil(VIS_CHUNK));
        let mut it = v.into_iter();
        loop {
            let c: Vec<_> = it.by_ref().take(VIS_CHUNK).collect();
            if c.is_empty() {
                break;
            }
            chunks.push(Arc::new(c));
        }
        VisTable { chunks }
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.chunks.iter().map(|c| c.len()).sum()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    /// The slot's section data (None past the end, like `Vec::get`).
    #[inline]
    pub fn get(&self, i: usize) -> Option<&Option<Arc<SectionVis>>> {
        self.chunks.get(i / VIS_CHUNK)?.get(i % VIS_CHUNK)
    }

    fn set(&mut self, i: usize, v: Option<Arc<SectionVis>>) {
        if let Some(c) = self.chunks.get_mut(i / VIS_CHUNK) {
            if let Some(slot) = Arc::make_mut(c).get_mut(i % VIS_CHUNK) {
                *slot = v;
            }
        }
    }
}

/// One slot's change: its index, origin and the section data a walk sees (None: no list in layer 0, or no data).
pub type SlotChange = (u32, (i32, i32, i32), Option<Arc<SectionVis>>);

/// What a job tells the worker about the window's slots: all of them (the first job, a new window, a new seam rule) or the ones that changed since
/// the job before.
pub enum WindowDelta {
    Full { origins: Vec<(i32, i32, i32)>, vis: Vec<Option<Arc<SectionVis>>> },
    Patch(Vec<SlotChange>),
}

/// The worker's copy of the window's slots.
#[derive(Default)]
pub struct WindowMirror {
    pub origins: Vec<(i32, i32, i32)>,
    pub vis: VisTable,
}

impl WindowMirror {
    pub fn apply(&mut self, d: WindowDelta) {
        match d {
            WindowDelta::Full { origins, vis } => {
                self.origins = origins;
                self.vis = VisTable::from_vec(vis);
            }
            WindowDelta::Patch(changes) => {
                for (i, origin, vis) in changes {
                    if let Some(o) = self.origins.get_mut(i as usize) {
                        *o = origin;
                        self.vis.set(i as usize, vis);
                    }
                }
            }
        }
    }
}

/// [`Done::touched_bits`]: the flags packed 64 to a word, the bits past the end set.
pub fn pack_touched(touched: &[bool]) -> Vec<u64> {
    let mut words: Vec<u64> = touched
        .chunks(64)
        .map(|c| {
            let mut w = !0u64;
            for (i, &t) in c.iter().enumerate() {
                w = w & !(1 << i) | u64::from(t) << i;
            }
            w
        })
        .collect();
    if touched.is_empty() {
        words.clear();
    }
    words
}

/// A finished walk.
pub struct Done {
    pub seq: u64,
    pub epoch: u64,
    pub eye: [f64; 3],
    pub radius: f64,
    pub cone: Cone,
    /// Per slot: touched (false for every slot when the eye's section was not in the window: then nothing is left out, see `ok`).
    pub touched: Vec<bool>,
    /// `touched` as a bitmap (bit `i % 64` of word `i / 64`); the bits past the last slot are set, as `touched.get(i).unwrap_or(true)` reads them.
    pub touched_bits: Vec<u64>,
    /// The source cells, sorted (see [`Walk::run`]).
    pub sources: Vec<[i32; 3]>,
    pub ok: bool,
    pub visited: u32,
    /// CULL-FARM: per slot the components the walk reached, the cells it reached in the start sections, and the sections' components it went by.
    pub reached: Vec<u64>,
    pub starts: Vec<((i32, i32, i32), Bits)>,
    pub vis: VisTable,
}

/// CULL-FARM: whether the walk may have reached a cell of the box `lo..=hi` (section-local cell coordinates) of a section: it touched the section and (for a start
/// section) reached one of the cells, or (else) reached a component that has one of them. `vis` None is the open section (everything).
pub fn cells_reached(touched: bool, start: Option<&Bits>, reached: u64, vis: Option<&SectionVis>, lo: [i32; 3], hi: [i32; 3]) -> bool {
    if !touched {
        return false;
    }
    let mut want = [0u64; 64];
    for y in lo[1].max(0)..=hi[1].min(15) {
        for z in lo[2].max(0)..=hi[2].min(15) {
            for x in lo[0].max(0)..=hi[0].min(15) {
                set(&mut want, cell(x, y, z));
            }
        }
    }
    if is_empty(&want) {
        return false;
    }
    if let Some(cells) = start {
        return intersects(cells, &want);
    }
    match vis {
        None => true,
        Some(v) => intersects(&v.cells_of_components(reached), &want),
    }
}

impl Done {
    /// Whether the walk holds for a frame: the same window, the cells the frame's near reach touches (`eye +- radius`) all sources of the walk,
    /// the eye in the walk's eye box, the frustum's corner rays inside its cone, and no section it touched changed since it was made in a way
    /// that can open a line of sight (`opened`: the renderer's changes as (count, slot)).
    pub fn holds(&self, epoch: u64, eye: [f64; 3], radius: f64, corners: &[[f64; 3]; 4], opened: &[(u64, usize)]) -> bool {
        let (lo, hi) = (eye.map(|v| (v - radius).floor() as i32), eye.map(|v| (v + radius).floor() as i32));
        let near_ok = (lo[0]..=hi[0]).all(|x| (lo[1]..=hi[1]).all(|y| (lo[2]..=hi[2]).all(|z| self.sources.binary_search(&[x, y, z]).is_ok())));
        self.ok
            && epoch == self.epoch
            && near_ok
            && (0..3).map(|i| (eye[i] - self.eye[i]).abs()).fold(0f64, f64::max) + radius <= self.radius
            && corners.iter().all(|c| self.cone.holds(*c))
            && !opened.iter().any(|&(s, i)| s >= self.seq && self.touched.get(i).copied().unwrap_or(true))
    }
}

/// Runs a job's walk (on the worker, or inline).
pub fn run_job(mut job: Job, mirror: &mut WindowMirror, walk: &mut Walk) -> Done {
    mirror.apply(std::mem::replace(&mut job.window, WindowDelta::Patch(Vec::new())));
    let (origins, vis) = (&mirror.origins, &mirror.vis);
    walk.seams = job.seams;
    let (cx, cz) = job.count;
    let (row0, rows) = job.rows;
    let slot_of = |k: (i32, i32, i32)| -> Option<usize> {
        let y = k.1.wrapping_sub(row0);
        if cx <= 0 || y < 0 || y >= rows {
            return None;
        }
        let i = ((k.2.rem_euclid(cz) * rows + y) * cx + k.0.rem_euclid(cx)) as usize;
        (origins.get(i) == Some(&(k.0.wrapping_mul(16), k.1 * 16, k.2.wrapping_mul(16)))).then_some(i)
    };
    // (a section's box widened by 2 blocks; an eye anywhere in the eye box)
    let ok = walk.run(
        job.eye,
        job.core,
        job.radius,
        origins.len(),
        |k| slot_of(k).map(|i| Section { slot: i, vis: vis.get(i).and_then(|v| v.as_deref()) }),
        |k| job.masks.iter().find(|m| m.0 == k).map(|m| &m.1),
        |k| {
            let lo = [k.0 as f64 * 16.0 - 2.0, k.1 as f64 * 16.0 - 2.0, k.2 as f64 * 16.0 - 2.0];
            job.cone.admits_box(job.eye, lo, lo.map(|v| v + 20.0), job.radius - job.core)
        },
    );
    let touched: Vec<bool> = (0..origins.len()).map(|i| ok && walk.touched(i)).collect();
    let touched_bits = pack_touched(&touched);
    let starts = walk.starts.iter().map(|s| (s.0, s.1)).collect();
    Done {
        seq: job.seq,
        epoch: job.epoch,
        eye: job.eye,
        radius: job.radius,
        cone: job.cone,
        touched,
        touched_bits,
        sources: walk.sources.clone(),
        ok,
        visited: walk.visited,
        reached: walk.reached.clone(),
        starts,
        vis: vis.clone(),
    }
}

/// The thread that walks (one job at a time).
pub struct Worker {
    tx: std::sync::mpsc::Sender<Job>,
    rx: std::sync::mpsc::Receiver<Done>,
    busy: bool,
}

impl Worker {
    pub fn new() -> Worker {
        let (tx, jobs) = std::sync::mpsc::channel::<Job>();
        let (done, rx) = std::sync::mpsc::channel::<Done>();
        std::thread::Builder::new()
            .name("section-graph".into())
            .spawn(move || {
                let mut walk = Walk::default();
                let mut mirror = WindowMirror::default();
                while let Ok(job) = jobs.recv() {
                    if done.send(run_job(job, &mut mirror, &mut walk)).is_err() {
                        break;
                    }
                }
            })
            .expect("the section graph's thread");
        Worker { tx, rx, busy: false }
    }

    pub fn busy(&self) -> bool {
        self.busy
    }

    pub fn send(&mut self, job: Job) {
        if self.tx.send(job).is_ok() {
            self.busy = true;
        }
    }

    /// The walk that finished, if one did.
    pub fn poll(&mut self) -> Option<Done> {
        let d = self.rx.try_recv().ok()?;
        self.busy = false;
        Some(d)
    }
}

/// The walk on the main thread, every frame (the differential test: each of its frames has another camera).
static SYNC: AtomicBool = AtomicBool::new(false);

pub fn set_sync(on: bool) {
    SYNC.store(on, Ordering::Relaxed);
}

pub fn sync() -> bool {
    SYNC.load(Ordering::Relaxed) || {
        static ENV: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ENV.get_or_init(sync_from_env)
    }
}

/// A section's graph data, as `WorldRenderer` keeps it per compiled section.
#[derive(Clone, Default)]
pub struct Entry {
    /// None: the section's layer-0 list blocks nothing that the graph knows of.
    pub vis: Option<Arc<SectionVis>>,
    /// [`spill`] of its layers.
    pub spill: u8,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// CPU-2: a table a finished walk kept does not change when the worker applies later deltas (the chunks are copied on write).
    #[test]
    fn a_kept_vis_table_is_a_snapshot() {
        let mut m = WindowMirror::default();
        let a = Arc::new(SectionVis::open());
        m.apply(WindowDelta::Full { origins: vec![(0, 0, 0); 3000], vis: vec![None; 3000] });
        let kept = m.vis.clone();
        m.apply(WindowDelta::Patch(vec![(5, (16, 0, 0), Some(a.clone())), (2500, (32, 0, 0), Some(a.clone()))]));
        assert!(kept.get(5).unwrap().is_none() && kept.get(2500).unwrap().is_none() && kept.len() == 3000);
        assert!(m.vis.get(5).unwrap().is_some() && m.vis.get(2500).unwrap().is_some() && m.vis.get(6).unwrap().is_none());
        assert_eq!((m.origins[5], m.origins[2500], m.origins[6]), ((16, 0, 0), (32, 0, 0), (0, 0, 0)));
        assert!(m.vis.get(3000).is_none());
    }

    /// A splitmix64 stream.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        }

        fn f(&mut self) -> f64 {
            (self.next() >> 11) as f64 / (1u64 << 53) as f64
        }

        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
    }

    /// RD80-MEM-1: a far section's `SectionVis` without `comps` keeps what the walk reads (reach, faces, blocked) and answers every cell of a reached component
    /// (a superset of the exact answer), nothing for no component; it holds less memory.
    #[test]
    fn a_vis_without_its_components_answers_conservatively() {
        // a wall of faces across the section splits it into two components
        let mut m = FaceMasks::empty();
        for z in 0..16 {
            for y in 0..16 {
                m.set_bit(1, 8, y, z); // +x faces of the cells x = 8: blocks crossings between x = 8 and x = 9
                m.set_bit(0, 9, y, z);
            }
        }
        let full = SectionVis::build_with(Some(&m), false);
        assert!(full.components() > 1, "the wall makes more than one component");
        let lean = full.without_comps();
        assert!(lean.is_stripped() && !full.is_stripped());
        assert_eq!(lean.reach, full.reach);
        assert_eq!(lean.faces, full.faces);
        assert_eq!(lean.blocked, full.blocked);
        assert!(lean.heap_bytes().0 < full.heap_bytes().0 && lean.heap_bytes().1 == 0 && full.heap_bytes().1 >= 2 * 512);
        let (lo, hi) = ([0, 0, 0], [0, 0, 0]);
        for reached in [0u64, 1, 2, 3] {
            let exact = cells_reached(true, None, reached, Some(&full), lo, hi);
            let lean_answer = cells_reached(true, None, reached, Some(&lean), lo, hi);
            assert!(lean_answer || !exact, "reached {reached}: the lean answer never says unreached where the exact one says reached");
        }
        assert!(!cells_reached(true, None, 0, Some(&lean), lo, hi), "no component reached: no cell");
        assert!(cells_reached(true, None, 1, Some(&lean), [15, 15, 15], [15, 15, 15]));
    }

    #[test]
    fn shifts_move_cells_by_their_step() {
        let mut b = [0u64; 64];
        set(&mut b, cell(3, 4, 5));
        assert!(get(&shl(&b, 1), cell(4, 4, 5)));
        assert!(get(&shl(&b, 16), cell(3, 4, 6)));
        assert!(get(&shl(&b, 256), cell(3, 5, 5)));
        assert!(get(&shr(&b, 1), cell(2, 4, 5)));
        assert!(get(&shr(&b, 16), cell(3, 4, 4)));
        assert!(get(&shr(&b, 256), cell(3, 3, 5)));
        for axis in 0..3usize {
            let coord = |x: i32, y: i32, z: i32| [x, y, z][axis];
            for hi in [false, true] {
                let m = plane_mask(axis, hi);
                for y in 0..16 {
                    for z in 0..16 {
                        for x in 0..16 {
                            assert_eq!(get(&m, cell(x, y, z)), coord(x, y, z) == if hi { 15 } else { 0 }, "axis {axis} hi {hi}");
                        }
                    }
                }
            }
        }
        for d in 0..6 {
            for l in 0..256 {
                let mut one = NONE;
                one[l >> 6] = 1 << (l & 63);
                assert_eq!(layer_of(&cells_of(&one, d), d), one);
            }
        }
    }

    // ---- a voxel world for the brute-force rays

    /// Sections `n x n x n` of cells: solid or not, and the quads a mesher would draw (a solid cell's face towards a cell that is not solid),
    /// with some of them left out (a face nobody draws, as next to an unmeshed section) and some sections not drawn at all.
    struct World {
        n: i32,
        solid: Vec<bool>,
        masks: std::collections::HashMap<(i32, i32, i32), Box<FaceMasks>>,
        vis: std::collections::HashMap<(i32, i32, i32), SectionVis>,
        /// The components with the quads on the sections' boxes blocking too.
        vis_closed: std::collections::HashMap<(i32, i32, i32), SectionVis>,
    }

    impl World {
        fn new(rng: &mut Rng, n: i32, fill: f64, missing: f64, undrawn: f64) -> World {
            let size = (n * 16) as usize;
            let mut solid = vec![false; size * size * size];
            // blobs of rock with caves
            for c in solid.iter_mut() {
                *c = rng.f() < fill;
            }
            // smooth twice so it has walls and tunnels, not noise
            for _ in 0..3 {
                let old = solid.clone();
                let at = |x: i32, y: i32, z: i32| -> bool {
                    if x < 0 || y < 0 || z < 0 || x >= size as i32 || y >= size as i32 || z >= size as i32 {
                        return true;
                    }
                    old[(x as usize * size + y as usize) * size + z as usize]
                };
                for x in 0..size as i32 {
                    for y in 0..size as i32 {
                        for z in 0..size as i32 {
                            let mut k = 0;
                            for dx in -1..=1 {
                                for dy in -1..=1 {
                                    for dz in -1..=1 {
                                        k += at(x + dx, y + dy, z + dz) as i32;
                                    }
                                }
                            }
                            solid[(x as usize * size + y as usize) * size + z as usize] = k >= 14;
                        }
                    }
                }
            }
            World::from_solid(rng, n, solid, missing, undrawn)
        }

        fn from_solid(rng: &mut Rng, n: i32, solid: Vec<bool>, missing: f64, undrawn: f64) -> World {
            let mut w = World { n, solid, masks: Default::default(), vis: Default::default(), vis_closed: Default::default() };
            let mut undrawn_set = std::collections::HashSet::new();
            for sx in 0..n {
                for sy in 0..n {
                    for sz in 0..n {
                        if rng.f() < undrawn {
                            undrawn_set.insert((sx, sy, sz));
                        }
                    }
                }
            }
            for sx in 0..n {
                for sy in 0..n {
                    for sz in 0..n {
                        if undrawn_set.contains(&(sx, sy, sz)) {
                            continue;
                        }
                        let mut m = FaceMasks::empty();
                        let mut any = false;
                        for y in 0..16 {
                            for z in 0..16 {
                                for x in 0..16 {
                                    let (gx, gy, gz) = (sx * 16 + x, sy * 16 + y, sz * 16 + z);
                                    if !w.solid_at(gx, gy, gz) {
                                        continue;
                                    }
                                    for d in 0..6 {
                                        let mut nb = [gx, gy, gz];
                                        nb[d >> 1] += if d & 1 == 1 { 1 } else { -1 };
                                        if !w.solid_at(nb[0], nb[1], nb[2]) && rng.f() >= missing {
                                            m.set_bit(d, x, y, z);
                                            any = true;
                                        }
                                    }
                                }
                            }
                        }
                        if any {
                            w.vis.insert((sx, sy, sz), SectionVis::build(Some(&m)));
                            w.vis_closed.insert((sx, sy, sz), SectionVis::build_with(Some(&m), false));
                            w.masks.insert((sx, sy, sz), m);
                        }
                    }
                }
            }
            w
        }

        fn solid_at(&self, x: i32, y: i32, z: i32) -> bool {
            let size = self.n * 16;
            if x < 0 || y < 0 || z < 0 || x >= size || y >= size || z >= size {
                return false;
            }
            self.solid[((x * size + y) * size + z) as usize]
        }

        /// Whether the quad on face `dir` of cell (x, y, z) is drawn and blocks (with `seams`, not one with an edge on its section's box).
        fn quad(&self, dir: usize, x: i32, y: i32, z: i32, seams: bool) -> bool {
            let key = (x >> 4, y >> 4, z >> 4);
            let (lx, ly, lz) = (x & 15, y & 15, z & 15);
            if seams {
                let l = [lx, ly, lz];
                let a = dir >> 1;
                let on_box = l[a] == if dir & 1 == 1 { 15 } else { 0 } || (0..3).any(|b| b != a && (l[b] == 0 || l[b] == 15));
                if on_box {
                    return false;
                }
            }
            self.masks.get(&key).is_some_and(|m| m.get(dir, lx, ly, lz))
        }

        fn walk(&self, eye: [f64; 3], radius: f64, seams: bool) -> Walk {
            let n = self.n;
            let mut w = Walk { seams, ..Walk::default() };
            let ok = w.run(
                eye,
                radius,
                radius,
                (n * n * n) as usize,
                |k| {
                    if k.0 < 0 || k.1 < 0 || k.2 < 0 || k.0 >= n || k.1 >= n || k.2 >= n {
                        return None;
                    }
                    let vis = if seams { self.vis.get(&k) } else { self.vis_closed.get(&k) };
                    Some(Section { slot: ((k.0 * n + k.1) * n + k.2) as usize, vis })
                },
                |k| self.masks.get(&k).map(|b| &**b),
                |_| true,
            );
            assert!(ok);
            w
        }

        /// Walks the segment from `a` to `b` cell by cell (exact in `f64`): whether a crossing outside the eye box is blocked before the
        /// segment reaches the closed box `[lo, hi]` of a section. Returns true when the box is reached unblocked.
        #[allow(clippy::too_many_arguments)]
        fn reaches(&self, a: [f64; 3], b: [f64; 3], eye_lo: [f64; 3], eye_hi: [f64; 3], lo: [f64; 3], hi: [f64; 3], seams: bool) -> bool {
            let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let mut c = a.map(|v| v.floor() as i32);
            let mut t_max = [0f64; 3];
            let mut t_delta = [0f64; 3];
            let mut stp = [0i32; 3];
            for i in 0..3 {
                if d[i] > 0.0 {
                    stp[i] = 1;
                    t_max[i] = ((c[i] + 1) as f64 - a[i]) / d[i];
                    t_delta[i] = 1.0 / d[i];
                } else if d[i] < 0.0 {
                    stp[i] = -1;
                    t_max[i] = (c[i] as f64 - a[i]) / d[i];
                    t_delta[i] = -1.0 / d[i];
                } else {
                    t_max[i] = f64::INFINITY;
                    t_delta[i] = f64::INFINITY;
                }
            }
            let inside = |p: [f64; 3]| (0..3).all(|i| p[i] >= lo[i] && p[i] <= hi[i]);
            if inside(a) {
                return true;
            }
            loop {
                let i = if t_max[0] <= t_max[1] && t_max[0] <= t_max[2] {
                    0
                } else if t_max[1] <= t_max[2] {
                    1
                } else {
                    2
                };
                let t = t_max[i];
                if t > 1.0 {
                    return false;
                }
                let p = [a[0] + d[0] * t, a[1] + d[1] * t, a[2] + d[2] * t];
                if inside(p) {
                    // (the crossing point is on the box: the segment got there; whether its quad blocks or not, the section is hit)
                    return true;
                }
                let from = c;
                c[i] += stp[i];
                // the face between `from` and `c`: blocked by c's quad that looks back towards `from`
                let dir = i * 2 + usize::from(stp[i] < 0);
                let in_eye_box = (0..3).all(|k| p[k] >= eye_lo[k] && p[k] <= eye_hi[k]);
                let _ = from;
                if !in_eye_box && self.quad(dir, c[0], c[1], c[2], seams) {
                    return false;
                }
                t_max[i] += t_delta[i];
            }
        }
    }

    /// Every section the walk leaves untouched is out of reach of every segment from the eye that the brute force tries: random points of
    /// its box and of its faces. (A segment that meets the box only at an edge or a corner from a diagonal neighbour is not tried: it
    /// passes between the quads of the neighbours round that edge, where the rasteriser gives the pixel to one of them.)
    fn check(w: &World, rng: &mut Rng, eye: [f64; 3], radius: f64, rays: usize, seams: bool) -> (usize, usize) {
        let walk = w.walk(eye, radius, seams);
        let n = w.n;
        let (eye_lo, eye_hi) = (eye.map(|v| v - radius), eye.map(|v| v + radius));
        let (mut culled, mut total) = (0, 0);
        for sx in 0..n {
            for sy in 0..n {
                for sz in 0..n {
                    total += 1;
                    let slot = ((sx * n + sy) * n + sz) as usize;
                    if walk.touched(slot) {
                        continue;
                    }
                    culled += 1;
                    let lo = [sx as f64 * 16.0, sy as f64 * 16.0, sz as f64 * 16.0];
                    let hi = lo.map(|v| v + 16.0);
                    let mut targets: Vec<[f64; 3]> = (0..rays).map(|_| [lo[0] + rng.f() * 16.0, lo[1] + rng.f() * 16.0, lo[2] + rng.f() * 16.0]).collect();
                    // points on the faces (the near side is what a segment meets first)
                    for _ in 0..rays {
                        let mut p = [lo[0] + rng.f() * 16.0, lo[1] + rng.f() * 16.0, lo[2] + rng.f() * 16.0];
                        let a = rng.below(3) as usize;
                        p[a] = if eye[a] < lo[a] { lo[a] } else { hi[a] };
                        targets.push(p);
                    }
                    for p in targets {
                        assert!(
                            !w.reaches(eye, p, eye_lo, eye_hi, lo, hi, seams),
                            "section ({sx}, {sy}, {sz}) left out but the segment from {eye:?} to {p:?} reaches it unblocked"
                        );
                    }
                }
            }
        }
        (culled, total)
    }

    /// Random cave worlds, random eyes (now and then inside rock: the x-ray view of a camera in a block), brute-force rays against the walk.
    fn brute_force(seams: bool) -> (usize, usize) {
        let mut rng = Rng(7);
        let (mut culled, mut total) = (0, 0);
        for round in 0..40 {
            // rock with caves; some faces not drawn; some sections not drawn at all (unmeshed, out of the frustum)
            let (fill, missing, undrawn) = match round % 4 {
                0 => (0.54, 0.0, 0.0),
                1 => (0.55, 0.002, 0.0),
                2 => (0.53, 0.0, 0.08),
                _ => (0.56, 0.01, 0.04),
            };
            let w = World::new(&mut rng, 4, fill, missing, undrawn);
            for _ in 0..6 {
                let mut eye = [0f64; 3];
                for _ in 0..200 {
                    eye = [8.0 + rng.f() * 48.0, 8.0 + rng.f() * 48.0, 8.0 + rng.f() * 48.0];
                    if !w.solid_at(eye[0].floor() as i32, eye[1].floor() as i32, eye[2].floor() as i32) || rng.f() < 0.02 {
                        break;
                    }
                }
                let radius = [0.0, 0.07, 0.3, 1.2][rng.below(4) as usize];
                let (c, t) = check(&w, &mut rng, eye, radius, 100, seams);
                culled += c;
                total += t;
            }
        }
        (culled, total)
    }

    #[test]
    fn brute_force_rays_never_reach_a_section_the_walk_leaves_out() {
        // the walk's own logic, with every drawn quad blocking (the test means something only if it leaves sections out)
        let (culled, total) = brute_force(false);
        assert!(culled * 10 > total, "{culled} of {total} sections left out");
        // the real rule: the quads on the sections' boxes do not block, for the walk and the rays alike
        brute_force(true);
    }

    /// The worker's walk: made for an eye box and a view cone (`run_job`'s gate), it must hold for any eye in the box looking along any ray in
    /// the cone (`Done::holds`).
    #[test]
    fn brute_force_rays_from_an_eye_box_inside_a_view_cone() {
        let mut rng = Rng(11);
        let (mut culled, mut total) = (0usize, 0usize);
        for round in 0..24 {
            let w = World::new(&mut rng, 4, [0.54, 0.55, 0.53][round % 3], 0.0, if round % 4 == 3 { 0.05 } else { 0.0 });
            for _ in 0..4 {
                let mut eye = [0f64; 3];
                for _ in 0..200 {
                    eye = [10.0 + rng.f() * 44.0, 10.0 + rng.f() * 44.0, 10.0 + rng.f() * 44.0];
                    if !w.solid_at(eye[0].floor() as i32, eye[1].floor() as i32, eye[2].floor() as i32) {
                        break;
                    }
                }
                // a view: a random axis, corners 40 degrees off it
                let axis = [rng.f() * 2.0 - 1.0, rng.f() * 2.0 - 1.0, rng.f() * 2.0 - 1.0];
                let a = norm(axis);
                let axis = axis.map(|v| v / a);
                let side = if axis[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] };
                let u = [axis[1] * side[2] - axis[2] * side[1], axis[2] * side[0] - axis[0] * side[2], axis[0] * side[1] - axis[1] * side[0]];
                let un = norm(u);
                let u = u.map(|v| v / un);
                let v = [axis[1] * u[2] - axis[2] * u[1], axis[2] * u[0] - axis[0] * u[2], axis[0] * u[1] - axis[1] * u[0]];
                let t = 40f64.to_radians().tan() / 2f64.sqrt();
                let corners: [[f64; 3]; 4] = std::array::from_fn(|k| {
                    let (su, sv) = ([-1.0, 1.0, -1.0, 1.0][k], [-1.0, -1.0, 1.0, 1.0][k]);
                    std::array::from_fn(|i| axis[i] + t * (su * u[i] + sv * v[i]))
                });
                let cone = Cone::around(&corners, TURN_MARGIN);
                let radius = 0.2 + EYE_MARGIN;
                let n = w.n;
                let mut walk = Walk::default();
                assert!(walk.run(
                    eye,
                    0.2,
                    radius,
                    (n * n * n) as usize,
                    |k| {
                        if k.0 < 0 || k.1 < 0 || k.2 < 0 || k.0 >= n || k.1 >= n || k.2 >= n {
                            return None;
                        }
                        Some(Section { slot: ((k.0 * n + k.1) * n + k.2) as usize, vis: w.vis.get(&k) })
                    },
                    |k| w.masks.get(&k).map(|b| &**b),
                    |k| {
                        let lo = [k.0 as f64 * 16.0 - 2.0, k.1 as f64 * 16.0 - 2.0, k.2 as f64 * 16.0 - 2.0];
                        cone.admits_box(eye, lo, lo.map(|v| v + 20.0), EYE_MARGIN)
                    },
                ));
                for sx in 0..n {
                    for sy in 0..n {
                        for sz in 0..n {
                            total += 1;
                            if walk.touched(((sx * n + sy) * n + sz) as usize) {
                                continue;
                            }
                            culled += 1;
                            let lo = [sx as f64 * 16.0, sy as f64 * 16.0, sz as f64 * 16.0];
                            let hi = lo.map(|v| v + 16.0);
                            for _ in 0..150 {
                                // an eye in the box whose near cells are all sources (else the walk does not hold for it)
                                let e: [f64; 3] = std::array::from_fn(|i| eye[i] + (rng.f() * 2.0 - 1.0) * EYE_MARGIN);
                                let near = 0.2;
                                let (nlo, nhi) = (e.map(|v| (v - near).floor() as i32), e.map(|v| (v + near).floor() as i32));
                                let held = (nlo[0]..=nhi[0]).all(|x| (nlo[1]..=nhi[1]).all(|y| (nlo[2]..=nhi[2]).all(|z| walk.sources.binary_search(&[x, y, z]).is_ok())));
                                if !held {
                                    continue;
                                }
                                let p = [lo[0] + rng.f() * 16.0, lo[1] + rng.f() * 16.0, lo[2] + rng.f() * 16.0];
                                let d = [p[0] - e[0], p[1] - e[1], p[2] - e[2]];
                                if !cone.holds(d) {
                                    continue;
                                }
                                assert!(
                                    !w.reaches(e, p, e.map(|x| x - near), e.map(|x| x + near), lo, hi, true),
                                    "section ({sx}, {sy}, {sz}) left out but the segment from {e:?} to {p:?} in the cone reaches it"
                                );
                            }
                        }
                    }
                }
            }
        }
        assert!(culled * 20 > total, "{culled} of {total} left out");
    }

    #[test]
    fn a_walk_holds_while_the_eye_and_the_view_stay_inside_and_nothing_it_touched_opened() {
        let corners = [[-0.5, -0.4, 1.0], [0.5, -0.4, 1.0], [-0.5, 0.4, 1.0], [0.5, 0.4, 1.0]];
        let cone = Cone::around(&corners, TURN_MARGIN);
        assert!(corners.iter().all(|c| cone.holds(*c)) && !cone.all);
        // (a 16:9 view is no circle: a ray off the top edge by twice the margin is outside, one as far off the side edge too)
        assert!(!cone.holds([0.0, 0.62, 1.0]) && cone.holds([0.0, 0.45, 1.0]));
        let sources: Vec<[i32; 3]> = (-2..=1).flat_map(|x| (-2..=1).flat_map(move |y| (-2..=1).map(move |z| [x, y, z]))).collect();
        let d = Done { seq: 5, epoch: 2, eye: [0.0, 0.0, 0.0], radius: 1.2, cone, touched: vec![true, false], touched_bits: vec![!2u64], sources, ok: true, visited: 0, reached: vec![], starts: vec![], vis: Default::default() };
        assert!(d.holds(2, [0.5, 0.0, -0.5], 0.2, &corners, &[]));
        // another window, an eye too far for its near reach, a view turned too far
        assert!(!d.holds(3, [0.0; 3], 0.2, &corners, &[]));
        assert!(!d.holds(2, [1.01, 0.0, 0.0], 0.2, &corners, &[]));
        let turned = corners.map(|c| [c[0] + 0.6, c[1], c[2]]);
        assert!(!d.holds(2, [0.0; 3], 0.2, &turned, &[]));
        // a section it touched lost quads since it was made: no longer; one it did not touch, or a change before it: still
        assert!(!d.holds(2, [0.0; 3], 0.2, &corners, &[(5, 0)]));
        assert!(d.holds(2, [0.0; 3], 0.2, &corners, &[(5, 1), (4, 0)]));
        // a narrower view turned a little is within; the walk's own is not within a narrower one
        assert!(Cone::around(&corners, 0.0).within(&cone) && !cone.within(&Cone::around(&corners, 0.0)));
        // a box the view's rays can meet, one behind, one far off to the side
        assert!(cone.admits_box([0.0; 3], [-1.0, -1.0, 49.0], [1.0, 1.0, 51.0], 0.0));
        assert!(!cone.admits_box([0.0; 3], [-1.0, -1.0, -51.0], [1.0, 1.0, -49.0], 0.0));
        assert!(!cone.admits_box([0.0; 3], [-61.0, -1.0, 9.0], [-59.0, 1.0, 11.0], 0.0));
        // (a box just behind the eye, which an eye moved back by the margin can see)
        assert!(cone.admits_box([0.0; 3], [-0.5, -0.5, -1.5], [0.5, 0.5, -0.6], 1.0));
    }

    #[test]
    fn rooms_inside_sections_hide_the_rest_and_seams_do_not() {
        // a hollow box of rock, walls 2 thick, in the middle of section (1, 1, 1): from inside nothing else can be seen
        let size = 64usize;
        let world = |lo: i32, hi: i32, hole: bool| {
            let mut solid = vec![false; size * size * size];
            for x in lo..=hi {
                for y in lo..=hi {
                    for z in lo..=hi {
                        let wall = [x, y, z].iter().any(|&v| v < lo + 2 || v > hi - 2);
                        let punched = hole && y == (lo + hi) / 2 && z == (lo + hi) / 2 && x > hi - 2;
                        solid[(x as usize * size + y as usize) * size + z as usize] = wall && !punched;
                    }
                }
            }
            World::from_solid(&mut Rng(1), 4, solid, 0.0, 0.0)
        };
        let touched = |w: &World, eye: [f64; 3]| -> usize {
            let walk = w.walk(eye, 0.1, true);
            (0..64).filter(|&i| walk.touched(i)).count()
        };
        let mid = [24.5, 24.5, 24.5];
        // walls at 19..20 and 27..28 (local 3..4 and 11..12): no quad of the room touches the section's box
        assert_eq!(touched(&world(19, 28, false), mid), 1, "only the room's section");
        // a hole in the wall: the far side is seen
        assert!(touched(&world(19, 28, true), mid) > 1);
        // the eye inside the wall: it sees through the rock (no quad faces it from inside)
        assert!(touched(&world(19, 28, false), [19.5, 24.5, 24.5]) > 1);
        // a room across section seams (walls at 12..13 and 34..35): the inner quads along the seams may crack, so it hides nothing
        let w = world(12, 35, false);
        assert_eq!(touched(&w, mid), 64);
        // (with every quad blocking, it would hide all but the 27 sections it spans)
        let walk = w.walk(mid, 0.1, false);
        assert_eq!((0..64).filter(|&i| walk.touched(i)).count(), 27);
    }

    /// CULL-FARM: a room sealed in rock inside the section the surface is in: the section is touched (the surface's quads are hit), the room's cells are not
    /// reached; a shaft from the room to the surface makes them reached, and a box in the open above the surface always is.
    #[test]
    fn a_sealed_room_in_a_touched_section_is_unreached_at_the_grain_of_cells() {
        let size = 64usize;
        let world = |shaft: bool| {
            let mut solid = vec![false; size * size * size];
            for x in 0..size {
                for y in 0..24 {
                    for z in 0..size {
                        solid[(x * size + y) * size + z] = true;
                    }
                }
            }
            // the room: x 26..30, y 17..21, z 26..30 (section (1, 1, 1), the surface's: y 16..31)
            for x in 26..=30 {
                for y in 17..=21 {
                    for z in 26..=30 {
                        solid[(x * size + y) * size + z] = false;
                    }
                }
            }
            if shaft {
                for y in 22..=23 {
                    solid[(28 * size + y) * size + 28] = false;
                }
            }
            World::from_solid(&mut Rng(1), 4, solid, 0.0, 0.0)
        };
        for seams in [true, false] {
            for shaft in [false, true] {
                let w = world(shaft);
                let n = 4;
                let walk = w.walk([24.5, 28.5, 24.5], 0.1, seams);
                let slot = |k: (i32, i32, i32)| ((k.0 * n + k.1) * n + k.2) as usize;
                let vis = if seams { &w.vis } else { &w.vis_closed };
                let key = (1, 1, 1);
                let reached = |lo: [i32; 3], hi: [i32; 3]| {
                    let start = walk.starts.iter().find(|s| s.0 == key).map(|s| &s.1);
                    cells_reached(walk.touched(slot(key)), start, walk.reached[slot(key)], vis.get(&key), lo, hi)
                };
                assert!(walk.touched(slot(key)), "the surface's section is touched (seams {seams}, shaft {shaft})");
                // the room (section-local cells 10..14, 1..5, 10..14, a margin round it)
                // (with the seams open the quads along the section's border columns do not block, the rays get into the rock there and the rock flows into the
                // room: nothing is hidden at this grain, and the rule is only as sound as the walk; with the seams closed, as the player's build has them, it is)
                if !seams {
                    assert_eq!(reached([9, 0, 9], [15, 6, 15]), shaft, "the room is reached only through the shaft");
                } else {
                    assert!(reached([9, 0, 9], [15, 6, 15]), "open seams leak into the rock");
                }
                // the air above the surface (local y 8..12) is reached
                assert!(reached([2, 8, 2], [4, 12, 4]));
            }
        }
    }

    #[test]
    fn components_split_air_from_rock_and_rock_flows_into_air() {
        let mut m = FaceMasks::empty();
        // a solid lower half (y < 8): its top faces (y = 7, +y) are drawn
        for z in 0..16 {
            for x in 0..16 {
                m.set_bit(3, x, 7, z);
            }
        }
        let v = SectionVis::build_with(Some(&m), false);
        assert_eq!(v.components(), 2);
        // the air (the component of the top face) does not reach the rock; the rock reaches the air
        let top = (0..2).find(|&k| layer_any(&v.faces[k * 6 + 3])).unwrap();
        let rock = 1 - top;
        assert_eq!(v.reach[top], 1 << top);
        assert_eq!(v.reach[rock], 0b11);
        assert!(!layer_any(&v.faces[top * 6 + 2]) && layer_any(&v.faces[rock * 6 + 2]));
        // entering from below reaches both; from above only the air
        assert_eq!(v.entered(2, &FULL), 0b11);
        assert_eq!(v.entered(3, &FULL), 1 << top);
    }

    #[test]
    fn spill_names_the_sides_a_mesh_leaves() {
        let mut t = render_gl::Tesselator::new();
        t.begin();
        for (x, y, z) in [(0.0, 0.0, 0.0), (16.0, 16.0, 16.0), (1.0, 17.4, 2.0), (3.0, -0.0625, 4.0)] {
            t.vertex_uv(x, y, z, 0.0, 0.0);
        }
        let b = t.take();
        assert_eq!(spill(&[Some(&b)]), 1 << 3 | 1 << 2);
        let mut t = render_gl::Tesselator::new();
        t.begin();
        for p in [(0.0, 0.0, 0.0), (16.0, 16.0, 16.0), (8.0, 8.0, 8.0), (0.0, 16.0, 0.0)] {
            t.vertex_uv(p.0, p.1, p.2, 0.0, 0.0);
        }
        assert_eq!(spill(&[Some(&t.take()), None]), 0);
    }

    #[test]
    fn the_near_radius_covers_the_corners_of_the_near_plane() {
        // gluPerspective(70, 16 / 9, 0.05, 256), identity model-view
        let (fov, aspect, n, f) = (70f32, 16.0f32 / 9.0, 0.05f32, 256f32);
        let t = 1.0 / (fov.to_radians() / 2.0).tan();
        let mut p = [0f32; 16];
        p[0] = t / aspect;
        p[5] = t;
        p[10] = (f + n) / (n - f);
        p[11] = -1.0;
        p[14] = 2.0 * f * n / (n - f);
        let mut m = [0f32; 16];
        for i in 0..4 {
            m[i * 5] = 1.0;
        }
        let r = near_radius(&p, &m).unwrap();
        let tan = (fov.to_radians() / 2.0).tan() as f64;
        let corner = 0.05 * (1.0 + tan * tan * (1.0 + (aspect as f64) * (aspect as f64))).sqrt();
        assert!(r >= corner && r < corner * 2.0 + 0.02, "{r} vs {corner}");
        // a model-view that shrinks lengths (the portal wobble) widens it
        m[0] = 0.25;
        assert!(near_radius(&p, &m).unwrap() > r * 1.5);
        // an orthographic projection: no graph
        let mut o = [0f32; 16];
        o[0] = 1.0;
        o[5] = 1.0;
        o[10] = -1.0;
        o[15] = 1.0;
        assert!(near_radius(&o, &m).is_none());
    }
}
