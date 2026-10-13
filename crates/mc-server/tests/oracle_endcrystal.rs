//! Differential test (D163): ender crystals. Four crystals on bedrock-capped obsidian pillars burn fire in their block; a
//! snowball thrown at one makes it explode (`EnderCrystalEntity.takeDamage`: power 6, destructive) and the blast makes the
//! next one explode inside it; a player (made invulnerable so that the blast does not kill it) punches another; the probe
//! damages the last. Every packet, the player's state and the entities of both worlds match the original's
//! (oracle/golden/worldendcrystal.golden, ScenarioEndcrystal).

mod common;
use common::end::run_end;
use mc_core::entity::Entity;

#[test]
fn endcrystal_matches_oracle() {
    let mut max_crystals = 0;
    let mut gone = 0;
    let total = run_end(
        "worldendcrystal.golden",
        160,
        &mut |_run, _t| {},
        &mut |run, _t| {
            let n = run.server.world.entity_map.values().filter(|e| matches!(e, Entity::Crystal(c) if !c.base.removed)).count();
            max_crystals = max_crystals.max(n);
            gone = 4 - n;
        },
    );
    assert_eq!(max_crystals, 4);
    assert_eq!(gone, 4, "every crystal exploded");
    eprintln!("endcrystal: {total} packets in 160 ticks identical");
}
