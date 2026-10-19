//! `World::is_area_loaded*` answers from a memo (SERVER_PERF SP2): repeated asks must follow every change of the loaded
//! set (inserted chunks, removed chunks, `assume_loaded`), and the y early returns stay as they were.

use mc_core::chunk::Chunk;
use mc_core::world::World;

#[test]
fn memo_follows_the_loaded_set() {
    let mut w = World::new(true);
    // the box around block (8, 64, 8) with range 17 covers chunks -1..=1 on both axes (9 chunks)
    let ask = |w: &World| w.is_area_loaded(8, 64, 8, 17);
    for round in 0..2 {
        assert!(!ask(&w), "nothing loaded, ask {round}");
    }
    for cx in -1..=1 {
        for cz in -1..=1 {
            assert!(!ask(&w), "chunk {cx},{cz} still missing");
            assert!(!ask(&w), "chunk {cx},{cz} still missing (memo)");
            w.insert_chunk(Chunk::empty(cx, cz));
        }
    }
    assert!(ask(&w));
    assert!(ask(&w), "memo hit");
    // a smaller range and a different centre are their own entries
    assert!(w.is_area_loaded(0, 64, 0, 2));
    assert!(!w.is_area_loaded(8, 64, 8, 33));
    // a removed chunk makes the memoised `true` false at once
    assert!(w.remove_chunk(1, 1));
    assert!(!ask(&w), "removed chunk");
    assert!(!ask(&w), "removed chunk (memo)");
    // an assumed-loaded chunk (no data) counts as loaded and invalidates the memoised `false`
    w.assume_loaded(1, 1);
    assert!(ask(&w), "assumed chunk");
    assert!(ask(&w), "assumed chunk (memo)");
    // far from the rest: only the chunks of the box itself count (x and z separately)
    w.insert_chunk(Chunk::empty(3, 0));
    w.insert_chunk(Chunk::empty(0, 3));
    assert!(w.is_area_loaded_box(48, 64, 0, 48, 64, 0));
    assert!(w.is_area_loaded_box(0, 64, 48, 0, 64, 48));
    assert!(!w.is_area_loaded_box(48, 64, 48, 48, 64, 48));
    // the y early returns: a box entirely above 255 or below 0 is never loaded, one touching the world is
    assert!(!w.is_area_loaded_box(0, 256, 0, 15, 300, 15));
    assert!(!w.is_area_loaded_box(0, -20, 0, 15, -1, 15));
    assert!(w.is_area_loaded_box(0, -20, 0, 15, 0, 15));
    assert!(w.is_area_loaded_box(0, 255, 0, 15, 300, 15));
}
