//! Differential test (D165): every dispenser behaviour of 1.6.4 (`dispense`: ScenarioDispense). Two rows of dispensers
//! pulsed by a redstone block (arrows, eggs, snowballs, experience bottles, splash and drinkable potions, spawn eggs, fire
//! charges, fireworks, buckets, boats, minecarts, flint and steel, bone meal, dyes, TNT, plain items, armour onto the
//! standing player). A second player (joined at 40) watches. Both connections, every entity's state, the first player's
//! state and save data match the original's (oracle/golden/worlddispense.golden).

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

/// Replays the probe's block sets, facings, dispenser stocks and pins of tick `t`, in file order.
pub fn replay_dispensers(run: &mut Run, t: i32) {
    let recs: Vec<_> = run
        .records
        .iter()
        .filter(|r| matches!(r.op.as_str(), "dfill" | "dmeta" | "ditem") && r.v(0).i() == t)
        .cloned()
        .collect();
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
            _ => unreachable!(),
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
fn dispense_matches_oracle() {
    let hooks = d164::Hooks {
        before: Box::new(|run, t| {
            if t == 1 {
                for r in run.records.iter().filter(|r| r.op == "horsehash") {
                    run.server.net().jump_hashes.insert(r.v(0).i(), r.v(1).i());
                }
            }
            replay_dispensers(run, t);
        }),
        after: Box::new(|_, _| {}),
    };
    d164::run_scenario("worlddispense.golden", 360, "dispense", hooks);
}
