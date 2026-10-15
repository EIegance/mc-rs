//! Differential test (D230): `/tp` far into ungenerated terrain (three times) as a creative flier: the chunks round the new position
//! are generated, populated (unsupported sand and gravel included) and sent as the original does (oracle/golden/worldtpfar.golden,
//! ScenarioTpfar).

mod common;
mod stage;

#[test]
fn tpfar_matches_oracle() {
    let mut falls = 0usize;
    stage::run_stage("worldtpfar.golden", 340, "tpfar", |run, _t| {
        falls = falls.max(run.server.world.spawned_falling_blocks.len());
    });
    eprintln!("tpfar: 340 ticks identical to the original; falling-block entities made by first-load ticks: {falls}");
}
