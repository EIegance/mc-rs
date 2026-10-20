//! Differential test (NP6, T10b; oracle/golden/worldnpmob2.golden, ScenarioNpmob2): clicks in the horse menu that opens over a dead chested
//! donkey (`die` clears the chest flag and keeps the 17 slots: the menu has 2 slots over an inventory of 17). A saddle goes from the hotbar to
//! the saddle slot and back, all in the tick of the right-click (the next tick's player update shuts the menu: the donkey is dead); the menu
//! works on the donkey's inventory (the first 2 slots) after every click, and the 36 player slots follow the 2 horse slots whatever the
//! inventory holds. The packets and every entity's state match the original's.

mod common;
mod stage;

use mc_core::entity::Entity;

#[test]
fn npmob2_matches_oracle() {
    let mut menu_ticks = 0;
    stage::run_stage("worldnpmob2.golden", 60, "npmob2", |run, _t| {
        if let Some(Entity::Player(p)) = run.server.world.entity_map.get(&run.eid) {
            if let Some(menu) = p.open_menu.as_ref() {
                if let mc_core::menu::MenuKind::Horse(c) = &menu.kind {
                    if c.size == 17 && !c.chest {
                        menu_ticks += 1;
                    }
                }
            }
        }
    });
    eprintln!("npmob2: {menu_ticks} ticks of a horse menu over a dead chested donkey");
    assert!(menu_ticks >= 1, "the horse menu never opened over the dead donkey");
}
