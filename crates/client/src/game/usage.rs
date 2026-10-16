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
    } else if id == 346 {
        // FishingRodItem.startUsing: the cast, or the line reeled in
        w.player_use_fishing_rod(b);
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

    /// A fully drawn bow's arrow is critical, and `EntityArrow.onUpdate` draws four "crit" particles behind it every tick: the server
    /// makes none (`spawnParticle` is a no-op there), so the world hands them to the game that shows it.
    #[test]
    fn a_fully_drawn_arrow_leaves_crit_particles_in_the_sandbox() {
        let mut w = plateau();
        w.seed_unpinned(7);
        w.log_client_particles = true;
        let mut b = body_with(&mut w, Some(ItemStack::new(261, 1, 0)), false);
        b.inventory.items[1] = Some(ItemStack::new(262, 5, 0));
        let id = w.add_player_entity(mc_core::entity::Entity::Player(Box::new((*b).clone())));
        b.base.id = id;
        start_using(&mut w, &mut b, 261, 0);
        b.item_use_timer = 72000 - 25;
        w.player_stop_using_item(&mut b);
        let critical = w.entities().any(|e| matches!(e, mc_core::entity::Entity::Arrow(a) if a.critical));
        assert!(critical, "a fully drawn bow shoots a critical arrow");
        w.client_particles.clear();
        w.tick_entities();
        let crits = w.client_particles.iter().filter(|p| p.name == "crit").count();
        assert_eq!(crits, 4, "four crit particles behind it each tick (EntityArrow.onUpdate)");
        // the server's own world makes none (the flag is the sandbox's)
        w.log_client_particles = false;
        w.client_particles.clear();
        w.tick_entities();
        assert!(w.client_particles.is_empty());
        // and a half-drawn bow's arrow is not critical: no trail
        let mut w2 = plateau();
        w2.seed_unpinned(7);
        w2.log_client_particles = true;
        let mut b2 = body_with(&mut w2, Some(ItemStack::new(261, 1, 0)), false);
        b2.inventory.items[1] = Some(ItemStack::new(262, 5, 0));
        let id2 = w2.add_player_entity(mc_core::entity::Entity::Player(Box::new((*b2).clone())));
        b2.base.id = id2;
        start_using(&mut w2, &mut b2, 261, 0);
        b2.item_use_timer = 72000 - 12;
        w2.player_stop_using_item(&mut b2);
        w2.tick_entities();
        assert!(w2.client_particles.is_empty());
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
        // D210: it starts 0.1 under the eyes, 1.62 over the feet (64): the body of the sandbox has its y at the eyes
        let arrow_y = w.entities().find_map(|e| if let mc_core::entity::Entity::Arrow(a) = e { Some(a.base.y) } else { None }).expect("the arrow");
        assert!((arrow_y - (64.0 + 1.62f32 as f64 - 0.1f32 as f64)).abs() < 1e-6, "the arrow starts at {arrow_y}");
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

    /// D210: the sandbox's throws fly as the original's. The body of the sandbox keeps its `y` at the eyes (1.62 above the feet), the
    /// server player the port's throws were written for at the feet: the throw started 1.62 too high and flew too far. The golden
    /// `worldthrowarc` (the original server, `ScenarioThrowarc`: a player looking east over a flat corridor throws snowballs, experience
    /// bottles and splash potions at different pitches) has the thrown entity's state after every tick; the entity Randoms (the
    /// gaussian spread of the aim) are given the seeds the golden's throws had (the counter `World.entity_randoms` when the port's
    /// server test `oracle_throwarc` makes them), so every position, velocity and angle is bit-identical. The counter and the network
    /// id advance together (one per entity made), so a throw's seed is the first throw's (15) plus its id's distance from the first
    /// throw's id: the golden's falling sand between the throws differs from capture to capture (31, 34, 40, 47, 53 on the PC's
    /// capture, 29, 34, 41, 44, 46 on the GCP VM's) while the throws' own draws do not.
    #[test]
    fn a_sandbox_throw_follows_the_original() {
        use mc_core::entity::Entity;
        let records = mc_golden::load("worldthrowarc.golden");
        let stage = records.iter().find(|r| r.op == "stagepos").expect("the player's position");
        let (px, feet, pz) = (stage.v(0).d(), stage.v(1).d(), stage.v(2).d());
        let floor = feet.floor() as i32;
        // (tick of the throw, item, damage, pitch)
        const THROWS: [(i32, i32, i32, f32); 7] =
            [(10, 332, 0, -20.0), (55, 332, 0, 0.0), (100, 332, 0, 25.0), (145, 384, 0, -30.0), (190, 384, 0, 0.0), (235, 373, 16421, -30.0), (280, 373, 16421, 10.0)];
        let mut by_tick: std::collections::HashMap<i32, Vec<&mc_golden::Record>> = std::collections::HashMap::new();
        for r in records.iter().filter(|r| r.op == "estate") {
            by_tick.entry(r.v(0).i()).or_default().push(r);
        }
        let estates = |tick: i32| -> Vec<&mc_golden::Record> { by_tick.get(&tick).cloned().unwrap_or_default() };
        // the thrown entity of each throw: the one that appears in the golden at the throw's tick, by the thrower (the sand of the
        // stage's edges and their drops fall elsewhere)
        let thrown_id = |tick: i32| -> i32 {
            let before: Vec<i32> = estates(tick - 1).iter().map(|r| r.v(1).i()).collect();
            estates(tick)
                .iter()
                .filter(|r| !before.contains(&r.v(1).i()) && (r.v(2).d() - px).abs() < 1.0 && (r.v(4).d() - pz).abs() < 1.0)
                .map(|r| r.v(1).i())
                .next()
                .expect("a new entity at the thrower")
        };
        let first_id = thrown_id(THROWS[0].0);
        for (tick, item, damage, pitch) in THROWS {
            let nid = thrown_id(tick);
            let seed = 15 + (nid - first_id) as i64;
            // a flat stone world up to the stage's floor, the chunks round the corridor
            let mut w = World::new(true);
            let mut blocks = vec![0u8; 16 * 16 * 256];
            for bx in 0..16 {
                for bz in 0..16 {
                    for y in 0..floor {
                        blocks[bx << 11 | bz << 7 | y as usize] = 1;
                    }
                }
            }
            let (cx0, cz0) = ((px.floor() as i32) >> 4, (pz.floor() as i32) >> 4);
            for cx in cx0 - 3..=cx0 + 7 {
                for cz in cz0 - 3..=cz0 + 3 {
                    w.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
                }
            }
            w.spawn_point = (px.floor() as i32, floor - 1, pz.floor() as i32);
            w.seed_unpinned(7);
            let spawn = w.spawn_point;
            let mut b = survival::make_body(&mut w, "Player", spawn, false);
            b.spawn_protection_ticks = 0;
            b.inventory.items[0] = Some(ItemStack::new(item, 8, damage));
            b.selected_slot = 0;
            survival::place(&mut b, px, feet, pz, 270.0, pitch);
            let id = w.add_player_entity(Entity::Player(Box::new((*b).clone())));
            b.base.id = id;
            w.entity_randoms = seed;
            start_using(&mut w, &mut b, item, damage);
            let mut flown = 0;
            for t in tick.. {
                let want = estates(t).into_iter().find(|r| r.v(1).i() == nid);
                let have = w.entities().find_map(|e| if let Entity::Thrown(x) = e { Some(x.clone()) } else { None });
                let Some(want) = want else {
                    assert!(have.is_none(), "throw at {tick}: the original's entity is gone at tick {t}, the sandbox's still flies");
                    break;
                };
                let have = have.unwrap_or_else(|| panic!("throw at {tick}: the sandbox's entity is gone at tick {t}"));
                let got = [have.base.x, have.base.y, have.base.z, have.base.velocity_x, have.base.velocity_y, have.base.velocity_z];
                for (k, v) in got.iter().enumerate() {
                    assert_eq!(v.to_bits(), want.v(2 + k).d_bits(), "throw {item} at {tick}, tick {t}: field {k} ({v} vs {})", want.v(2 + k).d());
                }
                assert_eq!(have.base.yaw.to_bits(), want.v(8).f_bits(), "throw at {tick}, tick {t}: yaw");
                assert_eq!(have.pitch.to_bits(), want.v(9).f_bits(), "throw at {tick}, tick {t}: pitch");
                w.tick_entities();
                flown += 1;
            }
            assert!(flown >= 2, "throw at {tick} flew {flown} ticks");
        }
    }

    /// The fishing rod: the first use casts a bobber (the player's `fishingBobber`), the second reels it in.
    #[test]
    fn the_fishing_rod_casts_and_reels_in() {
        let mut w = plateau();
        w.seed_unpinned(7);
        let mut b = body_with(&mut w, Some(ItemStack::new(346, 1, 0)), false);
        start_using(&mut w, &mut b, 346, 0);
        let hook = b.fish_hook.expect("a bobber is out");
        assert!(matches!(w.entity_map.get(&hook), Some(mc_core::entity::Entity::Bobber(_))));
        start_using(&mut w, &mut b, 346, 0);
        assert_eq!(b.fish_hook, None);
        assert!(w.entity_map.get(&hook).is_none_or(|e| e.base().removed));
    }
}
