//! Server-side tests moved out of the client's sandbox unit tests (`survival.rs`, `mining.rs`, `game/usage.rs`) when single player went
//! to the integrated server (slice 1.6): the rules they checked live in `mc-core` / `mc-server`, which the integrated server runs.
//!
//! What each of the 23 sandbox tests became is in `docs/decisions/pending/integrated-server-slice6.md`. Here:
//! - `mining_figures`: the vanilla times to break stone and dirt (`mining.rs`: `stone_by_hand_and_with_pickaxes`, `dirt_by_hand`)
//! - `fall_damage_*`: the damage of falls from 3, 4, 10, 23 and 30 blocks, none in creative (`survival.rs`: `falling_hurts_by_the_vanilla_damage`,
//!   `a_creative_body_takes_no_fall_damage`)
//! - `hungry_*`: eating starts for a hungry player and not for a full one (`usage.rs`: `food_starts_to_be_eaten_when_hungry`,
//!   `survival.rs`: `eating_restores_food_and_uses_the_item_up`'s last line)
//! - `the_drop_key_*`: the throw of the drop key from a pinned `Random(1234)` (`tools/scripts/check_interactions.py`, sandbox half)

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::chunk::Chunk;
use mc_core::entity::{Entity, PlayerEntity};
use mc_core::item::ItemStack;
use mc_core::world::World;
use mc_net::{Out, Packet};
use mc_server::Server;

/// A world with a plateau of `floor` (y 0..=63) over 3 x 3 chunks round the origin and a survival player standing at (8.5, 64, 8.5): the
/// server's player (`y` is the feet).
fn plateau(floor: u8) -> (World, PlayerEntity) {
    let mut w = World::new(true);
    let mut blocks = vec![0u8; 16 * 16 * 256];
    for bx in 0..16 {
        for bz in 0..16 {
            for y in 0..64 {
                blocks[bx << 11 | bz << 7 | y] = floor;
            }
        }
    }
    for cx in -1..=1 {
        for cz in -1..=1 {
            w.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
        }
    }
    w.spawn_point = (8, 63, 8);
    let mut b = w.new_server_player("t", (8, 64, 8), 0, 0);
    place(&mut b, 64.0);
    b.base.on_ground = true;
    b.spawn_protection_ticks = 0;
    (w, b)
}

/// The player at rest at (8.5, `feet`, 8.5).
fn place(b: &mut PlayerEntity, feet: f64) {
    World::set_position_and_angles(&mut b.base, &mut b.living, 8.5, feet, 8.5, 0.0, 0.0);
    b.base.velocity_x = 0.0;
    b.base.velocity_y = 0.0;
    b.base.velocity_z = 0.0;
    b.base.fall_distance = 0.0;
}

/// The first tick count whose accumulated speed reaches 1.0, in f32 like `miningProgress`.
fn ticks_to_break(speed: f32) -> i32 {
    let (mut p, mut n) = (0.0f32, 0);
    while p < 1.0 {
        p += speed;
        n += 1;
    }
    n
}

#[test]
fn mining_figures() {
    // the vanilla figures: stone is 7.5 s by hand (the hand cannot harvest it: the 1/100 factor), 1.15 s with a wooden pickaxe, 0.4 s with
    // an iron one; dirt by hand 0.75 s
    for (floor, tool, ticks, name) in [(1u8, None, 150, "stone by hand"), (1, Some(270), 23, "stone, wooden pickaxe"), (1, Some(257), 8, "stone, iron pickaxe"), (3, None, 15, "dirt by hand")] {
        let (mut w, mut b) = plateau(floor);
        b.selected_slot = 0;
        b.inventory.items[0] = tool.map(|i| ItemStack::new(i, 1, 0));
        let speed = w.player_mining_speed(&b, 8, 63, 8);
        let n = ticks_to_break(speed);
        assert!((ticks..=ticks + 1).contains(&n), "{name}: {n} ticks for speed {speed}");
    }
}

/// Falls from `height` blocks onto the plateau, one tick of the body at a time (`PlayerEntity.tick`'s movement) and
/// `ServerPlayNetworkHandler.handleFall(dy, onGround)` after each, as the client's position packets make the server do it. Returns the player.
fn fall(height: f64, creative: bool) -> PlayerEntity {
    let (mut w, mut b) = plateau(1);
    place(&mut b, 64.0 + height);
    b.base.on_ground = false;
    if creative {
        b.abilities.invulnerable = true;
        b.abilities.allow_flying = true;
        b.abilities.creative_mode = true;
        b.game_mode = 1;
    }
    for t in 0..200 {
        let y0 = b.base.y;
        w.player_travel_input(&mut b, 0.0, 0.0, false, false, false);
        let (dy, on_ground) = (b.base.y - y0, b.base.on_ground);
        if b.living.health > 0.0 {
            w.player_handle_fall(&mut b, dy, on_ground);
        }
        if on_ground {
            return b;
        }
        assert!(t < 199, "never landed");
    }
    b
}

#[test]
fn fall_damage_follows_the_height() {
    // (the health comes back by hunger regeneration 80 ticks after a hit: this looks at the landing)
    for (height, damage) in [(3.0, 0.0), (4.0, 1.0), (10.0, 7.0), (23.0, 19.0), (30.0, 20.0)] {
        let b = fall(height, false);
        assert_eq!(b.base.shape.min_y, 64.0);
        assert_eq!(20.0 - b.living.health, damage, "a fall of {height} blocks");
        if damage >= 20.0 {
            assert!(b.living.health <= 0.0);
        }
    }
}

#[test]
fn fall_damage_is_none_in_creative() {
    let b = fall(90.0, true);
    assert_eq!(b.living.health, 20.0);
    assert_eq!(b.food_level, 20);
}

/// The bytes of a packet as the connection carries it (the id, then the body).
fn bytes(p: &dyn Packet) -> Vec<u8> {
    let mut o = Out::new();
    p.write(&mut o).expect("a packet that writes");
    let mut v = vec![p.id()];
    v.extend_from_slice(&o.buf);
    v
}

fn server_with_player() -> (Server, usize, u64) {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 16);
    let idx = server.login("sp");
    let eid = server.net().players[idx].eid;
    for _ in 0..3 {
        server.tick();
    }
    (server, idx, eid)
}

fn player<R>(server: &mut Server, eid: u64, f: impl FnOnce(&mut PlayerEntity) -> R) -> R {
    match server.world.entity_map.get_mut(&eid) {
        Some(Entity::Player(p)) => f(p),
        _ => panic!("the player"),
    }
}

/// `use` of the item in hand in the air: face 255 (`ServerPlayNetworkHandler.handlePlayerUse`).
fn use_in_air() -> Vec<u8> {
    bytes(&mc_net::packets::PlayerUse { x: -1, y: -1, z: -1, face: 255, ..Default::default() })
}

#[test]
fn hungry_players_start_to_eat_and_full_ones_do_not() {
    let (mut server, idx, eid) = server_with_player();
    // an apple (not an always-edible food) is eaten for 32 ticks when the food bar is not full
    player(&mut server, eid, |p| {
        p.food_level = 10;
        p.inventory.items[0] = Some(ItemStack::new(260, 3, 0));
        p.selected_slot = 0;
    });
    let t = server.net().ticks + 1;
    server.queue_incoming(idx, t, use_in_air());
    server.tick();
    let (in_use, timer) = player(&mut server, eid, |p| (p.item_in_use, p.item_use_timer));
    assert_eq!(in_use, Some(0), "a hungry player starts to eat");
    assert!((31..=32).contains(&timer), "the use timer is {timer}");
    // a full stomach does not eat
    player(&mut server, eid, |p| {
        p.item_in_use = None;
        p.food_level = 20;
        p.inventory.items[0] = Some(ItemStack::new(260, 3, 0));
    });
    let t = server.net().ticks + 1;
    server.queue_incoming(idx, t, use_in_air());
    server.tick();
    assert_eq!(player(&mut server, eid, |p| p.item_in_use), None, "a full player does not eat an apple");
}

/// The drop key (packet 14, action 4): the item is made 0.3 below the eyes, thrown 0.3 along the look direction plus the scatter of three
/// `nextFloat` draws of the player's Random (`PlayerEntity.dropItem(stack, false)`), here from `Random(1234)`.
#[test]
fn the_drop_key_throws_where_the_player_looks() {
    let (mut server, idx, eid) = server_with_player();
    player(&mut server, eid, |p| {
        p.inventory.items[0] = Some(ItemStack::new(4, 5, 0));
        p.selected_slot = 0;
        p.base.yaw = 123.0;
        p.living.pitch = 17.0;
        p.living.random.set_seed(1234);
    });
    let (x, feet, z) = player(&mut server, eid, |p| (p.base.x, p.base.y, p.base.z));
    let items_before = server.world.entity_map.values().filter(|e| matches!(e, Entity::Item(_))).count();
    let t = server.net().ticks + 1;
    server.queue_incoming(idx, t, bytes(&mc_net::packets_gen::PlayerHandAction { x: 0, y: 0, z: 0, face: 0, action: 4 }));
    server.tick();
    let items: Vec<_> = server.world.entity_map.values().filter_map(|e| if let Entity::Item(i) = e { Some(i.clone()) } else { None }).collect();
    assert_eq!(items.len(), items_before + 1, "an item entity");
    let it = items.iter().find(|i| i.stack.id == 4).expect("the thrown cobblestone");
    assert_eq!((it.stack.id, it.stack.size), (4, 1), "one item of the stack");
    assert_eq!(player(&mut server, eid, |p| p.inventory.items[0].as_ref().map(|s| s.size)), Some(4));
    assert_eq!(it.pickup_delay, 40, "the pickup delay");
    // the made position: the player's (the eyes are 1.62 over the feet, the item 0.3 under them)
    assert!((it.base.x - x).abs() < 1e-9 && (it.base.z - z).abs() < 1e-9, "at the player");
    assert!((it.base.y - (feet + 1.62f32 as f64 - 0.3f32 as f64)).abs() < 1e-6, "0.3 below the eyes: {} for feet {feet}", it.base.y);
    // the velocity: the look direction at 0.3 plus the scatter, derived here in double precision from `java.util.Random(1234)`
    let mut seed: i64 = (1234 ^ 0x5DEECE66D) & ((1 << 48) - 1);
    let mut next_float = || {
        seed = (seed.wrapping_mul(0x5DEECE66D).wrapping_add(0xB)) & ((1 << 48) - 1);
        ((seed >> 24) as f64) / (1u64 << 24) as f64
    };
    let (yaw, pitch) = (123.0f64.to_radians(), 17.0f64.to_radians());
    let angle = next_float() * std::f64::consts::PI * 2.0;
    let g = 0.02 * next_float();
    let dy = (next_float() - next_float()) * 0.1;
    let want = (-yaw.sin() * pitch.cos() * 0.3 + angle.cos() * g, -pitch.sin() * 0.3 + 0.1 + dy, yaw.cos() * pitch.cos() * 0.3 + angle.sin() * g);
    // (`MathHelper.sin` is a table of 65536 steps: it differs from the exact sine by up to 1e-4 of the 0.3)
    for (got, want, axis) in [(it.base.velocity_x, want.0, "x"), (it.base.velocity_y, want.1, "y"), (it.base.velocity_z, want.2, "z")] {
        assert!((got - want).abs() < 5e-5, "velocity {axis}: {got} vs {want}");
    }
}

/// The soak of the integrated server found `assert!(held != Some(383), "spawn eggs on mobs are not ported")` in `player_interact_entity`:
/// the spawn egg item does not override `Item.interact` (false) and no mob interprets an egg, so the click on a mob does nothing (the use in
/// the air that follows spawns the mob).
#[test]
fn a_spawn_egg_clicked_on_a_cow_makes_a_calf() {
    let (mut w, mut b) = plateau(1);
    let id = w.add_player_entity(Entity::Player(Box::new(b.clone())));
    b.base.id = id;
    assert!(w.spawn_egg_entity(92, 10.5, 64.0, 8.5, None), "a cow");
    let cow = w.entity_map.iter().find_map(|(k, e)| matches!(e, Entity::PathMob(_)).then_some(*k)).expect("the cow");
    b.inventory.items[0] = Some(ItemStack::new(383, 3, 92));
    b.selected_slot = 0;
    let mobs = |w: &World| w.entity_map.values().filter(|e| matches!(e, Entity::PathMob(_))).count();
    w.player_interact_entity(&mut b, cow);
    // PassiveEntity.interactMob: the cow's egg makes a baby cow (-24000), and the egg is used up (survival)
    assert_eq!(b.inventory.items[0].as_ref().map(|s| (s.id, s.size)), Some((383, 2)), "the egg is used up");
    assert_eq!(mobs(&w), 2, "and a calf came of it");
    let calf = w.entity_map.iter().find_map(|(k, e)| matches!(e, Entity::PathMob(m) if *k != cow).then_some(*k)).expect("the calf");
    let Entity::PathMob(m) = &w.entity_map[&calf] else { unreachable!() };
    assert!(m.living.baby, "a baby");
}
