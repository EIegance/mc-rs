//! The new-block base of the backports on a world (BP-10, `crate::bp_ext::blocks`): the right-click that turns a daylight detector inside out.

use super::mobs::Attacker;
use super::*;
use crate::bp_ext::blocks;
use crate::entity::{Entity, MobKind};
use crate::item::ItemStack;
use crate::math_helper::floor_d;

impl World {
    /// `bp_coarse_dirt`: whether the block here is coarse dirt (dirt 3:1) and the switch is on (off, the metadata of a dirt block means nothing: 1.6.4).
    pub(super) fn is_coarse_dirt(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.backports.is(mc_backports::Feature::CoarseDirt) && self.get_block(x, y, z) == crate::bp_ext::coarse_dirt::DIRT && self.get_block_metadata(x, y, z) == crate::bp_ext::coarse_dirt::COARSE
    }

    /// The use of a daylight detector (`bp_inverted_detector`; ref 1.21.7 `DaylightDetectorBlock.useWithoutItem`): a normal detector (151) becomes an inverted
    /// one (205) and back. The power it shows is the other block's formula at once (modern recomputes it in the click), the block entity is the same
    /// kind, the neighbours are told (flags 3). With the switch off a normal detector does nothing (1.6.4) and an inverted one - a block the world
    /// already has - can still be turned back. Returns whether the click was taken.
    pub(super) fn daylight_detector_use(&mut self, x: i32, y: i32, z: i32) -> bool {
        let id = self.get_block(x, y, z);
        let Some(to) = blocks::toggled(self.backports, id) else { return false };
        let power = self.get_block_metadata(x, y, z);
        self.set_block_with_metadata(x, y, z, to, power, 3);
        self.daylight_update_output_state(x, y, z);
        true
    }

    /// `bp_stonecutter` (`StonecutterMenu` result slot `onTake`): the cut sound at the block, the pitch 0.9 to 1.0 from the world's Random. The client plays
    /// the file `bp.stonecutter.cut` of the backports' folder, or `random.click` without it.
    pub fn cutter_took(&mut self, x: i32, y: i32, z: i32) {
        let pitch = self.random.next_float() * 0.1f32 + 0.9f32;
        if !self.is_multiplayer {
            self.entity_notify(EntityEvent::Sound { name: "bp.stonecutter.cut", x: x as f64 + 0.5, y: y as f64 + 0.5, z: z as f64 + 0.5, volume: 1.0f32, pitch, except: None });
        }
    }

    /// Whether the entity `id` is a wither (alive, or a ghost of one that has just left).
    fn is_wither_mob(&self, id: u64) -> bool {
        matches!(self.entity_or_ghost(id), Some(Entity::PathMob(m)) if m.kind == MobKind::Wither)
    }

    /// `bp_wither_rose` (ref 1.21.7 `LivingEntity.createWitherRose`): a mob whose kill credit is a wither - the one that dealt the blow, else the one it
    /// was last hurt by - leaves a wither rose where it died if mob griefing is on and the cell is air over a soil the rose survives on; otherwise the
    /// rose drops as an item at the mob. (Modern also does this for a player; here a mob only.)
    pub(super) fn wither_rose_on_kill(&mut self, e: &crate::entity::EntityBase, l: &crate::entity::LivingBase, attacker: Option<Attacker>) {
        let by_wither = attacker.is_some_and(|a| self.is_wither_mob(a.id)) || l.attacker.is_some_and(|a| self.is_wither_mob(a));
        if !by_wither {
            return;
        }
        let (x, y, z) = (floor_d(e.x), floor_d(e.y), floor_d(e.z));
        let placed = self.mob_griefing
            && self.is_chunk_loaded_at(x >> 4, z >> 4)
            && self.y_in_world(y)
            && self.get_block(x, y, z) == 0
            && crate::block_logic::can_survive(self, blocks::WITHER_ROSE, x, y, z);
        if placed {
            self.set_block_with_metadata(x, y, z, blocks::WITHER_ROSE, 0, 3);
        } else {
            self.entity_drop_stack(e, ItemStack::new(blocks::WITHER_ROSE, 1, 0), 0.0);
        }
    }

    /// `bp_wither_rose` (`WitherRoseBlock.entityInside`): gives Wither ([`blocks::ROSE_EFFECT`]) to each entity that stood in a rose since the last call -
    /// a living one that is not a wither (the wither refuses every effect), not in peaceful and not a player in creative mode.
    pub(super) fn apply_wither_rose_touches(&mut self) {
        let mut ids = std::mem::take(&mut self.wither_rose_touches);
        ids.sort_unstable();
        ids.dedup();
        let (amp, duration) = blocks::ROSE_EFFECT;
        for id in ids {
            let creative = matches!(self.entity_map.get(&id), Some(Entity::Player(p)) if p.abilities.creative_mode);
            if !blocks::rose_poisons(self.difficulty, creative) {
                continue;
            }
            self.entity_add_effect_by_id(id, crate::entity::EffectInstance::new(super::effects::WITHER_EFFECT, duration, amp));
        }
    }
}
