//! Differential test (D210): end portal frames and tripwire hooks placed by the player. The frames take their facing from the
//! player's yaw (`EndPortalFrameBlock.onPlaced`), eyes of ender go in (a ring facing the hole completes: nine portal blocks; a
//! ring of frames all facing north does not), and the hooks (`canBePlaced(face)`, the metadata from the clicked side,
//! `updateState` at the end of the placement) are put on the sides of pillars, in pairs joined by a string, around a single
//! pillar and where they cannot stand; a pillar is removed at the end (oracle/golden/worldplaceframe.golden, ScenarioPlaceframe).
//! The packets of both connections and every entity's state match the original's.

mod common;
mod stage;

#[test]
fn placeframe_matches_oracle() {
    let first = mc_golden::load("worldplaceframe.golden").iter().find(|r| r.op == "fill").cloned().expect("a fill");
    let (px, py, pz) = (first.v(0).i() + 9, first.v(1).i(), first.v(2).i() + 5);
    stage::run_stage("worldplaceframe.golden", 140, "placeframe", |run, t| {
        if t == 140 {
            let w = &mut run.server.world;
            let (cx1, cx2, cz) = (px + 3, px - 3, pz + 4);
            // ring 1: every frame faces the hole, has its eye, and the nine blocks of the portal stand in the middle
            for k in -1..=1 {
                assert_eq!((w.get_block(cx1 + k, py, cz - 2), w.get_block_metadata(cx1 + k, py, cz - 2)), (120, 4), "ring 1, north row");
                assert_eq!((w.get_block(cx1 + k, py, cz + 2), w.get_block_metadata(cx1 + k, py, cz + 2)), (120, 6), "ring 1, south row");
                assert_eq!((w.get_block(cx1 - 2, py, cz + k), w.get_block_metadata(cx1 - 2, py, cz + k)), (120, 7), "ring 1, west column");
                assert_eq!((w.get_block(cx1 + 2, py, cz + k), w.get_block_metadata(cx1 + 2, py, cz + k)), (120, 5), "ring 1, east column");
                for j in -1..=1 {
                    assert_eq!(w.get_block(cx1 + k, py, cz + j), 119, "the portal of ring 1");
                }
            }
            // ring 2: every frame north, eyes in them, no portal
            for k in -1..=1 {
                assert_eq!((w.get_block(cx2 + k, py, cz - 2), w.get_block_metadata(cx2 + k, py, cz - 2)), (120, 6), "ring 2, north row");
                assert_eq!(w.get_block(cx2 + k, py, cz), 0, "no portal in ring 2");
            }
            // the hooks: a pair along z joined by a string (attached), four round a pillar, nothing on a top face / a bottom / glass
            assert_eq!((w.get_block(px + 3, py, pz - 4), w.get_block_metadata(px + 3, py, pz - 4)), (131, 4), "the far hook of the z pair");
            assert_eq!((w.get_block(px + 3, py, pz - 2), w.get_block_metadata(px + 3, py, pz - 2)), (131, 6), "the near hook of the z pair");
            assert_eq!(w.get_block(px + 6, py, pz - 1), 131, "a hook on a south face");
            assert_eq!(w.get_block_metadata(px + 6, py, pz - 1), 0);
            assert_eq!(w.get_block_metadata(px + 6, py, pz - 3), 2);
            assert_eq!(w.get_block_metadata(px + 7, py, pz - 2), 3);
            assert_eq!(w.get_block_metadata(px + 5, py, pz - 2), 1);
            assert_eq!(w.get_block(px - 8, py, pz - 2), 0, "no hook on a top face");
            assert_eq!(w.get_block(px - 6, py, pz - 2), 0, "no hook under a pillar");
            assert_eq!(w.get_block(px - 6, py + 1, pz - 2), 1);
            assert_eq!(w.get_block(px - 6, py, pz - 4), 0, "no hook on glass");
            // the x pair: the left pillar was removed at the end, its hook dropped
            assert_eq!(w.get_block(px - 3, py, pz - 2), 0, "the left hook dropped with its pillar");
            assert_eq!(w.get_block(px - 1, py, pz - 2), 131, "the right hook stays");
        }
    });
}
