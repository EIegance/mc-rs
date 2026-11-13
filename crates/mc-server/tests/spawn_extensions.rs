//! The extensions of PT3 through the server's own entry points: `monster-spawn-max-light` reaches all three dimensions from `HostConfig`,
//! and `/setworldspawn` (from the console) sets the overworld's spawn, saves it in level.dat, and tells the players with packet 6.

use mc_server::host::{Host, HostConfig};
use std::path::{Path, PathBuf};

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-spawnext-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn config(dir: &Path, monster_spawn_block_light_limit: i32) -> HostConfig {
    HostConfig { monster_spawn_block_light_limit, modern_commands: true, ..HostConfig::integrated(dir.join("world"), "spawnext", 0, 0, dir.to_path_buf()) }
}

#[test]
fn the_light_cap_reaches_the_three_dimensions_and_is_vanilla_by_default() {
    let tmp = Temp::new("light");
    for (cap, want) in [(7, 7), (0, 0), (5, 5), (15, 15)] {
        let mut host = Host::open(config(&tmp.0, cap), |_, _| {}).expect("the world opens");
        assert_eq!(host.server.world.monster_spawn_block_light_limit, want);
        assert_eq!(host.server.with_net_in(-1, |_, w| w.monster_spawn_block_light_limit), want, "the Nether");
        assert_eq!(host.server.with_net_in(1, |_, w| w.monster_spawn_block_light_limit), want, "the End");
        drop(host);
        let _ = std::fs::remove_dir_all(tmp.0.join("world"));
    }
}

#[test]
fn the_mob_caps_reach_the_three_dimensions_and_are_vanilla_by_default() {
    use mc_core::world::MobCaps;
    let tmp = Temp::new("caps");
    let split = MobCaps { monster: 90, creature: 20, ambient: 0, water: 8, split_monsters: true, monster_surface: 30, monster_underground: 140, ..MobCaps::VANILLA };
    for want in [MobCaps::VANILLA, split] {
        let mut host = Host::open(HostConfig { mob_caps: want, ..config(&tmp.0, 7) }, |_, _| {}).expect("the world opens");
        assert_eq!(host.server.world.mob_caps, want);
        assert_eq!(host.server.with_net_in(-1, |_, w| w.mob_caps), want, "the Nether");
        assert_eq!(host.server.with_net_in(1, |_, w| w.mob_caps), want, "the End");
        drop(host);
        let _ = std::fs::remove_dir_all(tmp.0.join("world"));
    }
    assert_eq!(HostConfig::integrated(tmp.0.join("w"), "x", 0, 0, tmp.0.clone()).mob_caps, MobCaps::VANILLA);
}

#[test]
fn server_relight_reaches_the_three_dimensions_and_is_off_by_default() {
    let tmp = Temp::new("relight");
    for on in [false, true] {
        let mut host = Host::open(HostConfig { server_relight: on, ..config(&tmp.0, 7) }, |_, _| {}).expect("the world opens");
        assert_eq!(host.server.world.server_relight, on);
        assert_eq!(host.server.with_net_in(-1, |_, w| w.server_relight), on, "the Nether");
        assert_eq!(host.server.with_net_in(1, |_, w| w.server_relight), on, "the End");
        drop(host);
        let _ = std::fs::remove_dir_all(tmp.0.join("world"));
    }
    assert!(!mc_core::world::World::new(true).server_relight && !HostConfig::integrated(tmp.0.join("w"), "x", 0, 0, tmp.0.clone()).server_relight);
}

#[test]
fn setworldspawn_from_the_console_sets_saves_and_tells_the_players() {
    let tmp = Temp::new("spawn");
    let mut host = Host::open(config(&tmp.0, 7), |_, _| {}).expect("the world opens");
    // the packets are logged (not sent to a transport): the player's `sent` list is what the client would get
    host.server.net().net_mode = false;
    let idx = host.server.login("alice");
    host.server.net().players[idx].sent.clear();

    mc_server::console::run(&mut host.server, "setworldspawn 12 70 -34", 0);
    assert_eq!(host.server.world.spawn_point, (12, 70, -34));
    let sent = host.server.net().players[idx].sent.clone();
    let spawn: Vec<_> = sent.iter().filter(|s| s.id == 6).collect();
    assert_eq!(spawn.len(), 1, "one spawn-position packet (6)");
    assert_eq!(spawn[0].len, 12, "x, y, z as ints");
    if let Some(bytes) = &spawn[0].bytes {
        assert_eq!(bytes, &[0, 0, 0, 12, 0, 0, 0, 70, 255, 255, 255, 222], "the packet's bytes");
    }

    // the level data is saved with the spawn: a host opened again on the same folder has it
    host.save(false);
    drop(host);
    let host = Host::open(config(&tmp.0, 7), |_, _| {}).expect("the world opens again");
    assert_eq!(host.server.world.spawn_point, (12, 70, -34), "saved in level.dat");
    drop(host);
    let _ = std::fs::remove_dir_all(tmp.0.join("world"));
}

#[test]
fn setworldspawn_with_no_coordinates_is_the_origin_from_the_console_and_a_usage_line_otherwise() {
    let tmp = Temp::new("usage");
    let mut host = Host::open(config(&tmp.0, 7), |_, _| {}).expect("the world opens");
    let before = host.server.world.spawn_point;
    mc_server::console::run(&mut host.server, "setworldspawn 1 2", 0);
    assert_eq!(host.server.world.spawn_point, before, "a usage line changes nothing");
    mc_server::console::run(&mut host.server, "setworldspawn", 0);
    assert_eq!(host.server.world.spawn_point, (0, 0, 0), "the console's position is the origin");
}

#[test]
fn setworldspawn_reaches_every_dimension_so_the_spawner_keeps_away_from_the_new_point() {
    let tmp = Temp::new("spawn-dims");
    let mut host = Host::open(config(&tmp.0, 7), |_, _| {}).expect("the world opens");
    assert!(host.server.has_dimension(&host.server.world, -1) && host.server.has_dimension(&host.server.world, 1), "the three dimensions exist");
    mc_server::console::run(&mut host.server, "setworldspawn 12 70 -34", 0);
    assert_eq!(host.server.world.spawn_point, (12, 70, -34));
    assert_eq!(host.server.with_net_in(-1, |_, w| w.spawn_point), (12, 70, -34), "the Nether");
    assert_eq!(host.server.with_net_in(1, |_, w| w.spawn_point), (12, 70, -34), "the End");
    assert_eq!(host.server.world.dimension, 0, "the overworld is back in the slot");
}
