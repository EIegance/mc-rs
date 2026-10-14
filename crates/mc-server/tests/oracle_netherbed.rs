//! Differential test (D196): a bed used in the Nether explodes (`BedBlock.use`: no spawn point in the dimension; both halves
//! are removed, the blast has power 5 and fire). After the portal journey the client walks away from the portal in a
//! glass-shelled room and right-clicks a bed six blocks ahead of it. Every packet the player is sent (the explosion packet
//! with his velocity, the damage), his state, and the entities of both worlds match the original's
//! (oracle/golden/worldnetherbed.golden, ScenarioNetherbed).

mod common;
use common::nether::run_nether;

#[test]
fn netherbed_matches_oracle() {
    let beds: Vec<(i32, i32, i32)> = mc_golden::load("worldnetherbed.golden").iter().filter(|r| r.op == "nsetb" && r.v(4).i() == 26).map(|r| (r.v(1).i(), r.v(2).i(), r.v(3).i())).collect();
    assert_eq!(beds.len(), 4);
    let mut after = Vec::new();
    let (total, in_nether) = run_nether("worldnetherbed.golden", 280, &["built", "found"], &mut |run, t| {
        if t == 279 {
            after = run.server.with_nether(|w| beds.iter().map(|&(x, y, z)| w.get_block(x, y, z)).collect::<Vec<_>>());
        }
    });
    assert_eq!(after, vec![0, 0, 0, 0], "all four halves are gone");
    eprintln!("netherbed: {total} packets in 280 ticks identical ({in_nether} ticks in the Nether)");
}
