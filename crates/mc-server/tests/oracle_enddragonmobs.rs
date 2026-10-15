//! Differential test (D22x): the ender dragon hurting mobs (`enddragonmobs`: ScenarioEnddragonmobs). A dozen mobs on the End
//! platform, the dragon put on top of them every 8 ticks: `damageMobs` takes 10 health from each living entity in reach
//! (`DamageSource.mob(dragon)`, through every kind's `takeDamage` chain). Every packet, the player's state and the entities
//! and Randoms of both worlds match the original's (oracle/golden/worldenddragonmobs.golden).

mod common;
use common::end::{player_of, run_end};
use mc_core::entity::Entity;

#[test]
fn enddragonmobs_matches_oracle() {
    let mut in_end = 0;
    let mut hurt = false;
    let total = run_end(
        "worldenddragonmobs.golden",
        160,
        &mut |_run, _t| {},
        &mut |run, _t| {
            if player_of(run).base.dimension == 1 {
                in_end += 1;
            }
            run.server.with_end(|w| {
                if w.entity_map.values().any(|e| matches!(e, Entity::PathMob(m) if m.living.damaged_time > 0 && m.living.dragon.is_none())) {
                    hurt = true;
                }
            });
        },
    );
    assert!(in_end > 100, "the player spent {in_end} ticks in the End");
    assert!(hurt, "no mob was ever hurt");
    eprintln!("enddragonmobs: {total} packets in 160 ticks identical ({in_end} ticks in the End)");
}
