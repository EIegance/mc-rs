//! STATS-SURVIVAL (`stats-survival-only`) on a server: a statistic does not reach a player who is in creative or adventure mode (packet 200 is
//! not sent); survival and hardcore count; an achievement still counts; the setting off is vanilla.

use mc_core::biome_layer::WorldGeneratorType;
use mc_net::packets_gen::Stat;
use mc_net::{In, Packet};
use mc_server::stats_survival::paused;
use mc_server::Server;

/// A player at (8.5, 70, 8.5) on a stone floor (y 69) in `mode` (0 survival, 1 creative, 2 adventure), on a server with the setting `on` or off.
fn stage(on: bool, mode: i32) -> (Server, usize) {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 0);
    server.net().arbitrary_attr_hashes = true;
    server.net().keep_bytes_up_to = 1 << 20;
    server.net().stats_survival_only = on;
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
    server.set_game_mode_at(idx, t, mode);
    server.tick();
    server.tick();
    (server, idx)
}

fn send(server: &mut Server, idx: usize, bytes: Vec<u8>) {
    let t = server.net().ticks + 1;
    server.queue_incoming(idx, t, bytes);
    server.tick();
}

/// `PlayerHandAction` (14): `action` 0 starts digging, 2 finishes it.
fn hand_packet(action: u8, x: i32, y: i32, z: i32, face: u8) -> Vec<u8> {
    let mut b = vec![14, action];
    b.extend(x.to_be_bytes());
    b.push(y as u8);
    b.extend(z.to_be_bytes());
    b.push(face);
    b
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

/// Breaks a torch (a block that breaks at once) placed at (9, 70, 9) and returns the statistics that came of it.
fn break_torch(server: &mut Server, idx: usize) -> Vec<(i32, i32)> {
    let t = server.net().ticks + 1;
    server.world_edit_at(t, |w| {
        w.set_block_with_metadata(9, 70, 9, 50, 5, 3);
    });
    server.tick();
    let before = stats(server, idx).len();
    send(server, idx, hand_packet(0, 9, 70, 9, 1));
    send(server, idx, hand_packet(2, 9, 70, 9, 1));
    stats(server, idx).split_off(before)
}

#[test]
fn a_survival_break_counts_and_a_creative_or_adventure_break_does_not() {
    let (mut survival, idx) = stage(true, 0);
    assert!(!break_torch(&mut survival, idx).is_empty(), "survival counts");
    for mode in [1, 2] {
        let (mut server, idx) = stage(true, mode);
        assert_eq!(break_torch(&mut server, idx), vec![], "mode {mode}: nothing counts");
    }
}

#[test]
fn the_pause_rule_keeps_achievements_and_timer_restarts() {
    let (mut server, idx) = stage(true, 1);
    let eid = server.net().players[idx].eid;
    let walked = mc_core::stats::CM_WALKED;
    assert!(paused(true, &server.world, eid, walked, 5), "creative pauses a statistic");
    assert!(!paused(true, &server.world, eid, mc_core::stats::ACHIEVEMENT_BASE, 1), "an achievement still counts");
    assert!(!paused(true, &server.world, eid, walked, mc_core::bp_ext::stats::RESET), "a timer's restart is not a count");
    assert!(!paused(false, &server.world, eid, walked, 5), "the setting off: vanilla");
    assert!(!paused(true, &server.world, eid + 1000, walked, 5), "a player not in the world counts");
    let (mut survival, idx) = stage(true, 0);
    let eid = survival.net().players[idx].eid;
    assert!(!paused(true, &survival.world, eid, walked, 5), "survival counts");
}
