//! Differential test (D187): right-clicks on stairs, fences, pistons, TNT, redstone ore, an enchanting table, a command
//! block, a moving block, a trapped chest and a daylight detector with an empty hand, and doors, skulls, a lead, flint and
//! steel, a bucket, a stick and a sword used on blocks (oracle/golden/worldblockuse2.golden, ScenarioBlockuse2). The
//! packets of both connections and every entity's state match the original's.

mod common;
mod stage;

#[test]
fn blockuse2_matches_oracle() {
    // the stage: row A is at z + 1 and starts at x - 3 (the first `put` record)
    let first = mc_golden::load("worldblockuse2.golden").iter().find(|r| r.op == "put").cloned().expect("a put");
    let (px, py, pz) = (first.v(0).i() + 3, first.v(1).i(), first.v(2).i() - 1);
    stage::run_stage("worldblockuse2.golden", 120, "blockuse2", |run, t| {
        if t == 120 {
            let w = &mut run.server.world;
            // the doors, the floor skull and the fire stand on row D (z + 4); the moving block of row C is gone
            assert_eq!(w.get_block(px - 3, py + 1, pz + 4), 64, "the wooden door");
            assert_eq!(w.get_block(px - 2, py + 1, pz + 4), 64, "the second wooden door");
            assert_eq!(w.get_block(px - 1, py + 1, pz + 4), 71, "the iron door");
            assert_eq!(w.get_block(px, py + 1, pz + 4), 144, "the floor skull");
            assert_eq!(w.get_block(px + 3, py + 1, pz + 4), 51, "the fire");
            assert_eq!(w.get_block(px - 1, py, pz + 3), 144, "the skull on the pillar's west face");
            assert_eq!(w.get_block(px + 3, py, pz + 3), 144, "the skull on the other pillar's east face");
            // (the moving block there was removed by its use, then the wall skull took the cell)
            assert_eq!(w.get_block(px + 1, py, pz + 3), 144, "the wall skull");
            assert_eq!(w.get_block(px + 2, py, pz + 1), 0, "the lit TNT block is gone");
        }
    });
}
