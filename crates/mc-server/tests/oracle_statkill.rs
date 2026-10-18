//! Differential test (A1, the statistics and achievements the server sends: packet 200): `statkill` (ScenarioStatkill,
//! oracle/golden/worldstatkill.golden). A Power 100 bow shot along a roofed lane kills a skeleton 57 blocks away (the
//! "snipeSkeleton" achievement: an arrow of a player, 50 blocks or more, horizontally) and one 46 blocks away (no achievement);
//! a Sharpness 100 sword kills a zombie ("overkill" at 18 damage, "killEnemy", damage dealt, the sword used) and a cow; a log,
//! leather, a diamond, a blaze rod and a stone dropped on the player (the pickup achievements). Both connections, every
//! entity's state and the player's save data match the original's.

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

#[test]
fn statkill_matches_oracle() {
    d164::run_scenario("worldstatkill.golden", 170, "statkill", d164::Hooks::none());
}
