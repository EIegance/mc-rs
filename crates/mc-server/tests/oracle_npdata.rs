//! Differential test (NP5, enchantment / potion / map data; oracle/golden/worldnpdata.golden, ScenarioNpdata): nine filled maps
//! whose `map_N.dat` have other sizes than 128 x 128 (or fail to read half way), potions with `CustomPotionEffects` (named in the
//! anvil, drunk, thrown, dispensed), enchanted flint and steels in dispensers (Unbreaking), and a player under Strength and
//! Weakness hitting a boat and a minecart (the attack damage attribute with the operations 0 and 2). A second player (joined at
//! 40) watches. Both connections, every entity's state, the first player's state and save data match the original's.

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

/// Replays the probe's dispenser set-ups of tick `t` (as `oracle_dispense`) and the map files it wrote (`npmap i:tick i:id x:root`:
/// what `SavedDataStorage.load` + `SavedMapData.readNbt` make of them, inserted when the probe wrote the file).
fn replay(run: &mut Run, t: i32) {
    let recs: Vec<_> = run.records.iter().filter(|r| matches!(r.op.as_str(), "dfill" | "dmeta" | "ditem" | "npmap") && r.v(0).i() == t).cloned().collect();
    for r in recs {
        match r.op.as_str() {
            "dfill" => {
                for x in r.v(1).i()..=r.v(4).i() {
                    for y in r.v(2).i()..=r.v(5).i() {
                        for z in r.v(3).i()..=r.v(6).i() {
                            set_block_at(run, t, x, y, z, r.v(7).i(), r.v(8).i(), r.v(9).i());
                        }
                    }
                }
            }
            "dmeta" => {
                let (x, y, z, m, f) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i());
                run.server.world_edit_at(t, |w| {
                    w.set_block_metadata(x, y, z, m, f);
                });
            }
            "ditem" => {
                let (x, y, z, slot) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i());
                let c = mc_core::nbt::read(r.bytes(5)).expect("a compound").compound;
                let st = mc_core::chunk::read_item_stack_pub(&c).expect("a stack").expect("a registered item");
                run.server.world_edit_at(t, |w| w.dispenser_set_item(x, y, z, slot, st));
            }
            _ => {
                let id = r.v(1).i();
                let root = mc_core::nbt::read(r.bytes(2)).expect("a compound").compound;
                let data = root.get_compound("data").expect("the data compound");
                let m = mc_core::world::MapData::from_nbt(data).expect("a map");
                run.server.world.maps.insert(id, m);
            }
        }
    }
    // the dispensers' own Randoms, pinned at the stage (`circpin i:x i:y i:z l:seed`, no tick)
    if t == 2 {
        for r in run.records.iter().filter(|r| r.op == "circpin") {
            run.server.world.pin_dispenser_random(r.v(0).i(), r.v(1).i(), r.v(2).i(), r.v(3).l());
        }
    }
}

#[test]
fn npdata_matches_oracle() {
    let hooks = d164::Hooks {
        before: Box::new(|run, t| {
            // setTimeOfDay(15000) before the first tick
            if t == 1 {
                run.server.world.day_time = 15000;
            }
            replay(run, t);
        }),
        after: Box::new(|_, _| {}),
    };
    d164::run_scenario("worldnpdata.golden", 480, "npdata", hooks);
}
