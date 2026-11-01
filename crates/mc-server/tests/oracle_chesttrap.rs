//! Differential test: trapped chests (id 146, single and double) viewed live by two players while stacks are moved by
//! either viewer and by hoppers (oracle/golden/worldchesttrap.golden, ScenarioChesttrap). A trapped chest shares the chest's
//! block entity and menu: the open window shows every change of the container to every viewer, as a normal chest does.

mod common;
mod stage;

#[test]
fn chesttrap_matches_oracle() {
    stage::run_stage("worldchesttrap.golden", 100, "chesttrap", |_run, _t| {});
}
