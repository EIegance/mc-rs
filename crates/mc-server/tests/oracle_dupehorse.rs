//! Differential test (dupe audit, parity lane): a horse (1 health) that the player kills with the empty hand while its menu is open
//! (saddle and armour inside), with the player's pickup of the saddle in the same packet phase, then a click of the old window and the
//! pickup of the dropped stacks (oracle/golden/worlddupehorse.golden, ScenarioDupehorse). Vanilla drops the very stack objects the menu
//! shows. The packets of both connections and every entity's state match the original's.

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

#[test]
fn dupehorse_matches_oracle() {
    let hooks = d164::Hooks {
        before: Box::new(d164::check_horse_nbt),
        after: Box::new(|_, _| {}),
    };
    d164::run_scenario("worlddupehorse.golden", 70, "dupehorse", hooks);
}
