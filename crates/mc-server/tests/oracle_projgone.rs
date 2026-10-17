//! Differential test (Q24b): a witch killed while its splash potion flies still is the potion's thrower when it lands (the object, at the
//! place it was removed from): the harming potion hurts the player as `DamageSource.magic(player, witch)`
//! (oracle/golden/worldprojgone.golden, ScenarioProjgone). The packets and every entity's state match the original's.

mod common;
mod mob_run;
use mob_run::Opts;

#[test]
fn projgone_matches_oracle() {
    mob_run::run("worldprojgone.golden", Opts { ticks: 330, time_of_day: Some(16000), ..Default::default() });
}
