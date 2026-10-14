//! `ItemStack.startUsing` as the server dispatches it for a use in the air (the packet 15 with face 255, `handle_player_use` of
//! mc-server): the one table both the sandbox's right click and its tests go through.

use mc_core::entity::PlayerEntity;
use mc_core::world::World;

/// The held item `id` (damage `meta`) is used in the air: food starts to be eaten, a bow drawn, a sword raised, milk and potions
/// drunk (32 ticks), the throwables thrown, a bucket / bottle / boat / eye / spawn egg / empty map / carrot on a stick used,
/// armour put on. An item with a `startUsing` the port lacks panics ("is not ported"); the others do nothing.
pub(super) fn start_using(w: &mut World, b: &mut PlayerEntity, id: i32, meta: i32) {
    let splash = id == 373 && mc_core::potion::is_splash(meta);
    if mc_core::world::mining::food(id).is_some() {
        w.player_start_eating(b);
    } else if id == 261 {
        w.player_start_bow(b);
    } else if matches!(id, 332 | 344 | 368 | 384) {
        w.player_throw(b, id);
    } else if id == 381 {
        w.player_use_ender_eye(b);
    } else if splash {
        w.player_throw_potion(b);
    } else if id == 374 {
        w.player_use_glass_bottle(b);
    } else if matches!(id, 325..=327) {
        w.player_use_bucket(b);
    } else if id == 398 {
        w.player_use_carrot_stick(b);
    } else if id == 383 {
        w.player_use_spawn_egg(b);
    } else if id == 395 {
        w.player_use_empty_map(b);
    } else if id == 333 {
        w.player_use_boat(b);
    } else if matches!(id, 267 | 268 | 272 | 276 | 283) {
        World::player_start_using(b, 72000);
    } else if id == 335 || id == 373 {
        World::player_start_using(b, 32);
    } else if mc_core::world::mining::armor_item(id).is_some() {
        w.player_equip_armor(b);
    } else if mc_core::world::mining::use_not_ported(id) {
        panic!("using item {id} is not ported");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::survival;
    use mc_core::chunk::Chunk;
    use mc_core::item::ItemStack;

    /// A stone plateau (y 0..=63) over 9 x 9 chunks around the origin: the surface is y 64.
    fn plateau() -> World {
        let mut w = World::new(true);
        let mut blocks = vec![0u8; 16 * 16 * 256];
        for bx in 0..16 {
            for bz in 0..16 {
                for y in 0..64 {
                    blocks[bx << 11 | bz << 7 | y] = 1;
                }
            }
        }
        for cx in -4..=4 {
            for cz in -4..=4 {
                w.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
            }
        }
        w.spawn_point = (8, 63, 8);
        w
    }

    fn body_with(w: &mut World, stack: Option<ItemStack>, creative: bool) -> Box<PlayerEntity> {
        let mut b = survival::make_body(w, "Player", (8, 63, 8), creative);
        survival::place(&mut b, 8.5, 64.0, 8.5, 0.0, 0.0);
        b.spawn_protection_ticks = 0;
        b.inventory.items[0] = stack;
        b.selected_slot = 0;
        b
    }

    /// An apple is eaten for 32 ticks when the food bar is not full, not at all when it is.
    #[test]
    fn food_starts_to_be_eaten_when_hungry() {
        let mut w = plateau();
        let mut b = body_with(&mut w, Some(ItemStack::new(260, 3, 0)), false);
        b.food_level = 10;
        start_using(&mut w, &mut b, 260, 0);
        assert_eq!((b.item_in_use, b.item_use_timer), (Some(0), 32));
        let mut full = body_with(&mut w, Some(ItemStack::new(260, 3, 0)), false);
        start_using(&mut w, &mut full, 260, 0);
        assert_eq!(full.item_in_use, None);
    }

    /// The bow is drawn with an arrow (or in creative), a sword is raised for 72000 ticks, milk and a potion drunk for 32.
    #[test]
    fn bows_swords_and_drinks_set_the_use_timer() {
        let mut w = plateau();
        let mut bow = body_with(&mut w, Some(ItemStack::new(261, 1, 0)), false);
        start_using(&mut w, &mut bow, 261, 0);
        assert_eq!(bow.item_in_use, None, "no arrow, no draw");
        bow.inventory.items[1] = Some(ItemStack::new(262, 5, 0));
        start_using(&mut w, &mut bow, 261, 0);
        assert_eq!((bow.item_in_use, bow.item_use_timer), (Some(0), 72000));
        let mut sword = body_with(&mut w, Some(ItemStack::new(276, 1, 0)), false);
        start_using(&mut w, &mut sword, 276, 0);
        assert_eq!(sword.item_use_timer, 72000);
        let mut milk = body_with(&mut w, Some(ItemStack::new(335, 1, 0)), false);
        start_using(&mut w, &mut milk, 335, 0);
        assert_eq!(milk.item_use_timer, 32);
        let mut potion = body_with(&mut w, Some(ItemStack::new(373, 1, 0)), false);
        start_using(&mut w, &mut potion, 373, 0);
        assert_eq!(potion.item_use_timer, 32);
    }

    /// Releasing the drawn bow shoots (`stopUsing`): an arrow is in the world and one fewer in the inventory, the wear is on the bow.
    #[test]
    fn releasing_a_drawn_bow_shoots_an_arrow() {
        let mut w = plateau();
        w.seed_unpinned(7);
        let mut b = body_with(&mut w, Some(ItemStack::new(261, 1, 0)), false);
        b.inventory.items[1] = Some(ItemStack::new(262, 5, 0));
        let id = w.add_player_entity(mc_core::entity::Entity::Player(Box::new((*b).clone())));
        b.base.id = id;
        start_using(&mut w, &mut b, 261, 0);
        b.item_use_timer = 72000 - 20;
        let before = w.entities().count();
        w.player_stop_using_item(&mut b);
        assert_eq!(b.item_in_use, None);
        assert_eq!(w.entities().count(), before + 1, "the arrow");
        assert_eq!(b.inventory.items[1].as_ref().map(|s| s.size), Some(4));
    }

    /// A snowball is thrown (one fewer, an entity), a splash potion too, armour goes on the empty slot.
    #[test]
    fn throwables_and_armour() {
        let mut w = plateau();
        w.seed_unpinned(7);
        let mut b = body_with(&mut w, Some(ItemStack::new(332, 5, 0)), false);
        let id = w.add_player_entity(mc_core::entity::Entity::Player(Box::new((*b).clone())));
        b.base.id = id;
        start_using(&mut w, &mut b, 332, 0);
        assert_eq!(b.inventory.items[0].as_ref().map(|s| s.size), Some(4));
        b.inventory.items[0] = Some(ItemStack::new(373, 2, 16421));
        start_using(&mut w, &mut b, 373, 16421);
        assert_eq!(b.inventory.items[0].as_ref().map(|s| s.size), Some(1));
        assert_eq!(b.item_in_use, None, "a splash potion is thrown, not drunk");
        b.inventory.items[0] = Some(ItemStack::new(306, 1, 0));
        start_using(&mut w, &mut b, 306, 0);
        assert!(b.inventory.items[0].is_none() && b.inventory.armor[3].is_some(), "the helmet is worn");
    }

    /// The fishing rod's `startUsing` is not ported (the sandbox shows the panic as a message).
    #[test]
    #[should_panic(expected = "using item 346 is not ported")]
    fn the_fishing_rod_is_not_ported() {
        let mut w = plateau();
        let mut b = body_with(&mut w, Some(ItemStack::new(346, 1, 0)), false);
        start_using(&mut w, &mut b, 346, 0);
    }
}
