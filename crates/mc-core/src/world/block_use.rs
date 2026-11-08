//! Right-click `use` of the blocks that need the player or their own state (D118): cake, flower pots, jukeboxes (and
//! `MusicDiscItem.useOn`), dragon eggs (teleporting by hand, falling by tick). Note blocks, repeaters and comparators
//! are in redstone_io.rs / redstone.rs next to their redstone parts.

use super::*;
use crate::block_entity::BlockEntity;
use crate::entity::{Entity, PlayerEntity};
use crate::item::ItemStack;

impl World {
    /// `CakeBlock.eat` (`use` and `startMining`): a player that can eat (`canEat(false)`: hungry and not invulnerable)
    /// gets `HungerManager.add(2, 0.1F)` and the cake loses a slice (the sixth removes it).
    pub(super) fn cake_use(&mut self, x: i32, y: i32, z: i32, p: &mut PlayerEntity) {
        if p.food_level < 20 && !p.abilities.invulnerable {
            // HungerManager.add(2, 0.1F)
            p.food_level = (2 + p.food_level).min(20);
            p.saturation = (p.saturation + 2.0f32 * 0.1f32 * 2.0f32).min(p.food_level as f32);
            self.bp_stat(p.base.id, crate::bp_ext::stats::EAT_CAKE_SLICE, 1);
            let m = self.get_block_metadata(x, y, z) + 1;
            if m >= 6 {
                self.set_block_with_metadata(x, y, z, 0, 0, 3);
            } else {
                self.set_block_metadata(x, y, z, m, 2);
            }
        }
    }

    /// `FlowerPotBlock.getMetadata(stack)`: the pot's metadata for a plant item, 0 for anything else.
    pub fn flower_pot_metadata(stack: &ItemStack) -> i32 {
        match stack.id {
            38 => 1,
            // a wither rose (`bp_wither_rose`; `flower_pot_use` refuses it with the switch off)
            204 => 12,
            37 => 2,
            81 => 9,
            39 => 8,
            40 => 7,
            32 => 10,
            6 => match stack.metadata {
                0 => 3,
                1 => 4,
                2 => 5,
                3 => 6,
                _ => 0,
            },
            31 if stack.metadata == 2 => 11,
            _ => 0,
        }
    }

    /// `FlowerPotBlock.use`: an empty pot takes the plant in hand (one of the stack, unless creative); false when the
    /// hand is empty, the pot is filled or the item is no plant.
    pub(super) fn flower_pot_use(&mut self, x: i32, y: i32, z: i32, p: &mut PlayerEntity) -> bool {
        let sel = p.selected_slot as usize;
        let Some(held) = p.inventory.items[sel].as_ref() else { return false };
        if self.get_block_metadata(x, y, z) != 0 {
            return false;
        }
        let m = Self::flower_pot_metadata(held);
        let m = if m == 12 && !self.backports.is(mc_backports::Feature::WitherRose) { 0 } else { m };
        if m > 0 {
            self.bp_stat(p.base.id, crate::bp_ext::stats::POT_FLOWER, 1);
            self.set_block_metadata(x, y, z, m, 2);
            if !p.abilities.creative_mode {
                let st = p.inventory.items[sel].as_mut().expect("the held stack");
                st.size -= 1;
                if st.size <= 0 {
                    p.inventory.items[sel] = None;
                }
            }
            true
        } else {
            false
        }
    }

    /// `JukeboxBlock.use`: false for an empty jukebox, else the record is ejected.
    pub(super) fn jukebox_use(&mut self, x: i32, y: i32, z: i32) -> bool {
        if self.get_block_metadata(x, y, z) == 0 {
            return false;
        }
        self.jukebox_remove_record(x, y, z);
        true
    }

    /// `JukeboxBlock.removeRecord` (server side): event 1005 (data 0) to everybody, the record cleared (`markDirty`),
    /// metadata 0 (flags 2), then the record as an item entity at a spot picked with three `nextFloat`, pickup delay 10.
    pub(super) fn jukebox_remove_record(&mut self, x: i32, y: i32, z: i32) {
        let record = match self.get_block_entity(x, y, z) {
            Some(BlockEntity::RecordPlayer(r)) => r.clone(),
            None => return,
            other => panic!("ClassCastException: not a jukebox block entity ({other:?})"),
        };
        let Some(record) = record else { return };
        self.do_event(None, 1005, x, y, z, 0);
        // world.playRecordMusic(null, ...): the server's listener does nothing
        if let Some(BlockEntity::RecordPlayer(r)) = self.get_block_entity(x, y, z) {
            *r = None;
        }
        self.block_entity_mark_dirty(x, y, z);
        self.set_block_metadata(x, y, z, 0, 2);
        // `bp_jukebox_automation`: the song stops with the disc
        self.jukebox_stop_song(x, y, z);
        let f = 0.7f32;
        let dx = (self.random.next_float() * f) as f64 + (1.0f32 - f) as f64 * 0.5;
        let dy = (self.random.next_float() * f) as f64 + (1.0f32 - f) as f64 * 0.2 + 0.6;
        let dz = (self.random.next_float() * f) as f64 + (1.0f32 - f) as f64 * 0.5;
        let mut e = crate::entity::ItemEntity::new(x as f64 + dx, y as f64 + dy, z as f64 + dz, record);
        e.pickup_delay = 10;
        self.add_entity(Entity::Item(e));
    }

    /// `MusicDiscItem.useOn`: into an empty jukebox (`setRecord`: a copy in the block entity, `markDirty`, metadata 1
    /// with flags 2), event 1005 with the record's id to everybody, one fewer in the stack. False elsewhere.
    pub fn music_disc_use_on(&mut self, stack: &mut ItemStack, x: i32, y: i32, z: i32) -> bool {
        if !self.jukebox_insert(x, y, z, stack) {
            return false;
        }
        if !self.is_multiplayer {
            stack.size -= 1;
        }
        true
    }

    /// The one way a record goes into a jukebox (a player's right-click and `bp_dispenser_jukebox`): into an EMPTY jukebox
    /// (`setRecord`: a copy of `stack` in the block entity, `markDirty`, metadata 1 with flags 2), then event 1005 with the
    /// record's id to everybody (what a client plays; a Custom Disc's id is 2402). The caller takes the item from its stack.
    /// False when the block is no jukebox or already holds a record; true without any change on a client's world.
    /// CUSTOM-ART: a Custom Disc's event 1005 (data 2402) is what the server's `disc_net` watches: it reads the disc from the block entity, records the start
    /// tick (for players who arrive mid-song) and sends `PlayDisc` to the players near it, whoever inserted it (a player or a dispenser).
    pub fn jukebox_insert(&mut self, x: i32, y: i32, z: i32, stack: &ItemStack) -> bool {
        if self.get_block(x, y, z) != 84 || self.get_block_metadata(x, y, z) != 0 {
            return false;
        }
        if self.is_multiplayer {
            return true;
        }
        match self.get_block_entity(x, y, z) {
            Some(BlockEntity::RecordPlayer(r)) => {
                *r = Some(stack.clone());
                self.block_entity_mark_dirty(x, y, z);
                self.set_block_metadata(x, y, z, 1, 2);
            }
            None => {}
            other => panic!("ClassCastException: not a jukebox block entity ({other:?})"),
        }
        self.do_event(None, 1005, x, y, z, stack.id);
        // `bp_jukebox_automation`: the song runs, and the jukebox powers what is around it until it ends
        self.jukebox_start_song(x, y, z, stack);
        true
    }

    /// `DragonEggBlock.tryTeleport` (`use` and `startMining`): 1000 tries at a spot within 16 / 8 / 16 (`World.random`:
    /// the x offsets, then y, then z, each as `nextInt(n) - nextInt(n)`); at the first air block the egg is set there
    /// (flags 2, the metadata kept) and removed here (flags 3). (The client-only particles are not drawn.)
    pub(super) fn dragon_egg_teleport(&mut self, x: i32, y: i32, z: i32) {
        if self.get_block(x, y, z) != 122 {
            return;
        }
        for _ in 0..1000 {
            let a = self.random.next_int_bounded(16);
            let b = self.random.next_int_bounded(16);
            let tx = x + a - b;
            let a = self.random.next_int_bounded(8);
            let b = self.random.next_int_bounded(8);
            let ty = y + a - b;
            let a = self.random.next_int_bounded(16);
            let b = self.random.next_int_bounded(16);
            let tz = z + a - b;
            if self.get_block(tx, ty, tz) == 0 {
                if self.is_multiplayer {
                    // a client only shows the trail: 128 `portal` particles on the line from the new place to the egg
                    for _ in 0..128 {
                        let t = self.random.next_double();
                        let vx = ((self.random.next_float() - 0.5f32) * 0.2f32) as f64;
                        let vy = ((self.random.next_float() - 0.5f32) * 0.2f32) as f64;
                        let vz = ((self.random.next_float() - 0.5f32) * 0.2f32) as f64;
                        let px = tx as f64 + (x - tx) as f64 * t + (self.random.next_double() - 0.5) * 1.0 + 0.5;
                        let py = ty as f64 + (y - ty) as f64 * t + self.random.next_double() * 1.0 - 0.5;
                        let pz = tz as f64 + (z - tz) as f64 * t + (self.random.next_double() - 0.5) * 1.0 + 0.5;
                        self.client_particle(super::client_ticks::ClientParticle { name: "portal".into(), pos: (px, py, pz), vel: (vx, vy, vz) });
                    }
                    return;
                }
                let m = self.get_block_metadata(x, y, z);
                self.set_block_with_metadata(tx, ty, tz, 122, m, 2);
                self.set_block_with_metadata(x, y, z, 0, 0, 3);
                return;
            }
        }
    }

    /// `DragonEggBlock.tick` -> `tryFall`: like sand, but the entity is built without the metadata and the block is
    /// re-placed with metadata 0.
    pub(super) fn dragon_egg_try_fall(&mut self, x: i32, mut y: i32, z: i32) {
        if self.falling_can_fall_through(x, y - 1, z) && y >= self.bounds.min_y {
            let r = 32;
            if self.fall_immediately || !self.is_area_loaded_box(x - r, y - r, z - r, x + r, y + r, z + r) {
                self.set_block_with_metadata(x, y, z, 0, 0, 3);
                while self.falling_can_fall_through(x, y - 1, z) && y > self.bounds.min_y {
                    y -= 1;
                }
                if y > self.bounds.min_y {
                    self.set_block_with_metadata(x, y, z, 122, 0, 2);
                }
            } else {
                let e = crate::entity::FallingBlockEntity::new(
                    (x as f32 + 0.5f32) as f64,
                    (y as f32 + 0.5f32) as f64,
                    (z as f32 + 0.5f32) as f64,
                    122,
                    0,
                );
                self.add_entity(Entity::FallingBlock(e));
            }
        }
    }
}
