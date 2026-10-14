//! `handleCreativeMenuSlot` (packet 107, D195): a creative player sets slots 1..44 of its own menu and throws stacks (slot < 0, one
//! every tick up to a budget of 200 / 20 = 10); a survival player's packet does nothing, and nothing unregistered or oversized is accepted.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::Entity;
use mc_server::Server;

/// The bytes of the packet (written by hand: `Packet.writeItem` of an unregistered id is a NullPointerException in the original).
fn packet(slot: i32, item: Option<(i32, i32, i32)>) -> Vec<u8> {
    let mut bytes = vec![107];
    bytes.extend((slot as i16).to_be_bytes());
    match item {
        None => bytes.extend((-1i16).to_be_bytes()),
        Some((id, size, damage)) => {
            bytes.extend((id as i16).to_be_bytes());
            bytes.push(size as u8);
            bytes.extend((damage as i16).to_be_bytes());
            bytes.extend((-1i16).to_be_bytes());
        }
    }
    bytes
}

fn items_in_world(server: &Server) -> usize {
    server.world.entity_map.values().filter(|e| matches!(e, Entity::Item(_))).count()
}

#[test]
fn a_creative_player_sets_slots_and_throws_stacks() {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 16);
    let idx = server.login("creator");
    let eid = server.net().players[idx].eid;
    let slot = |server: &Server, k: usize| match server.world.entity_map.get(&eid) {
        Some(Entity::Player(p)) => mc_core::menu::slot_of(&p.inventory, &p.menu, k).map(|s| (s.id, s.size)),
        _ => panic!("the player"),
    };
    for _ in 0..3 {
        server.tick();
    }
    // survival: nothing happens
    let t = server.net().ticks + 1;
    server.queue_incoming(idx, t, packet(36, Some((4, 64, 0))));
    server.tick();
    assert_eq!(slot(&server, 36), None, "a survival player's slot packet is ignored");
    let t = server.net().ticks + 1;
    server.set_game_mode_at(idx, t, 1);
    // creative: the hotbar slot is set; the result slot (0), the armour of slot -> 45 and the like are not
    let packets = [
        packet(36, Some((4, 64, 0))),
        packet(0, Some((4, 1, 0))),
        packet(45, Some((4, 1, 0))),
        packet(37, Some((9999, 1, 0))),
        packet(38, Some((4, 65, 0))),
        packet(39, Some((4, 0, 0))),
        packet(40, Some((5, 3, 2))),
    ];
    let t = server.net().ticks + 1;
    for p in packets {
        server.queue_incoming(idx, t, p);
    }
    server.tick();
    assert_eq!(slot(&server, 36), Some((4, 64)), "a creative player sets a hotbar slot");
    assert_eq!(slot(&server, 0), None, "slot 0 is not settable");
    assert_eq!(slot(&server, 37), None, "an unregistered item is refused");
    assert_eq!(slot(&server, 38), None, "a stack of 65 is refused");
    assert_eq!(slot(&server, 39), None, "a stack of 0 is refused");
    assert_eq!(slot(&server, 40), Some((5, 3)), "a small stack is accepted");
    // throws: slot -1; the budget of 200 allows ten at once, the eleventh waits
    let before = items_in_world(&server);
    let t = server.net().ticks + 1;
    for _ in 0..11 {
        server.queue_incoming(idx, t, packet(-1, Some((3, 64, 0))));
    }
    server.tick();
    assert_eq!(items_in_world(&server) - before, 10, "ten throws, the eleventh is refused");
    // (a thrown stack lives 1200 ticks: `resetAge` sets the age to 4800)
    assert!(server.world.entity_map.values().any(|e| matches!(e, Entity::Item(i) if i.age >= 4800 && i.stack.id == 3)));
}
