//! Custom trees (world gen project, WG-TREES): the generators of `tree.rs` with the bounded parameters of a [`CustomTree`].
//!
//! Every generator here is `tree.rs`'s, step for step, with its constants read from the tree's parameters. With the parameters absent (the
//! defaults of the base) a custom tree draws the same random numbers in the same order and places the same blocks as the vanilla generator
//! (`mc-core/tests/wg_trees.rs` compares them over thousands of seeds). Where a parameter changes the *size* of a draw (a different height
//! range) the draw is `min + nextInt(max - min + 1)`, the vanilla form. Three shapes are new (mega spruce, fallen log, dead tree) and have no
//! vanilla twin.
//!
//! Notes on the places a parameter cannot be literal: the big oak is a fresh instance per tree (vanilla keeps one per biome and with it the
//! first tree's height for good, a bug that stays with the vanilla `big_oak` entry); a custom leaf block other than 18 counts as leaves for
//! the generator's own "may I grow through this" tests, a custom log other than 17 as a log.
#![deny(clippy::disallowed_methods)] // worldgen: no platform libm, use mc_jvm::det_math

#![allow(clippy::int_plus_one, clippy::too_many_arguments, clippy::needless_range_loop, clippy::if_same_then_else)]

use std::cell::RefCell;
use std::collections::BTreeSet;

use crate::block::{self, Material};
use crate::tree::{bottom, hanging_vines, set, top, LargeOakTreeFeature};
use crate::world::World;
use mc_jvm::JavaRandom;
use mc_worldgen_config::{CustomTree, MushroomVariant, TreeBase};

const GRASS: i32 = 2;
const DIRT: i32 = 3;
const FLOWING_WATER: i32 = 8;
const WATER: i32 = 9;
const LOG: i32 = 17;
const LEAVES: i32 = 18;
const SAPLING: i32 = 6;
const VINE: i32 = 106;
const COCOA: i32 = 127;
const MYCELIUM: i32 = 110;
const BROWN_MUSHROOM_BLOCK: i32 = 99;
const MOSSY_COBBLE: i32 = 48;

const FACING_X: [i32; 4] = [0, -1, 0, 1];
const FACING_Z: [i32; 4] = [1, 0, -1, 0];
const OPPOSITE: [usize; 4] = [2, 3, 0, 1];

/// The tree's parameters, resolved.
struct P<'a> {
    t: &'a CustomTree,
    log: [i32; 2],
    leaves: [i32; 2],
    /// (TREES-T1) `leaf_keep` and the random that decides which leaves are dropped; None = every leaf grows (the vanilla draws).
    keep: Option<(f64, JavaRandom)>,
    /// The cells whose leaf `keep` dropped (TREES-T1): the vine rolls of the jungle and swamp trees still draw for them.
    dropped: RefCell<BTreeSet<(i32, i32, i32)>>,
}

impl<'a> P<'a> {
    fn new(t: &'a CustomTree, keep: Option<(f64, JavaRandom)>) -> Self {
        let (l, v) = (t.log(), t.leaves());
        Self { t, log: [l.id, l.meta], leaves: [v.id, v.meta], keep, dropped: RefCell::new(BTreeSet::new()) }
    }

    /// A leaf, or a cell where `leaf_keep` dropped one (and no log went since): the vanilla tree has a leaf there.
    fn leafy(&self, b: i32, x: i32, y: i32, z: i32) -> bool {
        self.is_leaf(b) || self.dropped.borrow().contains(&(x, y, z))
    }

    fn is_leaf(&self, b: i32) -> bool {
        b == LEAVES || b == self.leaves[0]
    }

    fn is_log(&self, b: i32) -> bool {
        b == LOG || b == self.log[0]
    }

    /// The tree's own ground test (grass and dirt, or the `soil` list).
    fn soil_ok(&self, b: i32) -> bool {
        if self.t.soil.is_empty() {
            b == GRASS || b == DIRT
        } else {
            self.t.soil.contains(&b)
        }
    }

    /// Vanilla turns the ground under the trunk to dirt; a `soil` list keeps it.
    fn dirt_under(&self, world: &mut World, x: i32, y: i32, z: i32) {
        if self.t.soil.is_empty() {
            set(world, x, y, z, DIRT, 0);
        }
    }

    fn put_leaf(&self, world: &mut World, x: i32, y: i32, z: i32) {
        if let Some((k, rnd)) = &self.keep {
            if rnd.next_double() >= *k {
                self.dropped.borrow_mut().insert((x, y, z));
                return;
            }
        }
        // oak-family leaves next to a log the decay rule does not count (anything but LOG 17) would all decay: no-decay bit
        let meta = if self.leaves[0] == LEAVES && self.log[0] != LOG { self.leaves[1] | 4 } else { self.leaves[1] };
        set(world, x, y, z, self.leaves[0], meta);
    }

    fn put_log(&self, world: &mut World, x: i32, y: i32, z: i32, meta_or: i32) {
        if self.keep.is_some() {
            self.dropped.borrow_mut().remove(&(x, y, z));
        }
        set(world, x, y, z, self.log[0], self.log[1] | meta_or);
    }
}

/// `min + nextInt(max - min + 1)`.
fn roll(rnd: &JavaRandom, r: [i32; 2]) -> i32 {
    r[0] + rnd.next_int_bounded(r[1] - r[0] + 1)
}

/// Places `tree` with its base at (x, y, z) (y = the first air block above the ground, as the vanilla generators take it). True when it grew.
pub fn place_custom(world: &mut World, rnd: &JavaRandom, tree: &CustomTree, x: i32, y: i32, z: i32) -> bool {
    place_custom_in(world, rnd, tree, x, y, z, false)
}

/// [`place_custom`]; `force_cold` makes a "cold biomes only" snow cap grow anywhere (the Studio's preview has no biome).
///
/// The random of the dropped leaves and the one of the decorations are seeded from the *state* of `rnd` (before the tree, and after it when it
/// grew), which draws nothing: with `leaf_keep` and decorations the tree and everything the decorator draws afterwards stay the vanilla ones.
pub fn place_custom_in(world: &mut World, rnd: &JavaRandom, tree: &CustomTree, x: i32, y: i32, z: i32, force_cold: bool) -> bool {
    let keep = tree.leaf_keep.filter(|k| *k < 1.0 && tree.base != TreeBase::Shape).map(|k| (k, JavaRandom::new(rnd.state().0.wrapping_add(0x2F0B_4C27))));
    let Some(d) = tree.decor.as_ref().filter(|d| d.any()) else {
        return place_base(world, rnd, tree, x, y, z, keep);
    };
    // the decorations work on the cells this tree wrote (no scan of the area, nothing a neighbouring tree or the load order could change)
    let (grew, wrote) = crate::tree::record_writes(|| place_base(world, rnd, tree, x, y, z, keep));
    if grew {
        let seed = rnd.state().0.wrapping_add(0x6C07_8965);
        crate::tree_decor::decorate(world, seed, tree, d, &wrote, x, y, z, force_cold);
    }
    grew
}

fn place_base(world: &mut World, rnd: &JavaRandom, tree: &CustomTree, x: i32, y: i32, z: i32, keep: Option<(f64, JavaRandom)>) -> bool {
    let p = P::new(tree, keep);
    match tree.base {
        TreeBase::Oak => oak_like(world, rnd, &p, x, y, z, false),
        TreeBase::Jungle => oak_like(world, rnd, &p, x, y, z, true),
        TreeBase::BigOak => {
            let h = tree.height();
            let mid = tree.leaf_radius() as f32;
            let keep = p.keep.clone();
            let mut f = LargeOakTreeFeature::custom(h[0], h[1] - h[0] + 1, tree.branch_slope(), tree.leaf_density(), p.log, p.leaves).with_foliage(mid, keep);
            f.place(world, rnd, x, y, z)
        }
        TreeBase::Birch => birch(world, rnd, &p, x, y, z),
        TreeBase::Spruce => spruce(world, rnd, &p, x, y, z),
        TreeBase::Pine => pine(world, rnd, &p, x, y, z),
        TreeBase::Swamp => swamp(world, rnd, &p, x, y, z),
        TreeBase::JungleBush => bush(world, rnd, &p, x, y, z),
        TreeBase::GiantJungle => giant(world, rnd, &p, x, y, z),
        TreeBase::HugeMushroom => huge_mushroom(world, rnd, &p, x, y, z),
        TreeBase::MegaSpruce => mega_spruce(world, rnd, &p, x, y, z),
        TreeBase::FallenLog => fallen_log(world, rnd, &p, x, y, z),
        TreeBase::DeadTree => dead_tree(world, rnd, &p, x, y, z),
        TreeBase::Shape => crate::tree_shape::place_shape(world, rnd, tree, x, y, z),
    }
}

/// `TreeFeature`: the oak and (`jungle`) the small jungle tree.
fn oak_like(world: &mut World, random: &JavaRandom, p: &P, x: i32, y: i32, z: i32, jungle: bool) -> bool {
    let h = p.t.height();
    let (base, span) = if jungle { (h[0] + random.next_int_bounded(h[1] - 2 - h[0] + 1), 3) } else { (h[0], h[1] - h[0] + 1) };
    let top_r = p.t.leaf_radius();
    let extra = top_r - 2;
    let vines = p.t.vines();
    let height = random.next_int_bounded(span) + base;
    let mut clear = true;
    if !(y > bottom(world) && y + height + 1 <= top(world, 256)) {
        return false;
    }
    for yy in y..=y + 1 + height {
        let mut r = 1;
        if yy == y {
            r = 0;
        }
        if yy >= y + 1 + height - 2 {
            r = top_r;
        }
        let mut xx = x - r;
        while xx <= x + r && clear {
            let mut zz = z - r;
            while zz <= z + r && clear {
                if (bottom(world)..top(world, 256)).contains(&yy) {
                    let b = world.get_block(xx, yy, zz);
                    if b != 0 && !p.is_leaf(b) && b != GRASS && b != DIRT && !p.is_log(b) {
                        clear = false;
                    }
                } else {
                    clear = false;
                }
                zz += 1;
            }
            xx += 1;
        }
    }
    if !clear {
        return false;
    }
    let below = world.get_block(x, y - 1, z);
    if !(p.soil_ok(below) && y < top(world, 256) - height - 1) {
        return false;
    }
    p.dirt_under(world, x, y - 1, z);
    for yy in y - 3 + height..=y + height {
        let dy = yy - (y + height);
        let r = extra + 1 - dy / 2;
        for xx in x - r..=x + r {
            let dx = xx - x;
            for zz in z - r..=z + r {
                let dz = zz - z;
                if dx.abs() != r || dz.abs() != r || random.next_int_bounded(2) != 0 && dy != 0 {
                    let b = world.get_block(xx, yy, zz);
                    if b == 0 || p.is_leaf(b) {
                        p.put_leaf(world, xx, yy, zz);
                    }
                }
            }
        }
    }
    for k in 0..height {
        let b = world.get_block(x, y + k, z);
        if b == 0 || p.is_leaf(b) {
            p.put_log(world, x, y + k, z, 0);
            if vines && k > 0 {
                if random.next_int_bounded(3) > 0 && world.is_air(x - 1, y + k, z) {
                    set(world, x - 1, y + k, z, VINE, 8);
                }
                if random.next_int_bounded(3) > 0 && world.is_air(x + 1, y + k, z) {
                    set(world, x + 1, y + k, z, VINE, 2);
                }
                if random.next_int_bounded(3) > 0 && world.is_air(x, y + k, z - 1) {
                    set(world, x, y + k, z - 1, VINE, 1);
                }
                if random.next_int_bounded(3) > 0 && world.is_air(x, y + k, z + 1) {
                    set(world, x, y + k, z + 1, VINE, 4);
                }
            }
        }
    }
    if vines {
        for yy in y - 3 + height..=y + height {
            let dy = yy - (y + height);
            let r = top_r - dy / 2;
            for xx in x - r..=x + r {
                for zz in z - r..=z + r {
                    let b = world.get_block(xx, yy, zz);
                    if p.leafy(b, xx, yy, zz) {
                        // (a leaf that `leaf_keep` dropped draws the vanilla leaf's rolls, so the chunk keeps its draws, and hangs no vine)
                        let real = p.is_leaf(b);
                        if random.next_int_bounded(4) == 0 && real && world.get_block(xx - 1, yy, zz) == 0 {
                            hanging_vines(world, xx - 1, yy, zz, 8);
                        }
                        if random.next_int_bounded(4) == 0 && real && world.get_block(xx + 1, yy, zz) == 0 {
                            hanging_vines(world, xx + 1, yy, zz, 2);
                        }
                        if random.next_int_bounded(4) == 0 && real && world.get_block(xx, yy, zz - 1) == 0 {
                            hanging_vines(world, xx, yy, zz - 1, 1);
                        }
                        if random.next_int_bounded(4) == 0 && real && world.get_block(xx, yy, zz + 1) == 0 {
                            hanging_vines(world, xx, yy, zz + 1, 4);
                        }
                    }
                }
            }
        }
        if random.next_int_bounded(5) == 0 && height > 5 {
            for row in 0..2 {
                for facing in 0..4usize {
                    if random.next_int_bounded(4 - row) == 0 {
                        let age = random.next_int_bounded(3);
                        let o = OPPOSITE[facing];
                        set(world, x + FACING_X[o], y + height - 5 + row, z + FACING_Z[o], COCOA, age << 2 | facing as i32);
                    }
                }
            }
        }
    }
    true
}

/// The clearance check of the birch and swamp trees (`birch_like_clear` of `tree.rs`, with the parametrised leaf ids passed in `ok`).
fn clear_box(world: &mut World, x: i32, y: i32, z: i32, height: i32, top_r: i32, max_y: i32, ok: impl Fn(i32, i32) -> bool) -> bool {
    let mut clear = true;
    for yy in y..=y + 1 + height {
        let mut r = 1;
        if yy == y {
            r = 0;
        }
        if yy >= y + 1 + height - 2 {
            r = top_r;
        }
        let mut xx = x - r;
        while xx <= x + r && clear {
            let mut zz = z - r;
            while zz <= z + r && clear {
                if (bottom(world)..max_y).contains(&yy) {
                    let b = world.get_block(xx, yy, zz);
                    if !ok(b, yy) {
                        clear = false;
                    }
                } else {
                    clear = false;
                }
                zz += 1;
            }
            xx += 1;
        }
    }
    clear
}

fn birch(world: &mut World, random: &JavaRandom, p: &P, x: i32, y: i32, z: i32) -> bool {
    let h = p.t.height();
    let height = random.next_int_bounded(h[1] - h[0] + 1) + h[0];
    let lr = p.t.leaf_radius();
    if !(y > bottom(world) && y + height + 1 <= top(world, 256)) {
        return false;
    }
    if !clear_box(world, x, y, z, height, lr, top(world, 256), |b, _| b == 0 || p.is_leaf(b)) {
        return false;
    }
    let below = world.get_block(x, y - 1, z);
    if !(p.soil_ok(below) && y < top(world, 256) - height - 1) {
        return false;
    }
    p.dirt_under(world, x, y - 1, z);
    for yy in y - 3 + height..=y + height {
        let dy = yy - (y + height);
        let r = lr - 1 - dy / 2;
        for xx in x - r..=x + r {
            let dx = xx - x;
            for zz in z - r..=z + r {
                let dz = zz - z;
                if dx.abs() != r || dz.abs() != r || random.next_int_bounded(2) != 0 && dy != 0 {
                    let b = world.get_block(xx, yy, zz);
                    if b == 0 || p.is_leaf(b) {
                        p.put_leaf(world, xx, yy, zz);
                    }
                }
            }
        }
    }
    for k in 0..height {
        let b = world.get_block(x, y + k, z);
        if b == 0 || p.is_leaf(b) {
            p.put_log(world, x, y + k, z, 0);
        }
    }
    true
}

/// `conifer_clear` of `tree.rs`: radius 0 below `trunk_only`, else `r`; both loops stop when blocked.
fn conifer_box(world: &mut World, p: &P, x: i32, y: i32, z: i32, height: i32, trunk_only: i32, r: i32, max_y: i32) -> bool {
    let mut clear = true;
    let mut yy = y;
    while yy <= y + 1 + height && clear {
        let rr = if yy - y < trunk_only { 0 } else { r };
        let mut xx = x - rr;
        while xx <= x + rr && clear {
            let mut zz = z - rr;
            while zz <= z + rr && clear {
                if (bottom(world)..max_y).contains(&yy) {
                    let b = world.get_block(xx, yy, zz);
                    if b != 0 && !p.is_leaf(b) {
                        clear = false;
                    }
                } else {
                    clear = false;
                }
                zz += 1;
            }
            xx += 1;
        }
        yy += 1;
    }
    clear
}

fn spruce(world: &mut World, random: &JavaRandom, p: &P, x: i32, y: i32, z: i32) -> bool {
    let h = p.t.height();
    let height = random.next_int_bounded(h[1] - h[0] + 1) + h[0];
    let bare = roll(random, p.t.bare());
    let leafy = height - bare;
    let max_r = roll(random, p.t.radius());
    if !(y > bottom(world) && y + height + 1 <= top(world, 256)) {
        return false;
    }
    if !conifer_box(world, p, x, y, z, height, bare, max_r, top(world, 256)) {
        return false;
    }
    let below = world.get_block(x, y - 1, z);
    if !(p.soil_ok(below) && y < top(world, 256) - height - 1) {
        return false;
    }
    p.dirt_under(world, x, y - 1, z);
    let mut r = random.next_int_bounded(2);
    let mut limit = 1;
    let mut reset_to = 0;
    for k in 0..=leafy {
        let yy = y + height - k;
        for xx in x - r..=x + r {
            let dx = xx - x;
            for zz in z - r..=z + r {
                let dz = zz - z;
                if (dx.abs() != r || dz.abs() != r || r <= 0) && !block::is_solid_render(world.get_block(xx, yy, zz)) {
                    p.put_leaf(world, xx, yy, zz);
                }
            }
        }
        if r >= limit {
            r = reset_to;
            reset_to = 1;
            limit += 1;
            if limit > max_r {
                limit = max_r;
            }
        } else {
            r += 1;
        }
    }
    let cut = random.next_int_bounded(3);
    for k in 0..height - cut {
        let b = world.get_block(x, y + k, z);
        if b == 0 || p.is_leaf(b) {
            p.put_log(world, x, y + k, z, 0);
        }
    }
    true
}

fn pine(world: &mut World, random: &JavaRandom, p: &P, x: i32, y: i32, z: i32) -> bool {
    let h = p.t.height();
    let height = random.next_int_bounded(h[1] - h[0] + 1) + h[0];
    let leafy = roll(random, p.t.crown());
    let bare = height - leafy;
    let drawn_r = 1 + random.next_int_bounded(leafy + 1);
    // (a set crown width replaces the drawn one; the draw is still made, so the rest of the tree draws what the vanilla one does)
    let max_r = if p.t.leaf_radius.is_some() { p.t.leaf_radius() } else { drawn_r };
    if !(y > bottom(world) && y + height + 1 <= top(world, 128)) {
        return false;
    }
    if !conifer_box(world, p, x, y, z, height, bare, max_r, top(world, 128)) {
        return false;
    }
    let below = world.get_block(x, y - 1, z);
    if !(p.soil_ok(below) && y < top(world, 128) - height - 1) {
        return false;
    }
    p.dirt_under(world, x, y - 1, z);
    let mut r = 0;
    let mut yy = y + height;
    while yy >= y + bare {
        for xx in x - r..=x + r {
            let dx = xx - x;
            for zz in z - r..=z + r {
                let dz = zz - z;
                if (dx.abs() != r || dz.abs() != r || r <= 0) && !block::is_solid_render(world.get_block(xx, yy, zz)) {
                    p.put_leaf(world, xx, yy, zz);
                }
            }
        }
        if r >= 1 && yy == y + bare + 1 {
            r -= 1;
        } else if r < max_r {
            r += 1;
        }
        yy -= 1;
    }
    for k in 0..height - 1 {
        let b = world.get_block(x, y + k, z);
        if b == 0 || p.is_leaf(b) {
            p.put_log(world, x, y + k, z, 0);
        }
    }
    true
}

fn swamp(world: &mut World, random: &JavaRandom, p: &P, x: i32, mut y: i32, z: i32) -> bool {
    let h = p.t.height();
    let height = random.next_int_bounded(h[1] - h[0] + 1) + h[0];
    let lr = p.t.leaf_radius();
    while world.get_material(x, y - 1, z) == Material::Water {
        y -= 1;
    }
    if !(y > bottom(world) && y + height + 1 <= top(world, 128)) {
        return false;
    }
    let base = y;
    let ok = |b: i32, yy: i32| {
        if b != 0 && !p.is_leaf(b) {
            if b != WATER && b != FLOWING_WATER {
                return false;
            } else if yy > base {
                return false;
            }
        }
        true
    };
    if !clear_box(world, x, y, z, height, lr, top(world, 128), ok) {
        return false;
    }
    let below = world.get_block(x, y - 1, z);
    if !(p.soil_ok(below) && y < top(world, 128) - height - 1) {
        return false;
    }
    p.dirt_under(world, x, y - 1, z);
    for yy in y - 3 + height..=y + height {
        let dy = yy - (y + height);
        let r = lr - 1 - dy / 2;
        for xx in x - r..=x + r {
            let dx = xx - x;
            for zz in z - r..=z + r {
                let dz = zz - z;
                if (dx.abs() != r || dz.abs() != r || random.next_int_bounded(2) != 0 && dy != 0)
                    && !block::is_solid_render(world.get_block(xx, yy, zz))
                {
                    p.put_leaf(world, xx, yy, zz);
                }
            }
        }
    }
    for k in 0..height {
        let b = world.get_block(x, y + k, z);
        if b == 0 || p.is_leaf(b) || b == FLOWING_WATER || b == WATER {
            p.put_log(world, x, y + k, z, 0);
        }
    }
    for yy in y - 3 + height..=y + height {
        let dy = yy - (y + height);
        let r = lr - 1 - dy / 2;
        for xx in x - r..=x + r {
            for zz in z - r..=z + r {
                let b = world.get_block(xx, yy, zz);
                if p.leafy(b, xx, yy, zz) {
                    // (a dropped leaf draws the vanilla leaf's rolls and hangs no vine)
                    let real = p.is_leaf(b);
                    if random.next_int_bounded(4) == 0 && real && world.get_block(xx - 1, yy, zz) == 0 {
                        hanging_vines(world, xx - 1, yy, zz, 8);
                    }
                    if random.next_int_bounded(4) == 0 && real && world.get_block(xx + 1, yy, zz) == 0 {
                        hanging_vines(world, xx + 1, yy, zz, 2);
                    }
                    if random.next_int_bounded(4) == 0 && real && world.get_block(xx, yy, zz - 1) == 0 {
                        hanging_vines(world, xx, yy, zz - 1, 1);
                    }
                    if random.next_int_bounded(4) == 0 && real && world.get_block(xx, yy, zz + 1) == 0 {
                        hanging_vines(world, xx, yy, zz + 1, 4);
                    }
                }
            }
        }
    }
    true
}

fn bush(world: &mut World, random: &JavaRandom, p: &P, x: i32, mut y: i32, z: i32) -> bool {
    let lr = p.t.leaf_radius();
    // (the vanilla bush is 1 log tall: with no range, or a range of one number, nothing is drawn)
    let hr = p.t.height();
    let logs = if hr[1] > hr[0] { roll(random, hr) } else { hr[0] };
    loop {
        let b = world.get_block(x, y, z);
        if !((b == 0 || p.is_leaf(b)) && y > bottom(world)) {
            break;
        }
        y -= 1;
    }
    let b = world.get_block(x, y, z);
    if b == DIRT || b == GRASS {
        y += 1;
        for k in 0..logs {
            p.put_log(world, x, y + k, z, 0);
        }
        let top_log = y + logs - 1;
        for yy in top_log..=top_log + 2 {
            let r = lr - (yy - top_log);
            for xx in x - r..=x + r {
                let dx = xx - x;
                for zz in z - r..=z + r {
                    let dz = zz - z;
                    if (dx.abs() != r || dz.abs() != r || random.next_int_bounded(2) != 0) && !block::is_solid_render(world.get_block(xx, yy, zz)) {
                        p.put_leaf(world, xx, yy, zz);
                    }
                }
            }
        }
    }
    true
}

/// `GiantTreeFeature` (`leaves_ring` is its `placeLeavesRing`, called with (x, z, height) as vanilla does).
fn giant(world: &mut World, random: &JavaRandom, p: &P, x: i32, y: i32, z: i32) -> bool {
    let h = p.t.height();
    let size = h[0] + random.next_int_bounded(h[1] - 2 - h[0] + 1);
    let vines = p.t.vines();
    let height = random.next_int_bounded(3) + size;
    let mut clear = true;
    if !(y > bottom(world) && y + height + 1 <= top(world, 256)) {
        return false;
    }
    let top_r = p.t.leaf_radius().max(2);
    for yy in y..=y + 1 + height {
        let mut r = 2;
        if yy == y {
            r = 1;
        }
        if yy >= y + 1 + height - 2 {
            r = top_r;
        }
        let mut xx = x - r;
        while xx <= x + r && clear {
            let mut zz = z - r;
            while zz <= z + r && clear {
                if (bottom(world)..top(world, 256)).contains(&yy) {
                    let b = world.get_block(xx, yy, zz);
                    if b != 0 && !p.is_leaf(b) && b != GRASS && b != DIRT && !p.is_log(b) && b != SAPLING {
                        clear = false;
                    }
                } else {
                    clear = false;
                }
                zz += 1;
            }
            xx += 1;
        }
    }
    if !clear {
        return false;
    }
    let below = world.get_block(x, y - 1, z);
    if !(p.soil_ok(below) && y < top(world, 256) - height - 1) {
        return false;
    }
    if p.t.soil.is_empty() {
        world.set_block_with_metadata(x, y - 1, z, DIRT, 0, 2);
        world.set_block_with_metadata(x + 1, y - 1, z, DIRT, 0, 2);
        world.set_block_with_metadata(x, y - 1, z + 1, DIRT, 0, 2);
        world.set_block_with_metadata(x + 1, y - 1, z + 1, DIRT, 0, 2);
    }
    ring(world, random, p, x, z, y + height, p.t.leaf_radius());
    let mut yy = y + height - 2 - random.next_int_bounded(4);
    while yy > y + height / 2 {
        let angle = random.next_float() * std::f32::consts::PI * 2.0;
        let bx = x + (0.5 + crate::math_helper::cos(angle) * 4.0) as i32;
        let bz = z + (0.5 + crate::math_helper::sin(angle) * 4.0) as i32;
        ring(world, random, p, bx, bz, yy, 0);
        for k in 0..5 {
            let lx = x + (1.5 + crate::math_helper::cos(angle) * k as f32) as i32;
            let lz = z + (1.5 + crate::math_helper::sin(angle) * k as f32) as i32;
            p.put_log(world, lx, yy - 3 + k / 2, lz, 0);
        }
        yy -= 2 + random.next_int_bounded(4);
    }
    for k in 0..height {
        let b = world.get_block(x, y + k, z);
        if b == 0 || p.is_leaf(b) {
            p.put_log(world, x, y + k, z, 0);
            if vines && k > 0 {
                if random.next_int_bounded(3) > 0 && world.is_air(x - 1, y + k, z) {
                    set(world, x - 1, y + k, z, VINE, 8);
                }
                if random.next_int_bounded(3) > 0 && world.is_air(x, y + k, z - 1) {
                    set(world, x, y + k, z - 1, VINE, 1);
                }
            }
        }
        if k < height - 1 {
            let b = world.get_block(x + 1, y + k, z);
            if b == 0 || p.is_leaf(b) {
                p.put_log(world, x + 1, y + k, z, 0);
                if vines && k > 0 {
                    if random.next_int_bounded(3) > 0 && world.is_air(x + 2, y + k, z) {
                        set(world, x + 2, y + k, z, VINE, 2);
                    }
                    if random.next_int_bounded(3) > 0 && world.is_air(x + 1, y + k, z - 1) {
                        set(world, x + 1, y + k, z - 1, VINE, 1);
                    }
                }
            }
            let b = world.get_block(x + 1, y + k, z + 1);
            if b == 0 || p.is_leaf(b) {
                p.put_log(world, x + 1, y + k, z + 1, 0);
                if vines && k > 0 {
                    if random.next_int_bounded(3) > 0 && world.is_air(x + 2, y + k, z + 1) {
                        set(world, x + 2, y + k, z + 1, VINE, 2);
                    }
                    if random.next_int_bounded(3) > 0 && world.is_air(x + 1, y + k, z + 2) {
                        set(world, x + 1, y + k, z + 2, VINE, 4);
                    }
                }
            }
            let b = world.get_block(x, y + k, z + 1);
            if b == 0 || p.is_leaf(b) {
                p.put_log(world, x, y + k, z + 1, 0);
                if vines && k > 0 {
                    if random.next_int_bounded(3) > 0 && world.is_air(x - 1, y + k, z + 1) {
                        set(world, x - 1, y + k, z + 1, VINE, 8);
                    }
                    if random.next_int_bounded(3) > 0 && world.is_air(x, y + k, z + 2) {
                        set(world, x, y + k, z + 2, VINE, 4);
                    }
                }
            }
        }
    }
    true
}

/// `GiantTreeFeature.placeLeavesRing(world, x, y, z, radius, random)`, literally: it is called with (x, z, height), so `z` here is the height and
/// `y` the z coordinate.
fn ring(world: &mut World, random: &JavaRandom, p: &P, x: i32, y: i32, z: i32, radius: i32) {
    let depth = 2;
    for layer in z - depth..=z {
        let dl = layer - z;
        let r = radius + 1 - dl;
        for xx in x - r..=x + r + 1 {
            let dx = xx - x;
            for yy in y - r..=y + r + 1 {
                let dy = yy - y;
                if (dx >= 0 || dy >= 0 || dx * dx + dy * dy <= r * r)
                    && (dx <= 0 && dy <= 0 || dx * dx + dy * dy <= (r + 1) * (r + 1))
                    && (random.next_int_bounded(4) != 0 || dx * dx + dy * dy <= (r - 1) * (r - 1))
                {
                    let b = world.get_block(xx, layer, yy);
                    if b == 0 || p.is_leaf(b) {
                        p.put_leaf(world, xx, layer, yy);
                    }
                }
            }
        }
    }
}

/// `HugeMushroomFeature.place_variant` with the height range and the soil of the tree; the colour is `variant` or, absent, the vanilla draw.
fn huge_mushroom(world: &mut World, random: &JavaRandom, p: &P, x: i32, y: i32, z: i32) -> bool {
    let mut variant = random.next_int_bounded(2);
    match p.t.variant {
        Some(MushroomVariant::Brown) => variant = 0,
        Some(MushroomVariant::Red) => variant = 1,
        None => {}
    }
    let h = p.t.height();
    let height = random.next_int_bounded(h[1] - h[0] + 1) + h[0];
    let mut clear = true;
    if !(y > bottom(world) && y + height + 1 < top(world, 256)) {
        return false;
    }
    for yy in y..=y + 1 + height {
        let mut r = 3;
        if yy <= y + 3 {
            r = 0;
        }
        let mut xx = x - r;
        while xx <= x + r && clear {
            let mut zz = z - r;
            while zz <= z + r && clear {
                if (bottom(world)..top(world, 256)).contains(&yy) {
                    let b = world.get_block(xx, yy, zz);
                    if b != 0 && b != LEAVES {
                        clear = false;
                    }
                } else {
                    clear = false;
                }
                zz += 1;
            }
            xx += 1;
        }
    }
    if !clear {
        return false;
    }
    let below = world.get_block(x, y - 1, z);
    let soil_ok = if p.t.soil.is_empty() { below == DIRT || below == GRASS || below == MYCELIUM } else { p.t.soil.contains(&below) };
    if !soil_ok {
        return false;
    }
    let mut cap_bottom = y + height;
    if variant == 1 {
        cap_bottom = y + height - 3;
    }
    for yy in cap_bottom..=y + height {
        let mut r = 1;
        if yy < y + height {
            r += 1;
        }
        if variant == 0 {
            r = 3;
        }
        for xx in x - r..=x + r {
            for zz in z - r..=z + r {
                let mut meta = 5;
                if xx == x - r {
                    meta -= 1;
                }
                if xx == x + r {
                    meta += 1;
                }
                if zz == z - r {
                    meta -= 3;
                }
                if zz == z + r {
                    meta += 3;
                }
                if variant == 0 || yy < y + height {
                    if (xx == x - r || xx == x + r) && (zz == z - r || zz == z + r) {
                        continue;
                    }
                    if xx == x - (r - 1) && zz == z - r {
                        meta = 1;
                    }
                    if xx == x - r && zz == z - (r - 1) {
                        meta = 1;
                    }
                    if xx == x + (r - 1) && zz == z - r {
                        meta = 3;
                    }
                    if xx == x + r && zz == z - (r - 1) {
                        meta = 3;
                    }
                    if xx == x - (r - 1) && zz == z + r {
                        meta = 7;
                    }
                    if xx == x - r && zz == z + (r - 1) {
                        meta = 7;
                    }
                    if xx == x + (r - 1) && zz == z + r {
                        meta = 9;
                    }
                    if xx == x + r && zz == z + (r - 1) {
                        meta = 9;
                    }
                }
                if meta == 5 && yy < y + height {
                    meta = 0;
                }
                // vanilla's `y >= y + height - 1` is always false (kept)
                if (meta != 0 || y >= y + height - 1) && !block::is_solid_render(world.get_block(xx, yy, zz)) {
                    set(world, xx, yy, zz, BROWN_MUSHROOM_BLOCK + variant, meta);
                }
            }
        }
    }
    for k in 0..height {
        let b = world.get_block(x, y + k, z);
        if !block::is_solid_render(b) {
            set(world, x, y + k, z, BROWN_MUSHROOM_BLOCK + variant, 10);
        }
    }
    true
}

/// New: a 2 x 2 trunk (the giant tree's footprint and clearance) with the bushy spruce's cones stacked up it.
fn mega_spruce(world: &mut World, random: &JavaRandom, p: &P, x: i32, y: i32, z: i32) -> bool {
    let height = roll(random, p.t.height());
    let max_r = roll(random, p.t.radius());
    if !(y > bottom(world) && y + height + 1 <= top(world, 256)) {
        return false;
    }
    let mut clear = true;
    for yy in y..=y + 1 + height {
        let r = if yy == y { 1 } else { 2 };
        let mut xx = x - r;
        while xx <= x + r + 1 && clear {
            let mut zz = z - r;
            while zz <= z + r + 1 && clear {
                if (bottom(world)..top(world, 256)).contains(&yy) {
                    let b = world.get_block(xx, yy, zz);
                    if b != 0 && !p.is_leaf(b) && b != GRASS && b != DIRT && !p.is_log(b) && b != SAPLING {
                        clear = false;
                    }
                } else {
                    clear = false;
                }
                zz += 1;
            }
            xx += 1;
        }
    }
    if !clear {
        return false;
    }
    let below = world.get_block(x, y - 1, z);
    if !(p.soil_ok(below) && y < top(world, 256) - height - 1) {
        return false;
    }
    if p.t.soil.is_empty() {
        for (dx, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            world.set_block_with_metadata(x + dx, y - 1, z + dz, DIRT, 0, 2);
        }
    }
    let bare = 2 + height / 5;
    let leafy = height - bare;
    let mut r = random.next_int_bounded(2);
    let mut limit = 1;
    let mut reset_to = 0;
    for k in 0..=leafy {
        let yy = y + height - k;
        for xx in x - r..=x + 1 + r {
            let out_x = if xx < x { x - xx } else if xx > x + 1 { xx - (x + 1) } else { 0 };
            for zz in z - r..=z + 1 + r {
                let out_z = if zz < z { z - zz } else if zz > z + 1 { zz - (z + 1) } else { 0 };
                if (out_x != r || out_z != r || r <= 0) && !block::is_solid_render(world.get_block(xx, yy, zz)) {
                    p.put_leaf(world, xx, yy, zz);
                }
            }
        }
        if r >= limit {
            r = reset_to;
            reset_to = 1;
            limit += 1;
            if limit > max_r {
                limit = max_r;
            }
        } else {
            r += 1;
        }
    }
    for k in 0..height {
        for (dx, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            if (dx, dz) != (0, 0) && k >= height - 1 {
                continue;
            }
            let b = world.get_block(x + dx, y + k, z + dz);
            if b == 0 || p.is_leaf(b) {
                p.put_log(world, x + dx, y + k, z + dz, 0);
            }
        }
    }
    true
}

/// New: `height` (default 4 to 6) logs lying in a row on level ground; one in four of them gets mossy cobblestone or a mushroom on top.
fn fallen_log(world: &mut World, random: &JavaRandom, p: &P, x: i32, y: i32, z: i32) -> bool {
    let len = roll(random, p.t.height());
    let dir = random.next_int_bounded(4);
    let (dx, dz, axis) = match dir {
        0 => (1, 0, 4),
        1 => (-1, 0, 4),
        2 => (0, 1, 8),
        _ => (0, -1, 8),
    };
    if y <= bottom(world) || y + 2 > top(world, 256) {
        return false;
    }
    // the run of logs: air above ground that holds a log up
    let mut run = 0;
    for i in 0..len {
        let (px, pz) = (x + dx * i, z + dz * i);
        let below = world.get_block(px, y - 1, pz);
        if !world.is_air(px, y, pz) || !block::is_solid_render(below) || p.is_leaf(below) {
            break;
        }
        run += 1;
    }
    if run < 2 {
        return false;
    }
    for i in 0..run {
        p.put_log(world, x + dx * i, y, z + dz * i, axis);
    }
    if random.next_int_bounded(4) == 0 {
        let i = random.next_int_bounded(run);
        let (px, pz) = (x + dx * i, z + dz * i);
        if world.is_air(px, y + 1, pz) {
            if random.next_int_bounded(2) == 0 {
                set(world, px, y + 1, pz, MOSSY_COBBLE, 0);
            } else {
                set(world, px, y + 1, pz, 39 + random.next_int_bounded(2), 0);
            }
        }
    }
    true
}

/// New: a bare trunk (default 4 to 7 tall) with one to three short log branches in its upper half.
fn dead_tree(world: &mut World, random: &JavaRandom, p: &P, x: i32, y: i32, z: i32) -> bool {
    let height = roll(random, p.t.height());
    if !(y > bottom(world) && y + height + 2 <= top(world, 256)) {
        return false;
    }
    for k in 0..=height {
        let b = world.get_block(x, y + k, z);
        if b != 0 && !p.is_leaf(b) {
            return false;
        }
    }
    let below = world.get_block(x, y - 1, z);
    if !(p.soil_ok(below) && !matches!(below, WATER | FLOWING_WATER)) {
        return false;
    }
    p.dirt_under(world, x, y - 1, z);
    for k in 0..height {
        p.put_log(world, x, y + k, z, 0);
    }
    let branches = 1 + random.next_int_bounded(3);
    for _ in 0..branches {
        let by = y + height / 2 + random.next_int_bounded((height - height / 2 - 1).max(1));
        let dir = random.next_int_bounded(4);
        let len = 1 + random.next_int_bounded(2);
        let (dx, dz, axis) = match dir {
            0 => (1, 0, 4),
            1 => (-1, 0, 4),
            2 => (0, 1, 8),
            _ => (0, -1, 8),
        };
        let mut last = (x, z);
        for i in 1..=len {
            let (px, pz) = (x + dx * i, z + dz * i);
            let b = world.get_block(px, by, pz);
            if b != 0 && !p.is_leaf(b) {
                break;
            }
            p.put_log(world, px, by, pz, axis);
            last = (px, pz);
        }
        if last != (x, z) && random.next_int_bounded(2) == 0 && world.is_air(last.0, by + 1, last.1) {
            p.put_log(world, last.0, by + 1, last.1, 0);
        }
    }
    true
}
