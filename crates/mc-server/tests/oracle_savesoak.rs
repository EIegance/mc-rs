//! Differential tests (B2 soak 4): the bordersoak contraption 400 blocks from the spawn, built by an operator who flies there with
//! `/tp`; `save-all` in the middle of it, `/tp` back to the spawn (the chunks round the contraption are unloaded and saved: entities,
//! block entities, pending ticks), `/tp` there again (read from the files, the contraption resumes), for 1000 ticks
//! (oracle/golden/worldsavesoak*.golden, ScenarioSavesoak*): the blocks of the box (the loaded chunks' cells; `cdelta`), the packets of
//! both players and every entity's state match the original's.

#[allow(dead_code)]
mod common;
use common::Ticks;
#[path = "common/cells.rs"]
mod cells;
mod stage;

/// `probes`: (tick, the area is out of memory then).
fn soak(name: &str, ticks: usize, probes: &[(i32, bool)]) {
    let mut cells: Option<cells::Cells> = None;
    // (the loaded chunks after the previous tick)
    let mut last_loaded = 0i32;
    // (tick, out, loaded chunks, entities)
    let mut counts: Vec<(i32, bool, usize, usize)> = Vec::new();
    stage::run_stage(&format!("world{name}.golden"), ticks, name, |run, t| {
        // `lc i:tick i:size`: `ServerChunkCache.size()` (the probe's save-off variant), taken at the START of the probe's iteration `tick`:
        // the state after tick - 1 (before the second player's login at 40; 4 ticks of the unload queue after the 350 `save-on` at 355)
        if let Some(r) = run.records.at_tick(t).find(|r| r.op == "lc" && r.v(0).i() == t).cloned() {
            assert_eq!(last_loaded, r.v(1).i(), "loaded chunks after tick {} (port, original)", t - 1);
        }
        last_loaded = run.server.world.loaded_chunk_count() as i32;
        let c = cells.get_or_insert_with(|| cells::Cells::new(run));
        c.check(run, t, ticks as i32);
        if let Some(&(_, out)) = probes.iter().find(|p| p.0 == t) {
            counts.push((t, out, run.server.world.loaded_chunk_count(), run.server.world.entity_map.len()));
        }
    });
    let c = cells.expect("cells");
    eprintln!("{name}: {} cell changes in {} ticks; (tick, out, loaded chunks, entities) {counts:?}", c.changes, c.changed_ticks);
    assert!(c.changes > 1000, "the contraption kept moving: {counts:?}");
    // the 441 chunks round the contraption and its entities are out when asked and in again afterwards
    let base = counts.iter().find(|c| !c.1).expect("a probe with the area in memory");
    for k in &counts {
        if k.1 {
            assert!(k.2 + 300 < base.2 && k.3 + 100 < base.3, "unloaded at {}: {counts:?}", k.0);
        } else {
            assert!(k.2 + 20 >= base.2, "loaded at {}: {counts:?}", k.0);
        }
    }
}

#[test]
fn savesoak_matches_oracle() {
    // out from 300 to 400 and from 640 to 740 (tp away at 300 / 640, back at 400 / 740)
    soak("savesoak", 1000, &[(200, false), (380, true), (580, false), (700, true), (900, false)]);
}

/// Short absences while the pistons move (237-252, 330-360, 451-470) and saves right before and during them.
#[test]
fn savesoak2_matches_oracle() {
    soak("savesoak2", 900, &[(200, false), (250, true), (300, false), (355, true), (400, false), (470, true), (600, false)]);
}

/// `save-off` (250 / 620) and `save-on` (350 / 700): while saving is off no chunk is unloaded or written (the area stays loaded and
/// keeps running while the player is away); `save-on` lets the queue drain.
#[test]
fn savesoak3_matches_oracle() {
    soak("savesoak3", 900, &[(200, false), (330, false), (380, true), (580, false), (690, false), (720, true)]);
}
