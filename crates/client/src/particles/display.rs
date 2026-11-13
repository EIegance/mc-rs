//! The particles the blocks make: `ClientWorld.doRandomDisplayTicks` (1000 random cells within 16 blocks of the player,
//! each block's `randomDisplayTick`), `ParticleManager.handleBlockBreaking` (the 4 x 4 x 4 `DiggingFX` grid of a broken
//! block) and `handleBlockMining` (the chip of the block being hit). The block ids are the 1.6.4 ones.
//!
//! Where a vanilla display plays a sound, its random draws are still made here (the sound itself is the sound
//! subsystem's), so the particle draws keep vanilla's order.

use super::fx::{Particle, Rnd};
use super::kinds;
use super::ParticleManager;
use crate::render_world::Colormaps;
use mc_core::biome::Biome;
use mc_core::block::Material;
use mc_core::world::World;

/// `Dimension.hasFog()`: the sky dimensions (the overworld; not the Nether or the End). The flat world's exception is
/// not modelled (mc-core keeps no generator type on the world).
fn has_fog(world: &World) -> bool {
    world.has_sky_light
}

/// The biome average `BlockRenderer` takes of a colour: the 3 x 3 of vanilla, or the square of the `biome_blend` radius (GFXFIX-2).
fn avg_biomes(world: &mut World, radius: u8, x: i32, z: i32, f: &dyn Fn(&Biome) -> i32) -> i32 {
    crate::biome_blend::average(radius, x, z, |cx, cz| f(world.get_biome(cx, cz)))
}

/// `Block.getColorTint(world, x, y, z)` of the blocks whose fragments are tinted (the mirror of the block renderer's
/// table; the others are white).
pub fn color_tint(world: &mut World, colors: &Colormaps, id: i32, meta: i32, x: i32, z: i32) -> i32 {
    color_tint_with(world, colors, crate::biome_blend::radius(), id, meta, x, z)
}

/// [`color_tint`] for a biome blend radius (GFXFIX-2): tall grass and vines take the radius too when it is not vanilla's 1.
pub fn color_tint_with(world: &mut World, colors: &Colormaps, radius: u8, id: i32, meta: i32, x: i32, z: i32) -> i32 {
    let blend = radius != crate::biome_blend::VANILLA;
    match id {
        18 | 161 => match meta & 3 {
            1 => 6_396_257,
            2 => 8_431_445,
            _ => avg_biomes(world, radius, x, z, &|b| colors.foliage_color(b)),
        },
        31 => {
            if meta == 0 {
                16_777_215
            } else {
                // (as it was, this chip averages the 3 x 3 for tall grass; the radius replaces the 3 x 3)
                avg_biomes(world, radius, x, z, &|b| colors.grass_color(b))
            }
        }
        106 => {
            if blend {
                avg_biomes(world, radius, x, z, &|b| colors.foliage_color(b))
            } else {
                colors.foliage_color(world.get_biome(x, z))
            }
        }
        111 => 2_129_968,
        8 | 9 => avg_biomes(world, radius, x, z, &|b| if b.id == 6 { 0xE0FFAE } else { 0xFFFFFF }),
        55 => 8_388_608,
        _ => 16_777_215,
    }
}

/// `World.isSolidRender` of a cell: a full opaque cube.
fn solid_render(world: &mut World, x: i32, y: i32, z: i32) -> bool {
    mc_core::block::is_solid_render(world.get_block(x, y, z))
}

/// `FireBlock.isFlammable`: the blocks of `FireBlock.init`'s flammability table.
fn flammable(world: &mut World, x: i32, y: i32, z: i32) -> bool {
    matches!(world.get_block(x, y, z), 5 | 125 | 126 | 85 | 53 | 135 | 134 | 136 | 17 | 18 | 47 | 46 | 31 | 35 | 106 | 173 | 170)
}

/// `RepeaterBlock.RANDOM_DISPLAY`.
const REPEATER_DISPLAY: [f64; 4] = [-0.0625, 0.0625, 0.1875, 0.3125];

/// `(float) + float` of a cell coordinate and a draw, widened to the double the particle takes (`x + random.nextFloat()`).
fn cell_f(v: i32, r: f32) -> f64 {
    (v as f32 + r) as f64
}

impl ParticleManager {
    /// `ClientWorld.doRandomDisplayTicks(x, y, z)` at the player's floored cell: 1000 random cells within 16 blocks.
    pub fn random_display_ticks(&mut self, world: &mut World, px: i32, py: i32, pz: i32) {
        for _ in 0..1000 {
            let x = px + self.wrnd.next_int_bounded(16) - self.wrnd.next_int_bounded(16);
            let y = py + self.wrnd.next_int_bounded(16) - self.wrnd.next_int_bounded(16);
            let z = pz + self.wrnd.next_int_bounded(16) - self.wrnd.next_int_bounded(16);
            let id = world.get_block(x, y, z);
            // (in a world with a Deep, `nextInt(8) > y` holds in every air cell below y 0: the whole Deep has the void dust; the user wants
            // it there, 2026-11-10: "I specifically like the void dust down there" - DEEP-AUDIT's "over the world bottom" change is undone)
            if id == 0 && self.wrnd.next_int_bounded(8) > y && has_fog(world) {
                let a = cell_f(x, self.wrnd.next_float());
                let b = cell_f(y, self.wrnd.next_float());
                let c = cell_f(z, self.wrnd.next_float());
                // (ATM-2, not vanilla: a profile of the biome atmosphere may replace the dust; false at once without one, so the draws above and this
                // call are vanilla's, and the manager's own Random loses only the skipped constructors' draws, in the biome that replaces it)
                if !crate::atmos_client::replaces_dust_at(world, x, y, z) {
                    self.try_add(world, "depthsuspend", a, b, c, 0.0, 0.0, 0.0);
                }
            } else if id > 0 {
                self.block_random_display(world, id, x, y, z);
            }
        }
    }

    /// `Block.randomDisplayTick(world, x, y, z, random)` for the blocks that display particles. The others (the
    /// spawners, the skulls, the dragon egg, the pumpkins, the cauldrons) display none here.
    fn block_random_display(&mut self, world: &mut World, id: i32, x: i32, y: i32, z: i32) {
        match id {
            // TorchBlock: a smoke and a flame at the flame, on the side the torch is on
            50 => {
                let meta = world.get_block_metadata(x, y, z);
                let (v7, v9, v11) = (cell_f(x, 0.5), cell_f(y, 0.7), cell_f(z, 0.5));
                let (v13, v15) = (0.22_f32 as f64, 0.27_f32 as f64);
                let at = match meta {
                    1 => (v7 - v15, v9 + v13, v11),
                    2 => (v7 + v15, v9 + v13, v11),
                    3 => (v7, v9 + v13, v11 - v15),
                    4 => (v7, v9 + v13, v11 + v15),
                    _ => (v7, v9, v11),
                };
                self.try_add(world, "smoke", at.0, at.1, at.2, 0.0, 0.0, 0.0);
                self.try_add(world, "flame", at.0, at.1, at.2, 0.0, 0.0, 0.0);
            }
            // FireBlock: the smoke of the flames, along the faces that burn
            51 => self.fire_display(world, x, y, z),
            // FurnaceBlock (lit): the smoke and the flame out of the front
            62 => {
                let meta = world.get_block_metadata(x, y, z);
                let v7 = x as f32 + 0.5;
                let v8 = y as f32 + 0.0 + self.wrnd.next_float() * 6.0 / 16.0;
                let v9 = z as f32 + 0.5;
                let v10 = 0.52_f32;
                let v11 = self.wrnd.next_float() * 0.6 - 0.3;
                let at = match meta {
                    4 => Some((v7 - v10, v8, v9 + v11)),
                    5 => Some((v7 + v10, v8, v9 + v11)),
                    2 => Some((v7 + v11, v8, v9 - v10)),
                    3 => Some((v7 + v11, v8, v9 + v10)),
                    _ => None,
                };
                if let Some((a, b, c)) = at {
                    self.try_add(world, "smoke", a as f64, b as f64, c as f64, 0.0, 0.0, 0.0);
                    self.try_add(world, "flame", a as f64, b as f64, c as f64, 0.0, 0.0, 0.0);
                }
            }
            // RedstoneTorchBlock (lit): the red dust at the tip
            76 => {
                let meta = world.get_block_metadata(x, y, z);
                let jitter = |r: f32, base: f32| (base + 0.0) as f64 + (r as f64 - 0.5) * 0.2;
                let v7 = jitter(self.wrnd.next_float(), x as f32 + 0.5);
                let v9 = jitter(self.wrnd.next_float(), y as f32 + 0.7);
                let v11 = jitter(self.wrnd.next_float(), z as f32 + 0.5);
                let v13 = 0.22_f32 as f64;
                let v15 = 0.27_f32 as f64;
                let at = match meta {
                    1 => (v7 - v15, v9 + v13, v11),
                    2 => (v7 + v15, v9 + v13, v11),
                    3 => (v7, v9 + v13, v11 - v15),
                    4 => (v7, v9 + v13, v11 + v15),
                    _ => (v7, v9, v11),
                };
                self.try_add(world, "reddust", at.0, at.1, at.2, 0.0, 0.0, 0.0);
            }
            // RedstoneWireBlock: the dust of a powered wire, its colour and motion by the power
            55 => {
                let meta = world.get_block_metadata(x, y, z);
                if meta > 0 {
                    let v7 = x as f64 + 0.5 + (self.wrnd.next_float() as f64 - 0.5) * 0.2;
                    let v9 = y as f64 + 0.0625_f32 as f64;
                    let v11 = z as f64 + 0.5 + (self.wrnd.next_float() as f64 - 0.5) * 0.2;
                    let v13 = meta as f32 / 15.0;
                    let v14 = v13 * 0.6 + 0.4;
                    let v15 = (v13 * v13 * 0.7 - 0.5).max(0.0);
                    let v16 = (v13 * v13 * 0.6 - 0.7).max(0.0);
                    self.try_add(world, "reddust", v7, v9, v11, v14 as f64, v15 as f64, v16 as f64);
                }
            }
            // RepeaterBlock (powered): the dust at the tip, pointing where the repeater faces
            94 => {
                let meta = world.get_block_metadata(x, y, z);
                let facing = meta & 3;
                let v8 = cell_f(x, 0.5) + (self.wrnd.next_float() as f64 - 0.5) * 0.2;
                let v10 = cell_f(y, 0.4) + (self.wrnd.next_float() as f64 - 0.5) * 0.2;
                let v12 = cell_f(z, 0.5) + (self.wrnd.next_float() as f64 - 0.5) * 0.2;
                let (mut v14, mut v16) = (0.0, 0.0);
                if self.wrnd.next_int_bounded(2) == 0 {
                    match facing {
                        0 => v16 = -0.3125,
                        1 => v14 = 0.3125,
                        2 => v16 = 0.3125,
                        3 => v14 = -0.3125,
                        _ => {}
                    }
                } else {
                    let var18 = ((meta & 12) >> 2) as usize;
                    match facing {
                        0 => v16 = REPEATER_DISPLAY[var18],
                        1 => v14 = -REPEATER_DISPLAY[var18],
                        2 => v16 = -REPEATER_DISPLAY[var18],
                        3 => v14 = REPEATER_DISPLAY[var18],
                        _ => {}
                    }
                }
                self.try_add(world, "reddust", v8 + v14, v10, v12 + v16, 0.0, 0.0, 0.0);
            }
            // RedstoneOreBlock (lit): the dust on the faces that are open
            74 => self.ore_display(world, x, y, z),
            // PortalBlock: the violet swirl inside the frame
            90 => {
                if self.wrnd.next_int_bounded(100) == 0 {
                    // `playSound(x + 0.5, y + 0.5, z + 0.5, "portal.portal", 0.5F, nextFloat() * 0.4F + 0.8F, false)`
                    let pitch = self.wrnd.next_float() * 0.4f32 + 0.8f32;
                    self.hear("portal.portal", x as f64 + 0.5, y as f64 + 0.5, z as f64 + 0.5, 0.5, pitch);
                }
                for _ in 0..4 {
                    let mut v7 = cell_f(x, self.wrnd.next_float());
                    let v9 = cell_f(y, self.wrnd.next_float());
                    let mut v11 = cell_f(z, self.wrnd.next_float());
                    let v19 = self.wrnd.next_int_bounded(2) * 2 - 1;
                    let mut v20 = (self.wrnd.next_float() as f64 - 0.5) * 0.5;
                    let v15 = (self.wrnd.next_float() as f64 - 0.5) * 0.5;
                    let mut v22 = (self.wrnd.next_float() as f64 - 0.5) * 0.5;
                    if world.get_block(x - 1, y, z) != 90 && world.get_block(x + 1, y, z) != 90 {
                        v7 = x as f64 + 0.5 + 0.25 * v19 as f64;
                        v20 = (self.wrnd.next_float() * 2.0 * v19 as f32) as f64;
                    } else {
                        v11 = z as f64 + 0.5 + 0.25 * v19 as f64;
                        v22 = (self.wrnd.next_float() * 2.0 * v19 as f32) as f64;
                    }
                    self.try_add(world, "portal", v7, v9, v11, v20, v15, v22);
                }
            }
            // LiquidBlock: the water's dust and drips, the lava's pops and drips
            8..=11 => self.liquid_display(world, id, x, y, z),
            // LeavesBlock: the drip from the leaves in the rain
            18 | 161 => {
                if world.is_raining_at(x, y + 1, z) && !world.has_solid_top(x, y - 1, z) && self.wrnd.next_int_bounded(15) == 1 {
                    let a = cell_f(x, self.wrnd.next_float());
                    let c = cell_f(z, self.wrnd.next_float());
                    self.try_add(world, "dripWater", a, y as f64 - 0.05, c, 0.0, 0.0, 0.0);
                }
            }
            // MyceliumBlock: the spores
            110 => {
                if self.wrnd.next_int_bounded(10) == 0 {
                    let a = cell_f(x, self.wrnd.next_float());
                    let c = cell_f(z, self.wrnd.next_float());
                    self.try_add(world, "townaura", a, (y as f32 + 1.1) as f64, c, 0.0, 0.0, 0.0);
                }
            }
            // BrewingStandBlock: the smoke over the stand
            117 => {
                let a = (x as f32 + 0.4 + self.wrnd.next_float() * 0.2) as f64;
                let b = (y as f32 + 0.7 + self.wrnd.next_float() * 0.3) as f64;
                let c = (z as f32 + 0.4 + self.wrnd.next_float() * 0.2) as f64;
                self.try_add(world, "smoke", a, b, c, 0.0, 0.0, 0.0);
            }
            // EndPortalBlock: the smoke above the frame
            119 => {
                let a = cell_f(x, self.wrnd.next_float());
                let b = (y as f32 + 0.8) as f64;
                let c = cell_f(z, self.wrnd.next_float());
                self.try_add(world, "smoke", a, b, c, 0.0, 0.0, 0.0);
            }
            // EnchantingTableBlock: the glyphs fly from the bookshelves around it
            116 => self.enchanting_display(world, x, y, z),
            // EnderChestBlock: the portal dust around the chest
            130 => {
                // (the draws of the three: the position's first y, the two x and z and the three velocities are drawn,
                // the x and z of the position and the x and z velocities are then set over the draws)
                for _ in 0..3 {
                    let _ = cell_f(x, self.wrnd.next_float());
                    let vy = cell_f(y, self.wrnd.next_float());
                    let _ = cell_f(z, self.wrnd.next_float());
                    let v19 = self.wrnd.next_int_bounded(2) * 2 - 1;
                    let v20 = self.wrnd.next_int_bounded(2) * 2 - 1;
                    let _ = (self.wrnd.next_float() as f64 - 0.5) * 0.125;
                    let v15 = (self.wrnd.next_float() as f64 - 0.5) * 0.125;
                    let _ = (self.wrnd.next_float() as f64 - 0.5) * 0.125;
                    let vz = z as f64 + 0.5 + 0.25 * v20 as f64;
                    let vz_v = (self.wrnd.next_float() * 1.0 * v20 as f32) as f64;
                    let vx = x as f64 + 0.5 + 0.25 * v19 as f64;
                    let vx_v = (self.wrnd.next_float() * 1.0 * v19 as f32) as f64;
                    self.try_add(world, "portal", vx, vy, vz, vx_v, v15, vz_v);
                }
            }
            _ => {}
        }
    }

    /// `FireBlock.randomDisplayTick`: the flame's sound (its draws), then the smoke from the faces with flammable
    /// neighbours, or the rising smoke above a block that does not burn.
    fn fire_display(&mut self, world: &mut World, x: i32, y: i32, z: i32) {
        if self.wrnd.next_int_bounded(24) == 0 {
            // `playSound(x + 0.5F, y + 0.5F, z + 0.5F, "fire.fire", 1.0F + nextFloat(), nextFloat() * 0.7F + 0.3F, false)`
            let volume = 1.0f32 + self.wrnd.next_float();
            let pitch = self.wrnd.next_float() * 0.7f32 + 0.3f32;
            self.hear("fire.fire", (x as f32 + 0.5f32) as f64, (y as f32 + 0.5f32) as f64, (z as f32 + 0.5f32) as f64, volume, pitch);
        }
        if !world.has_solid_top(x, y - 1, z) && !flammable(world, x, y - 1, z) {
            if flammable(world, x - 1, y, z) {
                for _ in 0..2 {
                    let a = x as f32 + self.wrnd.next_float() * 0.1;
                    let b = y as f32 + self.wrnd.next_float();
                    let c = z as f32 + self.wrnd.next_float();
                    self.try_add(world, "largesmoke", a as f64, b as f64, c as f64, 0.0, 0.0, 0.0);
                }
            }
            if flammable(world, x + 1, y, z) {
                for _ in 0..2 {
                    let a = x as f32 + 1.0 - self.wrnd.next_float() * 0.1;
                    let b = y as f32 + self.wrnd.next_float();
                    let c = z as f32 + self.wrnd.next_float();
                    self.try_add(world, "largesmoke", a as f64, b as f64, c as f64, 0.0, 0.0, 0.0);
                }
            }
            if flammable(world, x, y, z - 1) {
                for _ in 0..2 {
                    let a = x as f32 + self.wrnd.next_float();
                    let b = y as f32 + self.wrnd.next_float();
                    let c = z as f32 + self.wrnd.next_float() * 0.1;
                    self.try_add(world, "largesmoke", a as f64, b as f64, c as f64, 0.0, 0.0, 0.0);
                }
            }
            if flammable(world, x, y, z + 1) {
                for _ in 0..2 {
                    let a = x as f32 + self.wrnd.next_float();
                    let b = y as f32 + self.wrnd.next_float();
                    let c = z as f32 + 1.0 - self.wrnd.next_float() * 0.1;
                    self.try_add(world, "largesmoke", a as f64, b as f64, c as f64, 0.0, 0.0, 0.0);
                }
            }
            if flammable(world, x, y + 1, z) {
                for _ in 0..2 {
                    let a = x as f32 + self.wrnd.next_float();
                    let b = y as f32 + 1.0 - self.wrnd.next_float() * 0.1;
                    let c = z as f32 + self.wrnd.next_float();
                    self.try_add(world, "largesmoke", a as f64, b as f64, c as f64, 0.0, 0.0, 0.0);
                }
            }
        } else {
            for _ in 0..3 {
                let a = x as f32 + self.wrnd.next_float();
                let b = y as f32 + self.wrnd.next_float() * 0.5 + 0.5;
                let c = z as f32 + self.wrnd.next_float();
                self.try_add(world, "largesmoke", a as f64, b as f64, c as f64, 0.0, 0.0, 0.0);
            }
        }
    }

    /// `RedstoneOreBlock.addParticles` (lit): six cells on the faces of the block that have nothing solid against them
    /// (drawn from the world's Random in vanilla, the particle Random here).
    fn ore_display(&mut self, world: &mut World, x: i32, y: i32, z: i32) {
        let v6 = 0.0625;
        for face in 0..6 {
            let mut v9 = cell_f(x, self.wrnd.next_float());
            let mut v11 = cell_f(y, self.wrnd.next_float());
            let mut v13 = cell_f(z, self.wrnd.next_float());
            if face == 0 && !solid_render(world, x, y + 1, z) {
                v11 = (y + 1) as f64 + v6;
            }
            if face == 1 && !solid_render(world, x, y - 1, z) {
                v11 = y as f64 + 0.0 - v6;
            }
            if face == 2 && !solid_render(world, x, y, z + 1) {
                v13 = (z + 1) as f64 + v6;
            }
            if face == 3 && !solid_render(world, x, y, z - 1) {
                v13 = z as f64 + 0.0 - v6;
            }
            if face == 4 && !solid_render(world, x + 1, y, z) {
                v9 = (x + 1) as f64 + v6;
            }
            if face == 5 && !solid_render(world, x - 1, y, z) {
                v9 = x as f64 + 0.0 - v6;
            }
            if v9 < x as f64 || v9 > (x + 1) as f64 || v11 < 0.0 || v11 > (y + 1) as f64 || v13 < z as f64 || v13 > (z + 1) as f64 {
                self.try_add(world, "reddust", v9, v11, v13, 0.0, 0.0, 0.0);
            }
        }
    }

    /// `LiquidBlock.randomDisplayTick`: water's suspended dust and its sound, the lava's pops and sound, the drips from
    /// the surface. (The dead loop of the original's splashes never runs.)
    fn liquid_display(&mut self, world: &mut World, id: i32, x: i32, y: i32, z: i32) {
        let water = id == 8 || id == 9;
        if water && self.wrnd.next_int_bounded(10) == 0 {
            let meta = world.get_block_metadata(x, y, z);
            if meta <= 0 || meta >= 8 {
                let a = cell_f(x, self.wrnd.next_float());
                let b = cell_f(y, self.wrnd.next_float());
                let c = cell_f(z, self.wrnd.next_float());
                self.try_add(world, "suspended", a, b, c, 0.0, 0.0, 0.0);
            }
        }
        if water && self.wrnd.next_int_bounded(64) == 0 {
            let meta = world.get_block_metadata(x, y, z);
            if meta > 0 && meta < 8 {
                // `playSound(x + 0.5F, y + 0.5F, z + 0.5F, "liquid.water", nextFloat() * 0.25F + 0.75F, nextFloat() * 1.0F + 0.5F, false)`
                let volume = self.wrnd.next_float() * 0.25f32 + 0.75f32;
                let pitch = self.wrnd.next_float() * 1.0f32 + 0.5f32;
                self.hear("liquid.water", (x as f32 + 0.5f32) as f64, (y as f32 + 0.5f32) as f64, (z as f32 + 0.5f32) as f64, volume, pitch);
            }
        }
        let lava = id == 10 || id == 11;
        if lava && world.get_material(x, y + 1, z) == Material::Air && !solid_render(world, x, y + 1, z) {
            if self.wrnd.next_int_bounded(100) == 0 {
                let a = cell_f(x, self.wrnd.next_float());
                let b = y as f64 + 1.0;
                let c = cell_f(z, self.wrnd.next_float());
                self.try_add(world, "lava", a, b, c, 0.0, 0.0, 0.0);
                // `playSound(x, y + maxY, z, "liquid.lavapop", 0.2F + nextFloat() * 0.2F, 0.9F + nextFloat() * 0.15F, false)`
                let volume = 0.2f32 + self.wrnd.next_float() * 0.2f32;
                let pitch = 0.9f32 + self.wrnd.next_float() * 0.15f32;
                self.hear("liquid.lavapop", a, b, c, volume, pitch);
            }
            if self.wrnd.next_int_bounded(200) == 0 {
                // `playSound(x, y, z, "liquid.lava", 0.2F + nextFloat() * 0.2F, 0.9F + nextFloat() * 0.15F, false)`
                let volume = 0.2f32 + self.wrnd.next_float() * 0.2f32;
                let pitch = 0.9f32 + self.wrnd.next_float() * 0.15f32;
                self.hear("liquid.lava", x as f64, y as f64, z as f64, volume, pitch);
            }
        }
        if self.wrnd.next_int_bounded(10) == 0 && world.has_solid_top(x, y - 1, z) && !world.get_material(x, y - 2, z).props().blocks_movement {
            let a = cell_f(x, self.wrnd.next_float());
            let b = y as f64 - 1.05;
            let c = cell_f(z, self.wrnd.next_float());
            if water {
                self.try_add(world, "dripWater", a, b, c, 0.0, 0.0, 0.0);
            } else {
                self.try_add(world, "dripLava", a, b, c, 0.0, 0.0, 0.0);
            }
        }
    }

    /// `EnchantingTableBlock.randomDisplayTick`: from the bookshelves within two cells (the ring, not the middle), a
    /// glyph flies to the book, unless a block stands between the two.
    fn enchanting_display(&mut self, world: &mut World, x: i32, y: i32, z: i32) {
        let mut vx = x - 2;
        while vx <= x + 2 {
            let mut vz = z - 2;
            while vz <= z + 2 {
                if vx > x - 2 && vx < x + 2 && vz == z - 1 {
                    vz = z + 2;
                }
                if self.wrnd.next_int_bounded(16) == 0 {
                    for vy in y..=y + 1 {
                        if world.get_block(vx, vy, vz) == 47 {
                            if !world.is_air((vx - x) / 2 + x, vy, (vz - z) / 2 + z) {
                                break;
                            }
                            let px = x as f64 + 0.5;
                            let py = y as f64 + 2.0;
                            let pz = z as f64 + 0.5;
                            let vxv = cell_f(vx - x, self.wrnd.next_float()) - 0.5;
                            let vyv = (vy - y) as f32 - self.wrnd.next_float() - 1.0;
                            let vzv = cell_f(vz - z, self.wrnd.next_float()) - 0.5;
                            self.try_add(world, "enchantmenttable", px, py, pz, vxv, vyv as f64, vzv);
                        }
                    }
                }
                vz += 1;
            }
            vx += 1;
        }
    }

    /// `ParticleManager.handleBlockBreaking(x, y, z, block, metadata)`: the block's 4 x 4 x 4 fragments fly outwards
    /// from their cells, each with the block's sprite and tint.
    #[allow(clippy::too_many_arguments)]
    pub fn handle_block_breaking(&mut self, world: &mut World, colors: &Colormaps, x: i32, y: i32, z: i32, block: i32, meta: i32) {
        if block == 0 {
            return;
        }
        let sprite = crate::backport_blocks::render(block).and_then(|b| b.sprite(0, meta));
        for i in 0..4 {
            for j in 0..4 {
                for k in 0..4 {
                    let px = x as f64 + (i as f64 + 0.5) / 4.0;
                    let py = y as f64 + (j as f64 + 0.5) / 4.0;
                    let pz = z as f64 + (k as f64 + 0.5) / 4.0;
                    let own = self.next_own();
                    let mut p = kinds::block(Rnd { own: &own, math: &self.math }, px, py, pz, px - x as f64 - 0.5, py - y as f64 - 0.5, pz - z as f64 - 0.5, sprite);
                    p.rand = own;
                    tint_fragment(&mut p, world, colors, block, meta, x, z);
                    if self.admitted("tilecrack", (px, py, pz)) {
                        self.add(p);
                    }
                }
            }
        }
    }

    /// `ParticleManager.handleBlockMining(x, y, z, face)`: a chip flies off the face being hit (the block's sprite,
    /// tinted, slow and small). `bounds` is the block's box, `getMinX` ... `getMaxZ`.
    #[allow(clippy::too_many_arguments)]
    pub fn handle_block_mining(&mut self, world: &mut World, colors: &Colormaps, x: i32, y: i32, z: i32, face: i32, bounds: [f64; 6]) {
        let id = world.get_block(x, y, z);
        if id == 0 {
            return;
        }
        let meta = world.get_block_metadata(x, y, z);
        let var7 = 0.1_f32 as f64;
        let [min_x, min_y, min_z, max_x, max_y, max_z] = bounds;
        let mut px = x as f64 + self.rnd.next_double() * (max_x - min_x - var7 * 2.0) + var7 + min_x;
        let mut py = y as f64 + self.rnd.next_double() * (max_y - min_y - var7 * 2.0) + var7 + min_y;
        let mut pz = z as f64 + self.rnd.next_double() * (max_z - min_z - var7 * 2.0) + var7 + min_z;
        match face {
            0 => py = y as f64 + min_y - var7,
            1 => py = y as f64 + max_y + var7,
            2 => pz = z as f64 + min_z - var7,
            3 => pz = z as f64 + max_z + var7,
            4 => px = x as f64 + min_x - var7,
            5 => px = x as f64 + max_x + var7,
            _ => {}
        }
        let sprite = crate::backport_blocks::render(id).and_then(|b| b.sprite(0, meta));
        let own = self.next_own();
        let mut p = kinds::block(Rnd { own: &own, math: &self.math }, px, py, pz, 0.0, 0.0, 0.0, sprite);
        p.rand = own;
        tint_fragment(&mut p, world, colors, id, meta, x, z);
        p.multiply_velocity(0.2);
        p.multiply_size(0.6);
        if self.admitted("tilecrack", (px, py, pz)) {
            self.add(p);
        }
    }
}

/// `BlockParticle.init(x, y, z)`: the fragment's colour times the block's tint; the grass block's are not tinted.
fn tint_fragment(p: &mut Particle, world: &mut World, colors: &Colormaps, id: i32, meta: i32, x: i32, z: i32) {
    if id == 2 {
        return;
    }
    let tint = color_tint(world, colors, id, meta, x, z);
    p.red *= ((tint >> 16) & 0xFF) as f32 / 255.0;
    p.green *= ((tint >> 8) & 0xFF) as f32 / 255.0;
    p.blue *= (tint & 0xFF) as f32 / 255.0;
}

/// `Block.getColor(metadata)`: the block's own colour (the item / inventory one) where it has one; white elsewhere.
pub fn block_color(id: i32, meta: i32) -> i32 {
    match id {
        18 => match meta & 3 {
            1 => 6_396_257,
            2 => 8_431_445,
            _ => 4_764_952,
        },
        31 => {
            if meta == 0 {
                16_777_215
            } else {
                4_764_952
            }
        }
        106 => 4_764_952,
        111 => 2_129_968,
        104 | 105 => ((meta * 32) << 16) | ((255 - meta * 8) << 8) | (meta * 4),
        _ => 16_777_215,
    }
}

/// `BlockParticle.updateColor(metadata)`: the fragment's colour times the block's colour; the grass block's are not tinted.
pub fn update_color(p: &mut Particle, id: i32, meta: i32) {
    if id == 2 {
        return;
    }
    let c = block_color(id, meta);
    p.red *= ((c >> 16) & 0xFF) as f32 / 255.0;
    p.green *= ((c >> 8) & 0xFF) as f32 / 255.0;
    p.blue *= (c & 0xFF) as f32 / 255.0;
}
