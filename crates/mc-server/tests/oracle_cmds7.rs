//! Differential test (F1-CMD): `/debug` (usage, "notStarted" before the profiler runs, start twice, tab completion, permission level 3,
//! the console) against oracle/golden/worldcmds7.golden (ScenarioCmds7). A successful `stop` carries wall-clock seconds and is not in it.

mod common;
mod stage;

#[test]
fn cmds7_matches_oracle() {
    stage::run_stage("worldcmds7.golden", 70, "cmds7", |run, t| {
        stage::compare_pstate(run, t);
    });
}

/// A successful `/debug stop` (its text carries wall-clock seconds, so the golden cannot hold it): the profiler starts at the tick after
/// `start`, `stop` says how many ticks went by since, and a second `stop` finds the profiler off.
#[test]
fn debug_stop_reports_the_ticks_since_start() {
    use mc_core::biome_layer::WorldGeneratorType;
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut server = mc_server::Server::new(started.world, 3, 20, 16);
    server.net().arbitrary_attr_hashes = true;
    server.net().lang = mc_server::commands::Lang::load(
        b"commands.debug.start=Started debug profiling\ncommands.debug.stop=Stopped debug profiling after %.2f seconds (%d ticks)\ncommands.debug.notStarted=Can't stop profiling when we haven't started yet!\n",
    );
    server.login("probe");
    server.tick();
    server.net().pending_console.push("debug start".into());
    server.tick();
    server.tick();
    server.tick();
    server.net().pending_console.push("debug stop".into());
    server.tick();
    server.net().pending_console.push("debug stop".into());
    server.tick();
    let lines = server.net().console_lines.clone();
    let stop = lines.iter().find(|l| l.starts_with("Stopped debug profiling after ")).unwrap_or_else(|| panic!("no stop line in {lines:?}"));
    assert!(stop.ends_with(" seconds (3 ticks)"), "{stop}");
    assert!(lines.iter().any(|l| l == "Can't stop profiling when we haven't started yet!"), "{lines:?}");
    assert!(!server.net().profiler_on);
}
