//! Differential test (D217): the block items that had no placement arm before (oracle/golden/worldplaceextra.golden,
//! ScenarioPlaceextra). Pressure plates (four kinds) on the floor, on a pillar top and on a fence, a plate on a plate
//! (refused); fence gates with yaws 0, 90, 180, 270, 45 and -100 (`onPlaced`), on the floor, a pillar and a fence; trapdoors on
//! the four sides (`canBePlaced(face)`, `getPlacementMetadata` with the hit height), refused on a fence and on the top face;
//! note blocks, jukeboxes, spawners, enchanting tables and daylight sensors, the spawner refused on a stone. The packets of
//! both connections and every entity's state match the original's.

mod common;
mod stage;

#[test]
fn placeextra_matches_oracle() {
    let first = mc_golden::load("worldplaceextra.golden").iter().find(|r| r.op == "fill").cloned().expect("a fill");
    let (px, py, pz) = (first.v(0).i() + 9, first.v(1).i(), first.v(2).i() + 5);
    stage::run_stage("worldplaceextra.golden", 60, "placeextra", |run, t| {
        if t == 60 {
            let w = &mut run.server.world;
            // the floor row (z + 1): plates, fence gates with their facing from the yaw, the block items
            assert_eq!((w.get_block(px - 7, py, pz + 1), w.get_block_metadata(px - 7, py, pz + 1)), (70, 0), "a stone plate");
            assert_eq!(w.get_block(px - 6, py, pz + 1), 72, "a wooden plate");
            assert_eq!(w.get_block(px - 5, py, pz + 1), 147, "a gold plate");
            assert_eq!(w.get_block(px - 4, py, pz + 1), 148, "an iron plate");
            assert_eq!(w.get_block(px - 7, py + 1, pz + 1), 0, "no plate on a plate");
            for (k, meta) in [(-3, 0), (-2, 1), (-1, 2), (0, 3), (1, 1), (2, 3)] {
                assert_eq!((w.get_block(px + k, py, pz + 1), w.get_block_metadata(px + k, py, pz + 1)), (107, meta), "a fence gate on the floor");
            }
            assert_eq!(w.get_block(px + 3, py, pz + 1), 25, "a note block");
            assert_eq!(w.get_block(px + 4, py, pz + 1), 84, "a jukebox");
            assert_eq!(w.get_block(px + 5, py, pz + 1), 52, "a spawner");
            assert_eq!(w.get_block(px + 6, py, pz + 1), 116, "an enchanting table");
            // the trapdoors on the sides of the pillars (z + 4)
            assert_eq!((w.get_block(px - 6, py, pz + 3), w.get_block_metadata(px - 6, py, pz + 3)), (96, 0), "a trapdoor on the north face, hit low");
            assert_eq!((w.get_block(px - 4, py, pz + 5), w.get_block_metadata(px - 4, py, pz + 5)), (96, 9), "a trapdoor on the south face, hit high");
            assert_eq!((w.get_block(px - 3, py, pz + 4), w.get_block_metadata(px - 3, py, pz + 4)), (96, 10), "a trapdoor on the west face, hit high");
            assert_eq!((w.get_block(px + 1, py, pz + 4), w.get_block_metadata(px + 1, py, pz + 4)), (96, 3), "a trapdoor on the east face");
            assert_eq!(w.get_block(px + 2, py, pz + 3), 0, "no trapdoor on a fence");
            assert_eq!((w.get_block(px + 6, py, pz + 3), w.get_block_metadata(px + 6, py, pz + 3)), (96, 8), "a trapdoor on stairs, hit high");
            // the pillar tops and sides
            assert_eq!(w.get_block(px - 4, py + 1, pz + 4), 70, "a plate on a stone top");
            assert_eq!(w.get_block(px + 2, py + 1, pz + 4), 147, "a plate on a fence top");
            assert_eq!((w.get_block(px - 2, py + 1, pz + 4), w.get_block_metadata(px - 2, py + 1, pz + 4)), (107, 2), "a gate on a stone top");
            assert_eq!(w.get_block(px + 4, py + 1, pz + 4), 148, "an iron plate on a stone top; the gate after it is refused (the cell is taken)");
            assert_eq!(w.get_block(px, py + 1, pz + 4), 151, "a daylight sensor on a top");
            assert_eq!(w.get_block(px - 6, py, pz + 5), 72, "a plate on the south side of a pillar");
            assert_eq!(w.get_block(px + 6, py, pz + 5), 25, "a note block on the south side of stairs");
            assert_eq!(w.get_block(px + 3, py, pz + 4), 84, "a jukebox on the west side of a stone");
            assert_eq!(w.get_block(px, py - 1, pz + 4), 1, "a spawner on the stone floor: refused");
            assert_eq!(w.get_block(px + 7, py, pz + 1), 0, "the flower on the stone is gone (the original's state)");
            assert_eq!(w.get_block(px + 7, py + 1, pz + 1), 0, "a fence gate with no solid support below: refused");
        }
    });
}
