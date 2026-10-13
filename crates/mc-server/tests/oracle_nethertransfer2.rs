//! Differential test (D158): mobs through a nether portal the other way. A pig and a chicken made in the Nether portal change
//! dimension in the tick after they touched it - into the overworld, where the `PortalForcer` looks for the lit portal over
//! 17 x 17 chunks around the position times eight, the old object is added where its chunk is loaded, placed, a copy from its NBT
//! stays. The entities of both worlds, the Nether's list of additions and every packet the player is sent match the original's
//! (oracle/golden/worldnethertransfer2.golden, ScenarioNethertransfer2).

mod common;
use common::nether::run_nether;
use mc_core::entity::{Entity, MobKind};

#[test]
fn nethertransfer2_matches_oracle() {
    let mut pig_in_overworld = false;
    let mut chicken_in_overworld = false;
    let (total, in_nether) = run_nether("worldnethertransfer2.golden", 300, &["built", "found"], &mut |run, _t| {
        for e in run.server.world.entity_map.values() {
            if let Entity::PathMob(m) = e {
                pig_in_overworld |= m.kind == MobKind::Pig && !m.base.removed;
                chicken_in_overworld |= m.kind == MobKind::Chicken && !m.base.removed;
            }
        }
    });
    assert!(pig_in_overworld && chicken_in_overworld, "pig {pig_in_overworld}, chicken {chicken_in_overworld}");
    eprintln!("nethertransfer2: {total} packets in 300 ticks identical ({in_nether} ticks in the Nether)");
}
