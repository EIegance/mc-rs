//! The F3 day counter (`World::played_ticks`, `MCRS|Day`): it runs only with a player online, a slept-through night adds the time it skipped,
//! `/time` never changes it, and a client that listed the channel is sent it.

use crate::Server;
use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::Entity;

fn server() -> Server {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    Server::new(world, 3, 20, 16)
}

fn played(s: &Server) -> i64 {
    s.world.played_ticks
}

#[test]
fn an_empty_server_does_not_advance_the_counter_but_a_player_does() {
    let mut s = server();
    for _ in 0..40 {
        s.tick();
    }
    assert_eq!(played(&s), 0, "nobody online");
    assert_eq!(s.world.time, 40, "the world itself ran");
    s.login("Dayman");
    for _ in 0..3 {
        s.tick();
    }
    let before = played(&s);
    let time_before = s.world.time;
    for _ in 0..100 {
        s.tick();
    }
    assert_eq!(played(&s) - before, 100);
    assert_eq!(s.world.time - time_before, 100);
    // the player leaves: it stops again
    s.close_connections("bye");
    s.tick();
    let after = played(&s);
    for _ in 0..30 {
        s.tick();
    }
    assert_eq!(played(&s), after);
}

#[test]
fn time_commands_never_change_the_counter() {
    let mut s = server();
    s.login("Dayman");
    for _ in 0..3 {
        s.tick();
    }
    let before = played(&s);
    s.with_net(|net, world| {
        net.run_rcon_command(world, "time set 18000");
        net.run_rcon_command(world, "time add 5000");
    });
    assert_eq!(s.world.day_time, 23000);
    assert_eq!(played(&s), before);
}

#[test]
fn a_skipped_night_counts_as_the_time_it_skipped() {
    let mut s = server();
    let idx = s.login("Sleeper");
    for _ in 0..3 {
        s.tick();
    }
    s.world.day_time = 15000;
    let (before, day_before) = (played(&s), s.world.day_time);
    s.with_net(|net, world| {
        let eid = net.players[idx].eid;
        if let Some(Entity::Player(p)) = world.entity_map.get_mut(&eid) {
            p.living.sleeping = true;
            p.sleeping_pos = Some((0, 64, 0));
            p.sleeping_time = 100;
        }
        world.all_players_sleeping = true;
    });
    s.tick();
    // the jump to the next sunrise (24000) plus the tick itself
    assert_eq!(s.world.day_time - s.world.day_time % 24000, s.world.day_time - 1, "the morning came");
    assert_eq!(played(&s) - before, (24000 - day_before) + 1);
}

#[test]
fn the_client_gets_the_counter_only_after_listing_the_channel() {
    let mut s = server();
    let idx = s.login("Dayman");
    for _ in 0..25 {
        s.tick();
    }
    let none = std::mem::take(&mut s.net().players[idx].outbox);
    assert!(!contains(&none, mc_net::day_channel::CHANNEL), "not listed: nothing on the channel");
    s.with_net(|net, world| {
        let _ = world;
        let newly = net.channels_register(idx, Some(b"MCRS|Day"));
        assert_eq!(newly, crate::chan_gate::CH_DAY);
    });
    let tick = s.net().ticks;
    s.net().send_played(idx, tick);
    let got = std::mem::take(&mut s.net().players[idx].outbox);
    assert!(contains(&got, mc_net::day_channel::CHANNEL));
}

/// Whether the UTF-16BE channel name is in the bytes.
fn contains(bytes: &[u8], channel: &str) -> bool {
    let name: Vec<u8> = channel.encode_utf16().flat_map(|u| u.to_be_bytes()).collect();
    bytes.windows(name.len()).any(|w| w == name.as_slice())
}
