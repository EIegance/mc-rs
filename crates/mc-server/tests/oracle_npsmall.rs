//! Differential test (NP2): the menu and spawn guards a client can reach (oracle/golden/worldnpsmall.golden, ScenarioNpsmall).
//! A menu click on the player's own inventory (window 0) and on an open chest (window 1): the base `onButtonClick` is false,
//! the listeners update. A hopper minecart right-clicked while the chest is open: window 2 replaces the chest without closing
//! it; a chest minecart right-clicked then (window 3) closes that window first. A spider's spawn egg used with the world Random's `nextInt(100)` pinned to 0 (the jockey: a skeleton added, then riding
//! the spider, which is added after it) and pinned to 1 (no jockey). Every packet and every entity's state match the original's.

mod common;
mod stage;

use mc_core::item::ItemStack;
use stage::player_mut;

#[test]
fn npsmall_matches_oracle() {
    stage::run_stage("worldnpsmall.golden", 30, "npsmall", |run, t| {
        // the scenario's changes before tick t + 1 (recorded at their tick: the hooks run after tick t)
        let next = t + 1;
        // the windows the port has open: the chest (window 1) from tick 6, replaced by the hopper cart's (window 2) at tick 12
        if t == 7 {
            assert_eq!(run.server.net().players[run.idx].open_id, 1, "the chest's window is open");
        }
        if t == 13 {
            assert_eq!(run.server.net().players[run.idx].open_id, 2, "the hopper cart's window replaces the chest's");
        }
        if t == 18 {
            assert_eq!(run.server.net().players[run.idx].open_id, 3, "the chest cart's window replaces the hopper's");
        }
        if t == 30 {
            eprintln!("npsmall: {} golden records in 30 ticks identical (menu clicks at 4 and 8, carts at 10 and 16, jockey at 20)", run.records.len());
        }
        for r in run.records.iter().filter(|r| r.op == "give" && r.v(0).i() == next).cloned().collect::<Vec<_>>() {
            player_mut(run).inventory.items[r.v(1).i() as usize] = Some(ItemStack::new(r.v(2).i(), r.v(3).i(), r.v(4).i()));
        }
        for r in run.records.iter().filter(|r| r.op == "wpin" && r.v(0).i() == next).cloned().collect::<Vec<_>>() {
            run.server.world.random.pin_next_int(r.v(1).i(), r.v(2).i());
        }
    });
}
