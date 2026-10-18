//! Differential test (S5, G16): the trades of librarians (1), priests (2) and butchers (4) (oracle/golden/worldtrade2.golden, ScenarioTrade2):
//! eight villagers in a pen (two of them children, whose menus do not open), each opened three times with every offer paid for and
//! shift-clicked three times (the `MC|TrList` offers, `MC|TrSel`, the uses running out, the level-up with its new offer); both connections and
//! every entity's state.

mod common;
mod mob_run;
use mob_run::Opts;

#[test]
fn trade2_matches_oracle() {
    mob_run::run("worldtrade2.golden", Opts { ticks: 1388, ..Default::default() });
}
