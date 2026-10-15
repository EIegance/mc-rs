//! Differential test (D22x): the block items of the blocks that have an item of their own, placed as plain `BlockItem`s
//! (oracle/golden/worldplaceall.golden, ScenarioPlaceall): bed, piston head and extension, fire, redstone wire, crops,
//! lit furnace, signs, doors, portal, cake, repeaters, stems, nether wart, brewing stand, cauldron, end portal, cocoa,
//! command block, flower pot, skulls, comparators, on their support and on the wrong ground. The packets of both
//! connections and every entity's state match the original's.

mod common;
mod stage;

#[test]
fn placeall_matches_oracle() {
    stage::run_stage("worldplaceall.golden", 70, "placeall", |_run, _t| {});
}
