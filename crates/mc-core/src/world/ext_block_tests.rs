//! Every block of ours (an id above 1.6.4's own: the backports, CUSTOM-ART's Easel and Disc Lathe, whatever joins them) x metadata 0..15 through the
//! entry points the world asks of a block - ray tracing, collision, bounds, mining speed, drops, neighbour updates, ticks, events, signals, use,
//! block entities, explosions - must never reach a "not ported" panic (build 0.6.32: the Easel crashed the client in `explosion.rs`' ray trace).

use super::*;
use crate::chunk::Chunk;
use crate::entity::{Aabb, PlayerEntity};
use std::panic::{catch_unwind, AssertUnwindSafe};

fn plateau() -> (World, PlayerEntity) {
    let mut w = World::new(true);
    let mut blocks = vec![0u8; 16 * 16 * 256];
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
    w.spawn_point = (8, 63, 8);
    let mut p = w.new_server_player("t", (3, 64, 3), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, 3.5, 64.0, 3.5, 0.0, 0.0);
    p.spawn_protection_ticks = 0;
    (w, p)
}

/// The ids of this game's own blocks: every registered block above 1.6.4's last one.
fn extension_ids() -> Vec<i32> {
    ((block::MAX_VANILLA_BLOCK_ID + 1)..4096).filter(|&id| block::registered(id).is_some()).collect()
}

#[test]
fn our_blocks_are_registered_and_none_is_vanilla_numbered() {
    let ids = extension_ids();
    for id in [200, 201, 202, 203, 204, 205, 232, 233] {
        assert!(ids.contains(&id), "block {id} is registered");
    }
    assert!(block::is_extension_block(232) && !block::is_extension_block(173));
}

#[test]
fn no_block_of_ours_reaches_a_not_ported_panic() {
    walk(&extension_ids());
}

/// F2: a block id this build does not register (a newer build's) is the placeholder; no entry point panics on it either.
#[test]
fn no_unknown_block_reaches_a_panic() {
    let ids: Vec<i32> = [241, 250, 255, 256, 300, 1000, 3000, 4095].into_iter().filter(|&id| block::registered(id).is_none()).collect();
    assert!(ids.len() >= 6);
    walk(&ids);
}

fn walk(ids: &[i32]) {
    let mut failed: Vec<String> = Vec::new();
    for &id in ids {
        let class = block::by_id(id).unwrap().class;
        for meta in 0..16 {
            let r = catch_unwind(AssertUnwindSafe(|| {
                let (mut w, mut p) = plateau();
                let (x, y, z) = (8, 64, 8);
                w.set_block_with_metadata(x, y, z, id, meta, 2);
                // ray tracing from the six directions (also with liquids), the hit chip and the selection bounds
                for (dx, dy, dz) in [(1.0, 0.0, 0.0), (-1.0, 0.0, 0.0), (0.0, 1.0, 0.0), (0.0, -1.0, 0.0), (0.0, 0.0, 1.0), (0.0, 0.0, -1.0)] {
                    let c = (x as f64 + 0.5, y as f64 + 0.5, z as f64 + 0.5);
                    let from = (c.0 + dx * 3.0, c.1 + dy * 3.0, c.2 + dz * 3.0);
                    w.ray_trace(from, c);
                    w.ray_trace_full(from, c, true, false);
                    w.ray_trace_ext(from, c, true);
                }
                w.hit_chip_bounds(x, y, z);
                // collision and bounds
                w.collision_shape(id, x, y, z);
                w.get_block_collisions(&Aabb::new(7.0, 63.5, 7.0, 10.0, 66.0, 10.0));
                w.get_block_collisions(&Aabb::new(x as f64, y as f64, z as f64, x as f64 + 1.0, y as f64 + 1.0, z as f64 + 1.0));
                // mining speed, drops and breaking
                w.player_mining_speed(&p, x, y, z);
                w.player_mining_speed_of(&p, id);
                w.client_player_mining_speed(&p, x, y, z);
                w.drop_items(x, y, z, id, meta);
                // neighbour updates, placement rules, ticks, events, signals, block entities
                w.neighbor_changed(x, y, z, 1);
                w.neighbor_changed(x, y, z, id);
                w.update_neighbors(x, y, z, id);
                w.update_neighbors_except(x, y, z, id, 1);
                let _ = crate::block_logic::can_survive(&mut w, id, x, y, z);
                let _ = crate::block_logic::can_be_placed(&mut w, id, x, y, z);
                w.tick_block(id, x, y, z, None);
                w.schedule_tick(x, y, z, id, 1, 0);
                w.do_scheduled_ticks(false);
                w.add_block_event(x, y, z, id, 1, 0);
                w.do_block_events();
                for dir in 0..6 {
                    w.get_signal(x, y, z, dir);
                    w.get_direct_signal(x, y, z, dir);
                }
                w.get_block_entity(x, y, z);
                w.use_block(x, y, z);
                if w.block_use_needs_player(x, y, z) {
                    w.block_use(x, y, z, 1, 0.0, Some(&mut p));
                } else {
                    w.block_use(x, y, z, 1, 0.0, None);
                }
                // a whole world tick around it, and an explosion next to it (the rays cross the block), then breaking it
                w.set_block_with_metadata(x, y, z, id, meta, 2);
                w.tick_server();
                w.explode(None, x as f64 + 3.5, y as f64 + 0.5, z as f64 + 0.5, 4.0);
                w.set_block_with_metadata(x, y, z, id, meta, 2);
                w.break_block(x, y, z);
                w.set_block_with_metadata(x, y, z, id, meta, 2);
                w.set_block_with_metadata(x, y, z, 0, 0, 3);
            }));
            if r.is_err() {
                failed.push(format!("{id}:{meta} ({class})"));
                // one failure per id is enough to name it
                break;
            }
        }
    }
    assert!(failed.is_empty(), "these blocks of ours panic in a world entry point: {failed:?}");
}
