//! INTERACT-AUDIT (2026-10-24, `rent_*` cases): every vanilla entity's own `Random` is `new Random()`, seeded from the clock. The oracle numbers them
//! (`entity_randoms` counts from 0, pinned); a live world (`seed_unpinned`) must not: with the count at 0 every session's cows walked the same way
//! from the same chunk load, and a click matrix that waits for a mob to stand under the crosshair never saw it do so.

use mc_core::world::World;

#[test]
fn a_live_world_starts_the_entity_random_count_at_a_clock_value() {
    let pinned = World::new(true);
    assert_eq!(pinned.entity_randoms, 0, "the oracle's count starts at 0");
    let (mut a, mut b) = (World::new(true), World::new(true));
    a.seed_unpinned(1_000_000_007);
    b.seed_unpinned(2_000_000_011);
    assert_ne!(a.entity_randoms, 0);
    assert_ne!(a.entity_randoms, b.entity_randoms);
}
