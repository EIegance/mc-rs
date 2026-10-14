//! Differential test (D197): a bed used in the End explodes like one in the Nether (`BedBlock.use`: the dimension has no spawn
//! point; both halves are removed, the blast has power 5 and fire). The client stands on the End's platform (made of glass: the
//! fire of the blast rolls an unseeded Random) and right-clicks the head of a bed; every packet the player is sent (the
//! explosion packet, the damage), his state, and the entities of both worlds match the original's
//! (oracle/golden/worldendbed.golden, ScenarioEndbed).

mod common;
use common::end::run_end;

#[test]
fn endbed_matches_oracle() {
    let beds: Vec<(i32, i32, i32)> = mc_golden::load("worldendbed.golden").iter().filter(|r| r.op == "xsetb" && r.v(4).i() == 26).map(|r| (r.v(1).i(), r.v(2).i(), r.v(3).i())).collect();
    assert_eq!(beds.len(), 4);
    let mut after = Vec::new();
    let total = run_end(
        "worldendbed.golden",
        100,
        &mut |_run, _t| {},
        &mut |run, t| {
            if t == 98 {
                after = run.server.with_end(|w| beds.iter().map(|&(x, y, z)| w.get_block(x, y, z)).collect::<Vec<_>>());
            }
        },
    );
    assert_eq!(after, vec![0, 0, 0, 0], "all four halves are gone");
    eprintln!("endbed: {total} packets in 100 ticks identical");
}
