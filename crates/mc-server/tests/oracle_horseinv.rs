//! Differential test (D167): the tame horse's inventory (`horseinv`: ScenarioHorseinv). A saddle right-clicked onto a tame
//! horse opens the horse menu (OpenScreen 11); saddle and armour shift-clicked and swapped in and out (the leather and armour
//! sounds, the saddled / armour metadata), items the slots refuse, the menu opened from the saddle (key packet 7); the armoured
//! horse hit; a chest on a donkey, its menu through a sneak-click with 15 more slots filled and moved around; both saved
//! (`entnbt`: the inventory in the NBT, read back); the donkey killed (its items and chest drop). Both connections, every
//! entity's state and the first player's state and save data match the original's (oracle/golden/worldhorseinv.golden).

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

#[test]
fn horseinv_matches_oracle() {
    let hooks = d164::Hooks {
        before: Box::new(d164::check_horse_nbt),
        after: Box::new(|_, _| {}),
    };
    d164::run_scenario("worldhorseinv.golden", 200, "horseinv", hooks);
}
