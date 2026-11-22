//! GP-1 R1 (`docs/extensions/perf/GPU-PLAN.md` section 4.1; **not vanilla**, an extension; needs `lod` and `lod_ring`, Vulkan only): the full detail ring.
//! Real chunk meshes are drawn out to N chunks (Chebyshev distance of the column from the player's column); from there outwards the distant terrain's
//! finest level takes over. This module is the **cover rule** and its snapshot, shared by the three places that must agree:
//!
//! - the terrain passes (`render_world::render_pass`) leave out the sections of a column that [`Ring::lod_only`] names,
//! - the distant terrain's cover mask hides its fragments over every column the real terrain draws (`lod_draw`), and
//! - the mesh queue keeps no new real mesh for a column [`Ring::holds`] names, and the renderer frees the meshes of [`Ring::frees`] columns.
//!
//! **No hole, no overlap.** A column is `ready` only when the distant terrain certainly draws it (its leaf node and every ancestor are resident: then the
//! GPU walk draws a ready node over it whatever the camera does, see `lod_cull.wgsl` `keeps_node`). The real terrain leaves a column out only when it is
//! beyond N and ready, and the mask hides the distant terrain exactly where the real terrain draws a mesh, both from the same snapshot. A column that
//! stops being ready is drawn by the real terrain again (and, once it is within the hold margin, meshed again), so the picture never opens a gap; only
//! a column that has no real mesh and no distant terrain (a chunk that never arrived) stays empty, as it does without the ring.
//!
//! Off (no snapshot published), every question answers "the real terrain draws it": the vanilla path.
#![cfg_attr(not(feature = "vulkan"), allow(dead_code))] // (its users are the Vulkan renderer's)

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

/// Real meshes are built (and kept) this far past N: a step out is free.
pub const HOLD_MARGIN: i32 = 2;
/// Real meshes past N plus this are freed (while the distant terrain draws the column).
pub const FREE_MARGIN: i32 = 3;

/// One snapshot of the ring: N, the player's column, and which columns of a window of chunks the distant terrain certainly draws.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ring {
    pub n: i32,
    pub player: (i32, i32),
    /// The lowest chunk x and z of the readiness bitmap and its edge in chunks.
    origin: (i32, i32),
    edge: i32,
    ready: Vec<u32>,
}

impl Ring {
    /// A ring with no ready column (the distant terrain is not there yet).
    pub fn new(n: i32, player: (i32, i32), window: (i32, i32, i32, i32)) -> Ring {
        let (x0, x1, z0, z1) = window;
        let edge = (x1 - x0 + 1).max(z1 - z0 + 1).max(0);
        Ring { n: n.max(0), player, origin: (x0, z0), edge, ready: vec![0; (edge as usize * edge as usize).div_ceil(32)] }
    }

    fn index(&self, cx: i32, cz: i32) -> Option<usize> {
        let (dx, dz) = (cx - self.origin.0, cz - self.origin.1);
        (dx >= 0 && dz >= 0 && dx < self.edge && dz < self.edge).then(|| dz as usize * self.edge as usize + dx as usize)
    }

    /// Marks column (cx, cz) as one the distant terrain certainly draws.
    pub fn set_ready(&mut self, cx: i32, cz: i32) {
        if let Some(i) = self.index(cx, cz) {
            self.ready[i >> 5] |= 1 << (i & 31);
        }
    }

    pub fn ready(&self, cx: i32, cz: i32) -> bool {
        self.index(cx, cz).is_some_and(|i| self.ready[i >> 5] >> (i & 31) & 1 == 1)
    }

    /// Chebyshev distance of the column from the player's column.
    pub fn distance(&self, cx: i32, cz: i32) -> i32 {
        (cx - self.player.0).abs().max((cz - self.player.1).abs())
    }

    /// Within `n + margin` chunks of the player.
    pub fn inside(&self, cx: i32, cz: i32, margin: i32) -> bool {
        self.distance(cx, cz) <= self.n + margin
    }

    /// The terrain passes leave this column out: beyond N and drawn by the distant terrain.
    pub fn lod_only(&self, cx: i32, cz: i32) -> bool {
        !self.inside(cx, cz, 0) && self.ready(cx, cz)
    }

    /// The mesh queue builds no new real mesh for this column.
    pub fn holds(&self, cx: i32, cz: i32) -> bool {
        !self.inside(cx, cz, HOLD_MARGIN) && self.ready(cx, cz)
    }

    /// The renderer may free the real meshes of this column.
    pub fn frees(&self, cx: i32, cz: i32) -> bool {
        !self.inside(cx, cz, FREE_MARGIN) && self.ready(cx, cz)
    }

    /// Whether the real terrain draws the column's mesh (when it has one) and so hides the distant terrain there.
    pub fn real_draws(&self, cx: i32, cz: i32, meshed: bool) -> bool {
        meshed && !self.lod_only(cx, cz)
    }
}

/// The columns the plan of the distant terrain treats as covered by the real chunks: the square of N minus the hold margin, so the nodes of the last
/// two rings are resident (hidden by the mask) before the real meshes there go. Cut to what the window and the server hold. Blocks, end exclusive.
pub fn plan_cover(window: Option<(i32, i32, i32, i32)>, player: (i32, i32), served: i32, n: i32) -> Option<(i64, i64, i64, i64)> {
    let m = (n - HOLD_MARGIN).max(0);
    let w = window?;
    let w = (w.0.max(player.0 - m), w.1.min(player.0 + m), w.2.max(player.1 - m), w.3.min(player.1 + m));
    if w.0 > w.1 || w.2 > w.3 || served <= 0 {
        return None;
    }
    let (x0, x1) = (w.0.max(player.0 - served), w.1.min(player.0 + served));
    let (z0, z1) = (w.2.max(player.1 - served), w.3.min(player.1 + served));
    (x0 <= x1 && z0 <= z1).then(|| (x0 as i64 * 16, z0 as i64 * 16, (x1 as i64 + 1) * 16, (z1 as i64 + 1) * 16))
}

/// LOD-SEAM-HOLD (ring off): the columns the plan of the distant terrain treats as covered by the real chunks. The plan drops every node wholly inside its cover, so
/// the cover may only hold columns whose real mesh is **complete** (`complete`: the chunk is there and every section up to its terrain's top is compiled): the
/// distant terrain stays drawn under every other column until the real one has replaced it (the per-column cover mask hides it only where a mesh is there). The cover is the
/// square round the player that reaches up to the first incomplete column of the window (cut to what the server sends), so it is the window of before whenever the window
/// is whole, and it only closes up behind a window that moved faster than the chunks arrived (walking, flying, a teleport, a respawn). Blocks, end exclusive.
pub fn hold_cover(window: Option<(i32, i32, i32, i32)>, player: (i32, i32), served: i32, complete: &dyn Fn(i32, i32) -> bool) -> Option<(i64, i64, i64, i64)> {
    let (x0, x1, z0, z1) = window?;
    if served <= 0 {
        return None;
    }
    let (x0, x1) = (x0.max(player.0 - served), x1.min(player.0 + served));
    let (z0, z1) = (z0.max(player.1 - served), z1.min(player.1 + served));
    if x0 > x1 || z0 > z1 {
        return None;
    }
    // (the Chebyshev distance of the nearest incomplete column; the square stops one short of it)
    let mut reach = i32::MAX;
    for cz in z0..=z1 {
        for cx in x0..=x1 {
            let d = (cx - player.0).abs().max((cz - player.1).abs());
            if d < reach && !complete(cx, cz) {
                reach = d;
            }
        }
    }
    if reach == 0 {
        return None;
    }
    let (x0, x1, z0, z1) = if reach == i32::MAX {
        (x0, x1, z0, z1)
    } else {
        let r = reach - 1;
        (x0.max(player.0 - r), x1.min(player.0 + r), z0.max(player.1 - r), z1.min(player.1 + r))
    };
    (x0 <= x1 && z0 <= z1).then(|| (x0 as i64 * 16, z0 as i64 * 16, (x1 as i64 + 1) * 16, (z1 as i64 + 1) * 16))
}

/// LOD-SEAM-HOLD: the columns the renderer's window will hold when it is placed round the camera at `cam` (blocks), `(x0, x1, z0, z1)` inclusive, for a window of the size of `window`.
/// The tick that makes the cover mask runs before the frame places the window (`sortChunks`: the origins of a window of n columns are the multiples of 16 in
/// `[c0 - 8n, c0 + 8n)`, `c0` = the camera's block - 8), so the mask made from the old window hides the distant terrain over columns whose meshes the frame is about to free:
/// a hole for one frame on a teleport, a thin one on every window step. The mask is cut to the columns the old window and the new one share. The camera of the frame
/// may differ from `cam` by a fraction of a block: the columns of the window at `cam` +- 1 block are shared too.
pub fn shared_window(window: (i32, i32, i32, i32), cam: (f64, f64)) -> (i32, i32, i32, i32) {
    fn axis(n: i32, c: i32) -> (i32, i32) {
        let lo = (c - 8 - n * 8).div_euclid(16) + i32::from((c - 8 - n * 8).rem_euclid(16) != 0);
        (lo, lo + n - 1)
    }
    let (nx, nz) = (window.1 - window.0 + 1, window.3 - window.2 + 1);
    let (mut x0, mut x1, mut z0, mut z1) = window;
    for dx in [-1.0, 0.0, 1.0] {
        let (a, b) = axis(nx, (cam.0 + dx).floor() as i32);
        (x0, x1) = (x0.max(a), x1.min(b));
        let (a, b) = axis(nz, (cam.1 + dx).floor() as i32);
        (z0, z1) = (z0.max(a), z1.min(b));
    }
    (x0, x1, z0, z1)
}

/// Which columns of the window the distant terrain's cover mask hides: those the real terrain draws a mesh for. `meshed` says which columns have a real
/// mesh; `mark` is called once per hidden column.
pub fn cover_columns(ring: Option<&Ring>, window: (i32, i32, i32, i32), meshed: &dyn Fn(i32, i32) -> bool, mut mark: impl FnMut(i32, i32)) {
    for cz in window.2..=window.3 {
        for cx in window.0..=window.1 {
            let real = match ring {
                Some(r) => r.real_draws(cx, cz, meshed(cx, cz)),
                None => meshed(cx, cz),
            };
            if real {
                mark(cx, cz);
            }
        }
    }
}

static ACTIVE: AtomicBool = AtomicBool::new(false);
static CURRENT: RwLock<Option<Arc<Ring>>> = RwLock::new(None);

/// Publishes the snapshot the terrain passes and the mesh queue follow (None: the ring is off).
pub fn publish(ring: Option<Arc<Ring>>) {
    let on = ring.is_some();
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = ring;
    ACTIVE.store(on, Ordering::Release);
}

/// The snapshot now; None (one atomic load) with the ring off.
#[inline]
pub fn current() -> Option<Arc<Ring>> {
    if !ACTIVE.load(Ordering::Acquire) {
        return None;
    }
    CURRENT.read().unwrap_or_else(|e| e.into_inner()).clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small deterministic generator (the tests must not depend on a rand version).
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> u32 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 33) as u32
        }
        fn below(&mut self, n: u32) -> u32 {
            self.next() % n
        }
    }

    #[test]
    fn a_column_is_lod_only_beyond_n_and_only_when_ready() {
        let mut r = Ring::new(8, (0, 0), (-20, 20, -20, 20));
        assert!(!r.lod_only(12, 0), "not ready yet: the real terrain keeps drawing it");
        r.set_ready(12, 0);
        r.set_ready(8, 0);
        r.set_ready(0, 0);
        assert!(r.lod_only(12, 0));
        assert!(!r.lod_only(8, 0), "N itself is a real chunk (the square of N chunks round the player)");
        assert!(!r.lod_only(0, 0), "the player's own column is never the distant terrain's");
        r.set_ready(9, 0);
        assert!(r.lod_only(9, 0));
        assert!(!r.holds(9, 0) && !r.holds(10, 0), "the hold margin keeps two rings of real meshes");
        r.set_ready(10, 0);
        r.set_ready(11, 0);
        assert!(!r.holds(10, 0) && r.holds(11, 0));
        assert!(!r.frees(11, 0), "freed only past N + 3");
        assert!(r.frees(12, 0));
    }

    #[test]
    fn outside_the_bitmap_nothing_is_ready() {
        let mut r = Ring::new(4, (0, 0), (-5, 5, -5, 5));
        r.set_ready(100, 100);
        r.set_ready(-6, 0);
        assert!(!r.ready(100, 100) && !r.ready(-6, 0) && !r.lod_only(100, 100));
    }

    #[test]
    fn the_plan_cover_is_n_minus_the_margin_cut_to_the_window_and_the_server() {
        let w = Some((-10, 10, -10, 10));
        assert_eq!(plan_cover(w, (0, 0), 10, 8), Some((-96, -96, 112, 112)), "N 8: 6 chunks each way");
        assert_eq!(plan_cover(w, (0, 0), 3, 8), Some((-48, -48, 64, 64)), "the server sends 3: only they are covered");
        assert_eq!(plan_cover(w, (0, 0), 10, 2), Some((0, 0, 16, 16)), "N 2: just the player's column");
        assert_eq!(plan_cover(w, (0, 0), 10, 30), Some((-160, -160, 176, 176)), "N past the window: the window");
        assert_eq!(plan_cover(w, (0, 0), 0, 8), None);
        assert_eq!(plan_cover(None, (0, 0), 10, 8), None);
        assert_eq!(plan_cover(Some((50, 60, 50, 60)), (0, 0), 10, 8), None);
    }

    #[test]
    fn the_hold_cover_stops_one_short_of_the_first_incomplete_column() {
        let w = Some((-10, 10, -10, 10));
        let all = |_: i32, _: i32| true;
        assert_eq!(hold_cover(w, (0, 0), 10, &all), cover_like(w, (0, 0), 10), "a whole window: the window cut to the server, as before");
        // the leading edge (x = 10) is not compiled yet: the square closes up to 9
        let edge = |x: i32, _: i32| x < 10;
        assert_eq!(hold_cover(w, (0, 0), 10, &edge), Some((-144, -144, 160, 160)));
        // one column at distance 3 is missing: the square reaches 2 chunks only
        let hole = |x: i32, z: i32| !(x == 3 && z == -1);
        assert_eq!(hold_cover(w, (0, 0), 10, &hole), Some((-32, -32, 48, 48)));
        // a teleport or a respawn: nothing is compiled, the player's own column included: no cover, the distant terrain is drawn everywhere
        assert_eq!(hold_cover(w, (0, 0), 10, &|_, _| false), None);
        assert_eq!(hold_cover(w, (0, 0), 10, &|x, z| x == 0 && z == 0), Some((0, 0, 16, 16)), "only the player's own column");
        assert_eq!(hold_cover(w, (0, 0), 10, &|x, z| x.abs() <= 1 && z.abs() <= 1), Some((-16, -16, 32, 32)));
        // the server sends 3: columns past it are not asked
        assert_eq!(hold_cover(w, (0, 0), 3, &|x, z| x.abs() <= 3 && z.abs() <= 3), Some((-48, -48, 64, 64)));
        // no window, nothing sent, a window the player is not near
        assert_eq!(hold_cover(None, (0, 0), 10, &all), None);
        assert_eq!(hold_cover(w, (0, 0), 0, &all), None);
        assert_eq!(hold_cover(Some((50, 60, 50, 60)), (0, 0), 10, &all), None);
        // a window moved by one chunk: the new leading column is the only one missing; the cover is the old one shifted, minus that ring
        let moved = Some((-9, 11, -10, 10));
        assert_eq!(hold_cover(moved, (1, 0), 10, &|x, _| x < 11), Some((-128, -144, 176, 160)));
    }

    /// LOD-SEAM-HOLD: through a random walk of the window (steps of 1-3 chunks, a teleport now and then) while columns compile a few at a time, the cover never holds a column
    /// that is not complete, and a column of the window is in it whenever it and every column nearer to the player are complete.
    #[test]
    fn the_hold_cover_never_holds_an_incomplete_column_through_a_random_walk() {
        let mut rng = Lcg(77);
        let (rd, served) = (8i32, 8i32);
        let mut player = (0i32, 0i32);
        let mut done: std::collections::HashSet<(i32, i32)> = std::collections::HashSet::new();
        for step in 0..400 {
            if step % 97 == 96 {
                player = (rng.below(400) as i32 - 200, rng.below(400) as i32 - 200);
            } else {
                player = (player.0 + rng.below(7) as i32 - 3, player.1 + rng.below(7) as i32 - 3);
            }
            let window = Some((player.0 - rd, player.0 + rd, player.1 - rd, player.1 + rd));
            // (columns that left the window are dropped; a few of the ones inside compile each step)
            done.retain(|&(x, z)| (x - player.0).abs() <= rd && (z - player.1).abs() <= rd);
            let mut todo: Vec<(i32, i32)> = Vec::new();
            for z in player.1 - rd..=player.1 + rd {
                for x in player.0 - rd..=player.0 + rd {
                    if !done.contains(&(x, z)) {
                        todo.push((x, z));
                    }
                }
            }
            todo.sort_by_key(|&(x, z)| (x - player.0).abs().max((z - player.1).abs()));
            let c = hold_cover(window, player, served, &|x, z| done.contains(&(x, z)));
            if let Some((x0, z0, x1, z1)) = c {
                for z in (z0 / 16) as i32..(z1 / 16) as i32 {
                    for x in (x0 / 16) as i32..(x1 / 16) as i32 {
                        assert!(done.contains(&(x, z)), "step {step}: column ({x}, {z}) is in the cover but not complete");
                    }
                }
            } else {
                assert!(!done.contains(&player), "step {step}: no cover only when the player's own column is incomplete");
            }
            let take = (rng.below(40) + 5) as usize;
            for &k in todo.iter().take(take) {
                done.insert(k);
            }
        }
    }

    /// LOD-SEAM-HOLD, the picture's reason: the window moved a chunk (a leading ring of columns not compiled yet). The plan made with the old whole-window cover has no node over those
    /// columns' neighbours' margin (a hole of sky until the real mesh is there); the plan made with the hold cover selects a node over every incomplete column.
    #[test]
    fn the_plan_keeps_a_node_over_every_column_whose_real_mesh_is_not_complete() {
        use mc_lod::select::{select, SelectParams};
        let (rd, player) = (12i32, (0i32, 0i32));
        let window = Some((player.0 - rd, player.0 + rd, player.1 - rd, player.1 + rd));
        let complete = |x: i32, z: i32| x.abs() < rd && z.abs() <= rd - 1 || x.abs() <= rd - 3 && z.abs() <= rd;
        // (the window's east and north-south edge rings are not compiled)
        let incomplete: Vec<(i32, i32)> = (-rd..=rd).flat_map(|z| (-rd..=rd).map(move |x| (x, z))).filter(|&(x, z)| !complete(x, z)).collect();
        assert!(!incomplete.is_empty());
        let covered_by = |nodes: &[mc_lod::select::Node], cx: i32, cz: i32| {
            let (bx, bz) = (cx as i64 * 16, cz as i64 * 16);
            nodes.iter().any(|n| {
                let r = n.rect();
                r.0 <= bx && bx < r.2 && r.1 <= bz && bz < r.3
            })
        };
        let plan = |cover| select(&SelectParams::new(8.0, 8.0, cover, 400.0, 2.0));
        let before = plan(cover_like(window, player, rd));
        let after = plan(hold_cover(window, player, rd, &complete));
        let (mut lost_before, mut lost_after) = (0, 0);
        for &(x, z) in &incomplete {
            lost_before += usize::from(!covered_by(&before, x, z));
            lost_after += usize::from(!covered_by(&after, x, z));
        }
        assert!(lost_before > 0, "the cover of before drops the nodes over columns that are not compiled");
        assert_eq!(lost_after, 0, "the hold cover keeps a node over every one of them");
    }

    /// The `cover_rect` of `lod_draw` (the window cut to what the server sends).
    fn cover_like(window: Option<(i32, i32, i32, i32)>, player: (i32, i32), served: i32) -> Option<(i64, i64, i64, i64)> {
        let (x0, x1, z0, z1) = window?;
        let (x0, x1) = (x0.max(player.0 - served), x1.min(player.0 + served));
        let (z0, z1) = (z0.max(player.1 - served), z1.min(player.1 + served));
        Some((x0 as i64 * 16, z0 as i64 * 16, (x1 as i64 + 1) * 16, (z1 as i64 + 1) * 16))
    }

    #[test]
    fn the_shared_window_is_what_the_old_and_the_new_window_hold() {
        // the bench's window: 25 columns, camera at block 175.5 / 264.5 -> columns -2..=22 / 4..=28
        let w = (-2, 22, 4, 28);
        assert_eq!(shared_window(w, (175.5, 264.5)), w, "the window stays where it is");
        // one chunk east: the first column goes (the new window is -1..=23)
        assert_eq!(shared_window(w, (175.5 + 16.0, 264.5)), (-1, 22, 4, 28));
        // a teleport 160 blocks east: ten columns are shared
        assert_eq!(shared_window(w, (175.5 + 160.0, 264.5)), (8, 22, 4, 28));
        // far away: nothing shared (an empty range)
        let far = shared_window(w, (5000.0, 264.5));
        assert!(far.0 > far.1);
        // a camera right at a step: the columns of both sides' windows only
        let edge = shared_window(w, (176.0 + 8.0 - 0.2, 264.5));
        assert!(edge.0 >= -2 && edge.0 <= -1, "{edge:?}");
        // negative blocks
        assert_eq!(shared_window((-23, 1, -10, 14), (-168.5, 40.5)), (-23, 1, -10, 14));
    }

    #[test]
    fn the_snapshot_is_published_and_withdrawn() {
        // (one test touches the global: the others use plain values)
        assert!(current().is_none());
        publish(Some(Arc::new(Ring::new(8, (1, 2), (-4, 4, -4, 4)))));
        assert_eq!(current().map(|r| r.player), Some((1, 2)));
        publish(None);
        assert!(current().is_none(), "off: every question answers with the real terrain");
    }

    /// The property of the cover rule: whatever the player does and whatever is meshed or ready, no column is drawn by both, and no column that the real
    /// terrain leaves out is left to a distant terrain that is not there.
    #[test]
    fn random_moves_and_n_changes_never_open_a_hole_or_overlap() {
        let mut g = Lcg(7);
        let window = (-40, 40, -40, 40);
        let mut ready_set = std::collections::HashSet::new();
        let mut meshed_set = std::collections::HashSet::new();
        for step in 0..400 {
            let player = (g.below(60) as i32 - 30, g.below(60) as i32 - 30);
            let n = 2 + g.below(31) as i32;
            // the world changes between steps: columns get meshed, the distant terrain gets ready or loses a node
            for _ in 0..200 {
                let c = (g.below(81) as i32 - 40, g.below(81) as i32 - 40);
                match g.below(4) {
                    0 => {
                        ready_set.insert(c);
                    }
                    1 => {
                        ready_set.remove(&c);
                    }
                    2 => {
                        meshed_set.insert(c);
                    }
                    _ => {
                        meshed_set.remove(&c);
                    }
                }
            }
            let mut ring = Ring::new(n, player, window);
            for &(cx, cz) in &ready_set {
                ring.set_ready(cx, cz);
            }
            let meshed = |cx: i32, cz: i32| meshed_set.contains(&(cx, cz));
            let mut hidden = std::collections::HashSet::new();
            cover_columns(Some(&ring), window, &meshed, |cx, cz| {
                hidden.insert((cx, cz));
            });
            for cz in window.2..=window.3 {
                for cx in window.0..=window.1 {
                    let c = (cx, cz);
                    let real_draws = ring.real_draws(cx, cz, meshed(cx, cz));
                    let lod_draws = !hidden.contains(&c);
                    // no overlap: a column with a real mesh drawn hides the distant terrain
                    assert!(!(real_draws && lod_draws), "step {step}: column {c:?} drawn twice (n {n}, player {player:?})");
                    // no hole: a column the terrain passes leave out has a distant terrain under it
                    if ring.lod_only(cx, cz) {
                        assert!(ready_set.contains(&c) && lod_draws, "step {step}: column {c:?} is left out and nothing draws it");
                        assert!(ring.distance(cx, cz) > n, "only past N");
                    }
                    // inside N the real terrain is never left out
                    if ring.distance(cx, cz) <= n {
                        assert!(!ring.lod_only(cx, cz));
                    }
                    // a column with a mesh that is not left out is drawn by the real terrain
                    if meshed(cx, cz) && !ring.lod_only(cx, cz) {
                        assert!(real_draws && !lod_draws);
                    }
                    // the mesh queue and the renderer's free never touch a column that is not ready (a gap would open)
                    if ring.holds(cx, cz) || ring.frees(cx, cz) {
                        assert!(ready_set.contains(&c));
                    }
                }
            }
        }
    }

    #[test]
    fn without_a_ring_the_mask_is_the_meshed_columns() {
        let meshed = |cx: i32, cz: i32| (cx + cz) % 2 == 0;
        let mut n = 0;
        cover_columns(None, (0, 3, 0, 3), &meshed, |_, _| n += 1);
        assert_eq!(n, 8);
    }
}
