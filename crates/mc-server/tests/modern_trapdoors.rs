//! The extension `modern-trapdoors` (not vanilla, off by default): a trapdoor placed against the top face of a block is a bottom-half one, against
//! the bottom face a top-half one, the hinge on the far side from the player; any face works and no support is needed. A click on a side keeps vanilla's rule
//! (the half from the hit height). With the option off every click is vanilla's: the top face refuses, a lost support drops the trapdoor.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::Entity;
use mc_server::Server;

/// A click on `face` of the block at (x, y, z) with the trapdoor in hand (`PlayerUse`: the cursor in sixteenths).
fn use_packet(x: i32, y: i32, z: i32, face: i32, cursor_y: u8) -> Vec<u8> {
    let mut b = vec![15];
    b.extend(x.to_be_bytes());
    b.push(y as u8);
    b.extend(z.to_be_bytes());
    b.push(face as u8);
    b.extend(96i16.to_be_bytes());
    b.push(1);
    b.extend(0i16.to_be_bytes());
    b.extend((-1i16).to_be_bytes());
    b.extend([8, cursor_y, 8]);
    b
}

fn slot_packet() -> Vec<u8> {
    let mut b = vec![107];
    b.extend(36i16.to_be_bytes());
    b.extend(96i16.to_be_bytes());
    b.push(64);
    b.extend(0i16.to_be_bytes());
    b.extend((-1i16).to_be_bytes());
    b
}

/// A creative player holding trapdoors, standing at (8.5, 70, 8.5) on a stone floor (y 69) with air around, looking along `yaw`.
fn stage(modern: bool, yaw: f32) -> (Server, usize) {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 0);
    server.net().arbitrary_attr_hashes = true;
    server.set_modern_trapdoors(modern);
    let idx = server.login("builder");
    for _ in 0..3 {
        server.tick();
    }
    let t = server.net().ticks + 1;
    server.world_edit_at(t, |w| {
        for x in 0..16 {
            for z in 0..16 {
                for y in 60..80 {
                    w.set_block_with_metadata(x, y, z, if y < 70 { 1 } else { 0 }, 0, 3);
                }
            }
        }
    });
    let t = server.net().ticks + 1;
    server.teleport_player_at(idx, t, 8.5, 70.0, 8.5, yaw, 0.0);
    server.net().players[idx].teleported = true;
    let t = server.net().ticks + 1;
    server.set_game_mode_at(idx, t, 1);
    let t = server.net().ticks + 1;
    server.queue_incoming(idx, t, slot_packet());
    server.tick();
    server.tick();
    (server, idx)
}

fn click(server: &mut Server, idx: usize, x: i32, y: i32, z: i32, face: i32, cursor_y: u8) {
    let t = server.net().ticks + 1;
    server.queue_incoming(idx, t, use_packet(x, y, z, face, cursor_y));
    server.tick();
}

fn at(server: &mut Server, x: i32, y: i32, z: i32) -> (i32, i32) {
    (server.world.get_block(x, y, z), server.world.get_block_metadata(x, y, z))
}

fn put(server: &mut Server, x: i32, y: i32, z: i32, id: i32) {
    let t = server.net().ticks + 1;
    server.world_edit_at(t, |w| {
        w.set_block_with_metadata(x, y, z, id, 0, 3);
    });
}

#[test]
fn the_top_face_gives_a_bottom_half_trapdoor_hinged_on_the_far_side() {
    // yaw 0 looks along +z: the hinge at z+1 (direction bits 0); 90 looks along -x (x-1, bits 3), 180 along -z (z-1, bits 1), 270 along +x (x+1, bits 2)
    for (yaw, dir) in [(0.0, 0), (90.0, 3), (180.0, 1), (270.0, 2)] {
        let (mut s, idx) = stage(true, yaw);
        click(&mut s, idx, 10, 69, 10, 1, 8);
        assert_eq!(at(&mut s, 10, 70, 10), (96, dir), "yaw {yaw}: bottom half, hinge on the far side");
    }
}

#[test]
fn the_bottom_face_gives_a_top_half_trapdoor_hinged_on_the_far_side() {
    // the same far-side hinge with bit 3 set: 8 looking along +z, 11 along -x, 9 along -z, 10 along +x
    for (yaw, meta) in [(0.0, 8), (90.0, 11), (180.0, 9), (270.0, 10)] {
        let (mut s, idx) = stage(true, yaw);
        put(&mut s, 10, 73, 10, 1);
        click(&mut s, idx, 10, 73, 10, 0, 8);
        assert_eq!(at(&mut s, 10, 72, 10), (96, meta), "yaw {yaw}: top half (bit 3), hinge on the far side");
    }
}

/// Puts the cells around the clicked stone (x 8..=12, y 69..=71, z 8..=12) back to the stage's: the stone floor at 69, air above.
fn reset_ring(server: &mut Server) {
    let t = server.net().ticks + 1;
    server.world_edit_at(t, |w| {
        for x in 8..=12 {
            for y in 69..=71 {
                for z in 8..=12 {
                    w.set_block_with_metadata(x, y, z, if y < 70 { 1 } else { 0 }, 0, 3);
                }
            }
        }
    });
    server.tick();
}

/// The cells of the ring after one wall click on a fresh ring of `s`.
fn wall_click_ring(s: &mut Server, idx: usize, face: i32, cursor_y: u8) -> Vec<(i32, i32)> {
    reset_ring(s);
    put(s, 10, 70, 10, 1);
    click(s, idx, 10, 70, 10, face, cursor_y);
    let mut cells = Vec::new();
    for x in 8..=12 {
        for y in 69..=71 {
            for z in 8..=12 {
                cells.push(at(s, x, y, z));
            }
        }
    }
    cells
}

#[test]
fn a_wall_click_places_the_same_trapdoor_as_vanilla_for_every_side_and_look() {
    // side faces 2..5 keep vanilla's placement (the cell and the half from the hit height): the modern ring around the clicked stone matches the off ring.
    // One staged world per (look, option) serves all eight clicks (the ring is reset between them): a stage costs seconds, 64 of them timed out under load.
    for yaw in [0.0, 90.0, 180.0, 270.0] {
        let (mut modern, mi) = stage(true, yaw);
        let (mut vanilla, vi) = stage(false, yaw);
        for face in 2..=5 {
            for cursor_y in [2u8, 13] {
                let on = wall_click_ring(&mut modern, mi, face, cursor_y);
                let off = wall_click_ring(&mut vanilla, vi, face, cursor_y);
                assert!(on.iter().any(|&(id, _)| id == 96), "yaw {yaw} face {face}: a trapdoor is placed");
                assert_eq!(on, off, "yaw {yaw} face {face} cursor {cursor_y}: modern matches vanilla on a side");
            }
        }
    }
}

#[test]
fn a_side_click_keeps_vanillas_half_from_the_hit_height() {
    let (mut s, idx) = stage(true, 0.0);
    put(&mut s, 10, 70, 10, 1);
    put(&mut s, 12, 70, 10, 1);
    // the west face (4) of a stone: low hit, then high hit
    click(&mut s, idx, 10, 70, 10, 4, 2);
    assert_eq!(at(&mut s, 9, 70, 10), (96, 2), "the hinge on the stone's side, lower half");
    click(&mut s, idx, 12, 70, 10, 4, 13);
    assert_eq!(at(&mut s, 11, 70, 10), (96, 2 | 8), "upper half");
}

#[test]
fn it_needs_no_support_and_stays_when_the_block_behind_goes() {
    let (mut s, idx) = stage(true, 0.0);
    put(&mut s, 10, 70, 10, 1);
    click(&mut s, idx, 10, 70, 10, 4, 2);
    assert_eq!(at(&mut s, 9, 70, 10), (96, 2));
    put(&mut s, 10, 70, 10, 0);
    s.tick();
    assert_eq!(at(&mut s, 9, 70, 10), (96, 2), "no support is needed");
    // a fence is no support in vanilla, and a floor click needs only the block clicked
    put(&mut s, 12, 70, 12, 85);
    click(&mut s, idx, 12, 70, 12, 1, 8);
    assert_eq!(at(&mut s, 12, 71, 12).0, 96, "a trapdoor on top of a fence");
}

#[test]
fn off_is_vanilla_the_top_face_refuses_and_a_lost_support_drops_it() {
    let (mut s, idx) = stage(false, 0.0);
    click(&mut s, idx, 10, 69, 10, 1, 8);
    assert_eq!(at(&mut s, 10, 70, 10).0, 0, "vanilla: no trapdoor on a top face");
    put(&mut s, 10, 70, 10, 1);
    click(&mut s, idx, 10, 70, 10, 4, 2);
    assert_eq!(at(&mut s, 9, 70, 10), (96, 2));
    put(&mut s, 10, 70, 10, 0);
    s.tick();
    assert_eq!(at(&mut s, 9, 70, 10).0, 0, "vanilla: the trapdoor pops off");
    assert!(s.world.entity_map.values().any(|e| matches!(e, Entity::Item(i) if i.stack.id == 96)), "and drops as an item");
}
