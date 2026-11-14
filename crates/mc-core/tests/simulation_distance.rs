//! The extension `simulation-distance` (D1): the chunk radius around a player whose chunks get random ticks
//! (`World.purgeTickingChunks`, vanilla's literal 7) and, one more, the natural spawner's square (`NaturalSpawner.tick`, the
//! literal 8: the same square plus its edge ring). The default is vanilla (7 / 8).

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::world::{ChunkSource, World, SIMULATION_DISTANCE_RANGE, VANILLA_SIMULATION_DISTANCE};

fn world(simulation_distance: Option<i32>) -> World {
    let mut w = World::new(true);
    w.source = Some(Box::new(ChunkSource::new(3, WorldGeneratorType::Default, false)));
    if let Some(n) = simulation_distance {
        w.simulation_distance = n;
    }
    w
}

fn square(cx: i32, cz: i32, r: i32) -> std::collections::BTreeSet<(i32, i32)> {
    (cx - r..=cx + r).flat_map(|x| (cz - r..=cz + r).map(move |z| (x, z))).collect()
}

fn ticking(w: &World) -> std::collections::BTreeSet<(i32, i32)> {
    let v = w.ticking_chunk_order();
    let set: std::collections::BTreeSet<_> = v.iter().copied().collect();
    assert_eq!(v.len(), set.len(), "every ticking chunk once");
    set
}

fn spawn_chunks(w: &World) -> usize {
    w.mem_counts().iter().find(|(k, _)| *k == "spawn_chunks").expect("counted").1
}

#[test]
fn the_default_is_vanilla_7() {
    assert_eq!(VANILLA_SIMULATION_DISTANCE, 7);
    assert_eq!(World::new(true).simulation_distance, 7);
    assert_eq!(*SIMULATION_DISTANCE_RANGE.start(), 1);
}

#[test]
fn a_changed_value_changes_the_ticking_and_spawning_squares() {
    // the player stands in chunk (0, 0) (block 8, 8); one tick of the sandbox builds both sets
    for n in [1, 2, 4] {
        let mut w = world(Some(n));
        w.tick_sandbox(vec![(8.0, 64.0, 8.0)]);
        assert_eq!(ticking(&w), square(0, 0, n), "simulation-distance {n}: random ticks in {} x {} chunks", 2 * n + 1, 2 * n + 1);
        // the spawner: the ticking square plus its edge ring
        let side = 2 * (n + 1) + 1;
        assert_eq!(spawn_chunks(&w), (side * side) as usize, "simulation-distance {n}: spawner chunks");
        let inner = 2 * n + 1;
        assert_eq!(w.spawner_chunk_counts(), ((inner * inner) as usize, (side * side - inner * inner) as usize), "simulation-distance {n}: spawn spots in the ticking square, only the ring marked");
    }
}

#[test]
fn the_squares_follow_the_player_and_union_over_players() {
    let mut w = world(Some(2));
    // (-20, 40) is chunk (-2, 2); (200, 5) is chunk (12, 0)
    w.tick_sandbox(vec![(-20.0, 64.0, 40.0), (200.0, 64.0, 5.0)]);
    let want: std::collections::BTreeSet<_> = square(-2, 2, 2).union(&square(12, 0, 2)).copied().collect();
    assert_eq!(ticking(&w), want);
    assert_eq!(spawn_chunks(&w), 2 * 49, "two disjoint 7 x 7 spawner squares");
}

#[test]
fn the_vanilla_value_ticks_the_15_x_15_square() {
    let mut w = world(None);
    w.tick_sandbox(vec![(8.0, 64.0, 8.0)]);
    assert_eq!(ticking(&w), square(0, 0, 7));
    assert_eq!(ticking(&w).len(), 225, "vanilla: 15 x 15 chunks");
    assert_eq!(spawn_chunks(&w), 17 * 17, "vanilla: 17 x 17 chunks, the outer ring only marked");
    assert_eq!(w.spawner_chunk_counts(), (225, 64), "vanilla: 15 x 15 chunks get spawn spots, the 64-chunk ring is only marked");
}

#[test]
fn an_explicit_7_is_the_default() {
    let (mut a, mut b) = (world(None), world(Some(7)));
    for _ in 0..2 {
        a.tick_sandbox(vec![(8.0, 64.0, 8.0)]);
        b.tick_sandbox(vec![(8.0, 64.0, 8.0)]);
        assert_eq!(a.ticking_chunk_order(), b.ticking_chunk_order());
    }
    assert_eq!(a.entity_order.len(), b.entity_order.len());
}

/// The host sets the view distance as `held_view`: a radius that reaches past the chunks the players hold would generate chunks that no
/// holder keeps (and that never unload), so ticks and spawns stay inside the held area. A view of 8 or more leaves vanilla's 7 / 8 as is.
#[test]
fn the_squares_stay_inside_the_held_view() {
    for view in 3..=10 {
        let mut w = world(None);
        w.held_view = Some(view);
        w.tick_sandbox(vec![(8.0, 64.0, 8.0)]);
        // (the spawner's set is the squares of vanilla's radius 8 = the ticking radius 7 plus the edge ring: at a small view the inner part is the held
        // area and the edge ring one more, which spawns nothing and loads nothing)
        let (tick_r, spawn_r) = (view.min(7), (view + 1).min(8));
        assert_eq!(ticking(&w), square(0, 0, tick_r), "view {view}: random ticks");
        assert_eq!(spawn_chunks(&w), ((2 * spawn_r + 1) * (2 * spawn_r + 1)) as usize, "view {view}: spawner chunks");
        // (the edge ring, view + 1, is where a spawn pack that starts in the last inner chunk may walk into, as in vanilla; nothing is made past it)
        for (cx, cz) in [(view + 2, 0), (0, -view - 2), (view + 2, view + 2)] {
            assert!(!w.has_chunk(cx, cz), "view {view}: chunk {cx},{cz} past the held area was generated");
        }
    }
}

/// `tick-limit-to-view` off (no `held_view`): vanilla's radii 7 / 8 hold whatever the view distance is; limited (`Some(view)`) the square shrinks
/// to the view at a small one.
#[test]
fn without_a_held_view_the_square_is_vanillas_radius() {
    let mut w = world(None);
    assert_eq!(w.held_view, None);
    w.tick_sandbox(vec![(8.0, 64.0, 8.0)]);
    assert_eq!(ticking(&w), square(0, 0, 7));
    assert_eq!(spawn_chunks(&w), 17 * 17);
    let mut limited = world(None);
    limited.held_view = Some(3);
    limited.tick_sandbox(vec![(8.0, 64.0, 8.0)]);
    assert_eq!(ticking(&limited), square(0, 0, 3));
    assert!(ticking(&limited).len() < ticking(&w).len());
}

#[test]
fn a_view_of_8_or_more_changes_nothing() {
    let (mut a, mut b) = (world(None), world(None));
    b.held_view = Some(8);
    for _ in 0..2 {
        a.tick_sandbox(vec![(8.0, 64.0, 8.0)]);
        b.tick_sandbox(vec![(8.0, 64.0, 8.0)]);
        assert_eq!(a.ticking_chunk_order(), b.ticking_chunk_order());
    }
    assert_eq!(spawn_chunks(&a), spawn_chunks(&b));
    assert_eq!(a.entity_order.len(), b.entity_order.len());
}
