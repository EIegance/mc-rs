//! The free-form tree (World Studio, `TreeBase::Shape`): a trunk (straight, bent or forked, 1 x 1 or 2 x 2), branches that are logs lying along a
//! line, a canopy (sphere, blob, cone, umbrella, droopy, layered) at every top and optionally at every branch end, and roots.
//!
//! The tree is first *planned* in blocks relative to its foot ([`plan`], pure: a seed and the numbers in, a set of log cells and leaf cells out)
//! and then *committed* to the world ([`place_shape`]): the trunk must find clear space (as every tree does), a branch or leaf that meets a solid
//! block is skipped. The plan draws from its own `JavaRandom`, seeded by one `nextLong` of the caller's, so the vanilla bases never see it and the
//! same seed always grows the same tree.
//!
//! Log axes follow the 1.6.4 metadata bits (4 = east-west, 8 = north-south, 0 = up). Leaves that lie more than 3 blocks from the nearest log
//! (a big canopy) carry the "no decay" bit (4) so they stay.
#![deny(clippy::disallowed_methods)] // worldgen: no platform libm, use mc_jvm::det_math

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::block::{self, Material};
use crate::tree::{bottom, set, top};
use crate::world::World;
use mc_jvm::{det_math, JavaRandom};
use mc_worldgen_config::{Canopy, CanopyShape, CustomTree, RootStyle, TreeShape, TrunkStyle, MAX_SHAPE_HEIGHT, MAX_SHAPE_REACH};

const GRASS: i32 = 2;
const DIRT: i32 = 3;
const LOG: i32 = 17;
const LEAVES: i32 = 18;
/// The second log and leaf blocks (the modern backports' acacia and dark oak): the same metadata bits.
const LOG2: i32 = 162;
const LEAVES2: i32 = 161;
/// How far below the foot (roots) and above it (trunk and canopy) a planned cell may lie.
const MIN_DY: i32 = -3;
const MAX_DY: i32 = MAX_SHAPE_HEIGHT + 24;

/// A block relative to the foot of the tree: (dx, dy, dz).
pub type Cell = (i32, i32, i32);

/// What a log cell needs of the world to be placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    /// The block there is clear (air, leaves, a plant).
    Clear,
    /// Clear, and something solid under it (a root flaring over the ground).
    Support,
    /// Clear or soil (a root digging into the ground).
    Dig,
}

/// A planned tree.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    /// The (dx, dz) of the trunk's foot: 1 cell or 2 x 2.
    pub footprint: Vec<(i32, i32)>,
    /// The trunk's own cells: they all need clear space or the tree does not grow.
    pub trunk: Vec<Cell>,
    /// Log cells: the axis bits of the metadata and what the cell needs.
    pub logs: BTreeMap<Cell, (i32, Need)>,
    /// The cells of each branch from the trunk outward: a branch that meets a solid block stops there.
    pub branches: Vec<Vec<Cell>>,
    /// Leaf cells: true when the leaf is far from every log and carries the no-decay bit.
    pub leaves: BTreeMap<Cell, bool>,
}

impl Plan {
    /// The highest planned cell (relative to the foot).
    pub fn max_dy(&self) -> i32 {
        self.logs.keys().chain(self.leaves.keys()).map(|c| c.1).max().unwrap_or(0)
    }

    /// The farthest planned cell from the trunk's foot, horizontally.
    pub fn max_reach(&self) -> i32 {
        self.logs.keys().chain(self.leaves.keys()).map(|c| c.0.abs().max(c.2.abs())).max().unwrap_or(0)
    }
}

fn tan_deg(deg: i32) -> f64 {
    let r = f64::from(deg) * std::f64::consts::PI / 180.0;
    det_math::sin(r) / det_math::cos(r)
}

fn roll(rng: &JavaRandom, r: [i32; 2]) -> i32 {
    let (lo, hi) = (r[0].min(r[1]), r[0].max(r[1]));
    lo + rng.next_int_bounded(hi - lo + 1)
}

fn round(v: f64) -> i32 {
    (v + 0.5).floor() as i32
}

/// The cells a straight segment passes, every two consecutive ones sharing a face (diagonal steps get the missing cell: x, then z, then y).
fn line(a: [f64; 3], b: [f64; 3]) -> Vec<Cell> {
    let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let n = (d.iter().fold(0.0f64, |m, v| m.max(v.abs())) * 2.0).ceil().max(1.0) as i32;
    let mut out: Vec<Cell> = Vec::new();
    let mut prev: Option<Cell> = None;
    for i in 0..=n {
        let f = f64::from(i) / f64::from(n);
        let c = (round(a[0] + d[0] * f), round(a[1] + d[1] * f), round(a[2] + d[2] * f));
        match prev {
            Some(p) if p == c => continue,
            Some(p) => {
                let mut q = p;
                while q != c {
                    if q.0 != c.0 {
                        q.0 += (c.0 - q.0).signum();
                    } else if q.2 != c.2 {
                        q.2 += (c.2 - q.2).signum();
                    } else {
                        q.1 += (c.1 - q.1).signum();
                    }
                    out.push(q);
                }
            }
            None => out.push(c),
        }
        prev = Some(c);
    }
    out
}

/// The log metadata bits of a log lying along `a -> b`: 0 up, 4 east-west, 8 north-south.
fn axis(a: [f64; 3], b: [f64; 3]) -> i32 {
    let (dx, dy, dz) = ((b[0] - a[0]).abs(), (b[1] - a[1]).abs(), (b[2] - a[2]).abs());
    if dy >= dx.max(dz) {
        0
    } else if dx >= dz {
        4
    } else {
        8
    }
}

fn lerp(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// Plans a tree of `shape` with a trunk of `height` logs (3 to 32).
pub fn plan(shape: &TreeShape, rng: &JavaRandom, height: i32) -> Plan {
    let h = height.clamp(3, MAX_SHAPE_HEIGHT);
    let t = &shape.trunk;
    let thick = t.thickness.clamp(1, 2);
    let top_y = f64::from(h - 1);
    let mut plan = Plan::default();
    for fx in 0..thick {
        for fz in 0..thick {
            plan.footprint.push((fx, fz));
        }
    }
    // --- the spine: a few segments from the foot to the tops
    let lean_dir = rng.next_double() * std::f64::consts::TAU;
    let rl = if t.random_lean > 0 { rng.next_int_bounded(t.random_lean.min(30) + 1) } else { 0 };
    let lt = tan_deg(rl);
    let phi = rng.next_double() * std::f64::consts::TAU;
    let kink = tan_deg(t.lean_angle.clamp(0, 60));
    let bend = (t.bend_height.clamp(0.1, 0.9) * top_y).round().clamp(1.0, (top_y - 1.0).max(1.0));
    let mut segs: Vec<([f64; 3], [f64; 3])> = Vec::new();
    let mut tops: Vec<[f64; 3]> = Vec::new();
    let foot = [0.0, 0.0, 0.0];
    match t.style {
        TrunkStyle::Straight => {
            let end = [0.0, top_y, 0.0];
            segs.push((foot, end));
            tops.push(end);
        }
        TrunkStyle::Bent => {
            let knee = [0.0, bend, 0.0];
            let r = top_y - bend;
            let end = [kink * r * det_math::cos(phi), top_y, kink * r * det_math::sin(phi)];
            segs.push((foot, knee));
            segs.push((knee, end));
            tops.push(end);
        }
        TrunkStyle::Forked => {
            let fork = [0.0, bend, 0.0];
            let n = t.tops.clamp(2, 3);
            let r = top_y - bend;
            segs.push((foot, fork));
            for i in 0..n {
                let a = phi + f64::from(i) * std::f64::consts::TAU / f64::from(n);
                let end = [kink * r * det_math::cos(a), top_y, kink * r * det_math::sin(a)];
                segs.push((fork, end));
                tops.push(end);
            }
        }
    }
    // the random lean shears everything by height; then the horizontal part is scaled so that the tops stay inside the reach
    let (sx, sz) = (lt * det_math::cos(lean_dir), lt * det_math::sin(lean_dir));
    let shear = |p: [f64; 3]| [p[0] + sx * p[1], p[1], p[2] + sz * p[1]];
    for s in segs.iter_mut() {
        *s = (shear(s.0), shear(s.1));
    }
    for p in tops.iter_mut() {
        *p = shear(*p);
    }
    let far = segs.iter().flat_map(|s| [s.0, s.1]).fold(0.0f64, |m, p| m.max(p[0].abs()).max(p[2].abs()));
    let room = f64::from(MAX_SHAPE_REACH - 3);
    if far > room {
        let k = room / far;
        for s in segs.iter_mut() {
            s.0 = [s.0[0] * k, s.0[1], s.0[2] * k];
            s.1 = [s.1[0] * k, s.1[1], s.1[2] * k];
        }
        for p in tops.iter_mut() {
            *p = [p[0] * k, p[1], p[2] * k];
        }
    }
    // --- the trunk's logs (every footprint cell, so a 2 x 2 trunk is 2 x 2 all the way up)
    for &(a, b) in &segs {
        let ax = axis(a, b);
        for c in line(a, b) {
            for &(fx, fz) in &plan.footprint {
                let cell = (c.0 + fx, c.1, c.2 + fz);
                plan.trunk.push(cell);
                plan.logs.entry(cell).or_insert((ax, Need::Clear));
            }
        }
    }
    // --- branches
    let mut ends: Vec<[f64; 3]> = Vec::new();
    let br = &shape.branches;
    let n = if br.count[1] <= 0 { 0 } else { roll(rng, [br.count[0].max(0), br.count[1]]) };
    if n > 0 {
        let start = br.start.clamp(0.0, 0.9);
        let base_phase = rng.next_double() * std::f64::consts::TAU;
        let (sa, ca) = {
            let r = f64::from(br.angle.clamp(0, 80)) * std::f64::consts::PI / 180.0;
            (det_math::sin(r), det_math::cos(r))
        };
        for i in 0..n {
            let frac = (start + (0.92 - start) * ((f64::from(i) + rng.next_double() * 0.8) / f64::from(n))).clamp(0.0, 0.95);
            let level = frac * top_y;
            let cand: Vec<&([f64; 3], [f64; 3])> = segs.iter().filter(|s| s.1[1] > s.0[1] && s.0[1] <= level && level <= s.1[1]).collect();
            let Some(seg) = cand.get(rng.next_int_bounded(cand.len().max(1) as i32) as usize) else { continue };
            let p = lerp(seg.0, seg.1, (level - seg.0[1]) / (seg.1[1] - seg.0[1]));
            let dir = base_phase + f64::from(i) * 2.399_963 + rng.next_double() * 0.6;
            let len = f64::from(roll(rng, br.length.map(|v| v.clamp(1, 10))));
            let end = [p[0] + len * ca * det_math::cos(dir), p[1] + len * sa, p[2] + len * ca * det_math::sin(dir)];
            let ax = axis(p, end);
            let cells = line(p, end);
            for &c in &cells {
                plan.logs.entry(c).or_insert((ax, Need::Clear));
            }
            plan.branches.push(cells);
            ends.push(end);
        }
    }
    // --- roots
    match shape.roots {
        RootStyle::None => {}
        RootStyle::Flare => {
            let w = thick;
            let mut ring: Vec<(i32, i32, i32)> = Vec::new();
            for k in 0..w {
                ring.push((-1, k, 4));
                ring.push((w, k, 4));
                ring.push((k, -1, 8));
                ring.push((k, w, 8));
            }
            for (rx, rz, ax) in ring {
                if rng.next_int_bounded(5) == 0 {
                    continue;
                }
                plan.logs.entry((rx, 0, rz)).or_insert((ax, Need::Support));
                if rng.next_int_bounded(2) == 0 {
                    // the second row sits on the first
                    plan.logs.entry((rx, 1, rz)).or_insert((ax, Need::Clear));
                }
            }
        }
        RootStyle::Exposed => {
            let n = 3 + rng.next_int_bounded(3);
            for _ in 0..n {
                let d = rng.next_int_bounded(8);
                let (dx, dz): (i32, i32) = [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)][d as usize];
                let len = 1 + rng.next_int_bounded(2);
                let down = 1 + rng.next_int_bounded(2);
                let ax = if dx.abs() >= dz.abs() { 4 } else { 8 };
                let (mut x, z0) = (if dx > 0 { thick - 1 } else { 0 }, if dz > 0 { thick - 1 } else { 0 });
                let mut z = z0;
                for _ in 0..len {
                    x += dx;
                    z += dz;
                    plan.logs.entry((x, 0, z)).or_insert((ax, Need::Support));
                }
                for j in 1..=down {
                    plan.logs.entry((x, -j, z)).or_insert((0, Need::Dig));
                }
            }
        }
    }
    // --- canopies
    let cv = &shape.canopy;
    let rr = roll(rng, cv.radius.map(|v| v.clamp(1, 8)));
    let hh = cv.height.clamp(1, 16);
    let c0 = f64::from(thick - 1) * 0.5;
    let mut leaves: BTreeSet<Cell> = BTreeSet::new();
    for p in &tops {
        canopy(&mut leaves, cv, [p[0] + c0, p[1], p[2] + c0], rr, hh, rng);
    }
    if cv.at_branch_ends {
        let (rb, hb) = ((rr * 3 / 5).max(1), (hh * 3 / 5).max(2));
        for p in &ends {
            canopy(&mut leaves, cv, *p, rb, hb, rng);
        }
    }
    // --- clip to the size cap, leaves never replace logs
    let inside = |c: &Cell| c.0.abs() <= MAX_SHAPE_REACH && c.2.abs() <= MAX_SHAPE_REACH && (MIN_DY..=MAX_DY).contains(&c.1);
    plan.logs.retain(|c, _| inside(c));
    plan.trunk.retain(inside);
    for b in plan.branches.iter_mut() {
        b.retain(inside);
    }
    leaves.retain(|c| inside(c) && !plan.logs.contains_key(c));
    // --- decay: a leaf more than 3 blocks (through leaves) from every log is made permanent
    plan.leaves = far_leaves(plan.logs.keys().copied(), &leaves);
    plan
}

/// Each leaf of `leaves` and whether it lies more than 3 blocks (through leaves) from every one of `logs`: such a leaf would decay, so it
/// carries the no-decay bit.
pub fn far_leaves(logs: impl IntoIterator<Item = Cell>, leaves: &BTreeSet<Cell>) -> BTreeMap<Cell, bool> {
    let mut dist: BTreeMap<Cell, i32> = BTreeMap::new();
    let mut queue: VecDeque<Cell> = VecDeque::new();
    for c in logs {
        if dist.insert(c, 0).is_none() {
            queue.push_back(c);
        }
    }
    while let Some(c) = queue.pop_front() {
        let d = dist[&c];
        if d >= 4 {
            continue;
        }
        for n in [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)] {
            let q = (c.0 + n.0, c.1 + n.1, c.2 + n.2);
            if leaves.contains(&q) && !dist.contains_key(&q) {
                dist.insert(q, d + 1);
                queue.push_back(q);
            }
        }
    }
    leaves.iter().map(|&c| (c, dist.get(&c).is_none_or(|&d| d >= 4))).collect()
}

/// The leaf cells of one canopy whose trunk (or branch) ends at `center` (a log at its top row), radius `r`, `hh` rows.
fn canopy(out: &mut BTreeSet<Cell>, cv: &Canopy, center: [f64; 3], r: i32, hh: i32, rng: &JavaRandom) {
    let top_row = round(center[1]);
    let (cx, cz) = (center[0], center[2]);
    let rf = f64::from(r);
    let (ox, oz) = (round(cx), round(cz));
    let span = r + 2;
    let mut cells: Vec<Cell> = Vec::new();
    // the rows run from top_row + 1 (one above the last log, as the oak's crown) down hh rows
    let ymax = top_row + 1;
    let ymin = top_row + 2 - hh;
    let d2 = |x: i32, z: i32| {
        let (dx, dz) = (f64::from(x) - cx, f64::from(z) - cz);
        dx * dx + dz * dz
    };
    match cv.shape {
        CanopyShape::Sphere | CanopyShape::Blob | CanopyShape::Droopy => {
            let cy = f64::from(ymin + ymax) * 0.5;
            let ry = (f64::from(hh) * 0.5).max(0.5);
            let ragged = cv.shape != CanopyShape::Sphere;
            for y in ymin..=ymax {
                let dy = (f64::from(y) - cy) / ry;
                for x in ox - span..=ox + span {
                    for z in oz - span..=oz + span {
                        let e = d2(x, z) / ((rf + 0.5) * (rf + 0.5)) + dy * dy;
                        let keep = if e <= 0.6 {
                            true
                        } else if ragged && e <= 1.6 {
                            e <= 1.0 + (rng.next_double() - 0.5) * 0.5
                        } else {
                            e <= 1.0 && !ragged
                        };
                        if keep {
                            cells.push((x, y, z));
                        }
                    }
                }
            }
        }
        CanopyShape::Cone => {
            for i in 0..hh {
                let t = if hh > 1 { f64::from(i) / f64::from(hh - 1) } else { 1.0 };
                let rad = rf * t + 0.5;
                for x in ox - span..=ox + span {
                    for z in oz - span..=oz + span {
                        if d2(x, z) <= rad * rad {
                            cells.push((x, ymax - i, z));
                        }
                    }
                }
            }
        }
        CanopyShape::Umbrella => {
            for j in 0..hh.clamp(1, 3) {
                let rad = f64::from((r - j).max(1)) + 0.5;
                for x in ox - span..=ox + span {
                    for z in oz - span..=oz + span {
                        if d2(x, z) <= rad * rad {
                            cells.push((x, top_row + j, z));
                        }
                    }
                }
            }
        }
        CanopyShape::Layered => {
            for i in 0..hh {
                let full = if hh > 1 { (rf * f64::from(i) / f64::from(hh - 1)).round() } else { rf };
                let rad = if i % 2 == 1 { (full - 1.0).max(1.0) } else { full } + 0.5;
                for x in ox - span..=ox + span {
                    for z in oz - span..=oz + span {
                        if d2(x, z) <= rad * rad {
                            cells.push((x, ymax - i, z));
                        }
                    }
                }
            }
        }
    }
    // the density thins the leaves out, except for the core around the top of the trunk
    let density = cv.density.clamp(0.0, 1.0);
    let kept: Vec<Cell> = cells
        .into_iter()
        .filter(|c| {
            let core = (c.0 - ox).abs() <= 1 && (c.2 - oz).abs() <= 1 && (c.1 - top_row).abs() <= 1;
            core || density >= 1.0 || rng.next_double() < density
        })
        .collect();
    if cv.shape == CanopyShape::Droopy {
        // strands hang 1 to 4 blocks below the lowest leaf of an edge column
        let mut low: BTreeMap<(i32, i32), i32> = BTreeMap::new();
        for c in &kept {
            low.entry((c.0, c.2)).and_modify(|y| *y = (*y).min(c.1)).or_insert(c.1);
        }
        let edge = (rf - 1.0).max(0.0);
        for (&(x, z), &y) in &low {
            if d2(x, z) >= edge * edge && rng.next_double() < 0.6 {
                for k in 1..=1 + rng.next_int_bounded(4) {
                    out.insert((x, y - k, z));
                }
            }
        }
    }
    out.extend(kept);
}

fn replaceable(b: i32, leaves_id: i32) -> bool {
    b == 0 || b == LEAVES || b == leaves_id || block::by_id(b).is_some_and(|p| matches!(p.material, Material::Leaves | Material::Plant | Material::ReplaceablePlant | Material::SnowLayer))
}

fn liquid(b: i32) -> bool {
    block::by_id(b).is_some_and(|p| matches!(p.material, Material::Water | Material::Lava))
}

/// Grows the tree at (x, y, z) (y = the first air block above the ground). True when it grew.
pub fn place_shape(world: &mut World, rnd: &JavaRandom, tree: &CustomTree, x: i32, y: i32, z: i32) -> bool {
    let shape = tree.shape.clone().unwrap_or_else(TreeShape::frozen_v1);
    let rng = JavaRandom::new(rnd.next_long());
    let hr = tree.height();
    let height = roll(&rng, [hr[0].max(3), hr[1].clamp(3, MAX_SHAPE_HEIGHT)]);
    let plan = plan(&shape, &rng, height);
    let (log, leaf) = (tree.log(), tree.leaves());
    let soil_ok = |b: i32| if tree.soil.is_empty() { b == GRASS || b == DIRT } else { tree.soil.contains(&b) };
    if !(y + MIN_DY > bottom(world) && y + plan.max_dy() < top(world, 256)) {
        return false;
    }
    // the ground: the origin of the foot needs the tree's soil, the other cells of a 2 x 2 foot any solid ground
    for &(fx, fz) in &plan.footprint {
        let below = world.get_block(x + fx, y - 1, z + fz);
        let ok = if (fx, fz) == (0, 0) { soil_ok(below) } else { !replaceable(below, leaf.id) && !liquid(below) };
        if !ok || liquid(below) {
            return false;
        }
    }
    // the usual "space is clear" check, for the trunk
    for &(dx, dy, dz) in &plan.trunk {
        let b = world.get_block(x + dx, y + dy, z + dz);
        if !replaceable(b, leaf.id) {
            return false;
        }
    }
    if tree.soil.is_empty() {
        for &(fx, fz) in &plan.footprint {
            if (fx, fz) == (0, 0) || world.get_block(x + fx, y - 1, z + fz) == GRASS {
                set(world, x + fx, y - 1, z + fz, DIRT, 0);
            }
        }
    }
    // a branch that meets a solid block ends there (the trunk's cells are never cut)
    let trunk: BTreeSet<Cell> = plan.trunk.iter().copied().collect();
    let mut cut: BTreeSet<Cell> = BTreeSet::new();
    for br in &plan.branches {
        let mut dead = false;
        for &c in br {
            if !dead && !trunk.contains(&c) && !replaceable(world.get_block(x + c.0, y + c.1, z + c.2), leaf.id) {
                dead = true;
            }
            if dead && !trunk.contains(&c) {
                cut.insert(c);
            }
        }
    }
    // the logs first (a leaf cell is never a log cell, and leaves count as clear space, so the order changes no verdict) ...
    let axis_bits = matches!(log.id, LOG | LOG2);
    let mut placed: Vec<Cell> = Vec::new();
    for (&(dx, dy, dz), &(ax, need)) in &plan.logs {
        if cut.contains(&(dx, dy, dz)) {
            continue;
        }
        let (px, py, pz) = (x + dx, y + dy, z + dz);
        let b = world.get_block(px, py, pz);
        let ok = match need {
            Need::Clear => replaceable(b, leaf.id),
            Need::Support => {
                let below = world.get_block(px, py - 1, pz);
                replaceable(b, leaf.id) && !replaceable(below, leaf.id) && !liquid(below)
            }
            Need::Dig => replaceable(b, leaf.id) || soil_ok(b),
        };
        if ok {
            set(world, px, py, pz, log.id, if axis_bits { log.meta | ax } else { log.meta });
            placed.push((dx, dy, dz));
        }
    }
    // ... then the leaves, whose no-decay bit counts only the logs that were placed (a cut branch holds no leaf up)
    let grows: BTreeSet<Cell> = plan.leaves.keys().copied().filter(|&(dx, dy, dz)| replaceable(world.get_block(x + dx, y + dy, z + dz), leaf.id)).collect();
    let leaf_bits = matches!(leaf.id, LEAVES | LEAVES2);
    // oak-family leaves with a log the decay rule does not count (anything but LOG 17) would all decay at the first update
    let keep_all = leaf.id == LEAVES && log.id != LOG;
    for ((dx, dy, dz), persistent) in far_leaves(placed, &grows) {
        set(world, x + dx, y + dy, z + dz, leaf.id, if (persistent || keep_all) && leaf_bits { leaf.meta | 4 } else { leaf.meta });
    }
    true
}
