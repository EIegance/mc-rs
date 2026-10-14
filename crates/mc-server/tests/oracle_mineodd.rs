//! Differential test (D187): a survival player mines two cakes, a piston head over an extended piston, a lone piston head,
//! skulls, a jukebox holding a record, a hopper, a dropper, an enchanting table, weighted pressure plates, a fence gate, a
//! trapped chest, a daylight detector and a dragon egg (oracle/golden/worldmineodd.golden, ScenarioMineodd). The packets of
//! both connections and every entity's state match the original's.

mod common;
mod stage;

#[test]
fn mineodd_matches_oracle() {
    // the stage: row A is at z + 1 and starts at x - 3 (the first `put` record)
    let first = mc_golden::load("worldmineodd.golden").iter().find(|r| r.op == "put").cloned().expect("a put");
    let (px, py, pz) = (first.v(0).i() + 3, first.v(1).i(), first.v(2).i() - 1);
    stage::run_stage("worldmineodd.golden", 400, "mineodd", |run, t| {
        if t == 400 {
            // everything was mined (the piston under its head went with it, the dragon egg moved): only the redstone
            // block that powered the piston is left
            let w = &mut run.server.world;
            let mut left = Vec::new();
            for x in px - 3..=px + 3 {
                for z in pz + 1..=pz + 3 {
                    for y in py..=py + 1 {
                        let id = w.get_block(x, y, z);
                        if id != 0 {
                            left.push((x - px, y - py, z - pz, id));
                        }
                    }
                }
            }
            assert_eq!(left, vec![(-1, 0, 1, 152)], "the blocks left on the stage");
        }
    });
}
