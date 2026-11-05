//! Per-block behaviour (`canSurvive`, `canBePlaced`, ...) for the blocks ported so far, bug-for-bug. Calling these
//! for a block whose behaviour is not ported panics rather than guessing.

use crate::block::{self, Material};
use crate::world::World;

pub const TALLGRASS: i32 = 31;
pub const DEADBUSH: i32 = 32;
pub const YELLOW_FLOWER: i32 = 37;
pub const RED_FLOWER: i32 = 38;
pub const BROWN_MUSHROOM: i32 = 39;
pub const RED_MUSHROOM: i32 = 40;
pub const CACTUS: i32 = 81;
pub const REEDS: i32 = 83;
pub const PUMPKIN: i32 = 86;
pub const LILY_PAD: i32 = 111;
pub const WHEAT: i32 = 59;
pub const CARROTS: i32 = 141;
pub const POTATOES: i32 = 142;
pub const SAPLING: i32 = 6;
pub const PUMPKIN_STEM: i32 = 104;
pub const MELON_STEM: i32 = 105;
pub const NETHER_WART: i32 = 115;
const SOUL_SAND: i32 = 88;

const GRASS: i32 = 2;
const DIRT: i32 = 3;
const WATER: i32 = 9;
const SAND: i32 = 12;
const FARMLAND: i32 = 60;
const MYCELIUM: i32 = 110;
const SNOW_LAYER: i32 = 78;
const LEAVES: i32 = 18;

/// `Block.canBePlaced` (base): the position is air or replaceable.
fn block_can_be_placed(world: &mut World, x: i32, y: i32, z: i32) -> bool {
    let id = world.get_block(x, y, z);
    id == 0 || block::by_id(id).expect("registered").material.props().replaceable
}

/// `canBePlacedOn(below)` of `PlantBlock` and its subclasses.
fn plant_soil(id: i32, below: i32) -> bool {
    match id {
        DEADBUSH => below == SAND,
        // StemBlock: farmland; NetherWartBlock: soul sand
        PUMPKIN_STEM | MELON_STEM => below == FARMLAND,
        NETHER_WART => below == SOUL_SAND,
        // WheatBlock (and carrots, potatoes): farmland only
        WHEAT | CARROTS | POTATOES => below == FARMLAND,
        LILY_PAD => below == WATER,
        // a wither rose (`bp_wither_rose`): the flowers' soil and netherrack and soul sand
        crate::bp_ext::blocks::WITHER_ROSE => crate::bp_ext::blocks::wither_rose_soil(below),
        BROWN_MUSHROOM | RED_MUSHROOM => block::is_solid_render(below),
        _ => below == GRASS || below == DIRT || below == FARMLAND,
    }
}

/// `Block.BY_ID[id].canSurvive(world, x, y, z)`.
pub fn can_survive(world: &mut World, id: i32, x: i32, y: i32, z: i32) -> bool {
    match id {
        // PlantBlock (flowers, tall grass, dead bush, crops): enough light or sky access, and the right soil
        YELLOW_FLOWER | RED_FLOWER | TALLGRASS | DEADBUSH | WHEAT | CARROTS | POTATOES | SAPLING | PUMPKIN_STEM | MELON_STEM => {
            (world.plants_ignore_light || world.get_actual_light(x, y, z) >= 8 || world.has_sky_access(x, y, z))
                && plant_soil(id, world.get_block(x, y - 1, z))
        }
        // the wither rose: the soil only (modern flowers have no light rule)
        crate::bp_ext::blocks::WITHER_ROSE => plant_soil(id, world.get_block(x, y - 1, z)),
        // MushroomPlantBlock: mycelium, or dark enough on a solid-rendering block
        BROWN_MUSHROOM | RED_MUSHROOM => {
            if world.y_in_world(y) {
                let below = world.get_block(x, y - 1, z);
                below == MYCELIUM || world.get_actual_light(x, y, z) < 13 && plant_soil(id, below)
            } else {
                false
            }
        }
        // LilyPadBlock: on still water (metadata 0)
        LILY_PAD => {
            if world.y_in_world(y) {
                world.get_material(x, y - 1, z) == Material::Water && world.get_block_metadata(x, y - 1, z) == 0
            } else {
                false
            }
        }
        REEDS => can_be_placed(world, REEDS, x, y, z),
        // NetherWartBlock.canSurvive: the soil only (no light rule)
        NETHER_WART => plant_soil(id, world.get_block(x, y - 1, z)),
        CACTUS => {
            for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                if world.get_material(x + dx, y, z + dz).props().solid {
                    return false;
                }
            }
            let below = world.get_block(x, y - 1, z);
            below == CACTUS || below == SAND
        }
        // a block of ours (the stonecutter, the easel, ...): `Block.canSurvive` is true
        other if block::is_extension_block(other) => true,
        other => panic!("canSurvive of block {other} not ported yet"),
    }
}

/// `Block.BY_ID[id].canBePlaced(world, x, y, z)`.
pub fn can_be_placed(world: &mut World, id: i32, x: i32, y: i32, z: i32) -> bool {
    match id {
        // PlantBlock.canBePlaced: base check and soil (mushrooms add canSurvive)
        YELLOW_FLOWER | RED_FLOWER | TALLGRASS | DEADBUSH | LILY_PAD | crate::bp_ext::blocks::WITHER_ROSE => {
            block_can_be_placed(world, x, y, z) && plant_soil(id, world.get_block(x, y - 1, z))
        }
        BROWN_MUSHROOM | RED_MUSHROOM => {
            block_can_be_placed(world, x, y, z)
                && plant_soil(id, world.get_block(x, y - 1, z))
                && can_survive(world, id, x, y, z)
        }
        // SugarCaneBlock: on itself, or on grass/dirt/sand next to water
        REEDS => {
            let below = world.get_block(x, y - 1, z);
            if below == REEDS {
                true
            } else if below != GRASS && below != DIRT && below != SAND {
                false
            } else {
                world.get_material(x - 1, y - 1, z) == Material::Water
                    || world.get_material(x + 1, y - 1, z) == Material::Water
                    || world.get_material(x, y - 1, z - 1) == Material::Water
                    || world.get_material(x, y - 1, z + 1) == Material::Water
            }
        }
        CACTUS => block_can_be_placed(world, x, y, z) && can_survive(world, CACTUS, x, y, z),
        // PumpkinBlock: replaceable position on a solid top
        PUMPKIN => {
            let here = world.get_block(x, y, z);
            (here == 0 || block::by_id(here).expect("registered").material.props().replaceable)
                && world.has_solid_top(x, y - 1, z)
        }
        // MelonBlock (WG-PRESETS-A): the plain `Block.canBePlaced` (air or replaceable); `MelonPatchFeature` asks for grass under it itself
        103 => block_can_be_placed(world, x, y, z),
        // SnowLayerBlock: on a full snow layer stack (metadata & 7 == 7), else on leaves or a solid-rendering block
        // (the instance method) whose material blocks movement
        SNOW_LAYER => {
            let below = world.get_block(x, y - 1, z);
            if below == 0 {
                false
            } else if below == SNOW_LAYER && (world.get_block_metadata(x, y - 1, z) & 7) == 7 {
                true
            } else if below != LEAVES && !block::by_id(below).expect("registered").is_solid_render_fn {
                false
            } else {
                world.get_material(x, y - 1, z).props().blocks_movement
            }
        }
        // a block of ours: `Block.canBePlaced` (air or replaceable)
        other if block::is_extension_block(other) => block_can_be_placed(world, x, y, z),
        other => panic!("canBePlaced of block {other} not ported yet"),
    }
}
