# LOD technology 7: the horizon field - spend only on land you can see (2026-11-15, read-only study, ~25 min)

Read: `U:/mcwt/reports/best-lod-tech.md` (T1-T6), `lod-v2-plan:docs/extensions/lod/V2-PLAN.md` (+ both answer rounds), headers of
`mc-lod/src/select.rs`, `mc-core/src/lod_seed.rs`, `lod_seed_src.rs`, `render-vk/shaders/{lod_hiz,lod_cull}.wgsl`, the fog lines of `lod.wgsl` and
LOOK-PLAN. Nothing was built or run: **every number is an estimate, every code block is an uncompiled design sketch.**

## Why this one
Candidates I weighed and dropped: *atmosphere / aerial perspective* (already planned: LOOK-PLAN T8, LK-7 (d), ATM-4, Smooth Skies);
*terrain-scale sun shadows* (the real chunks are vanilla-lit: it would open a new seam at the ring); *night emissive mips* (small);
*land beyond the disc* (tuning of the existing pyramid, not a technology).

Chosen: **T7, a conservative terrain-horizon visibility field on the CPU**, which orders all LOD work (refine, seed population, GPU mesher
dispatch, shading-brick residency) by what the camera can see or is about to see. Reasons:
- It is the user's round-2 idea, and it is the only item of the plan without a design.
- T1-T6 fix *how* the land looks once its data is there. What the user still feels after them is *when*: V2-7's exact population costs ~1.5 ms a
  chunk, T3's bricks have a budget, T2's mesher has a per-frame budget. From a ground-level eye a large part of the disc lies behind the next rise
  (my guess: 40-80 % of level-0/1 nodes at eye height on rolling land, 10-30 % from a peak; V2-0 can measure it). Everything spent there delays
  the land in view. T7 multiplies every other T instead of adding one more look feature.
- It is predictive. The existing LOD-G1 Hi-Z test (`lod_hiz.wgsl`, `seen` flags) knows what is occluded *this frame by what is drawn*; it cannot
  say what will appear when you crest the hill, and it knows nothing about land that has no section yet. The horizon field can, from heights alone.
- No shader, no format bump, picture identical once the queues are empty (a "lossless performance" feature: on, no settings row).

**Key rule: T7 never culls and never evicts. It only orders and defers.** Hidden land stays drawn at the pinned base (levels >= 3), so a wrong
"hidden" costs a coarse patch for a moment, never a hole. Drawing is still decided per frame by LOD-G1.

## Data
`HeightField`: a grid of 16-block cells (one chunk) over the LOD disc, two `i16` a cell (range covers -128..512):
- `lo` = a height every column of the cell is solid up to (the minimum of the opaque, non-leaf tops; water and leaves do not occlude);
- `hi` = a height nothing drawn in the cell exceeds (max top incl. water, leaves; seed cells without population: + 40 for trees to come).
- Unknown cell: `lo = MIN` (occludes nothing), `hi = MAX` (always counts as visible).
128 chunks: 257 x 257 cells = 264 KB. Sources, later ones override: (1) `Sampler::heights(4, x, z)` (level 4 = 16-block spacing, exists
today, heights only) for the whole disc on join / recentre, on a seed worker before any node job; (2) every section the store decodes (explored
chunks, populated seed, server data) reports (min, max) of its column tops per cell; a block change far away arrives the same way.

## Algorithm
1. **Erode** `lo` with a 5 x 5 min filter (2 cells, separable). Shrinking occluders by a radius makes a point test valid for every eye within
   that radius (occluder shrinking, Wonka et al. 2000, from memory). The 2 cells pay for two things: 1.43 cells of sampling slack (step 2) and a
   0.57-cell = 9-block eye hull. So one sweep is valid until the eye has moved 8 blocks: that is the re-plan trigger.
2. **Sweep** 512 azimuth sectors outwards in 16-block rings (128 rings at 128 chunks). Per sector keep the running maximum slope
   `h = max(h, (lo - eye_y_hi) / d)`; store `hz[s][k]` = the horizon in front of ring `k`. Each polar cell reads the eroded `lo` of the grid cell
   under its centre (the erosion covers the whole polar cell: at r = 128 cells a sector is 1.57 cells wide). Slopes use interval arithmetic so
   they only err low: far edge of the ring for an occluder above the eye, near edge below it; the eye height is an interval `[y - 2, y + 3]`
   (jump, stairs, third-person camera), occluders use the top of it, occludees the bottom.
3. **Classify** a node (footprint + its `hi`): take its nearest distance `d0`, the ring there, the sectors it spans (+-1), and its highest
   possible slope. `Seen` if that slope is above the horizon in any sector; `Near` if within `PRE = 0.03` (1.7 deg) under it (about to be seen:
   refined ahead, so cresting a hill shows finished land); else `Hidden`.
4. **GPU correction.** LOD-G1's `seen` flags are packed to bits and read back two frames late (2.5 KB at 20 k slots). A coarse node the GPU saw
   while T7 calls its area `Hidden` promotes that area to `Seen` for 5 s. This covers what a heightfield cannot know: arches, cave mouths,
   floating land, glass mountains. The GPU never demotes (its answer is for one camera and includes trees).
5. **Use.** Plan: a `Hidden` node's wanted level = `max(level_by_error, 3)` (the base). Queues (mesh, seed, brick, T2 dispatch) sort by
   `(class, gpu_seen, in_frustum, screen_error)`. When no `Seen` / `Near` job waits, `Hidden` ones run in distance order (by Q1), so a quiet
   minute fills everything. A node that was refined and becomes hidden is not dropped: D1's LRU rules apply unchanged.

**Invariant (the test's assert):** a node that any eye position in the hull can see over the heightfield is never `Hidden`.
Proof sketch: along a ray, every crossed cell holds terrain >= its true `lo` >= the eroded sample at a distance inside the ring, so the stored slope
is <= the true blocking slope; the node's slope is an upper bound; the horizon of the nearest ring is <= that of farther rings (prefix max).

**Edge cases**
- Rings 0-1 never occlude (`SKIP_R`): the eye's own cell, walls and builds next to the player; nodes there are always `Seen`.
- Underground (eye below the surface of its cell): classify with the eye lifted to `hi + 2` of its cell, i.e. "as if standing above". Otherwise
  everything is hidden while mining and the whole view pops on surfacing. (Q2.)
- Fast vertical motion (creative flight, pillars): re-sweep on |dy| > 2; at 0.5 ms a sweep even 10 blocks/s is 5 sweeps/s on a worker.
- Zoom changes nothing here (visibility does not depend on FOV): the zoom cone of V2-3 is simply intersected with `Seen | Near`.
- Hysteresis: `Seen` holds for 5 s after the last positive test (walking along a ridge must not thrash the queues).
- The End, and custom worlds whose config has floating land: off (`classify` returns `Seen`); the Nether has no LOD. The Deep needs nothing
  special: negative slopes are handled, and its dust is not touched.
- Unpopulated seed land: the +40 on `hi` keeps a forest behind a low rise visible before its trees exist.
- Water: the far shore over open sea is never hidden (`lo` of sea cells is the sea floor, below the eye).

## Code (sketch)
```rust
// crates/mc-lod/src/horizon.rs - pure, no GPU, no clock
pub const CELL: f32 = 16.0;   // blocks a cell and a ring
pub const AZ: usize = 512;    // sectors
pub const ERODE: i32 = 2;     // cells: 1.43 sampling slack + 0.57 (9 blocks) eye hull
pub const SKIP_R: usize = 2;  // rings that never occlude
pub const PRE: f32 = 0.03;    // slope band under the horizon = "about to be seen"
pub const EYE_DOWN: f32 = 2.0;
pub const EYE_UP: f32 = 3.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub enum Vis { Seen, Near, Hidden }

/// (2r+1)^2 cells; cell (0, 0) holds the eye. `lo` MIN = unknown (no occluder), `hi` MAX = unknown (always seen).
pub struct HeightField { pub r: i32, pub lo: Vec<i16>, pub hi: Vec<i16> }

impl HeightField {
    fn w(&self) -> i32 { 2 * self.r + 1 }
    fn at(&self, x: i32, z: i32) -> usize { ((z + self.r) * self.w() + x + self.r) as usize }
    /// Separable min filter of radius ERODE; cells outside the field count as unknown, so occluders only ever shrink.
    fn eroded(&self) -> Vec<i16> {
        let pass = |src: &[i16], dx: i32, dz: i32| -> Vec<i16> {
            let mut out = vec![i16::MIN; src.len()];
            for z in -self.r..=self.r { for x in -self.r..=self.r {
                let mut m = i16::MAX;
                for k in -ERODE..=ERODE {
                    let (px, pz) = (x + k * dx, z + k * dz);
                    m = m.min(if px.abs() > self.r || pz.abs() > self.r { i16::MIN } else { src[self.at(px, pz)] });
                }
                out[self.at(x, z)] = m;
            } }
            out
        };
        pass(&pass(&self.lo, 1, 0), 0, 1)
    }
}

pub struct Horizon { n: usize, eye: [f32; 3], hz: Vec<f32> }   // hz[s * (n + 1) + k]: the horizon slope in front of ring k

/// `eye`: x, z in blocks from the corner of cell (0, 0) (0..16), y = eye height (already lifted to the surface when underground).
pub fn sweep(f: &HeightField, eye: [f32; 3]) -> Horizon {
    let (lo, n) = (f.eroded(), f.r as usize);
    let mut hz = vec![f32::NEG_INFINITY; AZ * (n + 1)];
    for s in 0..AZ {
        let (dz, dx) = ((s as f32 + 0.5) * std::f32::consts::TAU / AZ as f32).sin_cos();
        let mut h = f32::NEG_INFINITY;
        for k in 0..=n {
            hz[s * (n + 1) + k] = h;
            if k < SKIP_R || k == n { continue; }
            let (d0, d1) = (k as f32 * CELL, (k + 1) as f32 * CELL);
            let m = d0 + CELL * 0.5;
            let (x, z) = (((eye[0] + dx * m) / CELL).floor() as i32, ((eye[2] + dz * m) / CELL).floor() as i32);
            if x.abs() > f.r || z.abs() > f.r { continue; }
            let y = lo[f.at(x, z)];
            if y == i16::MIN { continue; }
            let dy = y as f32 - (eye[1] + EYE_UP);                  // the highest eye sees the most over it
            h = h.max(if dy > 0.0 { dy / d1 } else { dy / d0 });    // the lowest slope this ring can block with
        }
    }
    Horizon { n, eye, hz }
}

impl Horizon {
    /// `rect`: x0, z0, x1, z1 in blocks on the same origin as `eye`; `hi`: nothing of the node is drawn above it.
    pub fn classify(&self, rect: [f32; 4], hi: i16) -> Vis {
        let (ex, ez) = (self.eye[0], self.eye[2]);
        let (nx, nz) = (ex.clamp(rect[0], rect[2]), ez.clamp(rect[1], rect[3]));
        let d0 = (nx - ex).hypot(nz - ez);
        let k = (d0 / CELL) as usize;
        if hi == i16::MAX || k <= SKIP_R { return Vis::Seen; }
        let k = k.min(self.n);
        let d1 = [(rect[0], rect[1]), (rect[2], rect[1]), (rect[0], rect[3]), (rect[2], rect[3])]
            .iter().map(|c| (c.0 - ex).hypot(c.1 - ez)).fold(0.0f32, f32::max);
        let dy = hi as f32 - (self.eye[1] - EYE_DOWN);              // the lowest eye gives the steepest view of it
        let slope = if dy > 0.0 { dy / d0 } else { dy / d1 };
        // sectors spanned: the eye is outside the rect (k > SKIP_R), so the span is under half a turn; walk from the centre both ways
        let ang = |x: f32, z: f32| (z - ez).atan2(x - ex).rem_euclid(std::f32::consts::TAU);
        let mid = ang((rect[0] + rect[2]) * 0.5, (rect[1] + rect[3]) * 0.5);
        let half = (0.71 * (rect[2] - rect[0]).max(rect[3] - rect[1]) / d0).atan();   // half diagonal seen from the nearest point
        let per = std::f32::consts::TAU / AZ as f32;
        let steps = (half / per).ceil() as i32 + 1;
        let mut best = f32::NEG_INFINITY;
        for i in -steps..=steps {
            let s = ((mid / per) as i32 + i).rem_euclid(AZ as i32) as usize;
            best = best.max(slope - self.hz[s * (self.n + 1) + k]);
        }
        if best > 0.0 { Vis::Seen } else if best > -PRE { Vis::Near } else { Vis::Hidden }
    }
}

// client/src/lod_render.rs - the one ordering every queue uses (mesh, seed `SeedSource::want`, bricks, T2 dispatch)
pub const HIDDEN_LEVEL: u8 = 3;   // the pinned base
fn wanted_level(by_error: u8, vis: Vis, promoted: bool) -> u8 {
    if vis == Vis::Hidden && !promoted { by_error.max(HIDDEN_LEVEL) } else { by_error }
}
fn job_key(vis: Vis, gpu_seen: bool, in_frustum: bool, err_px: f32) -> (Vis, bool, bool, std::cmp::Reverse<u32>) {
    (vis, !gpu_seen, !in_frustum, std::cmp::Reverse((err_px * 64.0) as u32))   // sort ascending
}
```
```wgsl
// lod_cull.wgsl - after the retest: LOD-G1's flags as bits for the frame-late readback (one vkCmdCopyBuffer to a host-visible buffer)
@group(0) @binding(10) var<storage, read_write> seen_bits: array<u32>;
@compute @workgroup_size(64)
fn cs_pack_seen(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= arrayLength(&seen_bits)) { return; }
    var bits = 0u;
    for (var i = 0u; i < 32u; i++) {
        let slot = id.x * 32u + i;
        if (slot < arrayLength(&seen) && seen[slot] != 0u) { bits |= 1u << i; }
    }
    seen_bits[id.x] = bits;
}
```
Open point in the sketch: the half-angle in `classify` is a loose upper bound for a square footprint; a builder should replace it with the exact
corner-angle span and keep the +-1 sector.

## Fit with T1-T6 and V2-PLAN
- **V2-2 (CPU fast refine):** its priority "screen error, in frustum first" gains the class as the first key. **V2-3 zoom:** cone x `Seen|Near`.
- **V2-7 population (where it pays most):** exact vanilla population windows run for `Seen` / `Near` nodes first; hidden land keeps the cheap
  heights-only form until idle. The 770-block disc at ~4 s (3 workers) becomes roughly "visible share x 4 s".
- **T2 GPU mesher:** dispatch order = the same key; its per-frame budget goes to land in view. **T3 bricks:** `Hidden` sections take no brick
  (baked mean fallback), so the automatic 120 MB tier covers more of what is seen. **T5:** card clusters only for `Seen | Near` level-1 nodes.
- **T1 / T6:** untouched. A hidden area that turns `Near` refines through the normal path: T1's morph and LK-7 (b)'s fade-in hide the switch.
- **LOD-G1 Hi-Z:** stays the per-frame draw cull; T7 adds one small pack pass and uses its flags as correction only.
- **Servers:** `HeightField` is client-side (seed heights + what the client has decoded): fits "LOD is client-side".

## Cost (RTX 4060 Ti class PC, estimates)
GPU: one compute pass over <= 20 k flags + a 2.5 KB copy on retest frames: < 0.01 ms. CPU, on a worker, per sweep (every 8 blocks walked, at
most ~1/s on foot): erosion 66 k cells x 10 reads + 65 k polar cells + ~10 k node tests: **0.3-0.8 ms**; nothing on the render thread but reading
a class per job. Memory: 264 KB field + 264 KB horizon. Initial `heights(4, ..)` for the disc: unknown, to measure in the slice (it is the
heights-only path; if it is > 0.3 s, fill ring by ring from the eye, unknown cells count as seen meanwhile).
Expected gain: time until the *visible* land is final ("ttd in view") down by the hidden share; none of it is measured.

## Headless tests (pure CPU, `mc-lod`, no GPU)
1. **Never wrongly hidden (property, tolerance 0):** 200 random heightfields (ridges, plateaus, single-column spikes, pits, unknown patches) and
   eyes; truth = block-exact DDA rays from 64 eye points sampled in the hull (9-block radius, y - 2 .. y + 3) to 16 points on each cell's top box.
   Assert: no cell a truth ray reaches is `Hidden`.
2. **Tight enough:** fixture ridge (200 high, 12 cells wide, 20 cells out, eye at 70): >= 60 % of the truly hidden cells behind it are `Hidden`;
   flat world: 0 cells `Hidden`; eye on the peak: the far side's foot is `Hidden`, the plain beyond is `Seen`.
3. **Plan rules:** all-hidden input gives exactly the base plan; a `seen` bit promotes for 5 s; with an empty visible queue the hidden jobs come
   out in distance order (per Q1); underground eye = surface eye result.
4. **Rig (V2-0, PC GPU, by the coordinator):** new metric `ttd_view` = seconds until the levels of GPU-seen sections stop changing, on/off
   (`MC_LOD_HORIZON=0`) at FS / DS / S; debug view 12 tints the three classes for a contact sheet; a walk over the FS crest must show no coarser
   land at the reveal than with the knob off after idle.

## Slice order
**V2-2b, right after V2-2** (it extends the same priority code), before V2-7 and V2-10 where it pays. Size S-M, files `mc-lod/src/horizon.rs`
(new), `client/src/lod_render.rs`, `mc-core/src/lod_seed_src.rs` (height pre-pass + order), `render-vk/src/lod/cull.rs` + `lod_cull.wgsl` (pack
pass only). No `lod.wgsl` change, so it can run beside V2-4 / V2-5. No format or COMPAT bump. Knob `MC_LOD_HORIZON`, no settings row.

## Questions for the user (recommendation first)
1. **Land hidden behind terrain:** (a) defer: it refines and populates only while nothing in view is waiting, so everything is still ready in
   the end (b) skip until it is about to come into view: least CPU and memory, a first look behind a mountain may be coarse for a moment
   (c) leave it out: load by distance as today.
2. **While you are underground (no sky in view):** (a) keep refining as if you stood on the surface above, so surfacing shows finished land
   (b) pause the far refine while mining (saves CPU), catch up when you surface.
3. **How early land behind a crest is prepared:** (a) standard: about 2 degrees under the horizon plus 9 blocks of movement (b) generous: about
   5 degrees, safest for fast creative flight, smaller saving (c) tight: only what is visible now, biggest saving, pops possible.
