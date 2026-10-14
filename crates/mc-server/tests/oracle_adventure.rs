//! Differential test (D193): an adventure-mode player (oracle/golden/worldadventure.golden, ScenarioAdventure). Mining is
//! restricted by `PlayerEntity.canMineBlock(x, y, z)` (glass, ice, plants, snow layers, lamps and carpets, and what the held
//! tool mines or speeds up), placing is as in survival (`canUseItemOn` is true for any stack). The packets of both
//! connections and every entity's state match the original's.

mod common;
mod stage;

#[test]
fn adventure_matches_oracle() {
    let first = mc_golden::load("worldadventure.golden").iter().find(|r| r.op == "put").cloned().expect("a put");
    let (px, py, pz) = (first.v(0).i() + 3, first.v(1).i(), first.v(2).i() - 1);
    stage::run_stage("worldadventure.golden", 260, "adventure", |run, t| {
        if t == 259 {
            let w = &mut run.server.world;
            // refused: stone and dirt by hand, stone by axe, obsidian with a wooden pickaxe
            assert_eq!(w.get_block(px - 3, py, pz + 1), 1, "stone by hand");
            assert_eq!(w.get_block(px - 2, py, pz + 1), 3, "dirt by hand");
            assert_eq!(w.get_block(px + 3, py, pz + 2), 1, "stone with an axe");
            assert_eq!(w.get_block(px - 1, py, pz + 3), 49, "obsidian with a wooden pickaxe");
            // mined
            assert_eq!(w.get_block(px - 1, py, pz + 1), 0, "glass");
            assert_eq!(w.get_block(px - 1, py, pz + 2), 0, "stone with an iron pickaxe");
            assert_eq!(w.get_block(px + 2, py, pz + 2), 0, "planks with an axe");
        }
    });
}
