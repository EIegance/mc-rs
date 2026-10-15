//! Differential test (REVIEW_2026-10-15 3.1: the menu of a zombie or skeleton horse): a tame zombie horse's menu ("Zombie Horse",
//! two slots; the horse armour is refused, the saddle goes in and out by shift-click), a chest and a stick that put the player on
//! its back, a sneaking player opening a skeleton horse's menu ("Skeleton Horse"), a saddle opening it, a horse armour mounting
//! it, and a wild zombie horse that is angry and ignores a saddle, a hand and a horse armour (ScenarioHorseundead,
//! oracle/golden/worldhorseundead.golden). Every packet of the connection and every entity's state match the original's.

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

#[test]
fn horseundead_matches_oracle() {
    let hooks = d164::Hooks {
        before: Box::new(d164::check_horse_nbt),
        after: Box::new(|_, _| {}),
    };
    d164::run_scenario("worldhorseundead.golden", 90, "horseundead", hooks);
}
