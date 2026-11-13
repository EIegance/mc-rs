//! Differential test (parity read of the commands): selector error paths (`@r[c=-1]`, `@f[c=2]`), Unicode digits and hex floats in the
//! number parsers, one supplementary character in `kick` / `ban-ip` / `pardon-ip`, the wrapping selector distance and the `Double.toString`
//! texts, against oracle/golden/worldcmds8.golden (ScenarioCmds8).

mod common;
mod stage;

#[test]
fn cmds8_matches_oracle() {
    stage::run_stage("worldcmds8.golden", 70, "cmds8", |run, t| {
        stage::compare_pstate(run, t);
    });
}
