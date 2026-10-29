//! BP-4 `bp_more_stats` on a server: the windows and block uses, the mined block, the dropped and the picked up items reach the player as
//! packet 200 with ids of `mc_core::bp_ext::stats`. With the switch off the same actions send 1.6.4's statistics and none of the new range.

use mc_backports::Backports;
use mc_core::biome_layer::WorldGeneratorType;
use mc_core::bp_ext::stats as bs;
use mc_core::entity::Entity;
use mc_core::item::ItemStack;
use mc_net::packets_gen::Stat;
use mc_net::{In, Packet};
use mc_server::Server;

fn on() -> Backports {
    Backports::all()
}

/// A player at (8.5, 70, 8.5) on a stone floor (y 69) with air around, survival, on a server with `backports`.
fn stage(backports: Backports) -> (Server, usize) {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 0);
    server.net().arbitrary_attr_hashes = true;
    server.net().keep_bytes_up_to = 1 << 20;
    server.set_backports(backports);
    let idx = server.login("counter");
    for _ in 0..3 {
        server.tick();
    }
    let t = server.net().ticks + 1;
    server.world_edit_at(t, |w| {
        for x in 0..32 {
            for z in 0..32 {
                for y in 60..80 {
                    w.set_block_with_metadata(x, y, z, if y < 70 { 1 } else { 0 }, 0, 3);
                }
            }
        }
    });
    let t = server.net().ticks + 1;
    server.teleport_player_at(idx, t, 8.5, 70.0, 8.5, 0.0, 0.0);
    server.net().players[idx].teleported = true;
    let t = server.net().ticks + 1;
    server.set_game_mode_at(idx, t, 0);
    server.tick();
    server.tick();
    (server, idx)
}

fn send(server: &mut Server, idx: usize, bytes: Vec<u8>) {
    let t = server.net().ticks + 1;
    server.queue_incoming(idx, t, bytes);
    server.tick();
}

/// A right click on `face` of the block at (x, y, z) (what the player holds is the server's inventory).
fn use_packet(x: i32, y: i32, z: i32, face: i32) -> Vec<u8> {
    let mut b = vec![15];
    b.extend(x.to_be_bytes());
    b.push(y as u8);
    b.extend(z.to_be_bytes());
    b.push(face as u8);
    b.extend((-1i16).to_be_bytes());
    b.extend([8, 8, 8]);
    b
}

/// `PlayerHandAction` (14): `action` 0 starts digging, 4 drops one item, 3 the whole stack.
fn hand_packet(action: u8, x: i32, y: i32, z: i32, face: u8) -> Vec<u8> {
    let mut b = vec![14, action];
    b.extend(x.to_be_bytes());
    b.push(y as u8);
    b.extend(z.to_be_bytes());
    b.push(face);
    b
}

fn put_block(server: &mut Server, x: i32, y: i32, z: i32, id: i32, meta: i32) {
    let t = server.net().ticks + 1;
    server.world_edit_at(t, |w| {
        w.set_block_with_metadata(x, y, z, id, meta, 3);
    });
}

fn hold(server: &mut Server, idx: usize, stack: Option<ItemStack>) {
    let eid = server.net().players[idx].eid;
    if let Some(Entity::Player(p)) = server.world.entity_map.get_mut(&eid) {
        p.inventory.items[0] = stack;
        p.selected_slot = 0;
    }
}

/// The `Stat` packets (200) the player was sent so far: (statistic id, value).
fn stats(server: &mut Server, idx: usize) -> Vec<(i32, i32)> {
    server.net().players[idx]
        .sent
        .iter()
        .filter(|s| s.id == 200)
        .map(|s| {
            let mut st = Stat::default();
            st.read(&mut In::new(s.bytes.as_ref().expect("kept"))).unwrap();
            (st.statId, st.value)
        })
        .collect()
}

/// The statistics of the new range among them.
fn new_stats(server: &mut Server, idx: usize) -> Vec<(i32, i32)> {
    stats(server, idx).into_iter().filter(|(s, _)| (bs::BASE..bs::END).contains(s)).collect()
}

/// Clicks the block `id` placed at (x, y, z) and returns the new statistics that came of it.
fn click(server: &mut Server, idx: usize, x: i32, y: i32, z: i32, id: i32) -> Vec<(i32, i32)> {
    put_block(server, x, y, z, id, 0);
    server.tick();
    let before = new_stats(server, idx).len();
    send(server, idx, use_packet(x, y, z, 1));
    server.tick();
    new_stats(server, idx).split_off(before)
}

#[test]
fn every_window_counts_its_own_interaction() {
    let (mut server, idx) = stage(on());
    // (block, position, what it counts): the player stands at (8.5, 70, 8.5), everything is within reach
    let cases = [
        (58, (8, 70, 11), bs::CRAFTING_TABLE),
        (61, (11, 70, 8), bs::FURNACE),
        (117, (5, 70, 8), bs::BREWING_STAND),
        (116, (8, 70, 5), bs::ENCHANTING_TABLE),
        (145, (11, 70, 11), bs::ANVIL),
        (138, (5, 70, 5), bs::BEACON),
        (23, (11, 70, 5), bs::INSPECT_DISPENSER),
        (158, (5, 70, 11), bs::INSPECT_DROPPER),
        (154, (8, 70, 12), bs::INSPECT_HOPPER),
        (130, (12, 70, 8), bs::OPEN_ENDER_CHEST),
    ];
    for (block, (x, y, z), want) in cases {
        let got = click(&mut server, idx, x, y, z, block);
        assert_eq!(got, vec![(want, 1)], "block {block}");
    }
}

#[test]
fn a_chest_counts_opened_and_a_trapped_chest_counts_triggered_as_well() {
    let (mut server, idx) = stage(on());
    assert_eq!(click(&mut server, idx, 8, 70, 11, 54), vec![(bs::OPEN_CHEST, 1)]);
    assert_eq!(click(&mut server, idx, 11, 70, 8, 146), vec![(bs::OPEN_CHEST, 1), (bs::TRIGGER_TRAPPED_CHEST, 1)]);
}

#[test]
fn a_note_block_is_tuned_by_a_click_and_a_record_is_played() {
    let (mut server, idx) = stage(on());
    assert_eq!(click(&mut server, idx, 8, 70, 11, 25), vec![(bs::TUNE_NOTEBLOCK, 1)]);
    // a record into a jukebox
    put_block(&mut server, 11, 70, 8, 84, 0);
    server.tick();
    hold(&mut server, idx, Some(ItemStack::new(2256, 1, 0)));
    let before = new_stats(&mut server, idx).len();
    send(&mut server, idx, use_packet(11, 70, 8, 1));
    assert_eq!(new_stats(&mut server, idx).split_off(before), vec![(bs::PLAY_RECORD, 1)]);
}

#[test]
fn nothing_of_the_new_range_is_sent_with_the_switch_off() {
    let (mut server, idx) = stage(Backports::none());
    for (block, x, z) in [(58, 8, 11), (61, 11, 8), (54, 5, 8), (25, 8, 5), (130, 12, 8)] {
        click(&mut server, idx, x, 70, z, block);
    }
    assert!(new_stats(&mut server, idx).is_empty(), "{:?}", new_stats(&mut server, idx));
    // a feature that is another switch does not turn it on
    let (mut server, idx) = stage(Backports::none().with(mc_backports::Feature::Sponge, true));
    click(&mut server, idx, 8, 70, 11, 58);
    assert!(new_stats(&mut server, idx).is_empty());
}

#[test]
fn a_mined_crop_counts_for_its_block() {
    for (b, want) in [(on(), true), (Backports::none(), false)] {
        let (mut server, idx) = stage(b);
        // wheat on farmland: the block has no mined statistic of 1.6.4
        put_block(&mut server, 9, 69, 9, 60, 7);
        put_block(&mut server, 9, 70, 9, 59, 7);
        server.tick();
        send(&mut server, idx, hand_packet(0, 9, 70, 9, 1));
        send(&mut server, idx, hand_packet(2, 9, 70, 9, 1));
        let got = new_stats(&mut server, idx);
        assert_eq!(got, if want { vec![(bs::MINED_ANY + 59, 1)] } else { vec![] }, "{b:?}");
    }
}

#[test]
fn a_dropped_stack_counts_by_item_and_amount() {
    let (mut server, idx) = stage(on());
    hold(&mut server, idx, Some(ItemStack::new(264, 5, 0)));
    send(&mut server, idx, hand_packet(4, 0, 0, 0, 0));
    send(&mut server, idx, hand_packet(3, 0, 0, 0, 0));
    assert_eq!(new_stats(&mut server, idx), vec![(bs::DROPPED + 264, 1), (bs::DROPPED + 264, 4)]);
    // an empty hand drops nothing
    send(&mut server, idx, hand_packet(4, 0, 0, 0, 0));
    assert_eq!(new_stats(&mut server, idx).len(), 2);
}

#[test]
fn an_item_lying_at_the_players_feet_is_picked_up_and_counted() {
    for (b, want) in [(on(), true), (Backports::none(), false)] {
        let (mut server, idx) = stage(b);
        let t = server.net().ticks + 1;
        server.world_edit_at(t, |w| {
            let mut it = mc_core::entity::ItemEntity::new(8.5, 70.0, 8.5, ItemStack::new(264, 3, 0));
            it.pickup_delay = 0;
            // (a new item hops about at random: this one lies still)
            it.base.velocity_x = 0.0;
            it.base.velocity_y = 0.0;
            it.base.velocity_z = 0.0;
            it.velocity_set = true;
            w.add_entity(Entity::Item(it));
        });
        // (a server player is updated by the movement packets it receives, and picks up in that update)
        for _ in 0..3 {
            send(&mut server, idx, vec![10, 1]);
        }
        let eid = server.net().players[idx].eid;
        let has = match server.world.entity_map.get(&eid) {
            Some(Entity::Player(p)) => p.inventory.items.iter().flatten().any(|s| s.id == 264),
            _ => false,
        };
        assert!(has, "the diamonds went into the inventory ({:?})", stats(&mut server, idx));
        assert_eq!(new_stats(&mut server, idx), if want { vec![(bs::PICKED_UP + 264, 3)] } else { vec![] }, "{b:?}");
    }
}
