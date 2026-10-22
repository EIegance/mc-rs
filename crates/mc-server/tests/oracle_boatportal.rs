//! Differential test: boats drifting into a nether portal on a water current (`boatportal`: ScenarioBoatportal). An empty boat goes
//! through (`Entity.baseTick`'s portal step: a boat has no maximum time), a boat with the player in it and a boat with a cow on it do
//! not (`PortalBlock.onEntityCollision`: an entity with a rider or a vehicle is left alone). Every packet, the player's state, the
//! entities and Randoms of all three worlds match the original's (oracle/golden/worldboatportal.golden).

mod common;
use common::dims::run_dims;

#[test]
fn boatportal_matches_oracle() {
    let seen = run_dims("worldboatportal.golden", 130, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("boatportal: {seen:?}");
    eprintln!("boatportal: {} packets in 130 ticks identical", seen.packets);
}
