//! Differential test (NP3b, oracle/golden/worldnpwither.golden, ScenarioNpwither): an idle wither alone in a 5 x 5 x 8 chamber for
//! 400 ticks. Its wander target is the best of ten random positions by `getPathfindingFavor`, which for the wither (a `MonsterEntity`)
//! is `0.5F - brightness`, not an animal's; the wander (first at tick 135) and every packet match the original's.

mod common;
mod stage;

use mc_core::entity::{Entity, MobKind};

#[test]
fn npwither_matches_oracle() {
    let mut moved = false;
    let mut start: Option<(f64, f64, f64)> = None;
    stage::run_stage("worldnpwither.golden", 400, "npwither", |run, t| {
        for e in run.server.world.entity_map.values() {
            if let Entity::PathMob(m) = e {
                if m.kind == MobKind::Wither && !m.base.removed {
                    let p = (m.base.x, m.base.y, m.base.z);
                    let s = *start.get_or_insert(p);
                    if (p.0 - s.0).abs() > 0.5 || (p.2 - s.2).abs() > 0.5 {
                        moved = true;
                    }
                }
            }
        }
        if t == 400 {
            assert!(moved, "the idle wither wandered");
            eprintln!("npwither: 400 ticks identical, the wither wandered");
        }
    });
}
