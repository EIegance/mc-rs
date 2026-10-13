//! Differential test (D158): blazes in the Nether. Two blazes hover and shoot bursts of small fireballs at the player (they set
//! him on fire and light the air beside the block they hit), strafe in the old AI's `stoppedMoving` mode, and die under his
//! snowballs (3 damage each) and sword, dropping blaze rods. Every packet the player is sent, his state, and the entities of
//! both worlds match the original's (oracle/golden/worldnetherblaze.golden, ScenarioNetherblaze).

mod common;
use common::nether::run_nether;
use mc_core::entity::{Entity, MobKind};

#[test]
fn netherblaze_matches_oracle() {
    let mut fireballs = 0usize;
    let mut seen = std::collections::HashSet::new();
    let (total, in_nether) = run_nether("worldnetherblaze.golden", 440, &["built", "found"], &mut |run, _t| {
        run.server.with_nether(|w| {
            for e in w.entity_map.values() {
                if matches!(e, Entity::Fireball(f) if f.small) && seen.insert(e.base().network_id) {
                    fireballs += 1;
                }
            }
            let _ = w.entity_map.values().filter(|e| matches!(e, Entity::PathMob(m) if m.kind == MobKind::Blaze)).count();
        });
    });
    assert!(fireballs >= 6, "{fireballs} small fireballs");
    eprintln!("netherblaze: {total} packets in 440 ticks identical ({in_nether} ticks in the Nether, {fireballs} small fireballs)");
}
