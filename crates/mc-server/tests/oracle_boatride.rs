//! Differential test (P16): a boat put on every kind of surface (stone, grass, sand, ice, snow layers, soul sand, slabs, stairs,
//! glass, water, farmland, carpet, fence, trapdoor, cobweb, piston, cactus, lily pad, bed, cauldron, chest; some under a ceiling),
//! entered by a survival player, driven a little, left and punched to pieces; the blocks of the area (`cdelta`), the packets and
//! every entity's state match the original's (oracle/golden/worldboatride.golden, ScenarioBoatride). Server side only: the
//! sinking boat of vanilla's client prediction is the port's accepted deviation (docs/decisions/pending/accepted-glitch-deviations.md).

#[allow(dead_code)]
mod common;
#[path = "common/cells.rs"]
mod cells;
mod stage;

#[test]
fn boatride_matches_oracle() {
    let mut cells: Option<cells::Cells> = None;
    stage::run_stage("worldboatride.golden", 1100, "boatride", |run, t| {
        let c = cells.get_or_insert_with(|| cells::Cells::new(run));
        c.check(run, t, 1100);
        stage::compare_pstate(run, t);
    });
}
