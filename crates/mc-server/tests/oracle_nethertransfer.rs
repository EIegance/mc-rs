//! Differential test (D158): non-player entities through a nether portal. An item and a pig made in the overworld portal touch
//! it in their first tick and change dimension in the next (`Entity.changeDimension`: the old object added to the Nether where its
//! chunk is loaded and announced, placed by the `PortalForcer`, a copy made from its NBT added, the old one removed on the
//! Nether's next pass), then stand in the Nether portal under the 900-tick portal cooldown. The player in the Nether is sent
//! every spawn and removal; the entities of both worlds match the original's
//! (oracle/golden/worldnethertransfer.golden, ScenarioNethertransfer).

mod common;
use common::nether::run_nether;
use mc_core::entity::{Entity, MobKind};

#[test]
fn nethertransfer_matches_oracle() {
    let mut item_in_nether = false;
    let mut pig_in_nether = false;
    let (total, in_nether) = run_nether("worldnethertransfer.golden", 330, &["built", "found", "cached", "cached"], &mut |run, _t| {
        run.server.with_nether(|w| {
            for e in w.entity_map.values() {
                match e {
                    Entity::Item(i) if !i.base.removed && i.stack.id == 4 => item_in_nether = true,
                    Entity::PathMob(m) if m.kind == MobKind::Pig && !m.base.removed => pig_in_nether = true,
                    _ => {}
                }
            }
        });
    });
    assert!(item_in_nether && pig_in_nether, "item {item_in_nether}, pig {pig_in_nether}");
    eprintln!("nethertransfer: {total} packets in 330 ticks identical ({in_nether} ticks in the Nether)");
}
