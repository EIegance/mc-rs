//! A held map paints a window of about 128 blocks around the player, which reaches past a small view distance (3..8 chunks): it used to
//! panic over an unloaded chunk. Vanilla `FilledMapItem.update` calls `world.getChunk(x, z)` (loads or generates it) and skips an empty chunk.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::chunk::Chunk;
use mc_core::item::ItemStack;
use mc_core::world::{ChunkSource, World};

fn held_map_world(with_source: bool) -> (World, mc_core::entity::PlayerEntity) {
    let mut w = World::new(true);
    w.log_changes = false;
    if with_source {
        w.source = Some(Box::new(ChunkSource::new(3, WorldGeneratorType::Default, false)));
    }
    // (the player's own chunk and its neighbours: the body takes its place near the spawn)
    for cx in -1..=1 {
        for cz in -1..=1 {
            w.insert_chunk(Chunk::empty(cx, cz));
        }
    }
    let mut p = w.new_server_player("t", (0, 64, 0), 0, 0);
    p.inventory.items[0] = Some(ItemStack::new(358, 1, 0));
    (w, p)
}

/// The view distances 3..8 all leave chunks of the paint window unloaded around the player: each tick of the held map paints one column in
/// sixteen, 16 ticks the whole window.
#[test]
fn a_held_map_over_unloaded_chunks_loads_them_like_vanilla() {
    for view in 3..=8 {
        let (mut w, mut p) = held_map_world(true);
        // only the chunks of the view are loaded
        for cx in -view..=view {
            for cz in -view..=view {
                w.load_chunk(cx, cz);
            }
        }
        for _ in 0..16 {
            w.map_item_tick(&mut p, 0, true);
        }
        // (the window covers the blocks -120..=120: the chunks -8..=7)
        if view <= 7 {
            assert!(w.has_chunk(-view - 1, 0), "view {view}: the window reaches past the view and loads the chunk");
        }
    }
}

#[test]
fn a_held_map_in_a_world_without_a_chunk_source_skips_missing_chunks() {
    let (mut w, mut p) = held_map_world(false);
    for _ in 0..16 {
        w.map_item_tick(&mut p, 0, true);
    }
    assert!(!w.has_chunk(5, 0), "nothing was loaded");
    assert!(w.has_chunk(0, 0));
}
