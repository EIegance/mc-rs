//! A fishing bobber that stays in the dimension its thrower left (`transferPlayerToDimension` keeps the player object, so
//! `player.fishingBobber` still names it): using the rod reels it in there (`retrieve()`), the fish lands in the bobber's world, the
//! experience orb in the thrower's, the rod takes the wear; never a panic (crash 2026-11-13).

use crate::Server;
use mc_core::biome_layer::WorldGeneratorType;
use mc_core::chunk::Chunk;
use mc_core::entity::Entity;
use mc_core::item::ItemStack;

fn server() -> Server {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.spawn_monsters = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 16);
    server.enable_nether(3, 77, 0x5DEECE6, 300);
    server.net().arbitrary_attr_hashes = true;
    server.net().keep_bytes_up_to = 1 << 20;
    server
}

#[test]
fn a_bobber_left_in_the_other_dimension_is_reeled_in_there() {
    let mut server = server();
    let idx = server.login("angler");
    for _ in 0..3 {
        server.tick();
    }
    let eid = server.net().players[idx].eid;
    // the player holds a rod and has a hook on a bobber that sits in the Nether, a fish biting
    let bobber = server.with_net(|_n, world| {
        let Some(Entity::Player(p)) = world.entity_map.get_mut(&eid) else { panic!("the player") };
        let slot = p.held_idx();
        p.inventory.items[slot] = Some(ItemStack::new(346, 1, 0));
        let thrower = (**p).clone();
        let mut b = world.new_bobber_by(&thrower);
        b.fish_travel_timer = 5;
        b.base.set_position(2.5, 64.0, 2.5);
        b
    });
    let bid = server.with_net_in(-1, |_n, w| {
        for cx in -1..=1 {
            for cz in -1..=1 {
                w.insert_chunk(Chunk::empty(cx, cz));
            }
        }
        w.add_entity_id(Entity::Bobber(bobber)).expect("the bobber is added in the Nether")
    });
    server.with_net(|_n, world| {
        let Some(Entity::Player(p)) = world.entity_map.get_mut(&eid) else { panic!("the player") };
        p.fish_hook = Some(bid);
    });
    let (orbs_before, items_before) = server.with_net(|_n, w| (count(w, |e| matches!(e, Entity::XpOrb(_))), count(w, |e| matches!(e, Entity::Item(_)))));
    // the use of the rod, as `handle_player_use_inner` does it
    let (changed, hook) = server.with_net(|net, world| {
        net.reel_in_other_dimension(world, eid);
        assert_eq!(world.dimension, 0, "the overworld is back in the slot");
        let used = crate::handler::with_player(world, eid, |w, p| w.player_use_fishing_rod(p));
        let Some(Entity::Player(p)) = world.entity_map.get(&eid) else { panic!("the player") };
        (used, p.fish_hook)
    });
    assert!(changed, "the rod took wear 1");
    assert_eq!(hook, None);
    let (orbs, items) = server.with_net(|_n, w| (count(w, |e| matches!(e, Entity::XpOrb(_))), count(w, |e| matches!(e, Entity::Item(_)))));
    assert_eq!((orbs - orbs_before, items - items_before), (1, 0), "the orb is the thrower's, the fish is not");
    let (nether_items, bobber_removed) = server.with_net_in(-1, |_n, w| {
        (count(w, |e| matches!(e, Entity::Item(_))), matches!(w.entity_map.get(&bid), Some(Entity::Bobber(b)) if b.base.removed))
    });
    assert_eq!(nether_items, 1, "the fish landed where the bobber was");
    assert!(bobber_removed);
}

fn count(w: &mc_core::world::World, f: impl Fn(&Entity) -> bool) -> usize {
    w.entity_map.values().filter(|e| f(e)).count()
}
