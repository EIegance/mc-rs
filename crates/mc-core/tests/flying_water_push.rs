//! `World.applyLiquidDrag` (1.6.4) pushes an entity only `if (flow.length() > 0.0 && entity.hasLiquidCollision())`, and
//! `PlayerEntity.hasLiquidCollision()` is `!abilities.flying`: flowing water does not push a flying player (the client's own body
//! included), and does push a walking one. (The original's server shows no push on its players in either state in the probe
//! `flywater`; the client's body has no golden, the source is the oracle.)

use mc_core::chunk::Chunk;
use mc_core::entity::PlayerEntity;
use mc_core::world::World;

/// A one-cell shaft at (8, 64..66, 8): stone around, falling water (metadata 8) in it: the flow vector is (0, -6, 0) normalized.
fn shaft() -> World {
    let mut w = World::new(true);
    w.log_changes = false;
    w.insert_chunk(Chunk::empty(0, 0));
    for x in 7..=9 {
        for z in 7..=9 {
            for y in 64..=67 {
                if x != 8 || z != 8 {
                    w.set_block_with_metadata(x, y, z, 1, 0, 2);
                }
            }
            w.set_block_with_metadata(x, 68, z, 1, 0, 2);
        }
    }
    w.set_block_with_metadata(8, 67, 8, 9, 0, 2);
    for y in 64..=66 {
        w.set_block_with_metadata(8, y, 8, 8, 8, 2);
    }
    w
}

fn body(w: &mut World, flying: bool) -> PlayerEntity {
    let mut p = w.new_server_player("t", (8, 64, 8), 0, 0);
    p.base.eye_height = 1.62;
    p.base.set_position(8.5, 64.0, 8.5);
    p.spawn_protection_ticks = 0;
    p.abilities.flying = flying;
    p
}

#[test]
fn a_walking_player_is_pushed_by_falling_water() {
    let mut w = shaft();
    let mut p = body(&mut w, false);
    w.player_check_fall(&mut p, 0.0, true);
    assert!(
        (p.base.velocity_y + 0.014).abs() < 1e-9,
        "vy = {} in_water {} blocks {} {} {} shape {:?} y {}",
        p.base.velocity_y,
        p.living.in_water,
        w.get_block(8, 64, 8),
        w.get_block(8, 65, 8),
        w.get_block(7, 64, 8),
        p.base.shape,
        p.base.y
    );
}

#[test]
fn a_flying_player_is_not() {
    let mut w = shaft();
    let mut p = body(&mut w, true);
    w.player_check_fall(&mut p, 0.0, true);
    assert_eq!(p.base.velocity_y, 0.0);
    assert_eq!((p.base.velocity_x, p.base.velocity_z), (0.0, 0.0));
}
