//! What the client does with the events the server sends it: `WorldRenderer.doWorldEvent` (the particles of the world
//! events 2000 to 2005), `ExplosionPacket` (`Explosion.damageBlocks`' particles), the entity statuses that make hearts,
//! smoke, villager faces and death puffs (`doEvent`), and the note block's pitch (`NoteBlock.onBlockEvent`).
//!
//! The sources are mc-core's [`mc_core::world::EntityEvent`]s and [`mc_core::world::ExplosionRecord`]s; the sound each
//! event plays is the sound subsystem's and is not made here. A status that makes no particle here is reported once
//! (see `drain_events`).

use super::{Made, ParticleManager};
use crate::render_world::Colormaps;
use mc_core::world::ExplosionRecord;
use mc_core::world::World;

impl ParticleManager {
    /// `WorldRenderer.doWorldEvent(event, x, y, z, data)`: the particles of the world events that make them (2000 smoke
    /// puffs, 2001 the block break grid, 2002 the splash potion, 2003 the eye of ender, 2004 the smoke and flame of a
    /// spawner, 2005 the bone meal). The other events make none.
    #[allow(clippy::too_many_arguments)]
    pub fn world_event(&mut self, world: &mut World, colors: &Colormaps, event: i32, x: i32, y: i32, z: i32, data: i32) {
        match event {
            2000 => {
                let var34 = data % 3 - 1;
                let var9 = data / 3 % 3 - 1;
                let var36 = x as f64 + var34 as f64 * 0.6 + 0.5;
                let var38 = y as f64 + 0.5;
                let var40 = z as f64 + var9 as f64 * 0.6 + 0.5;
                for _ in 0..10 {
                    let var45 = self.wrnd.next_double() * 0.2 + 0.01;
                    let var46 = var36 + var34 as f64 * 0.01 + (self.wrnd.next_double() - 0.5) * var9 as f64 * 0.5;
                    let var50 = var38 + (self.wrnd.next_double() - 0.5) * 0.5;
                    let var51 = var40 + var9 as f64 * 0.01 + (self.wrnd.next_double() - 0.5) * var34 as f64 * 0.5;
                    let var52 = var34 as f64 * var45 + self.wrnd.next_gaussian() * 0.01;
                    let var53 = -0.03 + self.wrnd.next_gaussian() * 0.01;
                    let var54 = var9 as f64 * var45 + self.wrnd.next_gaussian() * 0.01;
                    self.try_add(world, "smoke", var46, var50, var51, var52, var53, var54);
                }
            }
            2001 => {
                let block = data & 4095;
                let meta = (data >> 12) & 0xFF;
                self.handle_block_breaking(world, colors, x, y, z, block, meta);
            }
            2002 => {
                let (bx, by, bz) = (x as f64, y as f64, z as f64);
                let name = format!("iconcrack_373_{data}");
                for _ in 0..8 {
                    let (gx, gy, gz) = (self.wrnd.next_gaussian() * 0.15, self.wrnd.next_double() * 0.2, self.wrnd.next_gaussian() * 0.15);
                    self.try_add(world, &name, bx, by, bz, gx, gy, gz);
                }
                let color = mc_core::potion::color(data);
                let r = ((color >> 16) & 0xFF) as f32 / 255.0;
                let g = ((color >> 8) & 0xFF) as f32 / 255.0;
                let b = (color & 0xFF) as f32 / 255.0;
                let instant = mc_core::potion::status_effects(data)
                    .is_some_and(|effects| effects.iter().any(|e| mc_core::potion::is_instant(e.id)));
                let spell = if instant { "instantSpell" } else { "spell" };
                for _ in 0..100 {
                    let var48 = self.wrnd.next_double() * 4.0;
                    let var23 = self.wrnd.next_double() * std::f64::consts::PI * 2.0;
                    let var25 = var23.cos() * var48;
                    let var27 = 0.01 + self.wrnd.next_double() * 0.5;
                    let var29 = var23.sin() * var48;
                    // (a made particle that is dropped by the amounts still takes this draw: the same as the made one)
                    let made = self.try_make(world, spell, bx + var25 * 0.1, by + 0.3, bz + var29 * 0.1, var25, var27, var29);
                    if made != Made::Gone {
                        let var32 = 0.75 + self.wrnd.next_float() * 0.25;
                        if let Made::Kept(place) = made {
                            if let Some(p) = self.at_mut(place) {
                                p.set_color(r * var32, g * var32, b * var32);
                                p.multiply_velocity(var48 as f32);
                            }
                        }
                    }
                }
            }
            2003 => {
                let (x8, y10, z12) = (x as f64 + 0.5, y as f64, z as f64 + 0.5);
                for _ in 0..8 {
                    let (gx, gy, gz) = (self.wrnd.next_gaussian() * 0.15, self.wrnd.next_double() * 0.2, self.wrnd.next_gaussian() * 0.15);
                    self.try_add(world, "iconcrack_381", x8, y10, z12, gx, gy, gz);
                }
                let mut var41 = 0.0_f64;
                while var41 < std::f64::consts::PI * 2.0 {
                    let (c, s) = (var41.cos(), var41.sin());
                    self.try_add(world, "portal", x8 + c * 5.0, y10 - 0.4, z12 + s * 5.0, c * -5.0, 0.0, s * -5.0);
                    self.try_add(world, "portal", x8 + c * 5.0, y10 - 0.4, z12 + s * 5.0, c * -7.0, 0.0, s * -7.0);
                    var41 += std::f64::consts::PI / 20.0;
                }
            }
            2004 => {
                for _ in 0..20 {
                    let a = x as f64 + 0.5 + (self.wrnd.next_float() as f64 - 0.5) * 2.0;
                    let b = y as f64 + 0.5 + (self.wrnd.next_float() as f64 - 0.5) * 2.0;
                    let c = z as f64 + 0.5 + (self.wrnd.next_float() as f64 - 0.5) * 2.0;
                    self.try_add(world, "smoke", a, b, c, 0.0, 0.0, 0.0);
                    self.try_add(world, "flame", a, b, c, 0.0, 0.0, 0.0);
                }
            }
            2005 => self.bone_meal(world, x, y, z, data),
            // bp_sponge (modern `LevelEvent.PARTICLES_WATER_EVAPORATING`, only our server sends it): a wet sponge dries, eight clouds rise from the block
            2009 => {
                for _ in 0..8 {
                    let (px, pz) = (x as f64 + self.wrnd.next_double(), z as f64 + self.wrnd.next_double());
                    self.try_add(world, "cloud", px, y as f64 + 1.2, pz, 0.0, 0.0, 0.0);
                }
            }
            _ => {}
        }
    }

    /// `DyeItem.spawnParticles(world, x, y, z, color)`: the happy villager faces over a block that is there (`color` 0 is
    /// 15 of them).
    fn bone_meal(&mut self, world: &mut World, x: i32, y: i32, z: i32, color: i32) {
        let var5 = world.get_block(x, y, z);
        let color = if color == 0 { 15 } else { color };
        if var5 == 0 {
            return;
        }
        let max_y = crate::backport_blocks::render(var5).map_or(1.0, |b| b.shape[4]);
        for _ in 0..color {
            let vx = self.wrnd.next_gaussian() * 0.02;
            let vy = self.wrnd.next_gaussian() * 0.02;
            let vz = self.wrnd.next_gaussian() * 0.02;
            let px = x as f64 + self.wrnd.next_float() as f64;
            let py = y as f64 + self.wrnd.next_float() as f64 * max_y;
            let pz = z as f64 + self.wrnd.next_float() as f64;
            self.try_add(world, "happyVillager", px, py, pz, vx, vy, vz);
        }
    }

    /// `Explosion.damageBlocks`' particles for an explosion of `rec`: the big puff (huge at power 2 and up, as the
    /// explosion is taken destructive), then per destroyed block the `explode` fragment and its smoke, the draws of
    /// the explosion in order (the explosion's fire flag is taken as set).
    pub fn explosion(&mut self, world: &mut World, rec: &ExplosionRecord) {
        // (`Explosion.damageBlocks` plays `random.explode` first: its pitch is two `world.random.nextFloat()` of the client's world, drawn
        // before any particle; the sound itself comes through the audio events)
        self.wrnd.next_float();
        self.wrnd.next_float();
        let name = if rec.power >= 2.0 { "hugeexplosion" } else { "largeexplode" };
        self.try_add(world, name, rec.x, rec.y, rec.z, 1.0, 0.0, 0.0);
        for &(bx, by, bz) in &rec.blocks {
            let var8 = bx as f64 + self.wrnd.next_float() as f64;
            let var10 = by as f64 + self.wrnd.next_float() as f64;
            let var12 = bz as f64 + self.wrnd.next_float() as f64;
            let mut var14 = var8 - rec.x;
            let mut var16 = var10 - rec.y;
            let mut var18 = var12 - rec.z;
            // (`MathHelper.sqrt(double)` is a float: the length is rounded to one before it divides the direction)
            let var20 = mc_core::math_helper::sqrt_d(var14 * var14 + var16 * var16 + var18 * var18) as f64;
            var14 /= var20;
            var16 /= var20;
            var18 /= var20;
            let mut var22 = 0.5 / (var20 / rec.power as f64 + 0.1);
            var22 *= (self.wrnd.next_float() * self.wrnd.next_float() + 0.3) as f64;
            var14 *= var22;
            var16 *= var22;
            var18 *= var22;
            self.try_add(world, "explode", (var8 + rec.x) / 2.0, (var10 + rec.y) / 2.0, (var12 + rec.z) / 2.0, var14, var16, var18);
            self.try_add(world, "smoke", var8, var10, var12, var14, var16, var18);
        }
    }

    /// `Entity.doEvent(status)` of the mapped statuses, for an entity whose box is at (x, y, z) with width `w` and height
    /// `h`: the hearts (7 at the body, tamed or breeding), the smoke (6, a failed tame), the villager faces (12 hearts, 13 angry,
    /// 14 happy: five of them, from a foot up). Returns false for the statuses it does not make particles for (the death, 3, is
    /// one: `LivingEntity.doEvent(3)` plays the sound; the 20 `explode` puffs are `tickPostDeath`'s, 20 ticks later).
    #[allow(clippy::too_many_arguments)]
    pub fn entity_status(&mut self, world: &mut World, status: i8, x: f64, y: f64, z: f64, w: f32, h: f32) -> bool {
        if status == 15 {
            // WitchEntity.doEvent(15): a cloud of `witchMagic` over the head; the count is drawn again for every particle
            // (`i < random.nextInt(35) + 10`), the box's top is the entity's place plus its height
            let mut i = 0;
            while i < self.wrnd.next_int_bounded(35) + 10 {
                let px = x + self.wrnd.next_gaussian() * 0.13f32 as f64;
                let py = y + h as f64 + 0.5 + self.wrnd.next_gaussian() * 0.13f32 as f64;
                let pz = z + self.wrnd.next_gaussian() * 0.13f32 as f64;
                self.try_add(world, "witchMagic", px, py, pz, 0.0, 0.0, 0.0);
                i += 1;
            }
            return true;
        }
        let (name, count, y_off) = match status {
            6 => ("smoke", 7, 0.5),
            7 | 18 => ("heart", 7, 0.5),
            12 => ("heart", 5, 1.0),
            13 => ("angryVillager", 5, 1.0),
            14 => ("happyVillager", 5, 1.0),
            _ => return false,
        };
        for _ in 0..count {
            let vx = self.wrnd.next_gaussian() * 0.02;
            let vy = self.wrnd.next_gaussian() * 0.02;
            let vz = self.wrnd.next_gaussian() * 0.02;
            let px = x + self.wrnd.next_float() as f64 * w as f64 * 2.0 - w as f64;
            let py = y + y_off + self.wrnd.next_float() as f64 * h as f64;
            let pz = z + self.wrnd.next_float() as f64 * w as f64 * 2.0 - w as f64;
            self.try_add(world, name, px, py, pz, vx, vy, vz);
        }
        true
    }
}
