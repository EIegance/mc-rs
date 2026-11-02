//! Differential test (dimension travel seen by another player): `probe3` goes to the Nether, `probe` follows it and p3 watches the
//! arrival (`dimwatch`: ScenarioDimwatch, 900 ticks: past the tracker's forced teleport, which comes after 400 evaluations at one per two
//! ticks). Every packet, the player's state, the entities and Randoms of all three worlds match the original's
//! (oracle/golden/worlddimwatch.golden), the watcher's connection (`sent3`) included. In the original the watcher gets the spawn packet at
//! the position the traveller had BEFORE the portal forcer moved it (the destination's coordinates, the old y), and the tracker's first
//! tick (`ticks == 0`) sends no teleport: the traveller stays misplaced for the watcher until the forced teleport (a vanilla quirk).

mod common;
use common::dims::run_dims;

#[test]
fn dimwatch_matches_oracle() {
    let seen = run_dims("worlddimwatch.golden", 900, &mut |run, _t| {
        run.server.net().allow_flight = true;
        run.server.net().fix_traveller_position = false;
    }, &mut |_run, _t| {});
    eprintln!("dimwatch: {seen:?}");
    assert!(seen.hops >= 1, "the player changed dimension {} times", seen.hops);
    eprintln!("dimwatch: {} packets in 900 ticks identical", seen.packets);
}
