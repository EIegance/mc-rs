//! BP-10 the new-block base and `bp_inverted_detector` on a server: a right-click on a daylight detector turns it into an inverted one (205) and the clients
//! are told, the switch off leaves the click to 1.6.4, and the world stamp `<world>/mcrs/backports.json` names the backport ids the world stored.

use mc_backports::{Backports, Feature};
use mc_core::biome_layer::WorldGeneratorType;
use mc_server::Server;

/// A click on `face` of the block at (x, y, z) with an empty hand.
fn use_empty(x: i32, y: i32, z: i32, face: i32) -> Vec<u8> {
    let mut b = vec![15];
    b.extend(x.to_be_bytes());
    b.push(y as u8);
    b.extend(z.to_be_bytes());
    b.push(face as u8);
    b.extend((-1i16).to_be_bytes());
    b.extend([8, 8, 8]);
    b
}

/// A survival player at (8.5, 70, 8.5) on a stone floor (y 69), on a server with `backports`.
fn stage(backports: Backports) -> (Server, usize) {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 0);
    server.net().arbitrary_attr_hashes = true;
    server.set_backports(backports);
    let idx = server.login("builder");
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
    server.tick();
    server.tick();
    (server, idx)
}

fn click(server: &mut Server, idx: usize, bytes: Vec<u8>) {
    let t = server.net().ticks + 1;
    server.queue_incoming(idx, t, bytes);
    server.tick();
}

fn place(server: &mut Server, id: i32) {
    let t = server.net().ticks + 1;
    server.world_edit_at(t, |w| {
        w.set_block_with_metadata(10, 70, 10, id, 0, 3);
    });
    server.tick();
}

#[test]
fn a_right_click_on_a_daylight_detector_inverts_it_and_the_client_is_told() {
    let (mut s, idx) = stage(Backports::none().with(Feature::InvertedDetector, true));
    place(&mut s, 151);
    s.net().players[idx].sent.clear();
    click(&mut s, idx, use_empty(10, 70, 10, 1));
    assert_eq!(s.world.get_block(10, 70, 10), 205, "inverted");
    // a block change (packet 53) went out for the cell
    assert!(s.net().players[idx].sent.iter().any(|p| p.id == 53), "the block change reached the client");
    click(&mut s, idx, use_empty(10, 70, 10, 1));
    assert_eq!(s.world.get_block(10, 70, 10), 151, "and back");
}

#[test]
fn with_the_switch_off_the_click_is_1_6_4s_and_nothing_is_stamped() {
    let (mut s, idx) = stage(Backports::none());
    place(&mut s, 151);
    click(&mut s, idx, use_empty(10, 70, 10, 1));
    assert_eq!(s.world.get_block(10, 70, 10), 151, "a normal detector does nothing");
    assert_eq!(s.bp_blocks_used(), 0, "a world with no backport block has nothing to stamp");
}

#[test]
fn the_world_stamp_names_the_backport_blocks_the_world_stored_even_with_the_switch_off() {
    let (mut s, _) = stage(Backports::none());
    // a world that has an inverted detector (it was placed while the switch was on): it keeps working with the switch off
    place(&mut s, 205);
    assert_eq!(s.world.get_block(10, 70, 10), 205);
    let used = s.bp_blocks_used();
    assert_eq!(used, 1 << 5);
    let dir = std::env::temp_dir().join(format!("mc-bp10-stamp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    assert!(mc_backports::stamp::Stamp::record(&dir, &mc_core::bp_ext::blocks::stamp_keys(used), &[]).unwrap());
    let stamp = mc_backports::stamp::Stamp::load(&dir).unwrap().expect("a stamp");
    assert_eq!(stamp.blocks.get("inverted_daylight_detector"), Some(&205));
    assert!(stamp.check().is_clean());
    std::fs::remove_dir_all(&dir).unwrap();
}
