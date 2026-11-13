//! Differential test (parity read audit): a filled map without `map_N` data is made around the world spawn with scale 3
//! (`FilledMapItem.getSavedMapData`: `centerX = Math.round((float)spawnX / 1024) * 1024`, `centerZ = Math.round(spawnZ / 1024) * 1024`,
//! an int division for Z that truncates toward zero) (oracle/golden/worldmapspawn.golden, ScenarioMapspawn: spawn z 700, then -700).
//! The packets of both connections, every entity's state and the save data of both maps match the original's.

mod common;
mod stage;

use common::Ticks;

#[test]
fn mapspawn_matches_oracle() {
    stage::run_stage("worldmapspawn.golden", 100, "mapspawn", |run, t| {
        // the records of the next tick are applied now: the probe does them between ticks
        let next = t + 1;
        let recs: Vec<_> = run.records.at_tick(next).filter(|r| r.op == "wspawn").cloned().collect();
        for r in recs {
            run.server.world.spawn_point = (r.v(1).i(), r.v(2).i(), r.v(3).i());
        }
        if t == 89 {
            for r in run.records.iter().filter(|r| r.op == "mapnbt").cloned().collect::<Vec<_>>() {
                let id = r.v(0).i();
                let m = run.server.world.maps.get(&id).unwrap_or_else(|| panic!("map_{id} does not exist"));
                let ours = mc_core::nbt::write_ref(&mc_jvm::JString::from(""), &m.to_nbt()).expect("encodes");
                assert!(ours == r.bytes(1), "the save data of map_{id} differs");
            }
        }
    });
}
