//! Tree features (`net.minecraft.world.gen.feature.*Tree*`, `BushFeature`), bug-for-bug. All worldgen trees are
//! constructed with `notifyNeighbors = false`: their `setBlock` uses flags 2.

// Conditions are kept in the original's form (e.g. `y + height + 1 <= 256`).
#![allow(clippy::int_plus_one, clippy::if_same_then_else, clippy::needless_range_loop, clippy::too_many_arguments)]

use crate::block::{self, Material};
use crate::world::World;
use mc_jvm::JavaRandom;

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

/// `Feature.setBlockWithMetadata` with `notifyNeighbors = false`.
fn set(world: &mut World, x: i32, y: i32, z: i32, id: i32, meta: i32) {
    world.set_block_with_metadata(x, y, z, id, meta, 2);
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

    pub fn place(&self, world: &mut World, random: &mut JavaRandom, x: i32, y: i32, z: i32) -> bool {
        let height = random.next_int_bounded(3) + self.base_height;
        let mut clear = true;
        if !(y >= 1 && y + height + 1 <= 256) {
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
                    if (0..256).contains(&yy) {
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
        if !((below == GRASS || below == DIRT) && y < 256 - height - 1) {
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
fn hanging_vines(world: &mut World, x: i32, y: i32, z: i32, meta: i32) {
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
    world: &World,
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
                if (0..max_y).contains(&yy) {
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
    pub fn place(&self, world: &mut World, random: &mut JavaRandom, x: i32, y: i32, z: i32) -> bool {
        let height = random.next_int_bounded(3) + 5;
        if !(y >= 1 && y + height + 1 <= 256) {
            return false;
        }
        if !birch_like_clear(world, x, y, z, height, 2, 256, |b, _| b == 0 || b == LEAVES) {
            return false;
        }
        let below = world.get_block(x, y - 1, z);
        if !((below == GRASS || below == DIRT) && y < 256 - height - 1) {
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
fn conifer_clear(world: &World, x: i32, y: i32, z: i32, height: i32, trunk_only: i32, r: i32, max_y: i32) -> bool {
    let mut clear = true;
    let mut yy = y;
    while yy <= y + 1 + height && clear {
        let rr = if yy - y < trunk_only { 0 } else { r };
        let mut xx = x - rr;
        while xx <= x + rr && clear {
            let mut zz = z - rr;
            while zz <= z + rr && clear {
                if (0..max_y).contains(&yy) {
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
    pub fn place(&self, world: &mut World, random: &mut JavaRandom, x: i32, y: i32, z: i32) -> bool {
        let height = random.next_int_bounded(4) + 6;
        let bare = 1 + random.next_int_bounded(2);
        let leafy = height - bare;
        let max_r = 2 + random.next_int_bounded(2);
        if !(y >= 1 && y + height + 1 <= 256) {
            return false;
        }
        if !conifer_clear(world, x, y, z, height, bare, max_r, 256) {
            return false;
        }
        let below = world.get_block(x, y - 1, z);
        if !((below == GRASS || below == DIRT) && y < 256 - height - 1) {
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
    pub fn place(&self, world: &mut World, random: &mut JavaRandom, x: i32, y: i32, z: i32) -> bool {
        let height = random.next_int_bounded(5) + 7;
        let bare = height - random.next_int_bounded(2) - 3;
        let leafy = height - bare;
        let max_r = 1 + random.next_int_bounded(leafy + 1);
        if !(y >= 1 && y + height + 1 <= 128) {
            return false;
        }
        if !conifer_clear(world, x, y, z, height, bare, max_r, 128) {
            return false;
        }
        let below = world.get_block(x, y - 1, z);
        if !((below == GRASS || below == DIRT) && y < 128 - height - 1) {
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
    pub fn place(&self, world: &mut World, random: &mut JavaRandom, x: i32, mut y: i32, z: i32) -> bool {
        let height = random.next_int_bounded(4) + 5;
        while world.get_material(x, y - 1, z) == Material::Water {
            y -= 1;
        }
        if !(y >= 1 && y + height + 1 <= 128) {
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
        if !birch_like_clear(world, x, y, z, height, 3, 128, ok) {
            return false;
        }
        let below = world.get_block(x, y - 1, z);
        if !((below == GRASS || below == DIRT) && y < 128 - height - 1) {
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
    pub fn place(&self, world: &mut World, random: &mut JavaRandom, x: i32, mut y: i32, z: i32) -> bool {
        loop {
            let b = world.get_block(x, y, z);
            if !((b == 0 || b == LEAVES) && y > 0) {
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
