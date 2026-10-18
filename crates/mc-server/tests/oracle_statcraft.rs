//! Differential test (A1, the statistics and achievements the server sends: packet 200): `statcraft` (ScenarioStatcraft,
//! oracle/golden/worldstatcraft.golden). The probe dumps every statistic the server may send (`Stats.ALL` without the local
//! ones) and the ids of the four per-id arrays (mined / crafted / used / broken) at tick 1; the port's tables match them.
//! Then a survival player crafts through the menus (a table in the 2x2 grid; a pickaxe, a furnace, a hoe, bread, a cake with its
//! empty buckets, a stone pickaxe, a sword, an enchanting table, a bookshelf and 24 sticks in a crafting table's grid) and takes
//! smelted iron ingots (shift-click) and cooked fish (click) out of a furnace: the crafted-item statistics and the achievements
//! sent, the experience orbs, both connections, every entity's state and the player's save data match the original's.

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

use mc_server::interact::{broken_stat, mined_stat, used_stat};
use mc_server::menu_net::crafted_stat;

/// The tables of the port against the probe's dump: the set of statistics that are sent, and every array's (index, id) pairs.
fn check_tables(run: &Run) {
    let set = run.records.iter().find(|r| r.op == "statset").expect("the statset record");
    let n = set.v(0).i() as usize;
    // (mergeBlockStats removes a merged statistic from Stats.ALL but the arrays keep it: lava's, 11 -> 11)
    let mut want: Vec<i32> = (0..n).map(|k| set.v(1 + k).i()).collect();
    type StatFn = fn(i32) -> Option<i32>;
    let arrays: [(&str, StatFn, i32); 4] = [("mined", mined_stat, 256), ("crafted", crafted_stat, 32000), ("used", used_stat, 32000), ("broken", broken_stat, 32000)];
    let mut have: Vec<i32> = (2020..=2025).chain((1..=26).map(|a| 5242880 + a)).collect();
    for (a, (name, f, len)) in arrays.iter().enumerate() {
        let r = run.records.iter().find(|r| r.op == "statarr" && r.v(0).i() == a as i32).expect("a statarr record");
        let m = r.v(1).i() as usize;
        let want_pairs: Vec<(i32, i32)> = (0..m).map(|k| (r.v(2 + 2 * k).i(), r.v(3 + 2 * k).i())).collect();
        let have_pairs: Vec<(i32, i32)> = (0..*len).filter_map(|i| f(i).map(|s| (i, s))).collect();
        assert_eq!(have_pairs, want_pairs, "the {name} statistics per id (Stats array, after mergeBlockStats)");
        have.extend(have_pairs.iter().map(|p| p.1));
        want.extend(want_pairs.iter().map(|p| p.1));
    }
    have.sort_unstable();
    have.dedup();
    want.sort_unstable();
    want.dedup();
    assert_eq!(have, want, "the statistics the server may send (Stats.ALL without the local ones)");
}

#[test]
fn statcraft_matches_oracle() {
    let before = Box::new(|run: &mut common::Run, t: i32| {
        if t == 1 {
            check_tables(run);
        }
        // the smelted stack the probe put into a furnace's output slot (`cset i:tick i:x i:y i:z i:slot i:id i:count i:damage i:0`)
        for r in run.records.iter().filter(|r| r.op == "cset" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (x, y, z, slot) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i() as usize);
            match run.server.world.get_block_entity(x, y, z) {
                Some(mc_core::block_entity::BlockEntity::Furnace(f)) => f.inventory[slot] = Some(mc_core::item::ItemStack::new(r.v(5).i(), r.v(6).i(), r.v(7).i())),
                other => panic!("not a furnace: {other:?}"),
            }
        }
    });
    let hooks = d164::Hooks { before, after: Box::new(|_, _| {}) };
    d164::run_scenario("worldstatcraft.golden", 320, "statcraft", hooks);
}
