//! Differential test: the carrot on a stick (`carrotrod`: ScenarioCarrotrod), the one recipe made with `setCopyNbt()`: the tag of the
//! last grid stack that has one is copied onto the result (the rod's enchantment, name and RepairCost, a renamed carrot's, both tagged,
//! an empty tag), taken by click, shift-click, hotbar key and drop, from the player's own 2 x 2 grid and a crafting table. Both
//! connections and every entity's state match the original's (oracle/golden/worldcarrotrod.golden).

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

use mc_core::entity::Entity;
use mc_core::menu::Menu;

#[test]
fn carrotrod_match_oracle() {
    let hooks = d164::Hooks {
        before: Box::new(|run: &mut Run, t: i32| {
            let ops: Vec<_> = run.records.iter().filter(|r| matches!(r.op.as_str(), "gridset" | "gridclear") && r.v(0).i() == t).cloned().collect();
            let eid = run.eid;
            for r in ops {
                let slot = r.v(1).i() as usize;
                let stack = if r.op == "gridset" {
                    let c = mc_core::nbt::read(r.bytes(2)).expect("a compound").compound;
                    mc_core::chunk::read_item_stack_pub(&c).expect("a stack")
                } else {
                    None
                };
                run.server.world_edit_at(t, |w| {
                    let Some(Entity::Player(mut p)) = w.entity_map.remove(&eid) else { panic!("the player") };
                    {
                        let creative = p.abilities.creative_mode;
                        let menu = match p.open_menu.as_mut() {
                            Some(m) => m,
                            None => &mut p.menu,
                        };
                        let mut m = Menu { inv: &mut p.inventory, menu, creative, events: Vec::new(), world: Some(&mut *w) };
                        m.set_item(slot, stack);
                    }
                    w.entity_map.insert(eid, Entity::Player(p));
                });
            }
        }),
        after: Box::new(|_, _| {}),
    };
    d164::run_scenario("worldcarrotrod.golden", 140, "carrotrod", hooks);
}
