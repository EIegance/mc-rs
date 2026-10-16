//! Differential test (M3): spawn eggs used in the air on water while a menu is open and while an item is in use
//! (oracle/golden/worldeggmenu.golden, ScenarioEggmenu). `ServerPlayerInteractionManager.useItem` sends the player's own menu
//! (`setMenu(playerMenu)`, id 0) when no item is in use, whatever menu is open; with an item in use (a bow drawn in the same
//! tick) no menu packet goes out. The packets of both connections and every entity's state match the original's, and the
//! four cow eggs and the pig egg each made a mob on the water.

mod common;
mod stage;

use mc_core::entity::{Entity, MobKind};

#[test]
fn eggmenu_matches_oracle() {
    let mut mobs = std::collections::BTreeSet::new();
    stage::run_stage("worldeggmenu.golden", 50, "eggmenu", |run, _t| {
        for e in run.server.world.entity_map.values() {
            if let Entity::PathMob(m) = e {
                if matches!(m.kind, MobKind::Cow | MobKind::Pig) {
                    mobs.insert((m.kind == MobKind::Pig, m.base.network_id));
                }
            }
        }
    });
    let cows = mobs.iter().filter(|m| !m.0).count();
    let pigs = mobs.iter().filter(|m| m.0).count();
    assert_eq!((cows, pigs), (4, 1), "the cows and pigs made from the eggs");
}
