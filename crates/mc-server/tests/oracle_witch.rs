//! Differential test (D172): witches (oracle/golden/worldwitch.golden, ScenarioWitch): the potions a witch throws at the
//! player (harming, slowness, poison, weakness), a burning witch drinking fire resistance, a hurt one drinking healing (the
//! drinking speed penalty, the equipment), the player's blows.

mod common;
mod mob_run;
use mob_run::Opts;

#[test]
fn witch_matches_oracle() {
    mob_run::run("worldwitch.golden", Opts { ticks: 420, limit: Some(419), time_of_day: Some(16000), ..Default::default() });
}
