//! Differential test (A1, the statistics and achievements the server sends: packet 200): `statmine` (ScenarioStatmine,
//! oracle/golden/worldstatmine.golden). A survival player mines 84 blocks, each with a tool that breaks on its first use or by hand:
//! the mined-block statistic (merged blocks share one, crops, doors, signs, wire and more have none, the snow layer's comes
//! after its drop), the used-item and broken-item statistics of the tool, shears on leaves, tall grass and vines. The packets of both
//! connections and every entity's state match the original's.

mod common;
mod stage;

#[test]
fn statmine_matches_oracle() {
    stage::run_stage("worldstatmine.golden", 1000, "statmine", |_run, _t| {});
}
