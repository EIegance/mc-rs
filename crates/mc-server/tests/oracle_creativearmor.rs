//! Differential test (parity read audit): a creative player right-clicks armour in the air (oracle/golden/worldcreativearmor.golden,
//! ScenarioCreativearmor). `ArmorItem.startUsing` empties the stack (`size = 0`) and a copy goes into the empty armour slot;
//! `ServerPlayerInteractionManager.useItem` gives the old size back in creative mode, so the armour stays in the hand. A taken
//! slot changes nothing. The packets of both connections and every entity's state match the original's.

mod common;
mod stage;

use mc_core::entity::Entity;

#[test]
fn creativearmor_matches_oracle() {
    stage::run_stage("worldcreativearmor.golden", 100, "creativearmor", |run, t| {
        if t == 99 {
            let eid = run.eid;
            let Some(Entity::Player(p)) = run.server.world.entity_map.get(&eid) else { panic!("the player") };
            let worn: Vec<Option<i32>> = p.inventory.armor.iter().map(|a| a.as_ref().map(|s| s.id)).collect();
            // boots, leggings, chestplate, helmet
            assert_eq!(worn, [Some(317), Some(312), Some(307), Some(298)]);
            // the hand slots all keep their stacks (a stack of two helmets stays two)
            let held: Vec<(i32, i32)> = (0..7).map(|i| p.inventory.items[i].as_ref().map_or((0, 0), |s| (s.id, s.size))).collect();
            assert_eq!(held, [(298, 1), (307, 1), (312, 1), (317, 1), (306, 1), (309, 1), (306, 2)]);
        }
    });
}
