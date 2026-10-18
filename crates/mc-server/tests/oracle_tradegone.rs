//! Differential test (T2, N2): a trader that leaves the world while its trade menu is open (oracle/golden/worldtradegone.golden,
//! ScenarioTradegone): a librarian and a farmer are removed after the first offer is paid for; the menu stays (the villager object lives on with
//! its customer), the rest of the offers are traded, every slot is clicked and shift-clicked, the offers are selected, the menu is closed;
//! both connections and every entity's state match the original's.

mod common;
mod mob_run;
use mob_run::Opts;

#[test]
fn tradegone_matches_oracle() {
    mob_run::run("worldtradegone.golden", Opts { ticks: 700, ..Default::default() });
}
