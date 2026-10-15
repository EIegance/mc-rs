//! Differential test (D22x): the block items of the blocks that have an item of their own, placed as plain `BlockItem`s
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
    let mut hist: Vec<Vec<(i32, i32, i32)>> = vec![Vec::new(); 33];
    stage::run_stage("worldplaceall.golden", 70, "placeall", |run, t| {
        let w = &mut run.server.world;
        if t >= 3 {
            for k in 0..33i32 {
                let x = if k < 28 { px - 6 + 2 * (k % 7) } else { px - 4 + 2 * (k - 28) };
                let z = if k < 28 { [pz + 1, pz + 3, pz - 2, pz - 4][(k / 7) as usize] } else { pz + 5 };
                let (y, z) = if k == 23 { (py, z - 1) } else { (py, z) };
                let cur = (w.get_block(x, y, z) + 1000 * w.get_block(x, y - 1, z), w.get_block_metadata(x, y, z), t);
                let h = &mut hist[k as usize];
                if h.last().map(|l| (l.0, l.1)) != Some((cur.0, cur.1)) {
                    h.push(cur);
                }
            }
        }
        if t == 70 {
            assert_eq!(format!("{hist:?}"), "");
        }
    });
}
