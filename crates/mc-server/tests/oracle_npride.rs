//! Differential test (NP4, item / vehicle / rider arms; oracle/golden/worldnpride.golden, ScenarioNpride): mobs riding a horse or a
//! pig in ten sealed pens. A cow and a zombie on a wild horse are bucked off by the bond goal (the temper is only rolled for a
//! player), a tame saddled horse is steered by a zombie's, a cow's and a skeleton's own inputs, a horse and a pig that fall 13
//! blocks hurt their rider as well (the chicken on the horse dies of it). The packets and every entity's state match the original's.

mod common;
mod stage;

use mc_core::entity::{Entity, MobKind};

#[test]
fn npride_matches_oracle() {
    let (mut thrown, mut rider_ticks, mut rider_hurt) = (0, 0, 0);
    let mut had_rider: std::collections::HashMap<i32, bool> = std::collections::HashMap::new();
    let mut hp: std::collections::HashMap<i32, f32> = std::collections::HashMap::new();
    stage::run_stage("worldnpride.golden", 330, "npride", |run, _t| {
        let w = &run.server.world;
        for e in w.entity_map.values() {
            if let Entity::PathMob(m) = e {
                let nid = m.base.network_id;
                if m.kind == MobKind::Horse {
                    let has = m.base.rider.is_some();
                    if had_rider.insert(nid, has) == Some(true) && !has {
                        thrown += 1;
                    }
                    if has {
                        rider_ticks += 1;
                    }
                } else if m.base.vehicle.is_some() {
                    if let Some(h) = hp.insert(nid, m.living.health) {
                        if m.living.health < h {
                            rider_hurt += 1;
                        }
                    }
                }
            }
        }
    });
    eprintln!("npride: {thrown} riders off a horse, {rider_ticks} horse-ticks with a rider, {rider_hurt} riders hurt");
    assert!(thrown >= 1, "no horse ever lost its rider");
    assert!(rider_hurt >= 1, "no rider was hurt");
}
