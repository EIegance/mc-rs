//! The everyday tool items (D145): buckets (`BucketItem.startUsing` / `place`), flint and steel
//! (`FlintAndSteelItem.useOn`), hoes (`HoeItem.useOn`), bone meal (`DyeItem.useOn` -> `fertilize`, in hoppers.rs with
//! the dispenser) and flint and steel on TNT (`TntBlock.use`).
//!
//! Not ported (panic): the adventure mode, a damaged stack with a tag.

use super::*;
use crate::block_table::Material;
use crate::entity::PlayerEntity;
use crate::item::ItemStack;

/// `ServerPlayerInteractionManager.useItem` in creative mode (D194), for a stack that changed: the stack that results (a new
/// one, or the same) gets the old size back and, when it is damageable, the old damage.
pub(super) fn creative_use_item_restore(result: &mut ItemStack, old_size: i32, old_damage: i32) {
    result.size = old_size;
    if result.max_damage() > 0 {
        result.metadata = old_damage;
    }
}

impl World {
    /// `Item.getUseTarget(world, player, allowLiquids)`: the block the player looks at within 5 blocks, from the eyes
    /// (the previous and current position/angles interpolated with partial tick 1.0F).
    pub fn player_use_target(&mut self, p: &PlayerEntity, allow_liquids: bool) -> Option<super::explosion::RayHit> {
        let t = 1.0f32;
        let pitch = p.living.last_pitch + (p.living.pitch - p.living.last_pitch) * t;
        let yaw = p.living.last_yaw + (p.base.yaw - p.living.last_yaw) * t;
        let x = p.living.last_x + (p.base.x - p.living.last_x) * t as f64;
        let y = p.living.last_y + (p.base.y - p.living.last_y) * t as f64 + 1.62 - p.base.eye_height as f64;
        let z = p.living.last_z + (p.base.z - p.living.last_z) * t as f64;
        let rad = (std::f64::consts::PI / 180.0) as f32;
        let pi = std::f64::consts::PI as f32;
        let c = crate::math_helper::cos;
        let s = crate::math_helper::sin;
        let v14 = c(-yaw * rad - pi);
        let v15 = s(-yaw * rad - pi);
        let v16 = -c(-pitch * rad);
        let v17 = s(-pitch * rad);
        let (v18, v19, v20) = (v15 * v16, v17, v14 * v16);
        let reach = 5.0f64;
        let to = (x + v18 as f64 * reach, y + v19 as f64 * reach, z + v20 as f64 * reach);
        // (`create(x, y, z)` and its `add`)
        self.vec3_pool.create_n(2);
        self.ray_trace_full((x, y, z), to, allow_liquids, !allow_liquids)
    }

    /// `BucketItem.place(world, x, y, z)` for a filled bucket (`liquid` the flowing block's id).
    pub(super) fn bucket_place(&mut self, liquid: i32, x: i32, y: i32, z: i32) -> bool {
        if liquid <= 0 {
            return false;
        }
        let m = self.get_material(x, y, z);
        let non_solid = !m.props().solid;
        if !self.is_air(x, y, z) && !non_solid {
            return false;
        }
        if self.yeets_water && liquid == 8 {
            // `random.fizz` (0.5, 2.6 + (r - r) * 0.8) at the cell's centre, then 8 "largesmoke" particles at
            // `x + Math.random()`, `y + Math.random()`, `z + Math.random()` (24 draws; no particle server side)
            let pitch = 2.6f32 + (self.random.next_float() - self.random.next_float()) * 0.8f32;
            // (the 6-argument `World.playSound`: a client's listener of it, `WorldRenderer.playSound`, is empty - the server's packet 62 is
            // what is heard; the pitch is drawn all the same)
            if !self.is_multiplayer {
                self.entity_notify(EntityEvent::Sound {
                    name: "random.fizz",
                    x: (x as f32 + 0.5f32) as f64,
                    y: (y as f32 + 0.5f32) as f64,
                    z: (z as f32 + 0.5f32) as f64,
                    volume: 0.5f32,
                    pitch,
                    except: None,
                });
            }
            for _ in 0..8 {
                let px = x as f64 + self.math_random.next_double();
                let py = y as f64 + self.math_random.next_double();
                let pz = z as f64 + self.math_random.next_double();
                // (`world.addParticle` is the client world's own: the server makes none)
                if self.is_multiplayer {
                    self.client_particles.push(super::client_ticks::ClientParticle { name: "largesmoke".into(), pos: (px, py, pz), vel: (0.0, 0.0, 0.0) });
                }
            }
        } else {
            // (`!world.isMultiplayer &&`: the client's world drops nothing)
            if !self.is_multiplayer && non_solid && !m.props().liquid {
                self.break_block_with_drops(x, y, z);
            }
            self.set_block_with_metadata(x, y, z, liquid, 0, 3);
        }
        true
    }

    /// `ServerPlayerInteractionManager.useItem` for a lily pad (`LilyPadItem.startUsing`): a pad on the still water source the player
    /// looks at (liquids count) when the block above it is air; the stack loses one outside creative mode. True when the stack changed
    /// (the caller sends the menu again).
    pub fn player_use_lily_pad(&mut self, p: &mut PlayerEntity) -> bool {
        let sel = p.held_idx();
        let mut stack = p.inventory.items[sel].take().expect("the held lily pad");
        let old_size = stack.size;
        if let Some(h) = self.player_use_target(p, true).filter(|h| self.can_modify(h.x, h.z)) {
            // canUseItemOn: true for a stack in hand in every game mode (Item.canUseOnBlockInAdventureMode)
            if self.get_material(h.x, h.y, h.z) == Material::Water && self.get_block_metadata(h.x, h.y, h.z) == 0 && self.is_air(h.x, h.y + 1, h.z) {
                self.set_block_with_metadata(h.x, h.y + 1, h.z, 111, 0, 3);
                if !p.abilities.creative_mode {
                    stack.size -= 1;
                }
            }
        }
        // useItem: the same stack with another size is stored (in creative mode it gets its old size back)
        let changed = stack.size != old_size;
        if p.abilities.creative_mode && changed {
            let damage = stack.metadata;
            creative_use_item_restore(&mut stack, old_size, damage);
        }
        p.inventory.items[sel] = if stack.size == 0 { None } else { Some(stack) };
        changed
    }

    /// `ServerPlayerInteractionManager.useItem` for a bucket (`BucketItem.startUsing`): the held empty bucket takes a
    /// source of water or lava it looks at, a filled one places its liquid against the face looked at. True when the
    /// stack changed (a new stack, another size): the caller sends the menu again.
    pub fn player_use_bucket(&mut self, p: &mut PlayerEntity) -> bool {
        let sel = p.held_idx();
        let mut stack = p.inventory.items[sel].take().expect("the held bucket");
        let liquid = match stack.id {
            325 => 0,
            326 => 8,
            327 => 10,
            id => panic!("item {id} is no bucket"),
        };
        let (old_size, old_damage) = (stack.size, stack.metadata);
        let mut replaced: Option<ItemStack> = None;
        let hit = self.player_use_target(p, liquid == 0);
        if let Some(h) = hit.filter(|h| self.can_modify(h.x, h.z)) {
            let (mut x, mut y, mut z) = (h.x, h.y, h.z);
            if liquid == 0 {
                // canUseItemOn: true for a stack in hand in every game mode (Item.canUseOnBlockInAdventureMode)
                let m = self.get_material(x, y, z);
                if (m == Material::Water || m == Material::Lava) && self.get_block_metadata(x, y, z) == 0 {
                    let filled = if m == Material::Water { 326 } else { 327 };
                    self.set_block_with_metadata(x, y, z, 0, 0, 3);
                    if !p.abilities.creative_mode {
                        stack.size -= 1;
                        if stack.size <= 0 {
                            replaced = Some(ItemStack::new(filled, 1, 0));
                        } else {
                            // (the rest of the buckets stays in its slot while the filled one is added: `--stack.size` is in place, so a
                            // full inventory drops it - the slot is not free)
                            p.inventory.items[sel] = Some(stack.clone());
                            let mut b = ItemStack::new(filled, 1, 0);
                            if !p.inventory.add_item(&mut b, p.abilities.creative_mode) {
                                self.player_drop_item(p, ItemStack::new(filled, 1, 0));
                            }
                        }
                    }
                }
            } else {
                match h.face {
                    0 => y -= 1,
                    1 => y += 1,
                    2 => z -= 1,
                    3 => z += 1,
                    4 => x -= 1,
                    5 => x += 1,
                    _ => {}
                }
                // canUseItemOn: true for a stack in hand in every game mode (Item.canUseOnBlockInAdventureMode)
                if self.bucket_place(liquid, x, y, z) && !p.abilities.creative_mode {
                    replaced = Some(ItemStack::new(325, 1, 0));
                }
            }
        }
        // useItem: a new stack, or the same one with another size / damage, is the result (stored in the slot)
        let changed = replaced.is_some() || stack.size != old_size || stack.metadata != old_damage;
        let mut result = replaced.unwrap_or(stack);
        if p.abilities.creative_mode && changed {
            creative_use_item_restore(&mut result, old_size, old_damage);
        }
        p.inventory.items[sel] = if result.size == 0 { None } else { Some(result) };
        changed
    }

    /// `FlintAndSteelItem.useOn`: fire in the air cell next to the clicked face, the item wears by one.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn flint_and_steel_use_on(&mut self, p: &mut PlayerEntity, stack: &mut ItemStack, mut x: i32, mut y: i32, mut z: i32, face: i32) -> bool {
        match face {
            0 => y -= 1,
            1 => y += 1,
            2 => z -= 1,
            3 => z += 1,
            4 => x -= 1,
            5 => x += 1,
            _ => {}
        }
        // canUseItemOn: true for a stack in hand in every game mode (Item.canUseOnBlockInAdventureMode)
        if self.get_block(x, y, z) == 0 {
            // world.playSound(x + 0.5, y + 0.5, z + 0.5, "fire.ignite", 1.0F, Item.random.nextFloat() * 0.4F + 0.8F)
            let pitch = self.item_random.as_ref().expect("Item.random (unseeded, static) is not pinned").next_float() * 0.4f32 + 0.8f32;
            self.entity_notify(EntityEvent::Sound { name: "fire.ignite", x: x as f64 + 0.5, y: y as f64 + 0.5, z: z as f64 + 0.5, volume: 1.0f32, pitch, except: None });
            self.set_block_with_metadata(x, y, z, 51, 0, 3);
        }
        self.stack_take_damage_and_break(p, stack, 1);
        true
    }

    /// `FireChargeItem.useOn`: fire in the air cell next to the clicked face (the sound with the static `Item.random`), the
    /// stack one fewer (not in creative). True on the server; false where the player may not build.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn fire_charge_use_on(&mut self, p: &mut PlayerEntity, stack: &mut ItemStack, mut x: i32, mut y: i32, mut z: i32, face: i32) -> bool {
        // (`if (world.isMultiplayer) return true;` comes first)
        if self.is_multiplayer {
            return true;
        }
        match face {
            0 => y -= 1,
            1 => y += 1,
            2 => z -= 1,
            3 => z += 1,
            4 => x -= 1,
            5 => x += 1,
            _ => {}
        }
        // canUseItemOn: true for a stack in hand in every game mode (Item.canUseOnBlockInAdventureMode)
        if self.get_block(x, y, z) == 0 {
            let pitch = self.item_random.as_ref().expect("Item.random (unseeded, static) is not pinned").next_float() * 0.4f32 + 0.8f32;
            self.entity_notify(EntityEvent::Sound { name: "fire.ignite", x: x as f64 + 0.5, y: y as f64 + 0.5, z: z as f64 + 0.5, volume: 1.0f32, pitch, except: None });
            self.set_block_with_metadata(x, y, z, 51, 0, 3);
        }
        if !p.abilities.creative_mode {
            stack.size -= 1;
        }
        true
    }

    /// `HoeItem.useOn`: grass or dirt with air above (not the bottom face) becomes farmland.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn hoe_use_on(&mut self, p: &mut PlayerEntity, stack: &mut ItemStack, x: i32, y: i32, z: i32, face: i32) -> bool {
        // canUseItemOn: true for a stack in hand in every game mode (Item.canUseOnBlockInAdventureMode)
        let id = self.get_block(x, y, z);
        let above = self.get_block(x, y + 1, z);
        // (`bp_coarse_dirt`, `HoeItem`'s tillables: coarse dirt becomes plain dirt, not farmland)
        let coarse = self.is_coarse_dirt(x, y, z);
        if face != 0 && above == 0 && (id == 2 || id == 3) {
            let b = crate::block::by_id(60).expect("farmland");
            let s = &b.sounds;
            self.entity_notify(EntityEvent::Sound {
                name: s.step_sound,
                x: (x as f32 + 0.5f32) as f64,
                y: (y as f32 + 0.5f32) as f64,
                z: (z as f32 + 0.5f32) as f64,
                volume: (s.volume + 1.0f32) / 2.0f32,
                pitch: s.pitch * 0.8f32,
                except: None,
            });
            // (the client's world: the sound only; the tilled earth comes from the server)
            if self.is_multiplayer {
                return true;
            }
            self.set_block_with_metadata(x, y, z, if coarse { 3 } else { 60 }, 0, 3);
            self.stack_take_damage_and_break(p, stack, 1);
            true
        } else {
            false
        }
    }

    /// `DyeItem.useOn` with bone meal: `fertilize`, then the world event 2005 (the particles) for everyone.
    pub(super) fn bone_meal_use_on(&mut self, stack: &mut ItemStack, x: i32, y: i32, z: i32) -> bool {
        if self.fertilize(stack, x, y, z) {
            // (the client's world: the server's event reaches it)
            if !self.is_multiplayer {
                self.do_event(None, 2005, x, y, z, 0);
            }
            true
        } else {
            false
        }
    }

    /// `TntBlock.use`: with flint and steel in hand the block is primed and removed and the item wears by one.
    /// False when the player holds anything else (`Block.use`).
    pub(super) fn tnt_use(&mut self, x: i32, y: i32, z: i32, p: &mut PlayerEntity) -> bool {
        let sel = p.held_idx();
        if p.inventory.items[sel].as_ref().is_some_and(|s| s.id == 259) {
            self.light_tnt_block_by(x, y, z, Some(p.base.id));
            self.take_damage_and_break(p, sel, 1);
            true
        } else {
            false
        }
    }
}
