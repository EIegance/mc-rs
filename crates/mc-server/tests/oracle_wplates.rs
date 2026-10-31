//! Differential test (parity, playtest v0.6.25): weighted pressure plates (gold 147 weight 64, iron 148 weight 640): only item entities press
//! them (by stack size), a player walking over them presses nothing; the plates' metadata and the lamps under them (`cdelta`), the player,
//! the packets and every entity's state match the original's (oracle/golden/worldwplates.golden, ScenarioWplates).

#[allow(dead_code)]
mod common;
#[path = "common/cells.rs"]
mod cells;
mod stage;

#[test]
fn wplates_match_oracle() {
    let mut cells: Option<cells::Cells> = None;
    stage::run_stage("worldwplates.golden", 260, "wplates", |run, t| {
        let c = cells.get_or_insert_with(|| cells::Cells::new(run));
        c.check(run, t, 260);
        stage::compare_pstate(run, t);
        common::compare_enbt(&run.records, &mut run.server.world, t, "enbt");
    });
}
