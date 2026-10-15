//! Differential test (D230): a creative player mines a nether portal block (the portal collapses), an end portal block and an
//! end portal frame; a survivor cannot mine a portal block (oracle/golden/worldcreativeportal.golden, ScenarioCreativeportal).

mod common;
mod stage;

#[test]
fn creativeportal_matches_oracle() {
    let first = mc_golden::load("worldcreativeportal.golden").iter().find(|r| r.op == "put").cloned().expect("a put");
    let (px, py, pz) = (first.v(0).i(), first.v(1).i(), first.v(2).i() - 1);
    stage::run_stage("worldcreativeportal.golden", 80, "creativeportal", |run, t| {
        if t == 80 {
            let w = &mut run.server.world;
            // the first portal is gone, the survivor's one stays, the end portal block and the frame are mined
            for x in px..=px + 1 {
                for y in py..=py + 2 {
                    assert_ne!(w.get_block(x, y, pz + 1), 90, "the first portal collapsed");
                }
            }
            assert_eq!(w.get_block(px + 1, py + 1, pz + 3), 90, "a survivor cannot mine a portal block");
            assert_eq!(w.get_block(px - 3, py, pz + 2), 0, "the end portal block is mined in creative mode");
            assert_eq!(w.get_block(px + 3, py, pz + 2), 0, "the end portal frame is mined in creative mode");
        }
    });
}
