//! Differential test (D22x): a chest minecart and a hopper minecart with full stacks on a detector rail give a comparator beside
//! the rail the analog signal of their contents (a lamp lights and goes out); the carts are broken by sword hits
//! (oracle/golden/worldcartdet.golden, ScenarioCartdet). The packets of both connections and every entity's state match the
//! original's.

#[allow(dead_code)]
mod common;
mod stage;

#[test]
fn cartdet_matches_oracle() {
    stage::run_stage("worldcartdet.golden", 100, "cartdet", |_run, _t| {});
}
