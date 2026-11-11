//! DEEP-AUDIT-2 fix 2: a player who gets into a bed below y 0 (or above y 255) is seen lying down by the other players that have our protocol
//! (`UseBedV2` to the trackers; the vanilla packet's y is a byte and cannot carry the row). A watcher without it gets nothing, as before; a bed in
//! the core band still sends the vanilla packet 17 to the watchers.

use mc_core::entity::Entity;
use mc_net::proto2::WorldBounds;
use mc_server::host::{Host, HostConfig};
use std::path::PathBuf;

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-deepsleep-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn ids(host: &mut Host, player: usize) -> Vec<u8> {
    host.server.net().players[player].sent.iter().map(|s| s.id).collect()
}

/// Two players next to each other at row `y` (alice sleeps, bob watches); `bob_v2`: whether bob negotiated our protocol. Returns the packet ids
/// bob was sent by the sleep.
fn bob_sees(y: i32, bob_v2: bool) -> Vec<u8> {
    let dir = Temp::new(&format!("{y}-{bob_v2}"));
    let cfg = HostConfig {
        seed: 4242,
        generate_structures: false,
        worldgen: Some("vanilla".to_string()),
        worldgen_bounds: Some(WorldBounds::TALL),
        content_packs: false,
        ..HostConfig::integrated(dir.0.join("world"), "deepsleep", 0, 0, dir.0.clone())
    };
    let mut host = Host::open(cfg, |_, _| {}).expect("the world opens");
    host.server.net().net_mode = false;
    host.server.net().arbitrary_attr_hashes = true;
    host.server.world.spawn_animals = false;
    host.server.world.do_mob_spawning = false;
    let alice = host.server.login("alice");
    let bob = host.server.login("bob");
    for _ in 0..3 {
        host.server.tick();
    }
    host.server.with_net(|net, world| {
        let spawn = world.spawn_point;
        world.ambient_darkness = 4;
        for (i, v2) in [(alice, true), (bob, bob_v2)] {
            if v2 {
                net.players[i].v2.registered = true;
                // (`told` too: the window pass drops `active` when the bounds it told differ from the world's)
                net.players[i].v2.told = WorldBounds::TALL;
                net.players[i].v2.active = Some(WorldBounds::TALL);
            }
            let eid = net.players[i].eid;
            if let Some(Entity::Player(p)) = world.entity_map.get_mut(&eid) {
                let (x, z) = (spawn.0 as f64 + 0.5, spawn.2 as f64 + 0.5);
                mc_core::world::World::update_position_and_angles(&mut p.base, &mut p.living, x, y as f64, z, 0.0, 0.0);
            }
            world.sync_player_pos(eid, (spawn.0 as f64 + 0.5, y as f64, spawn.2 as f64 + 0.5));
        }
    });
    host.server.tick();
    let before = host.server.net().players[bob].sent.len();
    host.server.with_net(|net, world| {
        let eid = net.players[alice].eid;
        // (the night: the server's tick works the darkness out again, so it is set here, right before)
        world.ambient_darkness = 4;
        let mut p = match world.entity_map.remove(&eid) {
            Some(Entity::Player(p)) => p,
            _ => panic!("alice is in the world"),
        };
        let (x, z) = (p.base.x.floor() as i32, p.base.z.floor() as i32);
        world.player_try_sleep(&mut p, x, y, z);
        assert!(p.living.sleeping, "alice is asleep");
        world.entity_map.insert(eid, Entity::Player(p));
    });
    host.server.tick();
    let after = ids(&mut host, bob);
    after[before.min(after.len())..].to_vec()
}

#[test]
fn a_bed_in_the_deep_is_seen_by_a_watcher_with_our_protocol() {
    for y in [-20, 300] {
        let got = bob_sees(y, true);
        assert!(got.contains(&246), "row {y}: bob gets UseBedV2, got {got:?}");
        assert!(!got.contains(&17), "row {y}: and not the vanilla packet, got {got:?}");
    }
}

#[test]
fn a_watcher_without_our_protocol_gets_nothing_for_a_bed_outside_the_core_band() {
    let got = bob_sees(-20, false);
    assert!(!got.contains(&246) && !got.contains(&17), "got {got:?}");
}

#[test]
fn a_bed_in_the_core_band_is_the_vanilla_packet() {
    let got = bob_sees(70, true);
    assert!(got.contains(&17) && !got.contains(&246), "got {got:?}");
}
