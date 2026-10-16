//! Differential test (P14): pistons pushing the (survival) player standing among them - east, north and up, sticky and normal, on
//! 1 to 7 tick pulses - into a wall and a ceiling; the player's state (`pstate`), the blocks of the area (`cdelta`), the packets and
//! every entity's state match the original's (oracle/golden/worldpistplayer.golden, ScenarioPistplayer).

#[allow(dead_code)]
mod common;
#[path = "common/cells.rs"]
mod cells;
mod stage;

#[test]
fn pistplayer_matches_oracle() {
    let mut cells: Option<cells::Cells> = None;
    stage::run_stage("worldpistplayer.golden", 260, "pistplayer", |run, t| {
        let c = cells.get_or_insert_with(|| cells::Cells::new(run));
        c.check(run, t, 260);
        stage::compare_pstate(run, t);
    });
}
