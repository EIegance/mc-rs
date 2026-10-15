//! Differential test (D196): `FarmlandBlock.onFallenOn` (oracle/golden/worldfarmland.golden, ScenarioFarmland). A player
//! falls into pits floored with farmland from several heights (the draw `World.random.nextFloat() < fallDistance - 0.5F`,
//! the block turning to dirt), then pigs and a cow are dropped into pits with the mobGriefing rule on and off (a mob only
//! tramples with the rule on, the draw is made either way). The packets of both connections and every entity's state
//! match the original's.

mod common;
mod stage;

#[test]
fn farmland_matches_oracle() {
    let first = mc_golden::load("worldfarmland.golden").iter().find(|r| r.op == "put").cloned().expect("a put");
    // the player's pit is the first carved one: farmland at (px, py - 3, pz)
    let (px, fy, pz) = (first.v(0).i(), first.v(1).i(), first.v(2).i());
    let mut end = Vec::new();
    stage::run_stage("worldfarmland.golden", 200, "farmland", |run, t| {
        if t == 200 {
            let w = &mut run.server.world;
            end = [(px, pz), (px - 2, pz + 3), (px + 2, pz + 3), (px, pz + 3)].iter().map(|&(x, z)| w.get_block(x, fy, z)).collect::<Vec<i32>>();
        }
    });
    // the player's pit and the first pig's pit ended as dirt; the pit of the pig that did not trample is still farmland; the
    // cow's pit depends on its draw (World.random: the stream of the capture), which the packets above already compare
    assert_eq!(end[..3], [3, 3, 60]);
    eprintln!("the cow's pit ended as block {}", end[3]);
}
