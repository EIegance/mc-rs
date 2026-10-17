//! Differential test (B2 soak 4): the bordersoak contraption 400 blocks from the spawn, built by an operator who flies there with
//! `/tp`; `save-all` in the middle of it, `/tp` back to the spawn (the chunks round the contraption are unloaded and saved: entities,
//! block entities, pending ticks), `/tp` there again (read from the files, the contraption resumes), twice, for 1000 ticks
//! (oracle/golden/worldsavesoak.golden, ScenarioSavesoak): the blocks of the box (the loaded chunks' cells; `cdelta`), the packets of
//! both players and every entity's state match the original's.

#[allow(dead_code)]
mod common;
#[path = "common/cells.rs"]
mod cells;
mod stage;

#[test]
fn savesoak_matches_oracle() {
    let ticks = 1000usize;
    let mut cells: Option<cells::Cells> = None;
    // (tick, loaded chunks, entities): the contraption there at 200, 580 and 900, out at 380 and 700
    let mut counts: Vec<(i32, usize, usize)> = Vec::new();
    stage::run_stage("worldsavesoak.golden", ticks, "savesoak", |run, t| {
        let c = cells.get_or_insert_with(|| cells::Cells::new(run));
        c.check(run, t, ticks as i32);
        if [200, 380, 580, 700, 900].contains(&t) {
            counts.push((t, run.server.world.loaded_chunk_count(), run.server.world.entity_map.len()));
        }
    });
    let c = cells.expect("cells");
    eprintln!("savesoak: {} cell changes in {} ticks; (tick, loaded chunks, entities) {counts:?}", c.changes, c.changed_ticks);
    assert!(c.changes > 1000, "the contraption kept moving: {counts:?}");
    // the 441 chunks round the contraption and its entities are out at 380 and 700 and read again at 580 and 900
    let out = |i: usize| counts[i].1 + 300 < counts[0].1 && counts[i].2 + 100 < counts[0].2;
    let back = |i: usize| counts[i].1 >= counts[0].1 && counts[i].2 > counts[i - 1].2 + 100;
    assert!(out(1) && out(3) && back(2) && back(4), "chunks unloaded and read again: {counts:?}");
}
