//! Differential test (P20): a player walking over a stone pressure plate (pressed by any living entity, the player included), a wooden plate
//! and a tripwire, standing on each and stepping off between them; the plates' metadata (`cdelta`), the player's state (`pstate`), the packets
//! and every entity's state match the original's (oracle/golden/worldplateplayer.golden, ScenarioPlateplayer).

#[allow(dead_code)]
mod common;
#[path = "common/cells.rs"]
mod cells;
mod stage;

#[test]
fn plateplayer_matches_oracle() {
    let mut cells: Option<cells::Cells> = None;
    stage::run_stage("worldplateplayer.golden", 260, "plateplayer", |run, t| {
        let c = cells.get_or_insert_with(|| cells::Cells::new(run));
        c.check(run, t, 260);
        stage::compare_pstate(run, t);
        common::compare_enbt(&run.records, &mut run.server.world, t, "enbt");
    });
}
