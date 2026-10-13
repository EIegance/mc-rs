//! Differential test (D172): ocelots (oracle/golden/worldocelot.golden, ScenarioOcelot): tempted by fish, the stance that
//! follows the speed, taming (a third of the time), sitting, tame ocelots in love and their kitten, sitting on a chest, a furnace
//! and a bed, an ocelot hunting a chicken, a creeper fleeing an ocelot.

mod common;
mod mob_run;
use mob_run::Opts;

#[test]
fn ocelot_matches_oracle() {
    mob_run::run("worldocelot.golden", Opts { ticks: 900, limit: Some(899), ..Default::default() });
}
