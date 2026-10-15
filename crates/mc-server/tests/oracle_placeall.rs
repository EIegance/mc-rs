//! Differential test (D221): the block items of the blocks that have an item of their own, placed as plain `BlockItem`s
//! (oracle/golden/worldplaceall.golden, ScenarioPlaceall): bed, piston head and extension, fire, redstone wire, crops,
//! lit furnace, signs, doors, portal, cake, repeaters, stems, nether wart, brewing stand, cauldron, end portal, cocoa,
//! command block, flower pot, skulls, comparators, on their support and on the wrong ground. The packets of both
//! connections and every entity's state match the original's.

mod common;
mod stage;

#[test]
fn placeall_matches_oracle() {
    let first = mc_golden::load("worldplaceall.golden").iter().find(|r| r.op == "fill").cloned().expect("a fill");
    let (px, py, pz) = (first.v(0).i() + 9, first.v(1).i(), first.v(2).i() + 5);
    // the block at each slot at the end (the original's state: the piston head / extension, the wall sign and the iron
    // door are refused or fall off; the cane, stems, crops and wart stay on their ground; the last two are refused)
    let want: [(i32, i32); 33] = [
        (26, 0), (0, 0), (0, 0), (51, 0), (55, 0), (59, 0), (62, 2), (63, 0), (64, 0), (0, 0), (0, 0), (83, 0), (90, 0), (92, 0), (93, 3),
        (94, 0), (95, 0), (104, 0), (105, 0), (115, 0), (117, 0), (118, 0), (119, 0), (127, 2), (137, 0), (140, 0), (141, 0), (142, 0),
        (144, 3), (149, 1), (150, 2), (0, 0), (0, 0),
    ];
    stage::run_stage("worldplaceall.golden", 70, "placeall", |run, t| {
        if t == 70 {
            let w = &mut run.server.world;
            for (k, want) in want.iter().enumerate() {
                let k = k as i32;
                let x = if k < 28 { px - 6 + 2 * (k % 7) } else { px - 4 + 2 * (k - 28) };
                let z = if k < 28 { [pz + 1, pz + 3, pz - 2, pz - 4][(k / 7) as usize] } else { pz + 5 };
                let z = if k == 23 { z - 1 } else { z };
                assert_eq!((w.get_block(x, py, z), w.get_block_metadata(x, py, z)), *want, "slot {k}");
            }
        }
    });
}
