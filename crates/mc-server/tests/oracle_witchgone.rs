//! Differential test: a witch whose attack target left the world (oracle/golden/worldwitchgone.golden, ScenarioWitchgone): the
//! ProjectileAttackGoal keeps its own reference and throws at the object that is gone (the port panicked).

mod common;
mod mob_run;
use mob_run::Opts;

#[test]
fn witchgone_matches_oracle() {
    mob_run::run("worldwitchgone.golden", Opts { ticks: 200, limit: Some(199), time_of_day: Some(16000), ..Default::default() });
}
