//! Differential test (D158): ghasts in the Nether. Two ghasts, then a third, float about in a glass-shelled room, find the
//! player, charge (the world events at 10 and 20) and shoot large fireballs at him; the first two hit him (the fireball's damage
//! and its explosion), the others he hits back along his look vector, which kills the ghast they reach whatever its health;
//! the dead ghasts drop gunpowder and tears. Every packet the player is sent, his state, and the entities of both worlds match
//! the original's (oracle/golden/worldnetherghast.golden, ScenarioNetherghast).

mod common;
use common::nether::run_nether;
use mc_core::entity::{Entity, MobKind};

#[test]
fn netherghast_matches_oracle() {
    let mut max_ghasts = 0usize;
    let mut fireballs = 0usize;
    let mut seen = std::collections::HashSet::new();
    let (total, in_nether) = run_nether("worldnetherghast.golden", 440, &["built", "found"], &mut |run, _t| {
        run.server.with_nether(|w| {
            let n = w.entity_map.values().filter(|e| matches!(e, Entity::PathMob(m) if m.kind == MobKind::Ghast)).count();
            max_ghasts = max_ghasts.max(n);
            for e in w.entity_map.values() {
                if matches!(e, Entity::Fireball(_)) && seen.insert(e.base().network_id) {
                    fireballs += 1;
                }
            }
        });
    });
    assert!(max_ghasts >= 2 && fireballs >= 4, "{max_ghasts} ghasts, {fireballs} fireballs");
    eprintln!("netherghast: {total} packets in 440 ticks identical ({in_nether} ticks in the Nether, {max_ghasts} ghasts at most, {fireballs} fireballs)");
}
