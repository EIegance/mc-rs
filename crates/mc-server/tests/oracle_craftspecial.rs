//! Differential test (S1 crash sweep): the special crafting recipes (`craftspecial`: ScenarioCraftspecial). The probe fills the
//! crafting grid of the player's own menu and of a crafting table (`gridset` / `gridclear`) and the client clicks the result
//! (click, shift-click, hotbar key, drop): dyed leather armour, firework stars, faded stars and rockets, map copies and map
//! zoom (a chain from scale 0 to 4, a map without data, a shift-clicked zoom that makes the data twice). Both connections, every
//! entity's state, the first player's state and save data and the save data of every map match the original's
//! (oracle/golden/worldcraftspecial.golden).

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

use mc_core::entity::Entity;
use mc_core::menu::Menu;

#[test]
fn craftspecial_match_oracle() {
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
            if t == 259 {
                let recorded: Vec<i32> = run.records.iter().filter(|r| r.op == "mapnbt").map(|r| r.v(0).i()).collect();
                let ours: Vec<i32> = run.server.world.maps.keys().copied().collect();
                assert_eq!(ours, recorded, "the maps that exist");
                for r in run.records.iter().filter(|r| r.op == "mapnbt").cloned().collect::<Vec<_>>() {
                    let id = r.v(0).i();
                    let m = &run.server.world.maps[&id];
                    let have = mc_core::nbt::write_ref(&mc_jvm::JString::from(""), &m.to_nbt()).expect("encodes");
                    assert!(have == r.bytes(1), "the save data of map_{id} differs");
                }
            }
        }),
        after: Box::new(|_, _| {}),
    };
    d164::run_scenario("worldcraftspecial.golden", 260, "craftspecial", hooks);
}
