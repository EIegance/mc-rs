//! Differential test (NP3, the damage matrix, mobs against mobs; oracle/golden/worldnpdmg2.golden, ScenarioNpdmg2): sixteen sealed pens,
//! each with two mobs that meet through their own AI - an iron golem and a skeleton, a creeper, a spider, a cave spider, a witch, a zombie
//! pigman, a silverfish, a blaze, a slime, a magma cube, an enderman, a skeleton with a bow and a wither; a snow golem and a blaze, a
//! zombie and a skeleton. The packets of both players and every entity's state match the original's.

mod common;
mod stage;

use mc_core::entity::Entity;

#[test]
fn npdmg2_matches_oracle() {
    let (mut most, mut fewest) = (0usize, usize::MAX);
    stage::run_stage("worldnpdmg2.golden", 300, "npdmg2", |run, t| {
        if t >= 12 {
            let n = run.server.world.entity_map.values().filter(|e| matches!(e, Entity::PathMob(m) if !m.base.removed)).count();
            most = most.max(n);
            fewest = fewest.min(n);
        }
    });
    eprintln!("npdmg2: {most} mobs at most, {fewest} at least");
    assert!(most >= 28, "the pens' mobs (32 made)");
    assert!(fewest < most, "nothing died");
}
