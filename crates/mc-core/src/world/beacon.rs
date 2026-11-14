//! `BeaconBlockEntity` (D164): every 80 ticks the pyramid under the beacon is measured (`updateLevels`: sky access above,
//! up to four layers of emerald, gold, diamond and iron blocks) and the effects are spread over the players within
//! `levels * 10 + 10`; the effects a player may choose (`setPrimaryEffect` / `setSecondaryEffect`); `BeaconBlock.use`
//! and the beacon menu's payment slot (the beacon's own inventory).

use super::*;
use crate::block_entity::BlockEntity;
use crate::entity::{Aabb, EffectInstance, Entity};

/// `BeaconBlockEntity.EFFECTS`: the effects of each pyramid row.
const EFFECTS: [&[i32]; 4] = [&[1, 3], &[11, 8], &[5], &[10]];

/// What a beacon menu opens with: the payment slot, `levels`, the primary and secondary effects, the custom name.
pub type BeaconState = (Option<crate::item::ItemStack>, i32, i32, i32, Option<String>);

impl World {
    fn beacon_entity(&mut self, x: i32, y: i32, z: i32) -> Option<&mut BlockEntity> {
        match self.get_block_entity(x, y, z) {
            Some(be @ BlockEntity::Beacon { .. }) => Some(be),
            _ => None,
        }
    }

    /// `BeaconBlockEntity.tick()`.
    pub(super) fn beacon_tick(&mut self, x: i32, y: i32, z: i32) {
        if self.time % 80 == 0 {
            self.beacon_update_levels(x, y, z);
            // (`!this.world.isMultiplayer` in spreadEffects: the server gives the effects)
            if !self.is_multiplayer {
                self.beacon_spread_effects(x, y, z);
            }
        }
    }

    /// `updateLevels()`: no sky access above means inactive with 0 levels; else the layers below (a full square of the
    /// four materials at distance `i` around the column, to four) are counted.
    fn beacon_update_levels(&mut self, x: i32, y: i32, z: i32) {
        // (DEEP-BEACON-2: a client in the Deep: the server sends the Deep's sections in a vertical window, and a pyramid row in a section it did not
        // send reads as air - the beacon then keeps what the server's block entity packet said instead of putting itself out)
        if self.is_multiplayer && y < 0 && self.bounds.min_y < 0 {
            let missing = (1..=4).any(|i| y - i >= self.bounds.min_y && !self.chunks.get(&(x >> 4, z >> 4)).is_some_and(|c| c.section_at(y - i).is_some()));
            if missing {
                return;
            }
        }
        // (DEEP-BEACON-2: in the Deep of a tall world the sky is the bedrock ceiling, see `deep_beacon`; everywhere else vanilla's test)
        let deep = if self.bounds.min_y < 0 { crate::deep_beacon::deep_sky(y, |row| self.get_block(x, row, z)) } else { crate::deep_beacon::DeepSky::Vanilla };
        let sky = match deep {
            crate::deep_beacon::DeepSky::Open { .. } => true,
            crate::deep_beacon::DeepSky::Blocked => false,
            crate::deep_beacon::DeepSky::Vanilla => self.has_sky_access(x, y + 1, z),
        };
        let (active, levels) = if !sky {
            (false, 0)
        } else {
            let mut levels = 0;
            let mut i = 1;
            while i <= 4 {
                let ly = y - i;
                if ly < self.bounds.min_y {
                    break;
                }
                let mut ok = true;
                let mut bx = x - i;
                while bx <= x + i && ok {
                    for bz in z - i..=z + i {
                        let b = self.get_block(bx, ly, bz);
                        if b != 133 && b != 41 && b != 57 && b != 42 {
                            ok = false;
                            break;
                        }
                    }
                    bx += 1;
                }
                if !ok {
                    break;
                }
                levels = i;
                i += 1;
            }
            // (the loop's update clause runs after each full layer: `levels = i++`; a failed layer leaves the count)
            (levels > 0, levels)
        };
        if let Some(BlockEntity::Beacon { levels: l, active: a, .. }) = self.beacon_entity(x, y, z) {
            *l = levels;
            *a = active;
        }
    }

    /// `spreadEffects()`: the primary effect for every player in range (amplifier 1 when the secondary is the same at
    /// four levels), the secondary for the players too when it is another one.
    fn beacon_spread_effects(&mut self, x: i32, y: i32, z: i32) {
        let Some(BlockEntity::Beacon { levels, primary, secondary, active, .. }) = self.beacon_entity(x, y, z).cloned() else { return };
        if !(active && levels > 0 && primary > 0) {
            return;
        }
        let r = (levels * 10 + 10) as f64;
        let mut amp = 0;
        if levels >= 4 && primary == secondary {
            amp = 1;
        }
        let mut b = Aabb::new(x as f64, y as f64, z as f64, (x + 1) as f64, (y + 1) as f64, (z + 1) as f64).grown(r, r, r);
        // (the world's real height: 256 in vanilla, the Tall bounds reach 512)
        b.max_y = self.bounds.max_y as f64;
        let players: Vec<u64> = self.entities_in_box(None, &b).into_iter().filter(|id| matches!(self.entity_map.get(id), Some(Entity::Player(_)))).collect();
        for &id in &players {
            self.beacon_effect_on(id, EffectInstance { id: primary, duration: 180, amplifier: amp, ambient: true, permanent: false });
        }
        if levels >= 4 && primary != secondary && secondary > 0 {
            for &id in &players {
                self.beacon_effect_on(id, EffectInstance { id: secondary, duration: 180, amplifier: 0, ambient: true, permanent: false });
            }
        }
    }

    fn beacon_effect_on(&mut self, id: u64, inst: EffectInstance) {
        let Some(Entity::Player(p)) = self.entity_map.get(&id) else { return };
        let mut p = p.clone();
        self.player_add_effect(&mut p, inst);
        self.entity_map.insert(id, Entity::Player(p));
    }

    /// `setPrimaryEffect(id)` then `setSecondaryEffect(id)` (`MC|Beacon`), `markDirty`.
    pub fn beacon_choose(&mut self, x: i32, y: i32, z: i32, primary: i32, secondary: i32) {
        let Some(BlockEntity::Beacon { levels, primary: p, secondary: s, .. }) = self.beacon_entity(x, y, z) else { return };
        *p = 0;
        'a: for row in 0..4 {
            if row >= *levels || row >= 3 {
                break;
            }
            for &e in EFFECTS[row as usize] {
                if e == primary {
                    *p = primary;
                    break 'a;
                }
            }
        }
        *s = 0;
        if *levels >= 4 {
            'b: for row in EFFECTS {
                for &e in row {
                    if e == secondary {
                        *s = secondary;
                        break 'b;
                    }
                }
            }
        }
        // markDirty: the chunk, the neighbouring comparators
        self.notify_block_entity_changed(x, z);
        self.update_neighbor_comparators(x, y, z, 138);
    }

    /// The beacon's payment slot, levels and chosen effects (the menu's opening state).
    pub fn beacon_state(&mut self, x: i32, y: i32, z: i32) -> Option<BeaconState> {
        match self.beacon_entity(x, y, z) {
            Some(BlockEntity::Beacon { levels, primary, secondary, inventory, custom_name, .. }) => Some((inventory.clone(), *levels, *primary, *secondary, custom_name.clone())),
            _ => None,
        }
    }

    /// Puts the payment slot back after a menu worked on it.
    pub fn beacon_store(&mut self, x: i32, y: i32, z: i32, item: Option<crate::item::ItemStack>) {
        if let Some(BlockEntity::Beacon { inventory, .. }) = self.beacon_entity(x, y, z) {
            *inventory = item;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block_entity::BlockEntity;
    use crate::chunk::Chunk;
    use crate::entity::Entity;
    use mc_worldgen_config::WorldBounds;

    const SPEED: i32 = 1;

    /// A beacon at (0, y, 0) with one level and the speed effect, and a player standing at (8.5, y, 8.5).
    fn beacon_and_player(w: &mut World, y: i32) -> u64 {
        for cx in -2..=1 {
            for cz in -2..=1 {
                w.insert_chunk(Chunk::empty(cx, cz));
            }
        }
        assert!(w.set_block_with_metadata(0, y, 0, 138, 0, 3));
        w.set_block_entity(0, y, 0, BlockEntity::Beacon { levels: 1, primary: SPEED, secondary: 0, active: true, inventory: None, custom_name: None });
        let mut p = w.new_server_player("t", (8, y, 8), 0, 0);
        World::set_position_and_angles(&mut p.base, &mut p.living, 8.5, y as f64, 8.5, 0.0, 0.0);
        p.spawn_protection_ticks = 0;
        w.add_player_entity(Entity::Player(Box::new(p)))
    }

    fn speed_of(w: &World, id: u64) -> Option<i32> {
        match &w.entity_map[&id] {
            Entity::Player(p) => p.living.effect_amplifier(SPEED),
            _ => None,
        }
    }

    #[test]
    fn a_tall_world_beacon_at_y_300_reaches_a_player_at_y_300() {
        let mut w = World::new(true);
        w.set_bounds(WorldBounds::TALL);
        let id = beacon_and_player(&mut w, 300);
        w.beacon_spread_effects(0, 300, 0);
        assert_eq!(speed_of(&w, id), Some(0), "the speed effect reaches the player above y 256");
    }

    #[test]
    fn a_vanilla_world_beacon_keeps_its_256_reach() {
        let mut w = World::new(true);
        let id = beacon_and_player(&mut w, 240);
        w.beacon_spread_effects(0, 240, 0);
        assert_eq!(speed_of(&w, id), Some(0), "a vanilla beacon still reaches a player inside the world");
        assert_eq!(w.bounds.max_y, 256, "the vanilla world is 256 high");
    }
}
