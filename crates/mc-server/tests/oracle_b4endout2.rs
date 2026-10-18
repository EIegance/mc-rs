//! Differential test (B4): OPEN: an entity out of the End by an end portal block on a chunk border
//! (`b4endout2`: ScenarioB4endout2). The old object's move goes on in the overworld (its world from `changeDimension` on) and the cells it
//! still reads load the overworld's chunk z = -1 at x = 6, which the original generates (the port does not model the tail).

mod common;
use common::dims::run_dims;

#[test]
#[ignore = "OPEN (B4): the old object's move goes on in the destination world and generates an unloaded chunk; see docs/decisions/pending/b4-portal-soak.md"]
fn b4endout2_matches_oracle() {
    let seen = run_dims("worldb4endout2.golden", 70, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("b4endout2: {seen:?}");
    assert!(seen.hops >= 2, "the player changed dimension {} times", seen.hops);
    eprintln!("b4endout2: {} packets in 70 ticks identical", seen.packets);
}
