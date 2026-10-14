//! Differential test (strengthens D167's horse inventory): a tame horse with a saddle in hand opens its menu; the saddle is
//! shift-clicked into the saddle slot and back out (the horse slot to the player's inventory, the empty slots filled from the
//! end); a lead is shift-clicked, which no slot of the horse takes (the armour slot refuses it); the menu is closed; a stick is
//! right-clicked on the unsaddled horse (not food: the player is put on its back, the menu does not open); a sneak dismounts
//! (ScenarioHorsemenu, oracle/golden/worldhorsemenu.golden). Every packet of both connections and every entity's state match
//! the original's.

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

#[test]
fn horsemenu_matches_oracle() {
    let hooks = d164::Hooks {
        before: Box::new(d164::check_horse_nbt),
        after: Box::new(|_, _| {}),
    };
    d164::run_scenario("worldhorsemenu.golden", 60, "horsemenu", hooks);
}
