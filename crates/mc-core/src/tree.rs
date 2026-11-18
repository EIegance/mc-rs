//! Tree features (`net.minecraft.world.gen.feature.*Tree*`, `BushFeature`, `HugeMushroomFeature`), bug-for-bug.
//! Worldgen trees are constructed with `notifyNeighbors = false`: their `setBlock` uses flags 2. Saplings construct
//! them with `true` (flags 3); [`World::feature_notify`] carries that flag while a sapling grows.
#![deny(clippy::disallowed_methods)] // worldgen: no platform libm, use mc_jvm::det_math

// Conditions and constants are kept in the original's form (e.g. `y + height + 1 <= top(world, 256)`, `!(h < x)`, 3.14159).
#![allow(
    clippy::int_plus_one,
    clippy::if_same_then_else,
    clippy::needless_range_loop,
    clippy::too_many_arguments,
    clippy::approx_constant,
    clippy::neg_cmp_op_on_partial_ord
)]

use crate::block::{self, Material};
use crate::math_helper::{self, floor_d};
use crate::world::World;
use mc_jvm::{java_math, JavaRandom};

const GRASS: i32 = 2;
const DIRT: i32 = 3;
const FLOWING_WATER: i32 = 8;
const WATER: i32 = 9;
const LOG: i32 = 17;
const LEAVES: i32 = 18;
const VINE: i32 = 106;
const COCOA: i32 = 127;

/// `Facings.X_OFFSET`, `Z_OFFSET`, `OPPOSITE`.
const FACING_X: [i32; 4] = [0, -1, 0, 1];
const FACING_Z: [i32; 4] = [1, 0, -1, 0];
const OPPOSITE: [usize; 4] = [2, 3, 0, 1];

/// `Feature.setBlockWithMetadata`: flags 3 when the feature notifies neighbours (sapling growth), else 2.
pub(crate) fn set(world: &mut World, x: i32, y: i32, z: i32, id: i32, meta: i32) {
    let flags = if world.feature_notify { 3 } else { 2 };
    world.set_block_with_metadata(x, y, z, id, meta, flags);
    WRITES.with(|w| {
        if let Some(v) = w.borrow_mut().as_mut() {
            v.push((x, y, z));
        }
    });
}

thread_local! {
    /// The cells [`set`] wrote while [`record_writes`] runs (TREES-T1 decorations: a custom tree is decorated on the blocks it wrote itself).
    static WRITES: std::cell::RefCell<Option<Vec<(i32, i32, i32)>>> = const { std::cell::RefCell::new(None) };
}

/// Runs `f` and returns its result and every cell the tree generators wrote meanwhile (in write order, a cell may repeat). Draws nothing and
/// changes no block, so a recorded tree is the tree it was.
pub(crate) fn record_writes<R>(f: impl FnOnce() -> R) -> (R, Vec<(i32, i32, i32)>) {
    let outer = WRITES.with(|w| w.replace(Some(Vec::new())));
    let r = f();
    let mine = WRITES.with(|w| w.replace(None)).unwrap_or_default();
    WRITES.with(|w| {
        *w.borrow_mut() = outer.map(|mut o| {
            o.extend_from_slice(&mine);
            o
        });
    });
    (r, mine)
}

/// The y limit of a tree's space (WG-D7): `vanilla` (256, or the 128 some trees carry in 1.6.4) in a world with the vanilla bounds, the top
/// of the world in a world with a high band, so trees grow on tall peaks.
#[inline]
pub(crate) fn top(world: &World, vanilla: i32) -> i32 {
    let b = world.bounds();
    if b.is_vanilla() {
        vanilla
    } else {
        b.max_y
    }
}

/// The lowest row a tree may use (DEEP-AUDIT): 0 in a world with the vanilla bounds (the vanilla `y >= 1` and `0..top` tests), the world's bottom
/// row in a world with a Deep, so a sapling planted below y 0 grows like one above it.
#[inline]
pub(crate) fn bottom(world: &World) -> i32 {
    world.bounds().min_y.min(0)
}

/// `TreeFeature(notify, baseHeight, logVariant, leavesVariant, placeVines)`: oak (4, 0, 0, false) and the small
/// jungle tree (4 + nextInt(7), 3, 3, true) with vines and cocoa.
pub struct TreeFeature {
    pub base_height: i32,
    pub log_variant: i32,
    pub leaves_variant: i32,
    pub place_vines: bool,
}

impl TreeFeature {
    /// `new TreeFeature(false)`: the plain oak.
    pub fn oak() -> Self {
        Self { base_height: 4, log_variant: 0, leaves_variant: 0, place_vines: false }
    }

    pub fn place(&self, world: &mut World, random: &JavaRandom, x: i32, y: i32, z: i32) -> bool {
        let height = random.next_int_bounded(3) + self.base_height;
        let mut clear = true;
        if !(y > bottom(world) && y + height + 1 <= top(world, 256)) {
            return false;
        }
        // (the outer loop does not stop when blocked; only the inner loops check `clear`)
        for yy in y..=y + 1 + height {
            let mut r = 1;
            if yy == y {
                r = 0;
            }
            if yy >= y + 1 + height - 2 {
                r = 2;
            }
            let mut xx = x - r;
            while xx <= x + r && clear {
                let mut zz = z - r;
                while zz <= z + r && clear {
                    if (bottom(world)..top(world, 256)).contains(&yy) {
                        let b = world.get_block(xx, yy, zz);
                        if b != 0 && b != LEAVES && b != GRASS && b != DIRT && b != LOG {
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
        if !((below == GRASS || below == DIRT) && y < top(world, 256) - height - 1) {
            return false;
        }
        set(world, x, y - 1, z, DIRT, 0);
        let leaves_depth = 3;
        let extra = 0;
        for yy in y - leaves_depth + height..=y + height {
            let dy = yy - (y + height);
            let r = extra + 1 - dy / 2;
            for xx in x - r..=x + r {
                let dx = xx - x;
                for zz in z - r..=z + r {
                    let dz = zz - z;
                    if dx.abs() != r || dz.abs() != r || random.next_int_bounded(2) != 0 && dy != 0 {
                        let b = world.get_block(xx, yy, zz);
                        if b == 0 || b == LEAVES {
                            set(world, xx, yy, zz, LEAVES, self.leaves_variant);
                        }
                    }
                }
            }
        }
        for k in 0..height {
            let b = world.get_block(x, y + k, z);
            if b == 0 || b == LEAVES {
                set(world, x, y + k, z, LOG, self.log_variant);
                if self.place_vines && k > 0 {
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
        if self.place_vines {
            for yy in y - 3 + height..=y + height {
                let dy = yy - (y + height);
                let r = 2 - dy / 2;
                for xx in x - r..=x + r {
                    for zz in z - r..=z + r {
                        if world.get_block(xx, yy, zz) == LEAVES {
                            if random.next_int_bounded(4) == 0 && world.get_block(xx - 1, yy, zz) == 0 {
                                hanging_vines(world, xx - 1, yy, zz, 8);
                            }
                            if random.next_int_bounded(4) == 0 && world.get_block(xx + 1, yy, zz) == 0 {
                                hanging_vines(world, xx + 1, yy, zz, 2);
                            }
                            if random.next_int_bounded(4) == 0 && world.get_block(xx, yy, zz - 1) == 0 {
                                hanging_vines(world, xx, yy, zz - 1, 1);
                            }
                            if random.next_int_bounded(4) == 0 && world.get_block(xx, yy, zz + 1) == 0 {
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
}

/// `placeVines` of `TreeFeature` / `placeVine` of `SwampTreeFeature`: the vine, then up to 4 more below while air.
pub(crate) fn hanging_vines(world: &mut World, x: i32, y: i32, z: i32, meta: i32) {
    set(world, x, y, z, VINE, meta);
    let mut yy = y;
    let mut left = 4;
    loop {
        yy -= 1;
        if !(world.get_block(x, yy, z) == 0 && left > 0) {
            break;
        }
        set(world, x, yy, z, VINE, meta);
        left -= 1;
    }
}

/// The clearance check of the birch and swamp trees (`r` 0 at the base, 1, then `top_r` for the top two layers),
/// with the trees' different "acceptable block" rules and the outer loop not checking `clear`.
fn birch_like_clear(
    world: &mut World,
    x: i32,
    y: i32,
    z: i32,
    height: i32,
    top_r: i32,
    max_y: i32,
    ok: impl Fn(i32, i32) -> bool,
) -> bool {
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

/// `BirchTreeFeature(notify)`: the birch (`Biome.spruceTree` field in these mappings), 5-7 tall.
pub struct BirchTreeFeature;

impl BirchTreeFeature {
    pub fn place(&self, world: &mut World, random: &JavaRandom, x: i32, y: i32, z: i32) -> bool {
        let height = random.next_int_bounded(3) + 5;
        if !(y > bottom(world) && y + height + 1 <= top(world, 256)) {
            return false;
        }
        if !birch_like_clear(world, x, y, z, height, 2, top(world, 256), |b, _| b == 0 || b == LEAVES) {
            return false;
        }
        let below = world.get_block(x, y - 1, z);
        if !((below == GRASS || below == DIRT) && y < top(world, 256) - height - 1) {
            return false;
        }
        set(world, x, y - 1, z, DIRT, 0);
        for yy in y - 3 + height..=y + height {
            let dy = yy - (y + height);
            let r = 1 - dy / 2;
            for xx in x - r..=x + r {
                let dx = xx - x;
                for zz in z - r..=z + r {
                    let dz = zz - z;
                    if dx.abs() != r || dz.abs() != r || random.next_int_bounded(2) != 0 && dy != 0 {
                        let b = world.get_block(xx, yy, zz);
                        if b == 0 || b == LEAVES {
                            set(world, xx, yy, zz, LEAVES, 2);
                        }
                    }
                }
            }
        }
        for k in 0..height {
            let b = world.get_block(x, y + k, z);
            if b == 0 || b == LEAVES {
                set(world, x, y + k, z, LOG, 2);
            }
        }
        true
    }
}

/// The spruce/pine clearance check: radius 0 below `trunk_only`, else `r`; both loops stop when blocked.
fn conifer_clear(world: &mut World, x: i32, y: i32, z: i32, height: i32, trunk_only: i32, r: i32, max_y: i32) -> bool {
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
        yy += 1;
    }
    clear
}

/// `SpruceTreeFeature(notify)`: the bushy taiga spruce.
pub struct SpruceTreeFeature;

impl SpruceTreeFeature {
    pub fn place(&self, world: &mut World, random: &JavaRandom, x: i32, y: i32, z: i32) -> bool {
        let height = random.next_int_bounded(4) + 6;
        let bare = 1 + random.next_int_bounded(2);
        let leafy = height - bare;
        let max_r = 2 + random.next_int_bounded(2);
        if !(y > bottom(world) && y + height + 1 <= top(world, 256)) {
            return false;
        }
        if !conifer_clear(world, x, y, z, height, bare, max_r, top(world, 256)) {
            return false;
        }
        let below = world.get_block(x, y - 1, z);
        if !((below == GRASS || below == DIRT) && y < top(world, 256) - height - 1) {
            return false;
        }
        set(world, x, y - 1, z, DIRT, 0);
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
                        set(world, xx, yy, zz, LEAVES, 1);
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
            if b == 0 || b == LEAVES {
                set(world, x, y + k, z, LOG, 1);
            }
        }
        true
    }
}

/// `PineTreeFeature`: the tall taiga pine (note its 128 height limit).
pub struct PineTreeFeature;

impl PineTreeFeature {
    pub fn place(&self, world: &mut World, random: &JavaRandom, x: i32, y: i32, z: i32) -> bool {
        let height = random.next_int_bounded(5) + 7;
        let bare = height - random.next_int_bounded(2) - 3;
        let leafy = height - bare;
        let max_r = 1 + random.next_int_bounded(leafy + 1);
        if !(y > bottom(world) && y + height + 1 <= top(world, 128)) {
            return false;
        }
        if !conifer_clear(world, x, y, z, height, bare, max_r, top(world, 128)) {
            return false;
        }
        let below = world.get_block(x, y - 1, z);
        if !((below == GRASS || below == DIRT) && y < top(world, 128) - height - 1) {
            return false;
        }
        set(world, x, y - 1, z, DIRT, 0);
        let mut r = 0;
        let mut yy = y + height;
        while yy >= y + bare {
            for xx in x - r..=x + r {
                let dx = xx - x;
                for zz in z - r..=z + r {
                    let dz = zz - z;
                    if (dx.abs() != r || dz.abs() != r || r <= 0) && !block::is_solid_render(world.get_block(xx, yy, zz)) {
                        set(world, xx, yy, zz, LEAVES, 1);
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
            if b == 0 || b == LEAVES {
                set(world, x, y + k, z, LOG, 1);
            }
        }
        true
    }
}

/// `SwampTreeFeature`: sinks through water, wide canopy, hanging vines (128 height limit).
pub struct SwampTreeFeature;

impl SwampTreeFeature {
    pub fn place(&self, world: &mut World, random: &JavaRandom, x: i32, mut y: i32, z: i32) -> bool {
        let height = random.next_int_bounded(4) + 5;
        while world.get_material(x, y - 1, z) == Material::Water {
            y -= 1;
        }
        if !(y > bottom(world) && y + height + 1 <= top(world, 128)) {
            return false;
        }
        let base = y;
        let ok = |b: i32, yy: i32| {
            if b != 0 && b != LEAVES {
                if b != WATER && b != FLOWING_WATER {
                    return false;
                } else if yy > base {
                    return false;
                }
            }
            true
        };
        if !birch_like_clear(world, x, y, z, height, 3, top(world, 128), ok) {
            return false;
        }
        let below = world.get_block(x, y - 1, z);
        if !((below == GRASS || below == DIRT) && y < top(world, 128) - height - 1) {
            return false;
        }
        set(world, x, y - 1, z, DIRT, 0);
        for yy in y - 3 + height..=y + height {
            let dy = yy - (y + height);
            let r = 2 - dy / 2;
            for xx in x - r..=x + r {
                let dx = xx - x;
                for zz in z - r..=z + r {
                    let dz = zz - z;
                    if (dx.abs() != r || dz.abs() != r || random.next_int_bounded(2) != 0 && dy != 0)
                        && !block::is_solid_render(world.get_block(xx, yy, zz))
                    {
                        set(world, xx, yy, zz, LEAVES, 0);
                    }
                }
            }
        }
        for k in 0..height {
            let b = world.get_block(x, y + k, z);
            if b == 0 || b == LEAVES || b == FLOWING_WATER || b == WATER {
                set(world, x, y + k, z, LOG, 0);
            }
        }
        for yy in y - 3 + height..=y + height {
            let dy = yy - (y + height);
            let r = 2 - dy / 2;
            for xx in x - r..=x + r {
                for zz in z - r..=z + r {
                    if world.get_block(xx, yy, zz) == LEAVES {
                        if random.next_int_bounded(4) == 0 && world.get_block(xx - 1, yy, zz) == 0 {
                            hanging_vines(world, xx - 1, yy, zz, 8);
                        }
                        if random.next_int_bounded(4) == 0 && world.get_block(xx + 1, yy, zz) == 0 {
                            hanging_vines(world, xx + 1, yy, zz, 2);
                        }
                        if random.next_int_bounded(4) == 0 && world.get_block(xx, yy, zz - 1) == 0 {
                            hanging_vines(world, xx, yy, zz - 1, 1);
                        }
                        if random.next_int_bounded(4) == 0 && world.get_block(xx, yy, zz + 1) == 0 {
                            hanging_vines(world, xx, yy, zz + 1, 4);
                        }
                    }
                }
            }
        }
        true
    }
}

/// `BushFeature(logVariant, leavesVariant)`: the jungle bush.
pub struct BushFeature {
    pub log_variant: i32,
    pub leaves_variant: i32,
}

impl BushFeature {
    pub fn place(&self, world: &mut World, random: &JavaRandom, x: i32, mut y: i32, z: i32) -> bool {
        loop {
            let b = world.get_block(x, y, z);
            if !((b == 0 || b == LEAVES) && y > bottom(world)) {
                break;
            }
            y -= 1;
        }
        let b = world.get_block(x, y, z);
        if b == DIRT || b == GRASS {
            y += 1;
            set(world, x, y, z, LOG, self.log_variant);
            for yy in y..=y + 2 {
                let r = 2 - (yy - y);
                for xx in x - r..=x + r {
                    let dx = xx - x;
                    for zz in z - r..=z + r {
                        let dz = zz - z;
                        if (dx.abs() != r || dz.abs() != r || random.next_int_bounded(2) != 0)
                            && !block::is_solid_render(world.get_block(xx, yy, zz))
                        {
                            set(world, xx, yy, zz, LEAVES, self.leaves_variant);
                        }
                    }
                }
            }
        }
        true
    }
}

const SAPLING: i32 = 6;
const MYCELIUM: i32 = 110;
const BROWN_MUSHROOM_BLOCK: i32 = 99;

/// `LargeOakTreeFeature.MINOR_AXES`.
const MINOR_AXES: [usize; 6] = [2, 0, 0, 1, 2, 1];

/// `Math.pow(x, 2.0)`: `x * x` on both platforms (`java_math::pow2`, D29 / D240).
fn sq(x: f64) -> f64 {
    java_math::pow2(x)
}

/// `Math.abs(int)` (`MIN_VALUE` stays negative).
fn iabs(x: i32) -> i32 {
    x.wrapping_abs()
}

/// `LargeOakTreeFeature(false)`: the big oak. **Stateful, bug-for-bug:** vanilla keeps one instance per biome
/// (`Biome.largeTree`) for the life of the JVM, and `height` is only rolled while it is 0, so after its first
/// placement an instance keeps that height (lowered by `canPlace` when the trunk line is blocked at >= 6) for every
/// later big oak of that biome. Callers must likewise keep one instance per biome (D31). `prepare` (the decorator
/// calls `prepare(1.0, 1.0, 1.0)` before each placement) also changes the instance for good.
#[derive(Clone, Debug)]
pub struct LargeOakTreeFeature {
    random: JavaRandom,
    origin: [i32; 3],
    pub height: i32,
    trunk_height: i32,
    trunk_scale: f64,
    branch_slope: f64,
    branch_length_scale: f64,
    foliage_density: f64,
    trunk_width: i32,
    max_trunk_height: i32,
    foliage_cluster_height: i32,
    branches: Vec<[i32; 4]>,
    /// (WG-TREES) The lowest height `place` rolls (vanilla 5) and the blocks of the trunk and the foliage (17 / 18, species 0).
    height_base: i32,
    log_id: i32,
    log_meta: i32,
    leaf_id: i32,
    leaf_meta: i32,
    /// (TREES-T1) The radius of the middle layers of a foliage cluster (vanilla 3; the end layers are one less).
    cluster_mid: f32,
    /// (TREES-T1) The share of leaves that grow and the random that decides (None = all, vanilla).
    leaf_keep: Option<(f64, JavaRandom)>,
}

impl Default for LargeOakTreeFeature {
    fn default() -> Self {
        Self::new()
    }
}

impl LargeOakTreeFeature {
    /// `new LargeOakTreeFeature(notify)`: a fresh instance (worldgen keeps one per biome, D31; saplings make a new one
    /// each time, with neighbour updates via `World::feature_notify`). Its `Random` is unseeded in vanilla, but always
    /// reseeded before use.
    /// (`branchDensity` = 1.0 is never read in vanilla and is omitted.)
    pub fn new() -> Self {
        Self {
            random: JavaRandom::new(0),
            origin: [0, 0, 0],
            height: 0,
            trunk_height: 0,
            trunk_scale: 0.618,
            branch_slope: 0.381,
            branch_length_scale: 1.0,
            foliage_density: 1.0,
            trunk_width: 1,
            max_trunk_height: 12,
            foliage_cluster_height: 4,
            branches: Vec::new(),
            height_base: 5,
            log_id: LOG,
            log_meta: 0,
            leaf_id: LEAVES,
            leaf_meta: 0,
            cluster_mid: 3.0,
            leaf_keep: None,
        }
    }

    /// (WG-TREES) A custom big oak: `height` rolls `base ..= base + span - 1`, the branches rise by `slope` (vanilla 0.381), the foliage is
    /// `density` thick (vanilla 1.0, which `prepare` sets) and the blocks are the given ones. With the vanilla numbers the tree is the
    /// vanilla one. `prepare(1.0, 1.0, density)` is applied here.
    pub fn custom(base: i32, span: i32, slope: f64, density: f64, log: [i32; 2], leaves: [i32; 2]) -> Self {
        let mut f = Self::new();
        f.prepare(1.0, 1.0, density);
        f.height_base = base;
        f.max_trunk_height = span;
        f.branch_slope = slope;
        f.log_id = log[0];
        f.log_meta = log[1];
        f.leaf_id = leaves[0];
        f.leaf_meta = leaves[1];
        f
    }

    /// (TREES-T1) The foliage clusters are `mid` blocks wide in their middle layers (vanilla 3.0) and one less at the ends, and `keep` of the
    /// leaves grow (decided by `rnd`, a random of its own).
    pub fn with_foliage(mut self, mid: f32, keep: Option<(f64, JavaRandom)>) -> Self {
        self.cluster_mid = mid;
        self.leaf_keep = keep;
        self
    }

    /// `prepare(d0, d1, d2)`. Note `foliageClusterHeight` is never set back to 4.
    pub fn prepare(&mut self, d0: f64, d1: f64, d2: f64) {
        self.max_trunk_height = (d0 * 12.0) as i32;
        if d0 > 0.5 {
            self.foliage_cluster_height = 5;
        }
        self.branch_length_scale = d1;
        self.foliage_density = d2;
    }

    fn make_branches(&mut self, world: &mut World) {
        self.trunk_height = (self.height as f64 * self.trunk_scale) as i32;
        if self.trunk_height >= self.height {
            self.trunk_height = self.height - 1;
        }
        let mut per_layer = (1.382 + sq(self.foliage_density * self.height as f64 / 13.0)) as i32;
        if per_layer < 1 {
            per_layer = 1;
        }
        // vanilla: new int[per_layer * height][4], filled up to `count`
        let capacity = per_layer.wrapping_mul(self.height) as usize;
        let mut list: Vec<[i32; 4]> = Vec::with_capacity(capacity);
        let mut y = self.origin[1] + self.height - self.foliage_cluster_height;
        let trunk_top = self.origin[1] + self.trunk_height;
        let mut layer = y - self.origin[1];
        list.push([self.origin[0], y, self.origin[2], trunk_top]);
        y -= 1;
        while layer >= 0 {
            let mut k = 0;
            let shape = self.get_tree_shape(layer);
            if shape < 0.0 {
                y -= 1;
                layer -= 1;
            } else {
                let half = 0.5;
                while k < per_layer {
                    let len = self.branch_length_scale * (shape as f64 * (self.random.next_float() as f64 + 0.328));
                    let angle = self.random.next_float() as f64 * 2.0 * 3.14159;
                    let bx = floor_d(len * java_math::sin(angle) + self.origin[0] as f64 + half);
                    let bz = floor_d(len * java_math::cos(angle) + self.origin[2] as f64 + half);
                    let tip = [bx, y, bz];
                    let above = [bx, y + self.foliage_cluster_height, bz];
                    if self.try_branch(world, tip, above) == -1 {
                        let mut base = [self.origin[0], self.origin[1], self.origin[2]];
                        let dist =
                            (sq(iabs(self.origin[0] - tip[0]) as f64) + sq(iabs(self.origin[2] - tip[2]) as f64)).sqrt();
                        let drop = dist * self.branch_slope;
                        if tip[1] as f64 - drop > trunk_top as f64 {
                            base[1] = trunk_top;
                        } else {
                            // (`(int)` of an absolute row: a floor in a world with rows below 0, where the truncation toward zero would move the branch's
                            // base a row up under y 0; the same cast for every row above)
                            let v = tip[1] as f64 - drop;
                            base[1] = if world.bounds().min_y < 0 { floor_d(v) } else { v as i32 };
                        }
                        if self.try_branch(world, base, tip) == -1 {
                            assert!(list.len() < capacity, "ArrayIndexOutOfBoundsException in makeBranches");
                            list.push([bx, y, bz, base[1]]);
                        }
                    }
                    k += 1;
                }
                y -= 1;
                layer -= 1;
            }
        }
        self.branches = list;
    }

    fn place_cluster(&self, world: &mut World, x: i32, y: i32, z: i32, shape: f32, major: usize, cluster_block: i32) {
        let r = (shape as f64 + 0.618) as i32;
        let a1 = MINOR_AXES[major];
        let a2 = MINOR_AXES[major + 3];
        let center = [x, y, z];
        let mut pos = [0, 0, 0];
        pos[major] = center[major];
        let mut i = -r;
        while i <= r {
            pos[a1] = center[a1] + i;
            let mut j = -r;
            while j <= r {
                let d = sq(iabs(i) as f64 + 0.5) + sq(iabs(j) as f64 + 0.5);
                if d > (shape * shape) as f64 {
                    j += 1;
                } else {
                    pos[a2] = center[a2] + j;
                    let b = world.get_block(pos[0], pos[1], pos[2]);
                    if b != 0 && b != LEAVES {
                        j += 1;
                    } else {
                        if self.leaf_keep.as_ref().is_none_or(|(k, rnd)| rnd.next_double() < *k) {
                            set(world, pos[0], pos[1], pos[2], cluster_block, self.leaf_meta);
                        }
                        j += 1;
                    }
                }
            }
            i += 1;
        }
    }

    fn get_tree_shape(&self, layer: i32) -> f32 {
        // bytecode: (double)(float)this.height * 0.3
        if (layer as f64) < self.height as f32 as f64 * 0.3 {
            return -1.618;
        }
        let half = self.height as f32 / 2.0;
        let off = self.height as f32 / 2.0 - layer as f32;
        let r = if off == 0.0 {
            half
        } else if off.abs() >= half {
            0.0
        } else {
            mc_jvm::java_math::sqrt(sq(half.abs() as f64) - sq(off.abs() as f64)) as f32
        };
        r * 0.5
    }

    fn get_cluster_shape(&self, layer: i32) -> f32 {
        if layer < 0 || layer >= self.foliage_cluster_height {
            -1.0
        } else if layer != 0 && layer != self.foliage_cluster_height - 1 {
            self.cluster_mid
        } else {
            self.cluster_mid - 1.0
        }
    }

    fn place_foliage_cluster(&self, world: &mut World, x: i32, base_y: i32, z: i32) {
        let mut y = base_y;
        let end = base_y + self.foliage_cluster_height;
        while y < end {
            let shape = self.get_cluster_shape(y - base_y);
            self.place_cluster(world, x, y, z, shape, 1, self.leaf_id);
            y += 1;
        }
    }

    /// `placeBranch(from, to, log)`: a line of logs, oriented by its larger horizontal extent (metadata 4 / 8).
    fn place_branch(&self, world: &mut World, from: [i32; 3], to: [i32; 3], log: i32) {
        let mut d = [0, 0, 0];
        let mut major = 0usize;
        for i in 0..3 {
            d[i] = to[i].wrapping_sub(from[i]);
            if iabs(d[i]) > iabs(d[major]) {
                major = i;
            }
        }
        if d[major] != 0 {
            let a1 = MINOR_AXES[major];
            let a2 = MINOR_AXES[major + 3];
            let step = if d[major] > 0 { 1 } else { -1 };
            let s1 = d[a1] as f64 / d[major] as f64;
            let s2 = d[a2] as f64 / d[major] as f64;
            let mut p = [0, 0, 0];
            let mut i = 0;
            let end = d[major] + step;
            while i != end {
                p[major] = floor_d((from[major] + i) as f64 + 0.5);
                p[a1] = floor_d(from[a1] as f64 + i as f64 * s1 + 0.5);
                p[a2] = floor_d(from[a2] as f64 + i as f64 * s2 + 0.5);
                let mut meta = 0;
                let ax = iabs(p[0] - from[0]);
                let az = iabs(p[2] - from[2]);
                let m = ax.max(az);
                if m > 0 {
                    if ax == m {
                        meta = 4;
                    } else if az == m {
                        meta = 8;
                    }
                }
                set(world, p[0], p[1], p[2], log, meta | self.log_meta);
                i += step;
            }
        }
    }

    fn place_foliage(&self, world: &mut World) {
        for b in &self.branches {
            self.place_foliage_cluster(world, b[0], b[1], b[2]);
        }
    }

    fn should_place_branch(&self, height: i32) -> bool {
        !((height as f64) < self.height as f64 * 0.2)
    }

    fn place_trunk(&self, world: &mut World) {
        let (x, y, top, z) = (self.origin[0], self.origin[1], self.origin[1] + self.trunk_height, self.origin[2]);
        let mut from = [x, y, z];
        let mut to = [x, top, z];
        self.place_branch(world, from, to, self.log_id);
        if self.trunk_width == 2 {
            from[0] += 1;
            to[0] += 1;
            self.place_branch(world, from, to, self.log_id);
            from[2] += 1;
            to[2] += 1;
            self.place_branch(world, from, to, self.log_id);
            from[0] += -1;
            to[0] += -1;
            self.place_branch(world, from, to, self.log_id);
        }
    }

    fn place_branches(&self, world: &mut World) {
        let mut base = [self.origin[0], self.origin[1], self.origin[2]];
        for b in &self.branches {
            let tip = [b[0], b[1], b[2]];
            base[1] = b[3];
            let h = base[1] - self.origin[1];
            if self.should_place_branch(h) {
                self.place_branch(world, base, tip, self.log_id);
            }
        }
    }

    /// `tryBranch(from, to)`: -1 if the line (no +0.5 rounding, unlike `placeBranch`) is all air/leaves, else the
    /// distance along the major axis to the first obstacle.
    fn try_branch(&self, world: &mut World, from: [i32; 3], to: [i32; 3]) -> i32 {
        let mut d = [0, 0, 0];
        let mut major = 0usize;
        for i in 0..3 {
            d[i] = to[i].wrapping_sub(from[i]);
            if iabs(d[i]) > iabs(d[major]) {
                major = i;
            }
        }
        if d[major] == 0 {
            return -1;
        }
        let a1 = MINOR_AXES[major];
        let a2 = MINOR_AXES[major + 3];
        let step = if d[major] > 0 { 1 } else { -1 };
        let s1 = d[a1] as f64 / d[major] as f64;
        let s2 = d[a2] as f64 / d[major] as f64;
        let mut p = [0, 0, 0];
        let mut i = 0;
        let end = d[major] + step;
        while i != end {
            p[major] = from[major] + i;
            p[a1] = floor_d(from[a1] as f64 + i as f64 * s1);
            p[a2] = floor_d(from[a2] as f64 + i as f64 * s2);
            let b = world.get_block(p[0], p[1], p[2]);
            if b != 0 && b != LEAVES {
                break;
            }
            i += step;
        }
        if i == end { -1 } else { iabs(i) }
    }

    fn can_place(&mut self, world: &mut World) -> bool {
        let from = self.origin;
        let to = [self.origin[0], self.origin[1] + self.height - 1, self.origin[2]];
        let below = world.get_block(self.origin[0], self.origin[1] - 1, self.origin[2]);
        if below != GRASS && below != DIRT {
            return false;
        }
        let free = self.try_branch(world, from, to);
        if free == -1 {
            return true;
        }
        if free < 6 {
            return false;
        }
        self.height = free;
        true
    }

    /// `place`. Takes one `nextLong()` from `random` (the seed of its own `Random`), whatever happens. No height
    /// limit check: parts above y 255 are silently not placed.
    pub fn place(&mut self, world: &mut World, random: &JavaRandom, x: i32, y: i32, z: i32) -> bool {
        let seed = random.next_long();
        self.random.set_seed(seed);
        self.origin = [x, y, z];
        if self.height == 0 {
            self.height = self.height_base + self.random.next_int_bounded(self.max_trunk_height);
        }
        if !self.can_place(world) {
            return false;
        }
        self.make_branches(world);
        self.place_foliage(world);
        self.place_trunk(world);
        self.place_branches(world);
        true
    }
}

/// `GiantTreeFeature(false, size, logVariant, leavesVariant)`: the 2x2 jungle tree (JungleBiome uses
/// size 10 + nextInt(20), variants 3, 3).
pub struct GiantTreeFeature {
    pub size: i32,
    pub log_variant: i32,
    pub leaves_variant: i32,
}

impl GiantTreeFeature {
    pub fn place(&self, world: &mut World, random: &JavaRandom, x: i32, y: i32, z: i32) -> bool {
        let height = random.next_int_bounded(3) + self.size;
        let mut clear = true;
        if !(y > bottom(world) && y + height + 1 <= top(world, 256)) {
            return false;
        }
        // (the outer loop does not check `clear`)
        for yy in y..=y + 1 + height {
            let mut r = 2;
            if yy == y {
                r = 1;
            }
            if yy >= y + 1 + height - 2 {
                r = 2;
            }
            let mut xx = x - r;
            while xx <= x + r && clear {
                let mut zz = z - r;
                while zz <= z + r && clear {
                    if (bottom(world)..top(world, 256)).contains(&yy) {
                        let b = world.get_block(xx, yy, zz);
                        if b != 0 && b != LEAVES && b != GRASS && b != DIRT && b != LOG && b != SAPLING {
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
        if !((below == GRASS || below == DIRT) && y < top(world, 256) - height - 1) {
            return false;
        }
        world.set_block_with_metadata(x, y - 1, z, DIRT, 0, 2);
        world.set_block_with_metadata(x + 1, y - 1, z, DIRT, 0, 2);
        world.set_block_with_metadata(x, y - 1, z + 1, DIRT, 0, 2);
        world.set_block_with_metadata(x + 1, y - 1, z + 1, DIRT, 0, 2);
        // vanilla passes (x, z, y + height) to an (x, y, z) signature; the swap is consistent inside
        self.place_leaves_ring(world, x, z, y + height, 2, random);
        let mut yy = y + height - 2 - random.next_int_bounded(4);
        while yy > y + height / 2 {
            let angle = random.next_float() * std::f32::consts::PI * 2.0;
            let bx = x + (0.5 + math_helper::cos(angle) * 4.0) as i32;
            let bz = z + (0.5 + math_helper::sin(angle) * 4.0) as i32;
            self.place_leaves_ring(world, bx, bz, yy, 0, random);
            for k in 0..5 {
                let lx = x + (1.5 + math_helper::cos(angle) * k as f32) as i32;
                let lz = z + (1.5 + math_helper::sin(angle) * k as f32) as i32;
                set(world, lx, yy - 3 + k / 2, lz, LOG, self.log_variant);
            }
            yy -= 2 + random.next_int_bounded(4);
        }
        for k in 0..height {
            let b = world.get_block(x, y + k, z);
            if b == 0 || b == LEAVES {
                set(world, x, y + k, z, LOG, self.log_variant);
                if k > 0 {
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
                if b == 0 || b == LEAVES {
                    set(world, x + 1, y + k, z, LOG, self.log_variant);
                    if k > 0 {
                        if random.next_int_bounded(3) > 0 && world.is_air(x + 2, y + k, z) {
                            set(world, x + 2, y + k, z, VINE, 2);
                        }
                        if random.next_int_bounded(3) > 0 && world.is_air(x + 1, y + k, z - 1) {
                            set(world, x + 1, y + k, z - 1, VINE, 1);
                        }
                    }
                }
                let b = world.get_block(x + 1, y + k, z + 1);
                if b == 0 || b == LEAVES {
                    set(world, x + 1, y + k, z + 1, LOG, self.log_variant);
                    if k > 0 {
                        if random.next_int_bounded(3) > 0 && world.is_air(x + 2, y + k, z + 1) {
                            set(world, x + 2, y + k, z + 1, VINE, 2);
                        }
                        if random.next_int_bounded(3) > 0 && world.is_air(x + 1, y + k, z + 2) {
                            set(world, x + 1, y + k, z + 2, VINE, 4);
                        }
                    }
                }
                let b = world.get_block(x, y + k, z + 1);
                if b == 0 || b == LEAVES {
                    set(world, x, y + k, z + 1, LOG, self.log_variant);
                    if k > 0 {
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

    /// `placeLeavesRing(world, x, y, z, radius, random)`, literally: it is called with (x, z, height), so `z` here
    /// is the height and `y` the z coordinate.
    fn place_leaves_ring(&self, world: &mut World, x: i32, y: i32, z: i32, radius: i32, random: &JavaRandom) {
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
                        if b == 0 || b == LEAVES {
                            set(world, xx, layer, yy, LEAVES, self.leaves_variant);
                        }
                    }
                }
            }
        }
    }
}

/// `new HugeMushroomFeature()` (the decorator's, `notifyNeighbors = false`): variant -1, so brown (99) or red (100)
/// at random. `new HugeMushroomFeature(variant)` (bone meal) notifies neighbours ([`World::feature_notify`]) and fixes it.
pub struct HugeMushroomFeature;

impl HugeMushroomFeature {
    pub fn place(&self, world: &mut World, random: &JavaRandom, x: i32, y: i32, z: i32) -> bool {
        self.place_variant(world, random, -1, x, y, z)
    }

    /// `place` with the constructor's variant (>= 0 replaces the random colour, which is still drawn).
    pub fn place_variant(&self, world: &mut World, random: &JavaRandom, fixed: i32, x: i32, y: i32, z: i32) -> bool {
        let mut variant = random.next_int_bounded(2);
        if fixed >= 0 {
            variant = fixed;
        }
        let height = random.next_int_bounded(3) + 4;
        let mut clear = true;
        if !(y > bottom(world) && y + height + 1 < top(world, 256)) {
            return false;
        }
        // (the outer loop does not check `clear`)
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
        if below != DIRT && below != GRASS && below != MYCELIUM {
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
}
