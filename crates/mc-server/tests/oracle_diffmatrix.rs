//! Differential test (S2): one script at difficulty easy, normal, peaceful and hard in turn (oracle/golden/worlddiffmatrix.golden,
//! ScenarioDiffmatrix): the monsters' blows and the cave spider's poison on the player, a creeper, a skeleton's arrows, the monsters of
//! peaceful, a zombie and a villager in a pen (conversion), a fire against a planks wall, the starvation (easy stops at 10, normal at 1,
//! hard kills), the natural regeneration (peaceful: every 20 ticks; once with `naturalRegeneration` off).

mod common;
mod stage;

use mc_core::entity::{Entity, MobKind};

#[test]
fn diffmatrix_matches_oracle() {
    let first = mc_golden::load("worlddiffmatrix.golden").iter().find(|r| r.op == "fill").cloned().expect("a fill");
    let (px, py, pz) = (first.v(0).i() + 8, first.v(1).i() + 1, first.v(2).i() + 4);
    // per round: [lowest health in the first 100 ticks, zombies at 99 (a converted villager makes one more), planks left of the wall at 99,
    // health at 179, health at 279, health at 399, poisoned in the first 100 ticks]
    let mut rounds = [[f32::MAX, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]; 4];
    stage::run_stage("worlddiffmatrix.golden", 1650, "diffmatrix", |run, t| {
        if t < 50 {
            return;
        }
        let (s, r) = (((t - 50) / 400) as usize, (t - 50) % 400);
        if s > 3 {
            return;
        }
        let health = stage::player_opt(run).map_or(0.0, |p| p.living.health);
        let poisoned = stage::player_opt(run).is_some_and(|p| p.living.effects.contains_key(&19));
        let w = &mut run.server.world;
        if (5..=99).contains(&r) {
            rounds[s][0] = rounds[s][0].min(health);
            rounds[s][6] += poisoned as i32 as f32;
        }
        match r {
            99 => {
                rounds[s][1] = w.entity_map.values().filter(|e| matches!(e, Entity::PathMob(m) if m.kind == MobKind::Zombie && !m.base.removed)).count() as f32;
                let mut planks = 0;
                for x in px + 3..=px + 5 {
                    for y in py..=py + 2 {
                        planks += (w.get_block(x, y, pz - 2) == 5) as i32;
                    }
                }
                rounds[s][2] = planks as f32;
            }
            179 => rounds[s][3] = health,
            279 => rounds[s][4] = health,
            399 => rounds[s][5] = health,
            _ => {}
        }
    });
    eprintln!("diffmatrix rounds [low health, zombies, planks, health 179, 279, 399, poisoned ticks]: {rounds:?}");
    // the scenario did what it says: no poison on easy and peaceful, poison on normal and hard, no zombie on peaceful (they go in their first
    // tick), the starvation stops at 10 on easy, goes on on normal and kills on hard
    assert_eq!(rounds[0][6], 0.0, "no poison on easy");
    assert!(rounds[1][6] > 0.0 && rounds[3][6] > 0.0, "poison on normal and hard");
    assert_eq!(rounds[2][1], 0.0, "no monster on peaceful");
    assert!(rounds[0][4] > 9.0 && rounds[1][4] < rounds[0][4], "starvation: easy stops at 10, normal goes on: {rounds:?}");
    assert_eq!(rounds[3][4], 0.0, "starved to death on hard");
}
