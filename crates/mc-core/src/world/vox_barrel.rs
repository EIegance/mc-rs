//! The VOX barrel (`crate::bp_ext::vox_blocks::BARREL`, id 207; VOX WP-B): a chest-like container - one block of 27 slots (a [`BlockEntity::Chest`] under the
//! hood, so saving, the menu, `chest_store` and the scatter on removal are the chest's), never a double one, and it opens under any block. What is its own is
//! the look and the sound: its metadata bit 8 says it is open while a player has its menu open, and the open / close sounds are the user's chest sounds
//! (`bp.barrel.open` / `bp.barrel.close`, the vanilla chest's without `bp_vox_blocks` or without the files).

use super::*;
use crate::bp_ext::vox_blocks::{barrel_facing, barrel_meta, barrel_open, BARREL, BARREL_CLOSE_SOUND, BARREL_OPEN_SOUND};
use crate::block_entity::BlockEntity;
use crate::entity::Entity;

impl World {
    /// The menu of the barrel at (x, y, z): the one block, named `container.barrel`; `None` when it has no block entity.
    pub(super) fn barrel_menu_inventory(&mut self, x: i32, y: i32, z: i32) -> Option<chests::ChestInventory> {
        match self.get_block_entity(x, y, z) {
            Some(BlockEntity::Chest(_)) => Some(chests::ChestInventory { parts: vec![(x, y, z)], name: "container.barrel", size: 27 }),
            _ => None,
        }
    }

    /// A player opened (`viewers` rose to 1 or more) or closed (`viewers` is 0 or less) the barrel's menu: the block takes or loses its open bit (flags 3: the
    /// clients redraw it) and plays its sound at the 0 <-> 1 edge. Each open and close of a menu over a barrel comes here from `chest_viewer`.
    pub(super) fn barrel_viewed(&mut self, x: i32, y: i32, z: i32, viewers: i32) {
        let meta = self.get_block_metadata(x, y, z);
        let want = viewers > 0;
        if barrel_open(meta) == want {
            return;
        }
        self.set_block_metadata(x, y, z, barrel_meta(barrel_facing(meta), want), 3);
        let pitch = self.random.next_float() * 0.1f32 + 0.9f32;
        if !self.is_multiplayer {
            let vox = self.backports.is(mc_backports::Feature::VoxBlocks);
            let name = match (want, vox) {
                (true, true) => BARREL_OPEN_SOUND,
                (false, true) => BARREL_CLOSE_SOUND,
                (true, false) => "random.chestopen",
                (false, false) => "random.chestclosed",
            };
            self.entity_notify(EntityEvent::Sound { name, x: x as f64 + 0.5, y: y as f64 + 0.5, z: z as f64 + 0.5, volume: 0.5f32, pitch, except: None });
        }
    }

    /// The block entity tick of a barrel (`chest_tick` sends it here): every 200 ticks the server counts the players within 5 whose menu is a chest menu over
    /// this barrel, so a viewer who left without closing (a crash, a disconnect) does not keep it open. No lid.
    pub(super) fn barrel_tick(&mut self, x: i32, y: i32, z: i32) {
        let multiplayer = self.is_multiplayer;
        let Some(c) = self.chest_entity(x, y, z) else { return };
        c.ticks += 1;
        if multiplayer || c.viewers == 0 || (c.ticks + x + y + z) % 200 != 0 {
            return;
        }
        let b = crate::entity::Aabb::new(x as f64 - 5.0, y as f64 - 5.0, z as f64 - 5.0, (x + 6) as f64, (y + 6) as f64, (z + 6) as f64);
        let mut n = 0;
        for id in self.entities_in_box(None, &b) {
            if let Some(Entity::Player(p)) = self.entity_map.get(&id) {
                if let Some(crate::menu::MenuKind::Chest(inv)) = p.open_menu.as_ref().map(|m| m.kind.clone()) {
                    if inv.parts.contains(&(x, y, z)) {
                        n += 1;
                    }
                }
            }
        }
        if let Some(c) = self.chest_entity(x, y, z) {
            c.viewers = n;
        }
        if n == 0 && self.get_block(x, y, z) == BARREL {
            self.barrel_viewed(x, y, z, 0);
        }
    }
}
