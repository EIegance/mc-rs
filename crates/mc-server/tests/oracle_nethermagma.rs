//! Differential test (D158): magma cubes in the Nether. After the portal journey a size 4, a size 2 and a size 1 magma cube
//! jump at the player (`SlimeEntity.aiTick` with `MagmaCubeEntity`'s four times longer jump delay, its taller jump, its
//! sounds), hit him when they touch him (damage size + 2), and die under his sword, the big ones splitting into magma cubes
//! and dropping magma cream. Every packet the player is sent, his state, and the entities of both worlds match the original's
//! (oracle/golden/worldnethermagma.golden, ScenarioNethermagma).

mod common;
use common::nether::run_nether;
use mc_core::entity::{Entity, MobKind};

#[test]
fn nethermagma_matches_oracle() {
    let mut max_cubes = 0usize;
    let (total, in_nether) = run_nether("worldnethermagma.golden", 440, &["built", "found"], &mut |run, _t| {
        run.server.with_nether(|w| {
            let n = w.entity_map.values().filter(|e| matches!(e, Entity::PathMob(m) if m.kind == MobKind::MagmaCube)).count();
            max_cubes = max_cubes.max(n);
        });
    });
    assert!(max_cubes > 3, "the cubes split ({max_cubes} at most)");
    eprintln!("nethermagma: {total} packets in 440 ticks identical ({in_nether} ticks in the Nether, {max_cubes} cubes at most)");
}
