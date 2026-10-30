//! Where the world hands out loot tables (ST-6): the tables of the content packs (`World::loot`), asked for by the vanilla loot sites (chests at
//! generation, mob drops, fishing) and by custom structures and entity variants. A site whose table is not replaced takes its 1.6.4 path.

use std::sync::Arc;

use super::*;
use crate::entity::{EntityBase, LivingBase, Loot};
use crate::loot::{Context, LootHandle, LootRegistry};

impl World {
    /// The loot tables of the world's content packs (`None` = vanilla). An empty registry is the same as none.
    pub fn set_loot(&mut self, r: Option<Arc<LootRegistry>>) {
        self.loot = r.filter(|r| !r.is_empty());
    }

    /// The table that replaces the vanilla table `id` (`minecraft:chests/simple_dungeon`), if a pack replaces it. `None` is the 1.6.4 path.
    /// (`MC_LOOT_FORCE_TABLES=1`, a test switch, answers with the vanilla table itself.)
    pub fn loot_table(&self, id: &str) -> Option<LootHandle> {
        match &self.loot {
            Some(r) => {
                if let Some(t) = r.override_for(id) {
                    return Some(LootHandle::new(t, Some(r.clone())));
                }
                crate::loot::force_vanilla().then(|| crate::loot::vanilla::default(id)).flatten().map(|t| LootHandle::new(t, Some(r.clone())))
            }
            None => {
                if crate::loot::force_vanilla() {
                    crate::loot::vanilla::default(id).map(|t| LootHandle::new(t, None))
                } else {
                    None
                }
            }
        }
    }

    /// A table by any name (a pack's `pack:name`, a short name, a vanilla id), for custom structures and entity variants.
    pub fn loot_lookup(&self, name: &str) -> Option<LootHandle> {
        if name.is_empty() {
            return None;
        }
        match &self.loot {
            Some(r) => r.lookup(name).map(|t| LootHandle::new(t, Some(r.clone()))),
            None => crate::loot::vanilla::default(&mc_content::loot::full_id(name)).map(|t| LootHandle::new(t, None)),
        }
    }

    /// The table of a mob's death (its drops, equipment, rare drop, music disc and experience) when a pack replaces it (`None`: the 1.6.4 code).
    pub(super) fn mob_table(&self, l: &LivingBase) -> Option<LootHandle> {
        crate::loot::vanilla::entity_table_id(&l.loot).and_then(|id| self.loot_table(id))
    }

    /// The experience a dying mob gives when its table says (`experience`); `None` = the mob's own 1.6.4 value. The amount is drawn from the
    /// world's Random, the equipment bonus from the mob's. A variant that sets its own experience keeps it.
    pub(super) fn mob_table_xp(&mut self, e: &EntityBase, l: &LivingBase) -> Option<i32> {
        let h = self.mob_table(l)?;
        if self.variants.is_some() && self.variant_of(l).is_some_and(|v| v.xp >= 0) {
            return None;
        }
        let ctx = Self::drop_context(e, l, true, 0);
        let bonus = (0..5).filter(|&s| l.equipment[s].is_some() && l.drop_chances[s] <= 1.0f32).count() as i32;
        h.experience(&self.random, &l.random, &ctx, bonus)
    }

    /// The `Context` of a mob that dies: what the mob's drop tables may ask.
    pub(super) fn drop_context(e: &EntityBase, l: &LivingBase, by_player: bool, looting: i32) -> Context {
        let mut states: Vec<(&'static str, i32)> = Vec::new();
        match &l.loot {
            Loot::Slime { size } => states.push(("slime_size", *size)),
            Loot::MagmaCube { size } => states.push(("magma_cube_size", *size)),
            Loot::Pig { saddled } => states.push(("pig_saddled", *saddled as i32)),
            Loot::Sheep { sheared, color } => {
                states.push(("sheep_sheared", *sheared as i32));
                states.push(("fleece_color", *color));
            }
            Loot::Horse => {
                if let Some(h) = l.horse.as_ref() {
                    states.push(("horse_type", h.htype));
                }
            }
            _ => {}
        }
        Context { looting, by_player, on_fire: e.on_fire_timer > 0, states, ..Context::default() }
    }

    /// Fills the chest at (x, y, z) from a loot table with the random `random`: the stacks go to random slots (1.6.4's way). Used for chests of
    /// custom structures; the slots are those of a chest.
    pub fn fill_chest_from_table(&mut self, handle: &LootHandle, random: &mc_jvm::JavaRandom, x: i32, y: i32, z: i32) -> bool {
        if self.chest_entity(x, y, z).is_none() {
            return false;
        }
        let ctx = Context::default();
        let mut stacks = Vec::new();
        let prep = handle.prepare(random, &ctx);
        handle.fill(prep, random, &ctx, crate::block_entity::ChestBlockEntity::SIZE, &mut |slot, s| stacks.push((slot, s)));
        for (slot, s) in stacks {
            self.chest_set_item(x, y, z, slot, s);
        }
        true
    }
}

#[cfg(test)]
#[path = "loot_sites_tests.rs"]
mod tests;
