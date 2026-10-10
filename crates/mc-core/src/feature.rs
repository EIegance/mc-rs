//! World generation features (`net.minecraft.world.gen.feature`), bug-for-bug. Each takes the world and the
//! populating `Random`, like `Feature.place(world, random, x, y, z)`.

use crate::block::Material;
use crate::math_helper::{floor_d, sin};
use crate::world::World;
use mc_jvm::JavaRandom;

/// `(float) Math.PI`.
const PI_F: f32 = std::f64::consts::PI as f32;

const DIRT: i32 = 3;
const GRASS: i32 = 2;
const STONE: i32 = 1;
const CLAY: i32 = 82;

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

    pub fn place(&self, world: &mut World, random: &mut JavaRandom, x: i32, y: i32, z: i32) -> bool {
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
            for bx in min_x..=max_x {
                let dx = (bx as f64 + 0.5 - cx) / (w / 2.0);
                if dx * dx < 1.0 {
                    for by in min_y..=max_y {
                        let dy = (by as f64 + 0.5 - cy) / (h / 2.0);
                        if dx * dx + dy * dy < 1.0 {
                            for bz in min_z..=max_z {
                                let dz = (bz as f64 + 0.5 - cz) / (w / 2.0);
                                if dx * dx + dy * dy + dz * dz < 1.0 && world.get_block(bx, by, bz) == self.replaceable {
                                    world.set_block_with_metadata(bx, by, bz, self.block, 0, 2);
                                }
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
    pub fn place(&self, world: &mut World, random: &mut JavaRandom, x: i32, y: i32, z: i32) -> bool {
        disc(world, random, x, y, z, self.size, 2, self.block, |b| b == DIRT || b == GRASS)
    }
}

/// `ClayPatchFeature(size)`: clay discs replacing dirt (and clay) around water.
pub struct ClayPatchFeature {
    pub size: i32,
}

impl ClayPatchFeature {
    pub fn place(&self, world: &mut World, random: &mut JavaRandom, x: i32, y: i32, z: i32) -> bool {
        disc(world, random, x, y, z, self.size, 1, CLAY, |b| b == DIRT || b == CLAY)
    }
}

/// The shared body of the two patch features.
#[allow(clippy::too_many_arguments)]
fn disc(
    world: &mut World,
    random: &mut JavaRandom,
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
fn spread(random: &mut JavaRandom, a: i32) -> i32 {
    let p = random.next_int_bounded(a);
    p - random.next_int_bounded(a)
}

/// `PlantFeature(block)`: flowers and mushrooms, 64 attempts.
pub struct PlantFeature {
    pub block: i32,
}

impl PlantFeature {
    pub fn place(&self, world: &mut World, random: &mut JavaRandom, x: i32, y: i32, z: i32) -> bool {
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
fn down_to_ground(world: &World, x: i32, mut y: i32, z: i32) -> i32 {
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
    pub fn place(&self, world: &mut World, random: &mut JavaRandom, x: i32, y: i32, z: i32) -> bool {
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
    pub fn place(&self, world: &mut World, random: &mut JavaRandom, x: i32, y: i32, z: i32) -> bool {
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
    pub fn place(&self, world: &mut World, random: &mut JavaRandom, x: i32, y: i32, z: i32) -> bool {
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
    pub fn place(&self, world: &mut World, random: &mut JavaRandom, x: i32, y: i32, z: i32) -> bool {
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
    pub fn place(&self, world: &mut World, random: &mut JavaRandom, x: i32, y: i32, z: i32) -> bool {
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

/// `LilyPadFeature`: 10 attempts.
pub struct LilyPadFeature;

impl LilyPadFeature {
    pub fn place(&self, world: &mut World, random: &mut JavaRandom, x: i32, y: i32, z: i32) -> bool {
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
