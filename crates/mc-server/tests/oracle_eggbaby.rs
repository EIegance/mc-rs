//! Differential test (B1): a spawn egg in hand, right-clicked on a passive mob (`PassiveEntity.interactMob`, ScenarioEggbaby,
//! oracle/golden/worldeggbaby.golden). A pig egg on a pig (two eggs: the stack down to one, then used up), a named sheep egg
//! on a sheep (a lamb named "Woolly"), a cow egg on a mooshroom (a mooshroom baby), a villager egg on a villager, a horse egg
//! on a horse (a foal, the egg used up), a cow egg named "" on a cow; a pig egg on a cow, a chicken egg on a pig and a bat
//! egg on a bat do nothing; creative keeps its three pig eggs. Both connections, every entity's state (the children's
//! Random draws, their -24000 ages and the names) and the first player's state match the original's.

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

#[test]
fn eggbaby_matches_oracle() {
    let before = Box::new(|run: &mut common::Run, t: i32| {
        // the game mode of the first player (`gamemode i:tick i:mode`)
        for r in run.records.iter().filter(|r| r.op == "gamemode" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            run.server.set_game_mode_at(run.idx, t, r.v(1).i());
        }
        // a named stack (`givenamed i:tick i:slot i:id i:count i:damage u:<UTF-16 name>`)
        for r in run.records.iter().filter(|r| r.op == "givenamed" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let name = String::from_utf16(r.units(5)).expect("a name");
            let mut st = mc_core::item::ItemStack::new(r.v(2).i(), r.v(3).i(), r.v(4).i());
            mc_core::anvil::set_name(&mut st, &name);
            let eid = run.eid;
            if let Some(mc_core::entity::Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                p.inventory.items[r.v(1).i() as usize] = Some(st);
            }
        }
    });
    let hooks = d164::Hooks { before, after: Box::new(|_, _| {}) };
    d164::run_scenario("worldeggbaby.golden", 90, "eggbaby", hooks);
}
