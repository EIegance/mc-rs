//! Differential test (D193): armour with tags put on by a right-click in the air (oracle/golden/worldarmortag.golden,
//! ScenarioArmortag): `ArmorItem.startUsing` moves a copy (the tags go along) into the empty slot of its kind; a taken slot
//! changes nothing. The packets of both connections (the equipment seen by the second player) and every entity's state
//! match the original's.

mod common;
mod stage;

use mc_core::entity::Entity;

#[test]
fn armortag_matches_oracle() {
    stage::run_stage("worldarmortag.golden", 100, "armortag", |run, t| {
        if t == 99 {
            let eid = run.eid;
            let Some(Entity::Player(p)) = run.server.world.entity_map.get(&eid) else { panic!("the player") };
            let worn: Vec<Option<(i32, bool)>> = p.inventory.armor.iter().map(|a| a.as_ref().map(|s| (s.id, s.nbt.is_some()))).collect();
            // boots, leggings, chestplate, helmet
            assert_eq!(worn, [Some((317, true)), Some((312, true)), Some((307, true)), Some((298, true))]);
            assert!(p.inventory.items[4].as_ref().is_some_and(|s| s.id == 306), "the helmet that found its slot taken stays");
            assert!(p.inventory.items[5].as_ref().is_some_and(|s| s.id == 309), "the boots that found their slot taken stay");
        }
    });
}
