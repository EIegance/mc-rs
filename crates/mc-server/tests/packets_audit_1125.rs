//! Own-packet abuse audit 2026-11-25 regression tests through the real packet path, with `server-hardening` off (the always-on limits): the `MCRS|Ids` level rises of one
//! tick make one resend (M1), a connection takes a few rises only (M1), and REGISTER is capped (S1).

use mc_core::biome_layer::WorldGeneratorType;
use mc_net::packets::CustomPayload;
use mc_net::{JString, Out, Packet};
use mc_server::Server;

fn server() -> Server {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    world.live_seed = Some(0x5EED_1234);
    let mut server = Server::new(world, 3, 20, 16);
    server.net().arbitrary_attr_hashes = true;
    server.net().keep_bytes_up_to = 1 << 20;
    assert!(!server.net().hardening, "the limits under test are the always-on ones");
    server
}

fn raw(p: &dyn Packet) -> Vec<u8> {
    let mut o = Out::new();
    p.write(&mut o).expect("the packet encodes");
    let mut bytes = vec![p.id()];
    bytes.extend_from_slice(&o.buf);
    bytes
}

/// Queues a channel message for the next tick (no tick).
fn queue_channel(server: &mut Server, idx: usize, channel: &str, data: Vec<u8>) {
    let t = server.net().ticks + 1;
    server.queue_incoming(idx, t, raw(&CustomPayload { channel: JString::from(channel), size: data.len() as i32, data: Some(data) }));
}

fn join(server: &mut Server, name: &str) -> usize {
    let idx = server.login(name);
    for _ in 0..3 {
        server.tick();
    }
    idx
}

fn queue_ids(server: &mut Server, idx: usize, level: u32) {
    queue_channel(server, idx, mc_net::ids_channel::CHANNEL, mc_net::ids_channel::encode(level));
}

/// M1: the rises of one tick (a loop of 1, 2, 3 ...) make one resend, at the final level.
#[test]
fn level_rises_of_one_tick_make_one_resend_at_the_final_level() {
    let mut s = server();
    let p = join(&mut s, "Riser");
    let before = s.net().players[p].fb_resends;
    for level in 1..=4 {
        queue_ids(&mut s, p, level);
    }
    s.tick();
    assert_eq!(s.net().players[p].fb_level, 4);
    assert_eq!(s.net().players[p].fb_resends - before, 1, "one resend for four rises in one tick");
}

/// M1: a resend is made at most once per `IDS_RESEND_GAP` ticks per connection; a rise inside the gap waits for it (the level is in force at once).
#[test]
fn a_rise_inside_the_gap_waits_and_is_resent_once() {
    let mut s = server();
    let p = join(&mut s, "Gapper");
    let before = s.net().players[p].fb_resends;
    queue_ids(&mut s, p, 1);
    s.tick();
    assert_eq!(s.net().players[p].fb_resends - before, 1);
    // (a rise in each of the next ticks, all inside the gap)
    for level in 2..=4 {
        queue_ids(&mut s, p, level);
        s.tick();
        assert_eq!(s.net().players[p].fb_level, level, "the level is in force at once");
        assert_eq!(s.net().players[p].fb_resends - before, 1, "no resend inside the gap");
    }
    for _ in 0..mc_server::ids_net::IDS_RESEND_GAP {
        s.tick();
    }
    assert_eq!(s.net().players[p].fb_resends - before, 2, "the waiting rises were resent once, after the gap");
    for _ in 0..mc_server::ids_net::IDS_RESEND_GAP {
        s.tick();
    }
    assert_eq!(s.net().players[p].fb_resends - before, 2, "nothing more without a rise");
}

/// M1: one connection takes `MAX_IDS_RISES` rises of its announced level, the rest is dropped (a client announces once or twice).
#[test]
fn a_connection_takes_only_a_few_level_rises() {
    let mut s = server();
    let p = join(&mut s, "Climber");
    for level in 1..=33 {
        queue_ids(&mut s, p, level);
    }
    s.tick();
    let max = u32::from(mc_server::ids_net::MAX_IDS_RISES);
    assert_eq!(s.net().players[p].fb_rises, mc_server::ids_net::MAX_IDS_RISES);
    assert_eq!(s.net().players[p].fb_announced, Some(max));
    assert_eq!(s.net().players[p].fb_level, max);
    // a client that announces once (the normal case) is unaffected
    let q = join(&mut s, "Normal");
    queue_ids(&mut s, q, 33);
    s.tick();
    assert_eq!(s.net().players[q].fb_level, 33);
}

/// S1: REGISTER is capped per connection without `server-hardening` too.
#[test]
fn register_is_capped_without_hardening() {
    let mut s = server();
    let p = join(&mut s, "Registrar");
    for _ in 0..100 {
        queue_channel(&mut s, p, "REGISTER", b"MCRS|Skin".to_vec());
    }
    s.tick();
    assert_eq!(s.net().players[p].register_count, mc_server::hardening::MAX_REGISTERS_ALWAYS);
}

/// S1: the always-on gap is shorter than the hardened one, and never zero.
#[test]
fn the_always_on_gap_is_a_fraction_of_the_hardened_one() {
    use mc_server::hardening::{gap, ART_ACTION_GAP, DEEP_TOGGLE_GAP, VOICE_GAP, VOX_EDIT_GAP};
    for strict in [VOX_EDIT_GAP, VOICE_GAP, DEEP_TOGGLE_GAP, ART_ACTION_GAP] {
        assert_eq!(gap(true, strict), strict);
        assert!(gap(false, strict) >= 2 && gap(false, strict) <= strict, "{strict}");
    }
}
