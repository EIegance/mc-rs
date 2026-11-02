//! World generation features (`net.minecraft.world.gen.feature`), bug-for-bug. Each takes the world and the
//! populating `Random`, like `Feature.place(world, random, x, y, z)`.

use crate::block::Material;
use crate::math_helper::{floor_d, sin};
use crate::world::{LightType, World};
use mc_jvm::JavaRandom;

/// `(float) Math.PI`.
const PI_F: f32 = std::f64::consts::PI as f32;

const DIRT: i32 = 3;
const GRASS: i32 = 2;
const STONE: i32 = 1;
const CLAY: i32 = 82;
const MYCELIUM: i32 = 110;
const ICE: i32 = 79;

/// `VeinFeature(block, size[, replaceable = stone])`: ore, dirt and gravel veins.
pub struct VeinFeature {
    pub block: i32,
    pub size: i32,
    pub replaceable: i32,
}

impl VeinFeature {
    pub fn new(block: i32, size: i32) -> Self {
        Self { block, size, replaceable: STONE }
    }

    /// `WorldGenMinable.generate`: the same Random draws, the same cells in the same order as
    /// [`VeinFeature::place_reference`] (WG-PERF-1). What is faster: the per-axis terms of the ellipsoid test
    /// (`((b + 0.5 - c) / half)^2`, a division each) depend on one coordinate only, so they are computed once per
    /// cell column / row / layer of the step's box instead of once per cell; each cell then costs two additions and
    /// two comparisons. The values are the same doubles, the sums are formed in the same order.
    #[inline]
    pub fn place(&self, world: &mut World, random: &JavaRandom, x: i32, y: i32, z: i32) -> bool {
        self.place_from(world, random, x, y, z, 0)
    }

    /// [`VeinFeature::place`] with the lowest row a block may be placed in (`place` = 0, the vanilla floor; the feature rules of a band biome in the deep
    /// band pass the band's bottom, WG-BF1).
    pub fn place_from(&self, world: &mut World, random: &JavaRandom, x: i32, y: i32, z: i32, floor: i32) -> bool {
        let size = self.size;
        let angle = random.next_float() * PI_F;
        // `x + 8 + sin * size / 8.0F`: int + float is computed in float, then widened to double.
        let x0 = ((x + 8) as f32 + sin(angle) * size as f32 / 8.0f32) as f64;
        let x1 = ((x + 8) as f32 - sin(angle) * size as f32 / 8.0f32) as f64;
        let z0 = ((z + 8) as f32 + crate::math_helper::cos(angle) * size as f32 / 8.0f32) as f64;
        let z1 = ((z + 8) as f32 - crate::math_helper::cos(angle) * size as f32 / 8.0f32) as f64;
        let y0 = (y + random.next_int_bounded(3) - 2) as f64;
        let y1 = (y + random.next_int_bounded(3) - 2) as f64;
        // (a vein of size 32 has boxes of at most 6 cells per axis; a larger box takes the plain loops)
        const SPAN: usize = 24;
        let mut sq_x = [0f64; SPAN];
        let mut sq_y = [0f64; SPAN];
        let mut sq_z = [0f64; SPAN];
        for i in 0..=size {
            let cx = x0 + (x1 - x0) * i as f64 / size as f64;
            let cy = y0 + (y1 - y0) * i as f64 / size as f64;
            let cz = z0 + (z1 - z0) * i as f64 / size as f64;
            let r = random.next_double() * size as f64 / 16.0;
            let s = sin(i as f32 * PI_F / size as f32) + 1.0f32;
            let w = s as f64 * r + 1.0;
            let h = s as f64 * r + 1.0;
            let min_x = floor_d(cx - w / 2.0);
            let min_y = floor_d(cy - h / 2.0);
            let min_z = floor_d(cz - w / 2.0);
            let max_x = floor_d(cx + w / 2.0);
            let max_y = floor_d(cy + h / 2.0);
            let max_z = floor_d(cz + w / 2.0);
            let (half_w, half_h) = (w / 2.0, h / 2.0);
            let (nx, ny, nz) = (max_x as i64 - min_x as i64 + 1, max_y as i64 - min_y as i64 + 1, max_z as i64 - min_z as i64 + 1);
            if nx <= 0 || ny <= 0 || nz <= 0 {
                continue; // (the plain loops would not run)
            }
            if nx > SPAN as i64 || ny > SPAN as i64 || nz > SPAN as i64 {
                self.cells_plain(world, (cx, cy, cz), (half_w, half_h), (min_x, min_y, min_z), (max_x, max_y, max_z), floor);
                continue;
            }
            let (nx, ny, nz) = (nx as usize, ny as usize, nz as usize);
            for (k, v) in sq_x[..nx].iter_mut().enumerate() {
                let dx = ((min_x + k as i32) as f64 + 0.5 - cx) / half_w;
                *v = dx * dx;
            }
            for (k, v) in sq_y[..ny].iter_mut().enumerate() {
                let dy = ((min_y + k as i32) as f64 + 0.5 - cy) / half_h;
                *v = dy * dy;
            }
            for (k, v) in sq_z[..nz].iter_mut().enumerate() {
                let dz = ((min_z + k as i32) as f64 + 0.5 - cz) / half_w;
                *v = dz * dz;
            }
            for (kx, &dx2) in sq_x[..nx].iter().enumerate() {
                if dx2 < 1.0 {
                    let bx = min_x + kx as i32;
                    for (ky, &sy) in sq_y[..ny].iter().enumerate() {
                        let dxy = dx2 + sy;
                        if dxy < 1.0 {
                            let by = min_y + ky as i32;
                            // (WG-D9: a vein never reaches below y 0, as in vanilla, where the world has no such rows; in a world with a deep band it would
                            // read it, generate it and store a section of it for every vein of the surface, ~5 % on the size of the world)
                            if by < floor {
                                continue;
                            }
                            for (kz, &sz) in sq_z[..nz].iter().enumerate() {
                                if dxy + sz < 1.0 {
                                    let bz = min_z + kz as i32;
                                    if world.get_block(bx, by, bz) == self.replaceable {
                                        world.set_block_with_metadata(bx, by, bz, self.block, 0, 2);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        true
    }

    /// One step's box with the plain loops (the reference's), for a box too large for [`VeinFeature::place`]'s tables.
    fn cells_plain(&self, world: &mut World, c: (f64, f64, f64), half: (f64, f64), min: (i32, i32, i32), max: (i32, i32, i32), floor: i32) {
        let ((cx, cy, cz), (half_w, half_h)) = (c, half);
        let mut bx = min.0;
        while bx <= max.0 {
            let dx = (bx as f64 + 0.5 - cx) / half_w;
            let dx2 = dx * dx;
            if dx2 < 1.0 {
                let mut by = min.1;
                while by <= max.1 {
                    let dy = (by as f64 + 0.5 - cy) / half_h;
                    let dxy = dx2 + dy * dy;
                    if dxy < 1.0 && by >= floor {
                        let mut bz = min.2;
                        while bz <= max.2 {
                            let dz = (bz as f64 + 0.5 - cz) / half_w;
                            if dxy + dz * dz < 1.0 && world.get_block(bx, by, bz) == self.replaceable {
                                world.set_block_with_metadata(bx, by, bz, self.block, 0, 2);
                            }
                            bz += 1;
                        }
                    }
                    by += 1;
                }
            }
            bx += 1;
        }
    }

    /// WG-PERF-1: the straight port of `WorldGenMinable.generate`, kept as the reference the faster `place` is tested
    /// against (`tests/vein_equiv.rs`, `examples/wg_perf1_bench.rs`).
    #[doc(hidden)]
    pub fn place_reference(&self, world: &mut World, random: &JavaRandom, x: i32, y: i32, z: i32) -> bool {
        let size = self.size;
        let angle = random.next_float() * PI_F;
        // `x + 8 + sin * size / 8.0F`: int + float is computed in float, then widened to double.
        let x0 = ((x + 8) as f32 + sin(angle) * size as f32 / 8.0f32) as f64;
        let x1 = ((x + 8) as f32 - sin(angle) * size as f32 / 8.0f32) as f64;
        let z0 = ((z + 8) as f32 + crate::math_helper::cos(angle) * size as f32 / 8.0f32) as f64;
        let z1 = ((z + 8) as f32 - crate::math_helper::cos(angle) * size as f32 / 8.0f32) as f64;
        let y0 = (y + random.next_int_bounded(3) - 2) as f64;
        let y1 = (y + random.next_int_bounded(3) - 2) as f64;
        for i in 0..=size {
            let cx = x0 + (x1 - x0) * i as f64 / size as f64;
            let cy = y0 + (y1 - y0) * i as f64 / size as f64;
            let cz = z0 + (z1 - z0) * i as f64 / size as f64;
            let r = random.next_double() * size as f64 / 16.0;
            let s = sin(i as f32 * PI_F / size as f32) + 1.0f32;
            let w = s as f64 * r + 1.0;
            let h = s as f64 * r + 1.0;
            let min_x = floor_d(cx - w / 2.0);
            let min_y = floor_d(cy - h / 2.0);
            let min_z = floor_d(cz - w / 2.0);
            let max_x = floor_d(cx + w / 2.0);
            let max_y = floor_d(cy + h / 2.0);
            let max_z = floor_d(cz + w / 2.0);
            // (the same double operations as `(bx + 0.5 - cx) / (w / 2.0)` and the sums `dx * dx + dy * dy + dz * dz`,
            // evaluated left to right, with what does not change in an inner loop computed once; plain `while` loops: a
            // `RangeInclusive` costs more than the test it guards)
            let (half_w, half_h) = (w / 2.0, h / 2.0);
            let mut bx = min_x;
            while bx <= max_x {
                let dx = (bx as f64 + 0.5 - cx) / half_w;
                let dx2 = dx * dx;
                if dx2 < 1.0 {
                    let mut by = min_y;
                    while by <= max_y {
                        let dy = (by as f64 + 0.5 - cy) / half_h;
                        let dxy = dx2 + dy * dy;
                        if dxy < 1.0 && by >= 0 {
                            let mut bz = min_z;
                            while bz <= max_z {
                                let dz = (bz as f64 + 0.5 - cz) / half_w;
                                if dxy + dz * dz < 1.0 && world.get_block(bx, by, bz) == self.replaceable {
                                    world.set_block_with_metadata(bx, by, bz, self.block, 0, 2);
                                }
                                bz += 1;
                            }
                        }
                        by += 1;
                    }
                }
                bx += 1;
            }
        }
        true
    }
}

impl VeinFeature {
    /// WG-G1: a vein whose blocks are kept by their exposure to air. The same draws and cells as [`VeinFeature::place_reference`]; in addition each
    /// cell that would become ore is looked at: air (or, with `liquids_count`, water or lava) on any of its 6 sides makes it exposed, and a block is
    /// kept with probability `multiplier / max`. The chance of a cell is a hash of the cell and one `nextLong` the vein draws first (when the two
    /// multipliers differ), so a block that the overlapping ellipsoids visit several times is decided once. Rows under y 0 are never read (a vein of the
    /// surface does not reach into the deep band; they count as solid).
    pub fn place_exposed(&self, world: &mut World, random: &JavaRandom, x: i32, y: i32, z: i32, ex: &mc_worldgen_config::OreExposure) -> bool {
        let size = self.size;
        let salt = if ex.needs_draw() { random.next_long() as u64 } else { 0 };
        let angle = random.next_float() * PI_F;
        let x0 = ((x + 8) as f32 + sin(angle) * size as f32 / 8.0f32) as f64;
        let x1 = ((x + 8) as f32 - sin(angle) * size as f32 / 8.0f32) as f64;
        let z0 = ((z + 8) as f32 + crate::math_helper::cos(angle) * size as f32 / 8.0f32) as f64;
        let z1 = ((z + 8) as f32 - crate::math_helper::cos(angle) * size as f32 / 8.0f32) as f64;
        let y0 = (y + random.next_int_bounded(3) - 2) as f64;
        let y1 = (y + random.next_int_bounded(3) - 2) as f64;
        for i in 0..=size {
            let cx = x0 + (x1 - x0) * i as f64 / size as f64;
            let cy = y0 + (y1 - y0) * i as f64 / size as f64;
            let cz = z0 + (z1 - z0) * i as f64 / size as f64;
            let r = random.next_double() * size as f64 / 16.0;
            let s = sin(i as f32 * PI_F / size as f32) + 1.0f32;
            let w = s as f64 * r + 1.0;
            let h = s as f64 * r + 1.0;
            let (min_x, min_y, min_z) = (floor_d(cx - w / 2.0), floor_d(cy - h / 2.0), floor_d(cz - w / 2.0));
            let (max_x, max_y, max_z) = (floor_d(cx + w / 2.0), floor_d(cy + h / 2.0), floor_d(cz + w / 2.0));
            let (half_w, half_h) = (w / 2.0, h / 2.0);
            for bx in min_x..=max_x {
                let dx = (bx as f64 + 0.5 - cx) / half_w;
                if dx * dx >= 1.0 {
                    continue;
                }
                for by in min_y..=max_y {
                    let dy = (by as f64 + 0.5 - cy) / half_h;
                    if dx * dx + dy * dy >= 1.0 || by < 0 {
                        continue;
                    }
                    for bz in min_z..=max_z {
                        let dz = (bz as f64 + 0.5 - cz) / half_w;
                        if dx * dx + dy * dy + dz * dz < 1.0 && world.get_block(bx, by, bz) == self.replaceable {
                            let exposed = [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)]
                                .iter()
                                .any(|&(ox, oy, oz)| by + oy >= 0 && ex.exposes(world.get_block(bx + ox, by + oy, bz + oz)));
                            let keep = ex.keep_probability(exposed);
                            if keep >= 1.0 || mc_worldgen_config::cell_unit(salt, bx, by, bz) < keep {
                                world.set_block_with_metadata(bx, by, bz, self.block, 0, 2);
                            }
                        }
                    }
                }
            }
        }
        true
    }
}

/// `BlockPatchFeature(size, block)`: sand / gravel discs replacing dirt and grass around water.
pub struct BlockPatchFeature {
    pub block: i32,
    pub size: i32,
}

impl BlockPatchFeature {
    pub fn place(&self, world: &mut World, random: &JavaRandom, x: i32, y: i32, z: i32) -> bool {
        disc(world, random, x, y, z, self.size, 2, self.block, |b| b == DIRT || b == GRASS)
    }
}

/// `ClayPatchFeature(size)`: clay discs replacing dirt (and clay) around water.
pub struct ClayPatchFeature {
    pub size: i32,
}

impl ClayPatchFeature {
    pub fn place(&self, world: &mut World, random: &JavaRandom, x: i32, y: i32, z: i32) -> bool {
        disc(world, random, x, y, z, self.size, 1, CLAY, |b| b == DIRT || b == CLAY)
    }
}

/// The shared body of the two patch features.
#[allow(clippy::too_many_arguments)]
fn disc(
    world: &mut World,
    random: &JavaRandom,
    x: i32,
    y: i32,
    z: i32,
    size: i32,
    half_height: i32,
    block: i32,
    replaces: impl Fn(i32) -> bool,
) -> bool {
    if world.get_material(x, y, z) != Material::Water {
        return false;
    }
    let radius = random.next_int_bounded(size - 2) + 2;
    for bx in x - radius..=x + radius {
        for bz in z - radius..=z + radius {
            let dx = bx - x;
            let dz = bz - z;
            if dx * dx + dz * dz <= radius * radius {
                for by in y - half_height..=y + half_height {
                    if replaces(world.get_block(bx, by, bz)) {
                        world.set_block_with_metadata(bx, by, bz, block, 0, 2);
                    }
                }
            }
        }
    }
    true
}

use crate::block_logic::{self, CACTUS, LILY_PAD, PUMPKIN, REEDS};

const LEAVES: i32 = 18;

/// `random.nextInt(a) - random.nextInt(a)` (the triangular offsets every plant feature uses; left operand first).
fn spread(random: &JavaRandom, a: i32) -> i32 {
    let p = random.next_int_bounded(a);
    p - random.next_int_bounded(a)
}

/// `PlantFeature(block)`: flowers and mushrooms, 64 attempts.
pub struct PlantFeature {
    pub block: i32,
}

impl PlantFeature {
    pub fn place(&self, world: &mut World, random: &JavaRandom, x: i32, y: i32, z: i32) -> bool {
        for _ in 0..64 {
            let px = x + spread(random, 8);
            let py = y + spread(random, 4);
            let pz = z + spread(random, 8);
            if world.is_air(px, py, pz)
                && (world.has_sky_light || py < 127)
                && block_logic::can_survive(world, self.block, px, py, pz)
            {
                world.set_block_with_metadata(px, py, pz, self.block, 0, 2);
            }
        }
        true
    }
}

/// Walks down from `y` through air and leaves (`while ((b = getBlock) == 0 || b == LEAVES) && y > 0`).
fn down_to_ground(world: &mut World, x: i32, mut y: i32, z: i32) -> i32 {
    loop {
        let b = world.get_block(x, y, z);
        if !((b == 0 || b == LEAVES) && y > 0) {
            return y;
        }
        y -= 1;
    }
}

/// `TallPlantFeature(block, variant)`: tall grass and ferns, 128 attempts.
pub struct TallPlantFeature {
    pub block: i32,
    pub variant: i32,
}

impl TallPlantFeature {
    pub fn place(&self, world: &mut World, random: &JavaRandom, x: i32, y: i32, z: i32) -> bool {
        let y = down_to_ground(world, x, y, z);
        for _ in 0..128 {
            let px = x + spread(random, 8);
            let py = y + spread(random, 4);
            let pz = z + spread(random, 8);
            if world.is_air(px, py, pz) && block_logic::can_survive(world, self.block, px, py, pz) {
                world.set_block_with_metadata(px, py, pz, self.block, self.variant, 2);
            }
        }
        true
    }
}

/// `DeadBushFeature(block)`: 4 attempts.
pub struct DeadBushFeature {
    pub block: i32,
}

impl DeadBushFeature {
    pub fn place(&self, world: &mut World, random: &JavaRandom, x: i32, y: i32, z: i32) -> bool {
        let y = down_to_ground(world, x, y, z);
        for _ in 0..4 {
            let px = x + spread(random, 8);
            let py = y + spread(random, 4);
            let pz = z + spread(random, 8);
            if world.is_air(px, py, pz) && block_logic::can_survive(world, self.block, px, py, pz) {
                world.set_block_with_metadata(px, py, pz, self.block, 0, 2);
            }
        }
        true
    }
}

/// `SugarcaneFeature`: 20 attempts at the given height, next to water, 2-4 tall.
pub struct SugarcaneFeature;

impl SugarcaneFeature {
    pub fn place(&self, world: &mut World, random: &JavaRandom, x: i32, y: i32, z: i32) -> bool {
        for _ in 0..20 {
            let px = x + spread(random, 4);
            let pz = z + spread(random, 4);
            if world.is_air(px, y, pz)
                && (world.get_material(px - 1, y - 1, pz) == Material::Water
                    || world.get_material(px + 1, y - 1, pz) == Material::Water
                    || world.get_material(px, y - 1, pz - 1) == Material::Water
                    || world.get_material(px, y - 1, pz + 1) == Material::Water)
            {
                let inner = random.next_int_bounded(3) + 1;
                let height = 2 + random.next_int_bounded(inner);
                for k in 0..height {
                    if block_logic::can_survive(world, REEDS, px, y + k, pz) {
                        world.set_block_with_metadata(px, y + k, pz, REEDS, 0, 2);
                    }
                }
            }
        }
        true
    }
}

/// `CactusFeature`: 10 attempts, 1-3 tall.
pub struct CactusFeature;

impl CactusFeature {
    pub fn place(&self, world: &mut World, random: &JavaRandom, x: i32, y: i32, z: i32) -> bool {
        for _ in 0..10 {
            let px = x + spread(random, 8);
            let py = y + spread(random, 4);
            let pz = z + spread(random, 8);
            if world.is_air(px, py, pz) {
                let inner = random.next_int_bounded(3) + 1;
                let height = 1 + random.next_int_bounded(inner);
                for k in 0..height {
                    if block_logic::can_survive(world, CACTUS, px, py + k, pz) {
                        world.set_block_with_metadata(px, py + k, pz, CACTUS, 0, 2);
                    }
                }
            }
        }
        true
    }
}

/// `PumpkinPatchFeature`: 64 attempts on grass, random facing.
pub struct PumpkinPatchFeature;

impl PumpkinPatchFeature {
    pub fn place(&self, world: &mut World, random: &JavaRandom, x: i32, y: i32, z: i32) -> bool {
        for _ in 0..64 {
            let px = x + spread(random, 8);
            let py = y + spread(random, 4);
            let pz = z + spread(random, 8);
            if world.is_air(px, py, pz)
                && world.get_block(px, py - 1, pz) == GRASS
                && block_logic::can_be_placed(world, PUMPKIN, px, py, pz)
            {
                let facing = random.next_int_bounded(4);
                world.set_block_with_metadata(px, py, pz, PUMPKIN, facing, 2);
            }
        }
        true
    }
}

/// (WG-TREES) `MelonFeature`: as the pumpkin patch, 64 tries on grass, a melon block (103) with no facing.
pub struct MelonPatchFeature;

impl MelonPatchFeature {
    pub fn place(&self, world: &mut World, random: &JavaRandom, x: i32, y: i32, z: i32) -> bool {
        for _ in 0..64 {
            let px = x + spread(random, 8);
            let py = y + spread(random, 4);
            let pz = z + spread(random, 8);
            if world.is_air(px, py, pz) && world.get_block(px, py - 1, pz) == GRASS && block_logic::can_be_placed(world, 103, px, py, pz) {
                world.set_block_with_metadata(px, py, pz, 103, 0, 2);
            }
        }
        true
    }
}

/// `LilyPadFeature`: 10 attempts.
pub struct LilyPadFeature;

impl LilyPadFeature {
    pub fn place(&self, world: &mut World, random: &JavaRandom, x: i32, y: i32, z: i32) -> bool {
        for _ in 0..10 {
            let px = x + spread(random, 8);
            let py = y + spread(random, 4);
            let pz = z + spread(random, 8);
            if world.is_air(px, py, pz) && block_logic::can_be_placed(world, LILY_PAD, px, py, pz) {
                world.set_block_with_metadata(px, py, pz, LILY_PAD, 0, 2);
            }
        }
        true
    }
}

/// `LakeFeature(liquid)`: water (9) or lava (11) lakes. The 16x8x16 box starts at (x - 8, y - 4, z - 8) after `y`
/// sinks through air at the box's corner column (x - 8, z - 8). Vanilla details kept: the boundary check reads
/// only cells next to the shape, the grass/mycelium regrowth uses the biome's surface block, lava lakes get a
/// stone rim (above the liquid only on `nextInt(2) != 0`), water lakes freeze at their surface (`canFreeze`).
pub struct LakeFeature {
    pub liquid: i32,
}

impl LakeFeature {
    #[inline]
    pub fn place(&self, world: &mut World, random: &JavaRandom, x: i32, y: i32, z: i32) -> bool {
        self.place_from(world, random, x, y, z, 0)
    }

    /// [`LakeFeature::place`] over a floor row other than 0 (the lake needs 5 rows over it; a band biome in the deep band, WG-BF1).
    pub fn place_from(&self, world: &mut World, random: &JavaRandom, x: i32, mut y: i32, z: i32, floor: i32) -> bool {
        let x0 = x - 8;
        let z0 = z - 8;
        while y > floor + 5 && world.is_air(x0, y, z0) {
            y -= 1;
        }
        if y <= floor + 4 {
            return false;
        }
        let y0 = y - 4;
        let mut shape = [false; 2048];
        let blobs = random.next_int_bounded(4) + 4;
        for _ in 0..blobs {
            let sx = random.next_double() * 6.0 + 3.0;
            let sy = random.next_double() * 4.0 + 2.0;
            let sz = random.next_double() * 6.0 + 3.0;
            let cx = random.next_double() * (16.0 - sx - 2.0) + 1.0 + sx / 2.0;
            let cy = random.next_double() * (8.0 - sy - 4.0) + 2.0 + sy / 2.0;
            let cz = random.next_double() * (16.0 - sz - 2.0) + 1.0 + sz / 2.0;
            for i in 1..15 {
                for k in 1..15 {
                    for j in 1..7 {
                        let dx = (i as f64 - cx) / (sx / 2.0);
                        let dy = (j as f64 - cy) / (sy / 2.0);
                        let dz = (k as f64 - cz) / (sz / 2.0);
                        let d = dx * dx + dy * dy + dz * dz;
                        if d < 1.0 {
                            shape[((i * 16 + k) * 8 + j) as usize] = true;
                        }
                    }
                }
            }
        }
        let at = |i: i32, k: i32, j: i32| shape[((i * 16 + k) * 8 + j) as usize];
        let border = |i: i32, k: i32, j: i32| {
            !at(i, k, j)
                && (i < 15 && at(i + 1, k, j)
                    || i > 0 && at(i - 1, k, j)
                    || k < 15 && at(i, k + 1, j)
                    || k > 0 && at(i, k - 1, j)
                    || j < 7 && at(i, k, j + 1)
                    || j > 0 && at(i, k, j - 1))
        };
        for i in 0..16 {
            for k in 0..16 {
                for j in 0..8 {
                    if border(i, k, j) {
                        let m = world.get_material(x0 + i, y0 + j, z0 + k);
                        if j >= 4 && m.props().liquid {
                            return false;
                        }
                        if j < 4 && !m.props().solid && world.get_block(x0 + i, y0 + j, z0 + k) != self.liquid {
                            return false;
                        }
                    }
                }
            }
        }
        for i in 0..16 {
            for k in 0..16 {
                for j in 0..8 {
                    if at(i, k, j) {
                        world.set_block_with_metadata(x0 + i, y0 + j, z0 + k, if j >= 4 { 0 } else { self.liquid }, 0, 2);
                    }
                }
            }
        }
        for i in 0..16 {
            for k in 0..16 {
                for j in 4..8 {
                    if at(i, k, j)
                        && world.get_block(x0 + i, y0 + j - 1, z0 + k) == DIRT
                        && world.get_light(LightType::Sky, x0 + i, y0 + j, z0 + k) > 0
                    {
                        let biome = world.get_biome(x0 + i, z0 + k);
                        if biome.surface_block as i32 == MYCELIUM {
                            world.set_block_with_metadata(x0 + i, y0 + j - 1, z0 + k, MYCELIUM, 0, 2);
                        } else {
                            world.set_block_with_metadata(x0 + i, y0 + j - 1, z0 + k, GRASS, 0, 2);
                        }
                    }
                }
            }
        }
        let material = crate::block::by_id(self.liquid).expect("registered").material;
        if material == Material::Lava {
            for i in 0..16 {
                for k in 0..16 {
                    for j in 0..8 {
                        if border(i, k, j)
                            && (j < 4 || random.next_int_bounded(2) != 0)
                            && world.get_material(x0 + i, y0 + j, z0 + k).props().solid
                        {
                            world.set_block_with_metadata(x0 + i, y0 + j, z0 + k, STONE, 0, 2);
                        }
                    }
                }
            }
        }
        if material == Material::Water {
            for i in 0..16 {
                for k in 0..16 {
                    let j = 4;
                    if world.can_freeze(x0 + i, y0 + j, z0 + k, false) {
                        world.set_block_with_metadata(x0 + i, y0 + j, z0 + k, ICE, 0, 2);
                    }
                }
            }
        }
        true
    }
}

const NETHERRACK: i32 = 87;

/// The liquid-fall / liquid-pocket finish: place the liquid (flag 2: its `onAdded` schedules a normal tick, since
/// `doTicksImmediately` is still false), then tick it directly with the feature's `Random` while
/// `doTicksImmediately` is set, so the flow it starts runs to completion at once (nested ticks get `World.random`).
fn place_and_tick_liquid(world: &mut World, random: &JavaRandom, liquid: i32, x: i32, y: i32, z: i32) {
    world.set_block_with_metadata(x, y, z, liquid, 0, 2);
    world.do_ticks_immediately = true;
    world.tick_block(liquid, x, y, z, Some(random));
    world.do_ticks_immediately = false;
}

/// `LiquidFallFeature(liquid)`: a spring in a stone wall (stone above and below, 3 stone sides and 1 air side).
/// Returns true whenever the first checks pass, placed or not (vanilla).
pub struct LiquidFallFeature {
    pub liquid: i32,
}

impl LiquidFallFeature {
    pub fn place(&self, world: &mut World, random: &JavaRandom, x: i32, y: i32, z: i32) -> bool {
        if world.get_block(x, y + 1, z) != STONE {
            return false;
        }
        if world.get_block(x, y - 1, z) != STONE {
            return false;
        }
        if world.get_block(x, y, z) != 0 && world.get_block(x, y, z) != STONE {
            return false;
        }
        let mut stone = 0;
        if world.get_block(x - 1, y, z) == STONE {
            stone += 1;
        }
        if world.get_block(x + 1, y, z) == STONE {
            stone += 1;
        }
        if world.get_block(x, y, z - 1) == STONE {
            stone += 1;
        }
        if world.get_block(x, y, z + 1) == STONE {
            stone += 1;
        }
        let mut air = 0;
        if world.is_air(x - 1, y, z) {
            air += 1;
        }
        if world.is_air(x + 1, y, z) {
            air += 1;
        }
        if world.is_air(x, y, z - 1) {
            air += 1;
        }
        if world.is_air(x, y, z + 1) {
            air += 1;
        }
        if stone == 3 && air == 1 {
            place_and_tick_liquid(world, random, self.liquid, x, y, z);
        }
        true
    }
}

/// `LiquidPocketFeature(liquid, avoidAir)`: the nether's hidden lava (netherrack all round; with `avoidAir` false,
/// also 4 netherrack sides and 1 air side, below included).
pub struct LiquidPocketFeature {
    pub liquid: i32,
    pub avoid_air: bool,
}

impl LiquidPocketFeature {
    pub fn place(&self, world: &mut World, random: &JavaRandom, x: i32, y: i32, z: i32) -> bool {
        if world.get_block(x, y + 1, z) != NETHERRACK {
            return false;
        }
        if world.get_block(x, y, z) != 0 && world.get_block(x, y, z) != NETHERRACK {
            return false;
        }
        let mut rack = 0;
        if world.get_block(x - 1, y, z) == NETHERRACK {
            rack += 1;
        }
        if world.get_block(x + 1, y, z) == NETHERRACK {
            rack += 1;
        }
        if world.get_block(x, y, z - 1) == NETHERRACK {
            rack += 1;
        }
        if world.get_block(x, y, z + 1) == NETHERRACK {
            rack += 1;
        }
        if world.get_block(x, y - 1, z) == NETHERRACK {
            rack += 1;
        }
        let mut air = 0;
        if world.is_air(x - 1, y, z) {
            air += 1;
        }
        if world.is_air(x + 1, y, z) {
            air += 1;
        }
        if world.is_air(x, y, z - 1) {
            air += 1;
        }
        if world.is_air(x, y, z + 1) {
            air += 1;
        }
        if world.is_air(x, y - 1, z) {
            air += 1;
        }
        if !self.avoid_air && rack == 4 && air == 1 || rack == 5 {
            place_and_tick_liquid(world, random, self.liquid, x, y, z);
        }
        true
    }
}

const COBBLESTONE: i32 = 4;
const MOSSY_COBBLESTONE: i32 = 48;
const MOB_SPAWNER: i32 = 52;
const CHEST: i32 = 54;

/// `DungeonFeature`: a 3-high room (inner half-sizes 2..3 each way) needing solid floor and ceiling and 1..5
/// openings (air at y and y + 1 on the wall ring). The room is cleared with `removeBlock` (flag 3: neighbour
/// updates), walls become cobblestone, the floor mossy cobblestone (3 in 4) or cobblestone; up to two chests (8 loot
/// picks from the dungeon table plus one random enchanted book) where exactly one side is solid; a mob spawner of
/// skeleton / zombie (twice as likely) / spider in the centre.
pub struct DungeonFeature;

impl DungeonFeature {
    // the two removeBlock arms are kept as in the original
    #[allow(clippy::if_same_then_else)]
    pub fn place(&self, world: &mut World, random: &JavaRandom, x: i32, y: i32, z: i32) -> bool {
        let h = 3;
        let rx = random.next_int_bounded(2) + 2;
        let rz = random.next_int_bounded(2) + 2;
        let mut openings = 0;
        for xx in x - rx - 1..=x + rx + 1 {
            for yy in y - 1..=y + h + 1 {
                for zz in z - rz - 1..=z + rz + 1 {
                    let m = world.get_material(xx, yy, zz);
                    if yy == y - 1 && !m.props().solid {
                        return false;
                    }
                    if yy == y + h + 1 && !m.props().solid {
                        return false;
                    }
                    if (xx == x - rx - 1 || xx == x + rx + 1 || zz == z - rz - 1 || zz == z + rz + 1)
                        && yy == y
                        && world.is_air(xx, yy, zz)
                        && world.is_air(xx, yy + 1, zz)
                    {
                        openings += 1;
                    }
                }
            }
        }
        if !(1..=5).contains(&openings) {
            return false;
        }
        for xx in x - rx - 1..=x + rx + 1 {
            let mut yy = y + h;
            while yy >= y - 1 {
                for zz in z - rz - 1..=z + rz + 1 {
                    if xx != x - rx - 1
                        && yy != y - 1
                        && zz != z - rz - 1
                        && xx != x + rx + 1
                        && yy != y + h + 1
                        && zz != z + rz + 1
                    {
                        world.set_block_with_metadata(xx, yy, zz, 0, 0, 3); // removeBlock
                    } else if yy >= 0 && !world.get_material(xx, yy - 1, zz).props().solid {
                        world.set_block_with_metadata(xx, yy, zz, 0, 0, 3); // removeBlock
                    } else if world.get_material(xx, yy, zz).props().solid {
                        if yy == y - 1 && random.next_int_bounded(4) != 0 {
                            world.set_block_with_metadata(xx, yy, zz, MOSSY_COBBLESTONE, 0, 2);
                        } else {
                            world.set_block_with_metadata(xx, yy, zz, COBBLESTONE, 0, 2);
                        }
                    }
                }
                yy -= 1;
            }
        }
        for _ in 0..2 {
            for _ in 0..3 {
                let cx = x + random.next_int_bounded(rx * 2 + 1) - rx;
                let cy = y;
                let cz = z + random.next_int_bounded(rz * 2 + 1) - rz;
                if world.is_air(cx, cy, cz) {
                    let mut solid = 0;
                    if world.get_material(cx - 1, cy, cz).props().solid {
                        solid += 1;
                    }
                    if world.get_material(cx + 1, cy, cz).props().solid {
                        solid += 1;
                    }
                    if world.get_material(cx, cy, cz - 1).props().solid {
                        solid += 1;
                    }
                    if world.get_material(cx, cy, cz + 1).props().solid {
                        solid += 1;
                    }
                    if solid == 1 {
                        world.set_block_with_metadata(cx, cy, cz, CHEST, 0, 2);
                        let loot = crate::loot::SiteLoot::draw(world, crate::loot::vanilla::DUNGEON, random, |r| {
                            let mut entries = crate::item::dungeon_loot();
                            entries.push(crate::item::enchanted_book_loot(r));
                            (entries, 8)
                        });
                        if world.get_block_entity(cx, cy, cz).is_some() {
                            let size = crate::block_entity::ChestBlockEntity::SIZE;
                            // setItem calls in order (each also runs markDirty)
                            for (slot, s) in loot.fill(random, size) {
                                world.chest_set_item(cx, cy, cz, slot, s);
                            }
                        }
                        break;
                    }
                }
            }
        }
        world.set_block_with_metadata(x, y, z, MOB_SPAWNER, 0, 2);
        match world.get_block_entity(x, y, z) {
            Some(crate::block_entity::BlockEntity::MobSpawner(s)) => s.entity_type = Self::pick_dungeon_type(random).to_string(),
            // vanilla prints "Failed to fetch mob spawner entity" (a ClassCastException for another block entity)
            other => panic!("mob spawner block entity missing at {x},{y},{z}: {other:?}"),
        }
        true
    }

    /// `pickDungeonType`: skeleton, zombie, zombie, spider.
    fn pick_dungeon_type(random: &JavaRandom) -> &'static str {
        match random.next_int_bounded(4) {
            0 => "Skeleton",
            1 | 2 => "Zombie",
            3 => "Spider",
            _ => "",
        }
    }
}

const SANDSTONE: i32 = 24;
const STONE_SLAB: i32 = 44;
const VINE: i32 = 106;
const SAND: i32 = 12;
const FLOWING_WATER: i32 = 8;

/// `Facings.FROM_DIR` and `Directions.OPPOSITE`.
const FACINGS_FROM_DIR: [i32; 6] = [-1, -1, 2, 0, 1, 3];
const DIRECTIONS_OPPOSITE: [usize; 6] = [1, 0, 3, 2, 5, 4];

/// `VineBlock.canBePlaced(world, x, y, z, face)`: the block on that side (1 above, 2..5 sides) is a cube whose material
/// blocks movement.
fn vine_can_be_placed(world: &mut World, x: i32, y: i32, z: i32, face: usize) -> bool {
    let b = match face {
        1 => world.get_block(x, y + 1, z),
        2 => world.get_block(x, y, z + 1),
        3 => world.get_block(x, y, z - 1),
        4 => world.get_block(x + 1, y, z),
        5 => world.get_block(x - 1, y, z),
        _ => return false,
    };
    // canGrowOn
    if b == 0 {
        return false;
    }
    let p = crate::block::by_id(b).expect("registered");
    p.is_cube && p.material.props().blocks_movement
}

/// `VineFeature` (jungle): from y up to 127, air positions get a vine on the first side (2..5) with a cube to cling
/// to; non-air positions move the column by up to +-3 (`nextInt(4) - nextInt(4)`) around the start.
pub struct VineFeature;

impl VineFeature {
    pub fn place(&self, world: &mut World, random: &JavaRandom, mut x: i32, mut y: i32, mut z: i32) -> bool {
        let (x0, z0) = (x, z);
        while y < 128 {
            if world.is_air(x, y, z) {
                for face in 2..=5usize {
                    if vine_can_be_placed(world, x, y, z, face) {
                        let meta = 1 << FACINGS_FROM_DIR[DIRECTIONS_OPPOSITE[face]];
                        world.set_block_with_metadata(x, y, z, VINE, meta, 2);
                        break;
                    }
                }
            } else {
                x = x0 + random.next_int_bounded(4) - random.next_int_bounded(4);
                z = z0 + random.next_int_bounded(4) - random.next_int_bounded(4);
            }
            y += 1;
        }
        true
    }
}

/// `DesertWellFeature`: on sand (after sinking through air to y 2) with no 2-deep air under the 5x5; sandstone base,
/// flowing water (its tick is scheduled), sandstone rim with slab gaps, a pillared slab roof.
pub struct DesertWellFeature;

impl DesertWellFeature {
    pub fn place(&self, world: &mut World, _random: &JavaRandom, x: i32, mut y: i32, z: i32) -> bool {
        while world.is_air(x, y, z) && y > 2 {
            y -= 1;
        }
        if world.get_block(x, y, z) != SAND {
            return false;
        }
        for dx in -2..=2 {
            for dz in -2..=2 {
                if world.is_air(x + dx, y - 1, z + dz) && world.is_air(x + dx, y - 2, z + dz) {
                    return false;
                }
            }
        }
        for dy in -1..=0 {
            for dx in -2..=2 {
                for dz in -2..=2 {
                    world.set_block_with_metadata(x + dx, y + dy, z + dz, SANDSTONE, 0, 2);
                }
            }
        }
        world.set_block_with_metadata(x, y, z, FLOWING_WATER, 0, 2);
        world.set_block_with_metadata(x - 1, y, z, FLOWING_WATER, 0, 2);
        world.set_block_with_metadata(x + 1, y, z, FLOWING_WATER, 0, 2);
        world.set_block_with_metadata(x, y, z - 1, FLOWING_WATER, 0, 2);
        world.set_block_with_metadata(x, y, z + 1, FLOWING_WATER, 0, 2);
        for dx in -2..=2 {
            for dz in -2..=2 {
                if dx == -2 || dx == 2 || dz == -2 || dz == 2 {
                    world.set_block_with_metadata(x + dx, y + 1, z + dz, SANDSTONE, 0, 2);
                }
            }
        }
        world.set_block_with_metadata(x + 2, y + 1, z, STONE_SLAB, 1, 2);
        world.set_block_with_metadata(x - 2, y + 1, z, STONE_SLAB, 1, 2);
        world.set_block_with_metadata(x, y + 1, z + 2, STONE_SLAB, 1, 2);
        world.set_block_with_metadata(x, y + 1, z - 2, STONE_SLAB, 1, 2);
        for dx in -1..=1 {
            for dz in -1..=1 {
                if dx == 0 && dz == 0 {
                    world.set_block_with_metadata(x + dx, y + 4, z + dz, SANDSTONE, 0, 2);
                } else {
                    world.set_block_with_metadata(x + dx, y + 4, z + dz, STONE_SLAB, 1, 2);
                }
            }
        }
        for dy in 1..=3 {
            world.set_block_with_metadata(x - 1, y + dy, z - 1, SANDSTONE, 0, 2);
            world.set_block_with_metadata(x - 1, y + dy, z + 1, SANDSTONE, 0, 2);
            world.set_block_with_metadata(x + 1, y + dy, z - 1, SANDSTONE, 0, 2);
            world.set_block_with_metadata(x + 1, y + dy, z + 1, SANDSTONE, 0, 2);
        }
        true
    }
}


/// The rows of the bonus chest's table: (item, damage, min, max, weight).
pub const BONUS_LOOT_ROWS: [(i32, i32, i32, i32, i32); 9] = [
    (280, 0, 1, 3, 10),
    (5, 0, 1, 3, 10),
    (17, 0, 1, 3, 10),
    (275, 0, 1, 1, 3),
    (271, 0, 1, 1, 5),
    (274, 0, 1, 1, 3),
    (270, 0, 1, 1, 5),
    (260, 0, 2, 3, 5),
    (297, 0, 2, 3, 3),
];

/// `ServerWorld.BONUS_CHEST_LOOT_ENTRIES`: stick, planks, log, stone / wooden axe, stone / wooden pickaxe, apple, bread.
pub fn bonus_chest_loot() -> Vec<crate::item::LootEntry> {
    use crate::item::{ItemStack, LootEntry};
    BONUS_LOOT_ROWS.iter().map(|&(item, damage, min, max, weight)| LootEntry { item: ItemStack::new(item, 1, damage), min, max, weight }).collect()
}

/// `BonusChestFeature(lootEntries, amountOfLoot)`: from `y` down through air and leaves to the ground, then four tries
/// (`nextInt(4) - nextInt(4)`, `nextInt(3) - nextInt(3)`, `nextInt(4) - nextInt(4)`) for an air block with a solid top
/// below: the chest (flag 2) with the loot, and a torch on each side that is air over a solid top (all four test the
/// solid top below the chest's west neighbour, a bug kept).
pub struct BonusChestFeature {
    pub loot: Vec<crate::item::LootEntry>,
    pub amount: i32,
}

impl BonusChestFeature {
    pub fn place(&self, world: &mut World, random: &JavaRandom, x: i32, mut y: i32, z: i32) -> bool {
        const LEAVES: i32 = 18;
        const TORCH: i32 = 50;
        loop {
            let id = world.get_block(x, y, z);
            if (id == 0 || id == LEAVES) && y > 1 {
                y -= 1;
            } else {
                break;
            }
        }
        if y < 1 {
            return false;
        }
        y += 1;
        for _ in 0..4 {
            let cx = x + random.next_int_bounded(4) - random.next_int_bounded(4);
            let cy = y + random.next_int_bounded(3) - random.next_int_bounded(3);
            let cz = z + random.next_int_bounded(4) - random.next_int_bounded(4);
            if world.is_air(cx, cy, cz) && world.has_solid_top(cx, cy - 1, cz) {
                world.set_block_with_metadata(cx, cy, cz, CHEST, 0, 2);
                let loot = crate::loot::SiteLoot::draw(world, crate::loot::vanilla::BONUS_CHEST, random, |_| (self.loot.clone(), self.amount));
                if world.get_block_entity(cx, cy, cz).is_some() {
                    let size = crate::block_entity::ChestBlockEntity::SIZE;
                    for (slot, s) in loot.fill(random, size) {
                        world.chest_set_item(cx, cy, cz, slot, s);
                    }
                }
                // (the torches: the support test is always at (x - 1, y - 1, z))
                for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                    if world.is_air(cx + dx, cy, cz + dz) && world.has_solid_top(cx - 1, cy - 1, cz) {
                        world.set_block_with_metadata(cx + dx, cy, cz + dz, TORCH, 0, 2);
                    }
                }
                return true;
            }
        }
        false
    }
}
