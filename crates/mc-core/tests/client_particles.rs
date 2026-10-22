//! Particle source audit (docs/decisions/pending/particle-source-audit.md): the particles a client's own world makes where vanilla's code runs on
//! the client too - the sparks of redstone ore (`RedstoneOreBlock.interact` from `startMining` / `use` / `onSteppedOn`), the portal trail of a dragon
//! egg (`DragonEggBlock.tryTeleport` with `isMultiplayer`) - and that a server's world, which has no listener that shows them, still draws what
//! they draw.

use mc_core::chunk::Chunk;
use mc_core::world::World;

const STONE: i32 = 1;

/// A client world with a stone floor up to y 63.
fn world(client: bool) -> World {
    let mut w = World::new(true);
    w.log_changes = false;
    w.empty_for_missing = true;
    w.is_multiplayer = client;
    w.item_random = Some(mc_jvm::JavaRandom::new(7));
    let mut blocks = vec![0u8; 16 * 16 * 128];
    for bx in 0..16 {
        for bz in 0..16 {
            for y in 0..64 {
                blocks[bx << 11 | bz << 7 | y] = STONE as u8;
            }
        }
    }
    for cx in -3..=3 {
        for cz in -3..=3 {
            w.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
        }
    }
    w
}

/// `RedstoneOreBlock.addParticles` on a lone ore block: each of the six faces gets a `reddust` at a random point, moved to the face's plane when
/// nothing solid lies against it, and made when the point is outside the cell on x or z, over its top, or (the original compares y with 0, not
/// with the cell) never under it: the bottom face's point stays inside the cell, so five of six are shown.
#[test]
fn a_client_touching_redstone_ore_sparks_on_five_faces_and_lights_it() {
    let mut w = world(true);
    w.set_block_with_metadata(8, 64, 8, 73, 0, 3);
    w.client_block_touched(8, 64, 8);
    assert_eq!(w.get_block(8, 64, 8), 74, "unlit ore lights (`interact`: setBlock(LIT_REDSTONE_ORE))");
    let sparks = std::mem::take(&mut w.client_particles);
    assert_eq!(sparks.len(), 5, "{sparks:?}");
    assert!(sparks.iter().all(|p| p.name == "reddust" && p.vel == (0.0, 0.0, 0.0)));
    // the faces in order: top (y + 1.0625), then z + 1.0625, z - 0.0625, x + 1.0625, x - 0.0625; the bottom's (y - 0.0625) is not shown
    let at = |i: usize| sparks[i].pos;
    assert_eq!(at(0).1, 65.0 + 0.0625);
    assert_eq!(at(1).2, 9.0 + 0.0625);
    assert_eq!(at(2).2, 8.0 - 0.0625);
    assert_eq!(at(3).0, 9.0 + 0.0625);
    assert_eq!(at(4).0, 8.0 - 0.0625);
    // (the other two coordinates are `cell + nextFloat()`)
    assert!((8.0..9.0).contains(&at(0).0) && (8.0..9.0).contains(&at(0).2));
    // a lit ore sparks again and stays lit; a stone block next to it does nothing
    w.client_block_touched(8, 64, 8);
    assert_eq!(w.get_block(8, 64, 8), 74);
    assert_eq!(w.client_particles.len(), 5);
    w.client_particles.clear();
    w.client_block_touched(8, 63, 8);
    assert!(w.client_particles.is_empty());
}

/// A face with a solid block against it keeps its point inside the cell, and the point is not shown.
#[test]
fn ore_spark_faces_with_a_solid_neighbour_are_not_shown() {
    let mut w = world(true);
    w.set_block_with_metadata(8, 64, 8, 74, 0, 3);
    for (dx, dy, dz) in [(0, 1, 0), (1, 0, 0), (-1, 0, 0), (0, 0, 1)] {
        w.set_block_with_metadata(8 + dx, 64 + dy, 8 + dz, STONE, 0, 3);
    }
    w.client_block_touched(8, 64, 8);
    let sparks = std::mem::take(&mut w.client_particles);
    // only the z - 0.0625 face is open (the bottom's is the original's blind one)
    assert_eq!(sparks.len(), 1, "{sparks:?}");
    assert_eq!(sparks[0].pos.2, 8.0 - 0.0625);
}

/// The server's world makes the same draws (`world.random`: three floats per face) and shows nothing: the stream continues the same way.
#[test]
fn a_server_world_draws_the_ore_sparks_and_shows_none() {
    let mut client = world(true);
    let mut server = world(false);
    for w in [&mut client, &mut server] {
        w.set_block_with_metadata(8, 64, 8, 73, 0, 3);
        w.client_block_touched(8, 64, 8);
    }
    assert_eq!(server.get_block(8, 64, 8), 74);
    assert!(server.client_particles.is_empty() && server.remote_particles.is_empty());
    assert_eq!(client.client_particles.len(), 5);
    assert_eq!(client.random.next_long(), server.random.next_long(), "the same 18 floats were drawn");
}

/// `DragonEggBlock.tryTeleport` on a client (`isMultiplayer`): the egg stays, 128 `portal` particles trail from the new place to it; the draws
/// of the search (1000 tries of three int pairs) come first, then per particle a double, three floats and three doubles.
#[test]
fn a_client_touching_a_dragon_egg_shows_its_portal_trail_and_moves_nothing() {
    let mut w = world(true);
    w.set_block_with_metadata(8, 64, 8, 122, 0, 3);
    w.client_block_touched(8, 64, 8);
    assert_eq!(w.get_block(8, 64, 8), 122, "the server moves it");
    let trail = std::mem::take(&mut w.client_particles);
    assert_eq!(trail.len(), 128);
    assert!(trail.iter().all(|p| p.name == "portal"));
    // (a velocity is `(nextFloat - 0.5F) * 0.2F`: within 0.1)
    assert!(trail.iter().all(|p| p.vel.0.abs() <= 0.1 && p.vel.1.abs() <= 0.1 && p.vel.2.abs() <= 0.1));
    // the line runs between the egg's cell and a free cell within 16 / 8 / 16 blocks of it
    assert!(trail.iter().all(|p| (p.pos.0 - 8.5).abs() < 16.5 && (p.pos.1 - 64.0).abs() < 8.5 && (p.pos.2 - 8.5).abs() < 16.5));
    // the server's world moves the egg and shows nothing
    let mut s = world(false);
    s.set_block_with_metadata(8, 64, 8, 122, 0, 3);
    s.client_block_touched(8, 64, 8);
    assert_eq!(s.get_block(8, 64, 8), 0, "the egg went");
    assert!(s.client_particles.is_empty());
}
