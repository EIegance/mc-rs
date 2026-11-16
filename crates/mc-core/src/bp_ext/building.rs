//! BP-2 (Building): floor and ceiling buttons, buttons and levers on the tops of fences, walls and standing signs, a second minecart on a rail, a spawn
//! egg on a spawner. The pane post and the re-dye recipe have their own places (`world/entities.rs`, `recipes.rs`). Every hook tests its switch first; with
//! the world's set empty (the default) the game is 1.6.4's.

use crate::block_entity::BlockEntity;
use crate::entity::{Entity, PlayerEntity};
use crate::item::ItemStack;
use crate::world::World;
use mc_backports::Feature;

/// The blocks whose top a floor lever or button may stand on with `bp_post_mounts` (answer 14: tops only, never the side of a sign): fence 85, nether
/// brick fence 113, cobblestone wall 139 and the standing sign 63 (the wall sign 68 is not a post).
pub fn is_post(id: i32) -> bool {
    matches!(id, 85 | 113 | 139 | 63)
}

/// The minecart items (`MinecartItem`): minecart, with chest, with furnace, with TNT, with hopper.
pub fn is_minecart_item(id: i32) -> bool {
    matches!(id, 328 | 342 | 343 | 407 | 408)
}

/// The box of a floor or ceiling button (`bp_floor_buttons`) of this metadata, as fractions of the block: 6 x 4 pixels wide, 2 high (1 pressed), flat on
/// the floor (metadata 5, 6) or the ceiling (7, 0). The odd ones (5, 7) are 6 wide along x, the even ones (6, 0) along z, the way a floor lever turns with
/// the player. `None` for a button on a wall.
pub fn button_shape(meta: i32) -> Option<[f32; 6]> {
    let t = if meta & 8 != 0 { 0.0625f32 } else { 0.125f32 };
    let f = meta & 7;
    let (hx, hz) = if matches!(f, 5 | 7) { (0.1875f32, 0.125f32) } else { (0.125f32, 0.1875f32) };
    let (x0, x1, z0, z1) = (0.5f32 - hx, 0.5f32 + hx, 0.5f32 - hz, 0.5f32 + hz);
    match f {
        5 | 6 => Some([x0, 0.0, z0, x1, t, z1]),
        7 | 0 => Some([x0, 1.0 - t, z0, x1, 1.0, z1]),
        _ => None,
    }
}

/// What a spawn egg of this damage puts in a spawner: the entity's key (`Entities.getKey`), for the eggs that make a mob.
pub fn egg_entity_name(damage: i32) -> Option<&'static str> {
    match damage {
        50..=52 | 54..=62 | 65 | 66 | 90..=96 | 98 | 100 | 120 => crate::lang_names::entity_key(damage),
        _ => None,
    }
}

impl World {
    /// Whether the floor and ceiling buttons (metadata 5, 6, 7, 0) are in force: `bp_floor_buttons` is on, or this world has had one placed
    /// ([`World::bp_mounts_used`], kept in the world stamp), so it keeps working when the switch is turned off. A world that never had one is 1.6.4's.
    pub(crate) fn floor_buttons_kept(&self) -> bool {
        self.bp_mounts_used || self.backports.is(Feature::FloorButtons)
    }

    /// Whether the block below (x, y, z) keeps a floor lever or button at (x, y, z) standing: a solid top, or with `bp_post_mounts` (or in a world that has
    /// had one placed, [`World::bp_mounts_used`]) the top of a post. The switch itself only gates placing, [`World::floor_mount_place_ok`].
    pub(crate) fn floor_mount_ok(&mut self, x: i32, y: i32, z: i32) -> bool {
        if self.has_solid_top(x, y - 1, z) {
            return true;
        }
        (self.bp_mounts_used || self.backports.is(Feature::PostMounts)) && is_post(self.get_block(x, y - 1, z))
    }

    /// [`World::floor_mount_ok`] for putting a new lever or button there: the top of a post only with `bp_post_mounts`.
    pub(crate) fn floor_mount_place_ok(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.on_post(x, y, z) || self.has_solid_top(x, y - 1, z)
    }

    /// With `bp_post_mounts`: the block below (x, y, z) is the top of a post (and not a solid top). A query: it changes nothing.
    fn on_post(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.backports.is(Feature::PostMounts) && !self.has_solid_top(x, y - 1, z) && is_post(self.get_block(x, y - 1, z))
    }

    /// A lever or button was really put at (x, y, z): on the top of a post it makes the world remember that ([`World::bp_mounts_used`], kept in the
    /// stamp), so the mount keeps standing with the switch off. Not in the can-place query (a hover or a refused placement must not set it).
    pub(crate) fn note_post_mount(&mut self, x: i32, y: i32, z: i32) {
        if self.on_post(x, y, z) {
            self.bp_mounts_used = true;
        }
    }

    /// `bp_cart_stacking`: a player holding a minecart item who right-clicks a minecart standing on a rail puts a new cart on that rail instead of
    /// riding or opening the one there. False (nothing done) when the switch is off, the hand holds no minecart item, no rail is under the cart or
    /// the place is protected: the click then goes to the cart as in 1.6.4.
    pub(crate) fn minecart_stack_place(&mut self, p: &mut PlayerEntity, cart: u64) -> bool {
        if !self.backports.is(Feature::CartStacking) {
            return false;
        }
        let sel = p.held_idx();
        if !p.inventory.items[sel].as_ref().is_some_and(|s| is_minecart_item(s.id)) {
            return false;
        }
        let Some(Entity::Minecart(m)) = self.entity_map.get(&cart) else { return false };
        let (x, y, z) = (crate::math_helper::floor_d(m.base.x), crate::math_helper::floor_d(m.base.y), crate::math_helper::floor_d(m.base.z));
        // (the cart's own rule: the rail is the cell it is in, or the one below it)
        let rail = if crate::world::is_rail(self.get_block(x, y, z)) {
            y
        } else if crate::world::is_rail(self.get_block(x, y - 1, z)) {
            y - 1
        } else {
            return false;
        };
        if !self.can_modify(x, z) {
            return false;
        }
        let mut stack = p.inventory.items[sel].take().expect("the held minecart");
        let before = stack.size;
        let placed = self.minecart_item_use_on(&mut stack, x, rail, z);
        if p.abilities.creative_mode {
            stack.size = before;
        }
        p.inventory.items[sel] = if stack.size <= 0 { None } else { Some(stack) };
        placed
    }

    /// `bp_egg_spawner`: a spawn egg used on a monster spawner sets the spawner's mob (its spawn data and potentials are reset) and sends the block entity
    /// to the players; the egg is used up outside creative and nothing spawns. `None`: not for this click (the switch is off, the block is no spawner,
    /// the egg makes no mob) and the click goes on as in 1.6.4.
    pub(crate) fn egg_on_spawner(&mut self, p: &PlayerEntity, stack: &mut ItemStack, x: i32, y: i32, z: i32) -> Option<bool> {
        if !self.backports.is(Feature::EggSpawner) || self.get_block(x, y, z) != 52 {
            return None;
        }
        let name = egg_entity_name(stack.metadata)?;
        match self.get_block_entity(x, y, z) {
            Some(BlockEntity::MobSpawner(s)) => {
                s.entity_type = name.to_string();
                s.next_entry = None;
                s.potentials = None;
            }
            _ => return None,
        }
        // SAVE-AUDIT 1115 (7): the spawner's new mob is saved with its chunk
        self.block_entity_mark_dirty(x, y, z);
        self.notify_block_changed(x, y, z);
        if !p.abilities.creative_mode {
            stack.size -= 1;
        }
        Some(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_backports::Backports;

    #[test]
    fn the_floor_and_ceiling_button_boxes_are_flat_and_turned() {
        // floor: metadata 5 is wide along x (6 px), 6 along z; pressed is 1 px thick
        assert_eq!(button_shape(5), Some([0.3125, 0.0, 0.375, 0.6875, 0.125, 0.625]));
        assert_eq!(button_shape(6), Some([0.375, 0.0, 0.3125, 0.625, 0.125, 0.6875]));
        assert_eq!(button_shape(5 | 8).unwrap()[4], 0.0625);
        // ceiling: 7 along x, 0 along z, hanging from the top of the block
        assert_eq!(button_shape(7), Some([0.3125, 0.875, 0.375, 0.6875, 1.0, 0.625]));
        assert_eq!(button_shape(0), Some([0.375, 0.875, 0.3125, 0.625, 1.0, 0.6875]));
        assert_eq!(button_shape(8).unwrap()[1], 0.9375);
        // the wall buttons (1..4) keep their own boxes
        for m in 1..=4 {
            assert_eq!(button_shape(m), None);
        }
    }

    #[test]
    fn the_posts_are_fences_walls_and_standing_signs_only() {
        for id in [85, 113, 139, 63] {
            assert!(is_post(id), "{id}");
        }
        for id in [68, 1, 20, 101, 102, 107, 0] {
            assert!(!is_post(id), "{id}");
        }
        assert!(Backports::none().is_empty());
    }

    #[test]
    fn eggs_name_the_mob_a_spawner_gets() {
        assert_eq!(egg_entity_name(50), Some("Creeper"));
        assert_eq!(egg_entity_name(57), Some("PigZombie"));
        assert_eq!(egg_entity_name(62), Some("LavaSlime"));
        assert_eq!(egg_entity_name(98), Some("Ozelot"));
        assert_eq!(egg_entity_name(100), Some("EntityHorse"));
        assert_eq!(egg_entity_name(120), Some("Villager"));
        // damage 0 or an entity with no egg (a giant, a snow golem) is no mob for a spawner
        for d in [0, 53, 63, 64, 97, 99, 1] {
            assert_eq!(egg_entity_name(d), None, "{d}");
        }
    }
}
