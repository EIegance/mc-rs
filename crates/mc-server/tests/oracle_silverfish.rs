//! Differential test (D172): infested blocks and silverfish (oracle/golden/worldsilverfish.golden, ScenarioSilverfish): the
//! player mines infested blocks (a silverfish each), the silverfish bite, call for help (breaking the infested blocks
//! around, each a new silverfish) and hide in stone.

mod common;
mod mob_run;
use mob_run::Opts;

#[test]
fn silverfish_matches_oracle() {
    mob_run::run("worldsilverfish.golden", Opts { ticks: 360, limit: Some(359), ..Default::default() });
}
