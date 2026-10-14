//! Differential test (D199): the client's creative-menu packet (107) and the console's `gamemode` command
//! (oracle/golden/worldcreativeslot.golden, ScenarioCreativeslot). Slots are set (an enchanted, named sword with its tag, a full
//! stack, the crafting grid and the result, the helmet slot, a cleared slot), slots 0 and 45 and an oversized stack are refused,
//! a stack in slot 0 is not a throw, throws obey the drop cooldown (a burst of 11 lets ten through; the cooldown counts down
//! one per tick, +20 per throw), a survival player's packets are ignored, and a click is refused until a set synchronises the menu
//! again (also while a chest is open). The packets of both connections and every entity's state match the original's.

mod common;
mod stage;

use mc_core::entity::Entity;

#[test]
fn creativeslot_matches_oracle() {
    stage::run_stage("worldcreativeslot.golden", 130, "creativeslot", |run, t| {
        let eid = run.eid;
        let Some(Entity::Player(p)) = run.server.world.entity_map.get(&eid) else { panic!("the player") };
        let slot = |k: usize| mc_core::menu::slot_of(&p.inventory, &p.menu, k).map(|s| (s.id, s.size));
        match t {
            9 => {
                assert_eq!(p.game_mode, 1, "the console made the player creative");
                assert_eq!(slot(36), Some((276, 1)), "the sword");
                assert!(slot(36).is_some() && mc_core::menu::slot_of(&p.inventory, &p.menu, 36).unwrap().nbt.is_some(), "the tag is copied");
                assert_eq!(slot(37), Some((4, 64)));
                assert_eq!(slot(0), Some((280, 4)), "four sticks in the result slot");
                assert_eq!(slot(5), Some((310, 1)), "the helmet slot");
            }
            13 => {
                assert_eq!(slot(38), None, "a null stack clears the slot");
                assert_eq!(slot(39), Some((1, 7)));
                assert_eq!(slot(40), None, "a stack of 65 is refused");
                assert_eq!(slot(41), None, "a stack of 0 is refused");
            }
            _ => {}
        }
    });
}
