//! Differential test (P16): boats in lava (sources, flowing lava, lava under and beside water, a narrow pool, fire): lava damage
//! (`takeLavaDamage`: LAVA 4 = 40 swing damage, on fire for 15 seconds), the burning, the broken boats' drops; the blocks of the area
//! (`cdelta`), the packets and every entity's state match the original's (oracle/golden/worldboatlava.golden, ScenarioBoatlava).

#[allow(dead_code)]
mod common;
#[path = "common/cells.rs"]
mod cells;
mod stage;

#[test]
fn boatlava_matches_oracle() {
    let mut cells: Option<cells::Cells> = None;
    stage::run_stage("worldboatlava.golden", 160, "boatlava", |run, t| {
        let c = cells.get_or_insert_with(|| cells::Cells::new(run));
        c.check(run, t, 160);
    });
}
