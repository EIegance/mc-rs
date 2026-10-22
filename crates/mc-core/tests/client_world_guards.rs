//! Client-server guard audit (2026-10-21): the client's own `World` (`isMultiplayer`) must not do the work vanilla runs only on the server.
//! `World.setBlockWithMetadata` / `setBlockMetadata` tell the neighbours only `if (!this.isMultiplayer && (flags & 1) != 0)`,
//! `World.neighborChanged` is `if (!this.isMultiplayer)`, and `WorldChunk.setBlockWithMetadataAt` runs `beforeRemoved` / `onRemoved` /
//! `onAdded` `if (!this.world.isMultiplayer)`. The client's predicted placements (`client_item_use_on`, a bucket, a lily pad ...) reach these
//! through `set_block_with_metadata`: a pumpkin on a golem pattern made a golem of its own, a placed lamp or piston next to a powered block
//! switched on, a placed sand scheduled a fall, a removed support dropped the torch as an item entity.

use mc_core::chunk::Chunk;
use mc_core::world::World;

const STONE: i32 = 1;

/// A client world with a stone floor up to y 63.
fn client() -> World {
    let mut w = World::new(true);
    w.log_changes = false;
    w.empty_for_missing = true;
    w.is_multiplayer = true;
    w.item_random = Some(mc_jvm::JavaRandom::new(7));
    let mut blocks = vec![0u8; 16 * 16 * 128];
    for bx in 0..16 {
        for bz in 0..16 {
            for y in 0..64 {
                blocks[bx << 11 | bz << 7 | y] = STONE as u8;
            }
        }
    }
    for cx in -3..=3 {
        for cz in -3..=3 {
            w.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
        }
    }
    w
}

fn set(w: &mut World, x: i32, y: i32, z: i32, id: i32, meta: i32) {
    w.set_block_with_metadata(x, y, z, id, meta, 3);
}

#[test]
fn a_client_world_never_builds_a_golem() {
    // snow golem: two snow blocks, the pumpkin on top (PumpkinBlock.onAdded is `!isMultiplayer`)
    let mut w = client();
    set(&mut w, 8, 64, 8, 80, 0);
    set(&mut w, 8, 65, 8, 80, 0);
    set(&mut w, 8, 66, 8, 86, 0);
    assert_eq!(w.entities().count(), 0, "no golem in the client's world");
    assert_eq!((w.get_block(8, 64, 8), w.get_block(8, 65, 8), w.get_block(8, 66, 8)), (80, 80, 86), "the blocks stay until the server says");
    // iron golem: the T of iron blocks
    let mut w = client();
    for (x, y, z) in [(8, 64, 8), (8, 65, 8), (7, 65, 8), (9, 65, 8)] {
        set(&mut w, x, y, z, 42, 0);
    }
    set(&mut w, 8, 66, 8, 86, 0);
    assert_eq!(w.entities().count(), 0);
    assert_eq!((w.get_block(7, 65, 8), w.get_block(8, 66, 8)), (42, 86));
}

#[test]
fn a_client_world_schedules_no_block_ticks_for_the_blocks_it_places() {
    let mut w = client();
    // FallingBlock.onAdded, DragonEggBlock.onAdded, LiquidBlock.onAdded, a lit redstone torch, fire, rails ...
    for (n, id) in [12, 13, 122, 8, 9, 10, 11, 76, 75, 51, 66, 27, 28, 157, 50, 55, 93, 94, 149, 150, 123, 124, 154, 29, 33, 23, 158, 61, 62, 54, 146, 46].into_iter().enumerate() {
        set(&mut w, 2 + n as i32 % 12, 64 + n as i32 / 12 * 2, 3, id, 0);
    }
    assert_eq!(w.scheduled_ticks().count(), 0, "the server schedules them (and sends the results)");
    assert_eq!(w.entities().count(), 0);
}

#[test]
fn a_client_world_does_not_switch_a_lamp_a_piston_or_a_dispenser_by_itself() {
    let mut w = client();
    // the lamp is placed next to a redstone block: RedstoneLampBlock.onAdded is `!isMultiplayer` (it would light up: 123 -> 124)
    set(&mut w, 5, 64, 5, 152, 0);
    set(&mut w, 6, 64, 5, 123, 0);
    assert_eq!(w.get_block(6, 64, 5), 123);
    // a lit lamp whose power goes: RedstoneLampBlock.neighborChanged / tick
    set(&mut w, 8, 64, 5, 124, 0);
    set(&mut w, 8, 64, 6, 152, 0);
    set(&mut w, 8, 64, 6, 0, 0);
    assert_eq!(w.get_block(8, 64, 5), 124, "a client does not turn it off");
    // a sticky piston at rest next to the redstone block keeps its metadata (no block event, no head)
    set(&mut w, 10, 64, 5, 152, 0);
    set(&mut w, 11, 64, 5, 29, 1);
    assert_eq!((w.get_block(11, 64, 5), w.get_block_metadata(11, 64, 5)), (29, 1));
    assert_eq!(w.get_block(11, 65, 5), 0);
}

#[test]
fn a_client_world_never_breaks_a_block_that_lost_its_support() {
    let mut w = client();
    // a torch / a vine / a snow layer / a carpet / a cactus / a rail on a block that goes: `neighborChanged` is the server's, so the
    // item entity (`dropItems` is `!isMultiplayer` too) and the removal never happen here
    set(&mut w, 4, 64, 4, STONE, 0);
    set(&mut w, 4, 65, 4, 50, 5);
    set(&mut w, 6, 64, 4, STONE, 0);
    set(&mut w, 6, 65, 4, 171, 0);
    set(&mut w, 8, 64, 4, STONE, 0);
    set(&mut w, 8, 65, 4, 66, 0);
    set(&mut w, 10, 64, 4, 12, 0);
    set(&mut w, 10, 65, 4, 78, 0);
    for x in [4, 6, 8, 10] {
        set(&mut w, x, 64, 4, 0, 0);
    }
    assert_eq!((w.get_block(4, 65, 4), w.get_block(6, 65, 4), w.get_block(8, 65, 4), w.get_block(10, 65, 4)), (50, 171, 66, 78));
    assert_eq!(w.entities().count(), 0, "no dropped item in the client's world");
}

#[test]
fn a_client_world_does_not_decay_leaves_next_to_a_removed_log() {
    // LeavesBlock.onRemoved / LogBlock.onRemoved set the decay-check bit (`setBlockMetadata(.., 4)`): on the server
    let mut w = client();
    set(&mut w, 8, 64, 8, 17, 0);
    set(&mut w, 8, 65, 8, 18, 0);
    set(&mut w, 8, 64, 8, 0, 0);
    assert_eq!(w.get_block_metadata(8, 65, 8), 0);
}

#[test]
fn a_client_world_pairs_no_chest_by_itself() {
    // ChestBlock.onAdded -> updateState is `!isMultiplayer` (it turns the chest and its neighbour to face one way)
    let mut w = client();
    set(&mut w, 8, 64, 8, 54, 2);
    set(&mut w, 9, 64, 8, 54, 5);
    assert_eq!((w.get_block_metadata(8, 64, 8), w.get_block_metadata(9, 64, 8)), (2, 5));
}

#[test]
fn a_client_world_updates_no_neighbours_by_flag_one() {
    let mut w = client();
    // a lit wire / repeater chain: the neighbours of a changed block get no `neighborChanged` (the cactus beside a block would break)
    set(&mut w, 8, 64, 8, 12, 0);
    set(&mut w, 8, 65, 8, 81, 0);
    set(&mut w, 9, 65, 8, 1, 0); // a solid block next to a cactus: CactusBlock.neighborChanged would break it
    assert_eq!(w.get_block(8, 65, 8), 81);
    assert_eq!(w.entities().count(), 0);
    // set_block_metadata with flag 1 as well (a door's open bit)
    set(&mut w, 12, 64, 12, 64, 0);
    set(&mut w, 12, 65, 12, 64, 8);
    w.set_block_metadata(12, 64, 12, 4, 3);
    assert_eq!(w.get_block(12, 65, 12), 64);
}

/// The client's body: a survival player at (8.5, 64, 8.5) of the client world, as the game drives it.
fn body(w: &mut World) -> mc_core::entity::PlayerEntity {
    let mut p = w.new_server_player("t", (8, 64, 8), 0, 0);
    p.base.eye_height = 1.62;
    p.base.set_position(8.5, 64.0, 8.5);
    p.spawn_protection_ticks = 0;
    p
}

fn tick(w: &mut World, p: &mut mc_core::entity::PlayerEntity) {
    w.player_travel_input(p, 0.0, 0.0, false, false, false);
}

#[test]
fn a_client_body_takes_no_damage_by_itself() {
    use mc_core::world::mining::PlayerDamage;
    let mut w = client();
    let mut p = body(&mut w);
    // `LivingEntity.takeDamage`: `if (this.world.isMultiplayer) return false` (the cactus, the wall, the water, the fire ... of the body's tick)
    for source in [PlayerDamage::Cactus, PlayerDamage::Fire, PlayerDamage::InWall, PlayerDamage::Drown, PlayerDamage::OutOfWorld] {
        assert!(!w.player_take_damage(&mut p, source, 4.0));
    }
    assert_eq!(p.living.health, 20.0);
    assert_eq!(p.living.invulnerable_timer, 0, "no hurt state either");
    // a killing blow leaves the body alive and its inventory alone
    let mut p2 = body(&mut w);
    p2.living.health = 1.0;
    p2.inventory.items[0] = Some(mc_core::item::ItemStack::new(4, 5, 0));
    assert!(!w.player_take_damage(&mut p2, PlayerDamage::Cactus, 6.0));
    assert_eq!(p2.living.health, 1.0);
    assert!(p2.inventory.items[0].is_some(), "no `die`: the items are not dropped");
    assert_eq!(w.entities().count(), 0);
    // the void under the body: its tick used to hurt it by 4 every tick
    let mut p3 = body(&mut w);
    p3.base.set_position(8.5, -70.0, 8.5);
    for _ in 0..5 {
        tick(&mut w, &mut p3);
    }
    assert_eq!(p3.living.health, 20.0);
    // the same body in a server's world is hurt (the guard is the world's `isMultiplayer`)
    let mut server = client();
    server.is_multiplayer = false;
    let mut s = body(&mut server);
    assert!(server.player_take_damage(&mut s, PlayerDamage::Cactus, 4.0));
    assert_eq!(s.living.health, 16.0);
}

#[test]
fn a_water_bucket_in_the_nether_of_a_client_is_silent() {
    // BucketItem.place: `world.playSound(x, y, z, "random.fizz", ..)` is the 6-argument one - a client's listener is empty, the server's
    // packet 62 is what is heard. The particles are the client's own.
    for (multiplayer, sounds) in [(true, 0), (false, 1)] {
        let mut w = client();
        w.is_multiplayer = multiplayer;
        w.yeets_water = true;
        w.log_sounds = true;
        let mut p = body(&mut w);
        // (the eyes 1.5 over the floor, looking straight down)
        p.base.set_position(8.5, 65.5, 8.5);
        p.living.last_pitch = 90.0;
        p.living.pitch = 90.0;
        p.living.last_x = p.base.x;
        p.living.last_y = p.base.y;
        p.living.last_z = p.base.z;
        let sel = p.selected_slot as usize;
        p.inventory.items[sel] = Some(mc_core::item::ItemStack::new(326, 1, 0));
        w.player_use_bucket(&mut p);
        let fizz = w.heard.iter().filter(|e| matches!(e, mc_core::world::EntityEvent::Sound { name: "random.fizz", .. })).count();
        assert_eq!(fizz, sounds, "is_multiplayer {multiplayer}");
        assert_eq!(w.get_block(8, 64, 8), 0, "the Nether does not take the water");
    }
}

#[test]
fn a_dead_client_body_drops_no_experience_orbs() {
    // `LivingEntity.tickPostDeath`: `!this.world.isMultiplayer && (...)` - the orbs are the server's (packet 26)
    let mut w = client();
    let mut p = body(&mut w);
    p.xp_level = 10;
    p.living.health = 0.0;
    for _ in 0..25 {
        tick(&mut w, &mut p);
    }
    assert_eq!(w.entities().count(), 0, "no orb in the client's world");
}

#[test]
fn a_client_body_presses_no_plate_and_touches_no_portal() {
    // AbstractPressurePlateBlock.onEntityCollision / EndPortalBlock.onEntityCollision are `!world.isMultiplayer`
    let mut w = client();
    set(&mut w, 8, 64, 8, 70, 0);
    let mut p = body(&mut w);
    for _ in 0..3 {
        tick(&mut w, &mut p);
    }
    assert_eq!(w.get_block_metadata(8, 64, 8), 0, "the plate is pressed by the server's body, not by this one");
    assert_eq!(w.scheduled_ticks().count(), 0);
    let mut w = client();
    set(&mut w, 8, 64, 8, 119, 0);
    let mut p = body(&mut w);
    for _ in 0..3 {
        tick(&mut w, &mut p);
    }
    assert!(!w.end_portal_hit);
}

#[test]
fn a_bucket_that_does_not_fit_leaves_an_item_the_client_ticks() {
    // `BucketItem.startUsing`: `if (!inventory.addItem(..)) player.dropItem(..)`; `dropItem` has no `isMultiplayer` guard, so the client's
    // world holds the item and ticks it like any entity (`World.updateEntities`): it falls to the floor, never despawns or merges
    let mut w = client();
    let mut p = body(&mut w);
    p.base.set_position(8.5, 65.5, 8.5);
    p.living.last_pitch = 90.0;
    p.living.pitch = 90.0;
    p.living.last_x = p.base.x;
    p.living.last_y = p.base.y;
    p.living.last_z = p.base.z;
    set(&mut w, 8, 64, 8, 9, 0);
    for slot in p.inventory.items.iter_mut() {
        *slot = Some(mc_core::item::ItemStack::new(STONE, 64, 0));
    }
    let sel = p.selected_slot as usize;
    p.inventory.items[sel] = Some(mc_core::item::ItemStack::new(325, 2, 0));
    w.player_use_bucket(&mut p);
    assert_eq!(w.get_block(8, 64, 8), 0, "the water is taken");
    let ys = |w: &World| -> Vec<(f64, bool)> {
        w.entities().filter_map(|e| if let mc_core::entity::Entity::Item(i) = e { Some((i.base.y, i.base.on_ground)) } else { None }).collect()
    };
    let start = ys(&w);
    assert_eq!(start.len(), 1, "the dropped water bucket");
    for _ in 0..40 {
        w.client_tick_own_items();
    }
    let end = ys(&w);
    assert_eq!(end.len(), 1);
    assert!(end[0].1 && end[0].0 < start[0].0 - 0.5, "it fell to the floor: {start:?} -> {end:?}");
    for _ in 0..7000 {
        w.client_tick_own_items();
    }
    assert_eq!(ys(&w).len(), 1, "no despawn at age 6000 on a client");
}

/// S3 (sound audit): the items a client ticks (the ones the server told about, and its own drops) make no sound: the lava bounce's
/// `random.fizz` of `ItemEntity.tick` and the fizz of `Entity.move` for a burning item that reaches water are `Entity.playSound` =
/// `World.playSound(entity, ...)`, whose only listener on a client is empty. The server's packet 62 is what is heard.
#[test]
fn an_item_ticked_by_a_client_is_silent_in_lava_and_when_put_out_by_water() {
    let mut w = client();
    w.log_sounds = true;
    for x in 5..11 {
        for z in 5..11 {
            set(&mut w, x, 63, z, 11, 0);
        }
    }
    for x in 20..26 {
        for z in 5..11 {
            set(&mut w, x, 63, z, 9, 0);
        }
    }
    let mut lava = mc_core::entity::ItemEntity::new(8.5, 63.5, 8.5, mc_core::item::ItemStack::new(4, 1, 0));
    let mut fire = mc_core::entity::ItemEntity::new(23.5, 65.0, 8.5, mc_core::item::ItemStack::new(4, 1, 0));
    fire.base.on_fire_timer = 200;
    for _ in 0..80 {
        w.client_item_tick(&mut lava);
        w.client_item_tick(&mut fire);
    }
    let names: Vec<&str> = w.heard.iter().filter_map(|e| if let mc_core::world::EntityEvent::Sound { name, .. } = e { Some(*name) } else { None }).collect();
    assert!(names.is_empty(), "{names:?}");
}
