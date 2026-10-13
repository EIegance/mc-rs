//! Differential test (D172): a mob spawner with `SpawnPotentials` (oracle/golden/worldspawnernbt.golden, ScenarioSpawnernbt): the
//! weighted pick at each `delay()`, the entry's properties merged into the new mob's NBT and read back (no `initialize`), the
//! first spawn of the plain type; the mobs saved and read back at the end.

mod common;
mod mob_run;
use mob_run::Opts;

#[test]
fn spawnernbt_matches_oracle() {
    mob_run::run("worldspawnernbt.golden", Opts { ticks: 500, limit: Some(499), ..Default::default() });
}
