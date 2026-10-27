//! WG-D3: the pathfinder over a tall world. Two cells 256 rows apart are two nodes (`node_hash` only keeps `y & 0xFF`), a platform at y 300
//! or -60 is walked like the same platform at y 44, and the path stays on its row.
use super::*;
use crate::chunk::Chunk;

#[test]
fn a_tall_world_search_finds_the_same_path_on_platforms_256_apart() {
    let mut w = World::new(true);
    w.set_bounds(mc_worldgen_config::WorldBounds::TALL);
    for cx in -6..=8 {
        for cz in -6..=6 {
            w.insert_chunk(Chunk::empty(cx, cz));
        }
    }
    for x in 0..20 {
        for z in 0..12 {
            for floor in [43, 299, -61] {
                w.set_block_with_metadata(x, floor, z, 1, 0, 2);
            }
        }
    }
    // a wall across the platforms (a detour of the same shape on each)
    for floor in [43, 299, -61] {
        for z in 0..9 {
            for dy in 1..=3 {
                w.set_block_with_metadata(10, floor + dy, z, 1, 0, 2);
            }
        }
    }
    let mut lengths = Vec::new();
    for feet in [44, 300, -60] {
        let mut e = EntityBase::default();
        e.set_size(0.6, 1.8);
        e.set_position(2.5, feet as f64, 2.5);
        e.on_ground = true;
        let nav = Navigation::new();
        let p = w.find_path_to(&e, false, &nav, 16, feet, 2, 40.0, 3).expect("a path on the platform");
        let last = *p.nodes.last().unwrap();
        assert_eq!((last.0, last.1, last.2), (16, feet, 2), "it reaches the target on the platform at {feet}");
        assert!(p.nodes.iter().all(|n| n.1 == feet), "and stays on its row at {feet}: {:?}", p.nodes);
        lengths.push(p.length);
    }
    assert!(lengths[0] > 14 && lengths.iter().all(|&l| l == lengths[0]), "the detour is the same everywhere: {lengths:?}");
}

#[test]
fn the_node_identity_is_exact_in_an_extended_world_and_vanilla_hash_otherwise() {
    assert_ne!(Search::key(true, 5, 300, 7), Search::key(true, 5, 44, 7));
    assert_ne!(Search::key(true, 5, -60, 7), Search::key(true, 5, 196, 7));
    assert_eq!(Search::key(false, 5, 300, 7), Search::key(false, 5, 44, 7), "vanilla's collision, kept for vanilla bounds");
    assert_eq!(Search::key(false, 5, 44, 7), node_hash(5, 44, 7) as i64);
    // every cell of a column is its own key
    let keys: std::collections::HashSet<i64> = (-128..512).map(|y| Search::key(true, -3, y, 9)).collect();
    assert_eq!(keys.len(), 640);
}
