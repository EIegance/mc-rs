//! Packet-coverage audit (2026-10-22): `AddGlobalEntityPacket` (71). A lightning bolt of a CLIENT world (`isMultiplayer`) starts no fire,
//! strikes nothing and makes no sound (the 6-argument `World.playSound` only calls the empty listener of the client); while its stage is
//! not negative it sets `World.lightningCooldown = 2`, which flashes the sky and the light map. `Minecraft.tick` counts the cooldown down
//! before `World.tickEntities`.

use mc_core::chunk::Chunk;
use mc_core::world::{EntityEvent, World};

fn client() -> World {
    let mut w = World::new(true);
    w.log_changes = false;
    w.empty_for_missing = true;
    w.is_multiplayer = true;
    w.log_sounds = true;
    w.difficulty = 3;
    let mut blocks = vec![0u8; 16 * 16 * 128];
    for bx in 0..16 {
        for bz in 0..16 {
            for y in 0..64 {
                blocks[bx << 11 | bz << 7 | y] = 1;
            }
        }
    }
    for cx in -1..=1 {
        for cz in -1..=1 {
            w.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
        }
    }
    w
}

/// One `Minecraft.tick` of the client for the cooldown: `lightningCooldown--`, then the global entities.
fn tick(w: &mut World) {
    if w.lightning_cooldown > 0 {
        w.lightning_cooldown -= 1;
    }
    w.tick_global_entities();
}

#[test]
fn a_bolt_of_a_client_world_flashes_the_sky_and_does_nothing_else() {
    let mut w = client();
    w.client_add_lightning_bolt(77, 8.5, 64.0, 8.5);
    assert_eq!(w.global_entities.len(), 1);
    assert_eq!(w.global_entities[0].base.network_id, 77, "networkId = packet.id");
    // no fire around it at difficulty 3 (the constructor's fire is `!isMultiplayer`)
    for (dx, dy, dz) in [(0, 0, 0), (1, 0, 0), (-1, 0, 1), (0, 1, 0)] {
        assert_eq!(w.get_block(8 + dx, 64 + dy, 8 + dz), 0, "no fire at {dx} {dy} {dz}");
    }
    // stage 2 then 1 (the stage left is 1, then 0: not negative): the sky flashes, the cooldown is 2 after each tick
    for t in 0..2 {
        tick(&mut w);
        assert_eq!(w.lightning_cooldown, 2, "tick {t}: the cooldown is set to 2 while the stage is not negative");
        assert!(w.heard.iter().all(|e| !matches!(e, EntityEvent::Sound { .. })), "the bolt is silent on a client (the server's packet 62 is heard)");
    }
    // the bolt strikes again after each fire attempt (stage 1) and then removes itself: the world ends without it
    for _ in 0..200 {
        tick(&mut w);
    }
    assert!(w.global_entities.is_empty(), "the bolt removes itself when its fire attempts are used up");
    assert_eq!(w.lightning_cooldown, 0);
    for dy in 0..3 {
        assert_eq!(w.get_block(8, 64 + dy, 8), 0, "still no fire");
    }
}
