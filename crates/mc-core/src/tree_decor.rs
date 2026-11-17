//! Decorations of a custom tree (TREES-T1): vines, cocoa pods, mushrooms, a snow cap, fallen leaves and logs, a block at the foot.
//!
//! They run after the tree grew, on **its own** logs and leaves: [`snapshot`] lists the logs and leaves of the area before the base generator
//! places the tree, [`decorate`] lists them again afterwards and keeps the difference (a neighbouring tree is not decorated twice). Each
//! decoration draws from a `JavaRandom` of its own (derived from one seed, a different one per decoration), so switching one on or off does not
//! change another, and none of them touches the random of the vanilla generator. Everything is visited in a fixed order (sorted cells), so the same
//! seed gives the same tree. Nothing is read or written in a chunk that is not loaded (a population has 2 x 2 loaded: the tree's reach is
//! the same as the generator's).
#![deny(clippy::disallowed_methods)] // worldgen: no platform libm, use mc_jvm::det_math

use std::collections::BTreeSet;

use crate::block;
use crate::tree::{bottom, set, top};
use crate::world::World;
use mc_jvm::JavaRandom;
use mc_worldgen_config::{BaseBlock, CustomTree, FallenLeaves, FallenLogs, MushroomDecor, MushroomKind, MushroomSpot, SnowDecor, SnowMode, TreeBase, TreeDecor, VineDecor, MAX_SHAPE_HEIGHT, MAX_SHAPE_REACH};

const LOG: i32 = 17;
const LEAVES: i32 = 18;
const VINE: i32 = 106;
const COCOA: i32 = 127;
const SNOW_LAYER: i32 = 78;
const BROWN_MUSHROOM: i32 = 39;
const BROWN_MUSHROOM_BLOCK: i32 = 99;
/// The temperature at which snow falls (`canSnowFall`).
const COLD: f32 = 0.15;
/// The four free sides of a block: (dx, dz, the vine metadata of a vine on the side that faces the block).
const SIDES: [(i32, i32, i32); 4] = [(-1, 0, 8), (1, 0, 2), (0, -1, 1), (0, 1, 4)];
/// `Direction.facingX/Z` of the cocoa pod.
const FACING_X: [i32; 4] = [0, -1, 0, 1];
const FACING_Z: [i32; 4] = [1, 0, -1, 0];
const MAX_COCOA: usize = 6;
const MAX_GROUND_MUSHROOMS: usize = 6;
const MAX_TRUNK_MUSHROOMS: usize = 4;

type Pos = (i32, i32, i32);

/// The logs and leaves in the area of a tree.
pub(crate) struct Snapshot {
    logs: BTreeSet<Pos>,
    leaves: BTreeSet<Pos>,
}

/// The horizontal reach and the height above the foot to look at, by base.
fn extent(tree: &CustomTree) -> (i32, i32) {
    let h = tree.height()[1];
    match tree.base {
        TreeBase::Shape => (MAX_SHAPE_REACH, h.clamp(3, MAX_SHAPE_HEIGHT) + 24),
        TreeBase::BigOak => (12, h + 6),
        TreeBase::GiantJungle | TreeBase::MegaSpruce => (8, h + 6),
        _ => (7, h + 6),
    }
}

fn loaded(world: &World, x: i32, z: i32) -> bool {
    world.is_chunk_loaded_at(x >> 4, z >> 4)
}

/// Where a tree's logs and leaves are: `tree`'s own blocks, and the ordinary ones (17, 18).
struct Kinds {
    log: i32,
    leaf: i32,
}

impl Kinds {
    fn new(tree: &CustomTree) -> Self {
        Self { log: tree.log().id, leaf: tree.leaves().id }
    }

    fn is_log(&self, b: i32) -> bool {
        b == LOG || b == self.log
    }

    fn is_leaf(&self, b: i32) -> bool {
        b == LEAVES || b == self.leaf
    }
}

fn scan(world: &mut World, tree: &CustomTree, x: i32, y: i32, z: i32) -> Snapshot {
    let k = Kinds::new(tree);
    let (r, up) = extent(tree);
    let (lo, hi) = ((y - 3).max(bottom(world)), (y + up).min(top(world, 256) - 1));
    let mut s = Snapshot { logs: BTreeSet::new(), leaves: BTreeSet::new() };
    for xx in x - r..=x + r {
        for zz in z - r..=z + r {
            if !loaded(world, xx, zz) {
                continue;
            }
            for yy in lo..=hi {
                let b = world.get_block(xx, yy, zz);
                if b == 0 {
                    continue;
                }
                if k.is_log(b) {
                    s.logs.insert((xx, yy, zz));
                } else if k.is_leaf(b) {
                    s.leaves.insert((xx, yy, zz));
                }
            }
        }
    }
    s
}

/// The logs and leaves around the foot (x, y, z) before the tree grows.
pub(crate) fn snapshot(world: &mut World, tree: &CustomTree, x: i32, y: i32, z: i32) -> Snapshot {
    scan(world, tree, x, y, z)
}

/// What the decorations of one tree work on.
struct Cx {
    kinds: Kinds,
    leaf: [i32; 2],
    log: [i32; 2],
    x: i32,
    y: i32,
    z: i32,
    logs: BTreeSet<Pos>,
    leaves: BTreeSet<Pos>,
    /// The columns of the trunk (every column with a log of this tree): nothing is laid on them.
    columns: BTreeSet<(i32, i32)>,
    /// The columns of the foot: the tree's origin and every log in the first row.
    foot: BTreeSet<(i32, i32)>,
}

fn sub(seed: i64, salt: i64) -> JavaRandom {
    JavaRandom::new(seed.wrapping_add(salt.wrapping_mul(0x1234_5678_9ABC_DEF1)))
}

/// A write that stays inside the loaded chunks and the world's rows.
fn put(world: &mut World, x: i32, y: i32, z: i32, id: i32, meta: i32) -> bool {
    if y < bottom(world) || y >= top(world, 256) || !loaded(world, x, z) {
        return false;
    }
    set(world, x, y, z, id, meta);
    true
}

fn is_air(world: &mut World, x: i32, y: i32, z: i32) -> bool {
    loaded(world, x, z) && world.get_block(x, y, z) == 0
}

/// Ground that holds something up: solid, and neither a log nor a leaf.
fn ground_ok(world: &mut World, c: &Cx, x: i32, y: i32, z: i32) -> bool {
    if y < bottom(world) || !loaded(world, x, z) {
        return false;
    }
    let b = world.get_block(x, y, z);
    b != 0 && !c.kinds.is_log(b) && !c.kinds.is_leaf(b) && block::is_solid_render(b)
}

/// The air cell on the ground of column (x, z) near the foot's row (2 above to 2 below), if there is one.
fn surface(world: &mut World, c: &Cx, x: i32, z: i32) -> Option<i32> {
    if !loaded(world, x, z) {
        return None;
    }
    for gy in (c.y - 2..=c.y + 2).rev() {
        if gy >= top(world, 256) {
            continue;
        }
        if world.get_block(x, gy, z) == 0 && ground_ok(world, c, x, gy - 1, z) {
            return Some(gy);
        }
    }
    None
}

/// Adds `d` to the tree that grew at (x, y, z). `seed` is a draw of the decorator's random, `before` the area before the tree.
#[allow(clippy::too_many_arguments)]
pub(crate) fn decorate(world: &mut World, seed: i64, tree: &CustomTree, d: &TreeDecor, before: &Snapshot, x: i32, y: i32, z: i32, force_cold: bool) {
    let after = scan(world, tree, x, y, z);
    let logs: BTreeSet<Pos> = after.logs.difference(&before.logs).copied().collect();
    let leaves: BTreeSet<Pos> = after.leaves.difference(&before.leaves).copied().collect();
    let columns: BTreeSet<(i32, i32)> = logs.iter().map(|p| (p.0, p.2)).collect();
    let mut foot: BTreeSet<(i32, i32)> = logs.iter().filter(|p| p.1 == y).map(|p| (p.0, p.2)).collect();
    foot.insert((x, z));
    let (l, v) = (tree.log(), tree.leaves());
    let c = Cx { kinds: Kinds::new(tree), leaf: [v.id, v.meta], log: [l.id, l.meta], x, y, z, logs, leaves, columns, foot };
    if let Some(b) = &d.base_block {
        base_block(world, &c, &sub(seed, 1), b);
    }
    if let Some(f) = &d.fallen_leaves {
        fallen_leaves(world, &c, &sub(seed, 2), f);
    }
    if let Some(f) = &d.fallen_logs {
        fallen_logs(world, &c, &sub(seed, 3), f);
    }
    if let Some(m) = &d.mushrooms {
        mushrooms(world, &c, &sub(seed, 4), m);
    }
    if let Some(v) = &d.vines {
        vines(world, &c, &sub(seed, 5), v);
    }
    if let Some(cc) = &d.cocoa {
        cocoa(world, &c, &sub(seed, 6), cc.chance);
    }
    if let Some(s) = &d.snow {
        snow(world, &c, &sub(seed, 7), s, force_cold);
    }
}

fn chance(rnd: &JavaRandom, p: f64) -> bool {
    rnd.next_double() < p
}

/// The block at the foot: always under the trunk, with `chance` on the ring of ground around it.
fn base_block(world: &mut World, c: &Cx, rnd: &JavaRandom, b: &BaseBlock) {
    for &(fx, fz) in &c.foot {
        if ground_ok(world, c, fx, c.y - 1, fz) {
            put(world, fx, c.y - 1, fz, b.block.id, b.block.meta);
        }
    }
    let r = b.radius;
    for dx in -r..=r {
        for dz in -r..=r {
            let (px, pz) = (c.x + dx, c.z + dz);
            if dx * dx + dz * dz > r * r || c.foot.contains(&(px, pz)) || c.columns.contains(&(px, pz)) {
                continue;
            }
            if !chance(rnd, b.chance) {
                continue;
            }
            if let Some(gy) = surface(world, c, px, pz) {
                put(world, px, gy - 1, pz, b.block.id, b.block.meta);
            }
        }
    }
}

/// Leaf blocks (no-decay) on the ground within `radius` of the foot.
fn fallen_leaves(world: &mut World, c: &Cx, rnd: &JavaRandom, f: &FallenLeaves) {
    let r = f.radius;
    let meta = if c.leaf[0] == LEAVES { c.leaf[1] | 4 } else { c.leaf[1] };
    for dx in -r..=r {
        for dz in -r..=r {
            let (px, pz) = (c.x + dx, c.z + dz);
            if dx * dx + dz * dz > r * r || c.columns.contains(&(px, pz)) {
                continue;
            }
            if !chance(rnd, f.chance) {
                continue;
            }
            if let Some(gy) = surface(world, c, px, pz) {
                put(world, px, gy, pz, c.leaf[0], meta);
            }
        }
    }
}

/// Up to `count` logs of the tree's own block, 2 or 3 long, lying on level ground 2 to 4 blocks from the foot.
fn fallen_logs(world: &mut World, c: &Cx, rnd: &JavaRandom, f: &FallenLogs) {
    for _ in 0..f.count {
        if !chance(rnd, f.chance) {
            continue;
        }
        let (ox, oz) = (rnd.next_int_bounded(9) - 4, rnd.next_int_bounded(9) - 4);
        let along_x = rnd.next_boolean();
        let len = 2 + rnd.next_int_bounded(2);
        if ox.abs().max(oz.abs()) < 2 {
            continue;
        }
        let (sx, sz) = (c.x + ox, c.z + oz);
        let Some(gy) = surface(world, c, sx, sz) else { continue };
        // (away from the trunk, so the whole log is 2 or more blocks from the foot)
        let (dx, dz, axis) = if along_x { (if ox < 0 { -1 } else { 1 }, 0, 4) } else { (0, if oz < 0 { -1 } else { 1 }, 8) };
        let mut run = 0;
        for k in 0..len {
            let (px, pz) = (sx + dx * k, sz + dz * k);
            if c.columns.contains(&(px, pz)) || !is_air(world, px, gy, pz) || !ground_ok(world, c, px, gy - 1, pz) {
                break;
            }
            run += 1;
        }
        if run >= 2 {
            for k in 0..run {
                put(world, sx + dx * k, gy, sz + dz * k, c.log[0], c.log[1] | axis);
            }
        }
    }
}

fn pick_mushroom(rnd: &JavaRandom, kind: MushroomKind) -> i32 {
    match kind {
        MushroomKind::Brown => 0,
        MushroomKind::Red => 1,
        MushroomKind::Both => rnd.next_int_bounded(2),
    }
}

fn upright(world: &mut World, p: Pos) -> bool {
    world.get_block_metadata(p.0, p.1, p.2) & 12 == 0
}

/// Small mushrooms on the ground within 2 blocks of the trunk and shelf-like mushroom blocks on the lower trunk.
fn mushrooms(world: &mut World, c: &Cx, rnd: &JavaRandom, m: &MushroomDecor) {
    if matches!(m.at, MushroomSpot::Base | MushroomSpot::Both) {
        let mut placed = 0;
        for dx in -2..=2 {
            for dz in -2..=2 {
                let (px, pz) = (c.x + dx, c.z + dz);
                if c.columns.contains(&(px, pz)) || !chance(rnd, m.chance) || placed >= MAX_GROUND_MUSHROOMS {
                    continue;
                }
                let kind = pick_mushroom(rnd, m.kind);
                if let Some(gy) = surface(world, c, px, pz) {
                    put(world, px, gy, pz, BROWN_MUSHROOM + kind, 0);
                    placed += 1;
                }
            }
        }
    }
    if matches!(m.at, MushroomSpot::Trunk | MushroomSpot::Both) {
        let mut placed = 0;
        let cells: Vec<Pos> = c.logs.iter().copied().filter(|p| p.1 >= c.y && p.1 < c.y + 4).collect();
        for p in cells {
            if !upright(world, p) {
                continue;
            }
            for (dx, dz, _) in SIDES {
                let (px, pz) = (p.0 + dx, p.2 + dz);
                if !is_air(world, px, p.1, pz) || !chance(rnd, m.chance) || placed >= MAX_TRUNK_MUSHROOMS {
                    continue;
                }
                let kind = pick_mushroom(rnd, m.kind);
                // (meta 14: the cap on every side)
                put(world, px, p.1, pz, BROWN_MUSHROOM_BLOCK + kind, 14);
                placed += 1;
            }
        }
    }
}

/// Vines on the free sides of the upright logs above the first row, and hanging from the free sides of the leaves.
fn vines(world: &mut World, c: &Cx, rnd: &JavaRandom, v: &VineDecor) {
    let cells: Vec<Pos> = c.logs.iter().copied().filter(|p| p.1 > c.y).collect();
    for p in cells {
        if !upright(world, p) {
            continue;
        }
        for (dx, dz, meta) in SIDES {
            let (px, pz) = (p.0 + dx, p.2 + dz);
            if is_air(world, px, p.1, pz) && chance(rnd, v.trunk) {
                put(world, px, p.1, pz, VINE, meta);
            }
        }
    }
    let leaves: Vec<Pos> = c.leaves.iter().copied().collect();
    for p in leaves {
        for (dx, dz, meta) in SIDES {
            let (px, pz) = (p.0 + dx, p.2 + dz);
            if !is_air(world, px, p.1, pz) || !chance(rnd, v.leaves) {
                continue;
            }
            put(world, px, p.1, pz, VINE, meta);
            let mut yy = p.1;
            for _ in 1..v.length {
                yy -= 1;
                if !is_air(world, px, yy, pz) {
                    break;
                }
                put(world, px, yy, pz, VINE, meta);
            }
        }
    }
}

/// Cocoa pods on the free sides of upright jungle logs (not the lowest two rows).
fn cocoa(world: &mut World, c: &Cx, rnd: &JavaRandom, p_pod: f64) {
    let mut placed = 0;
    let cells: Vec<Pos> = c.logs.iter().copied().filter(|p| p.1 >= c.y + 2).collect();
    for p in cells {
        if world.get_block(p.0, p.1, p.2) != LOG || world.get_block_metadata(p.0, p.1, p.2) & 15 != 3 {
            continue;
        }
        for (dx, dz, _) in SIDES {
            let (px, pz) = (p.0 + dx, p.2 + dz);
            if !is_air(world, px, p.1, pz) || !chance(rnd, p_pod) || placed >= MAX_COCOA {
                continue;
            }
            // the pod faces the log: facing f such that the log lies in direction f
            let facing = (0..4).find(|&f| FACING_X[f] == -dx && FACING_Z[f] == -dz).unwrap_or(0) as i32;
            let age = rnd.next_int_bounded(3);
            put(world, px, p.1, pz, COCOA, age << 2 | facing);
            placed += 1;
        }
    }
}

/// A snow layer on every leaf with air above it, where it is cold (or `Always`).
fn snow(world: &mut World, c: &Cx, rnd: &JavaRandom, s: &SnowDecor, force_cold: bool) {
    let cold = force_cold || s.mode == SnowMode::Always || world.biome_at(c.x, c.y, c.z).temperature <= COLD;
    if !cold {
        return;
    }
    let leaves: Vec<Pos> = c.leaves.iter().copied().collect();
    for p in leaves {
        if is_air(world, p.0, p.1 + 1, p.2) && chance(rnd, s.chance) {
            put(world, p.0, p.1 + 1, p.2, SNOW_LAYER, 0);
        }
    }
}
