//! Differential test (NP9): an iron golem in the End walks towards the ender dragon, which it targets (it implements `Monster`), and is
//! put right under it (`np9end`: ScenarioNp9end): `EnderDragonEntity.takeDamage(source, amount)` of the body is `return false`. Every packet,
//! the player's state, and the entities and Randoms of both worlds match the original's (oracle/golden/worldnp9end.golden).

mod common;
use common::end::run_end;
use mc_core::entity::{Entity, MobKind};

#[test]
fn np9_golem_hits_the_dragon_body_matches_oracle() {
    let mut targeted = 0;
    let total = run_end("worldnp9end.golden", 120, &mut |_run, _t| {}, &mut |run, _t| {
        run.server.with_end(|w| {
            for e in w.entity_map.values() {
                if let Entity::PathMob(m) = e {
                    if m.kind == MobKind::IronGolem && m.mob.attack_target.is_some() {
                        targeted += 1;
                    }
                }
            }
        });
    });
    eprintln!("np9end: {total} packets in 120 ticks identical, the golem had a target in {targeted} ticks");
    assert!(targeted > 0, "the golem never took the dragon for its target");
}
