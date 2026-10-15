//! Differential test (D241): a comparator reads a detector rail whose pressed bit is clear while a chest minecart stands on it
//! (the rail is released with flags 2 and a block beside the comparator changes in the same tick; D230 mutant
//! `redstone.rs:1083` `& 8 > 0` -> `>= 0`). The packets, the pending tick counts and every entity's state match the original's
//! (oracle/golden/worldcartdet2.golden, ScenarioCartdet2).

#[allow(dead_code)]
mod common;
mod stage;

#[test]
fn cartdet2_matches_oracle() {
    stage::run_stage("worldcartdet2.golden", 80, "cartdet2", |_run, _t| {});
}
