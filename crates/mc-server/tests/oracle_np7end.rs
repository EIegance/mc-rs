//! Differential tests (NP7): end portals. `np7endtail` (ScenarioNp7endtail): what is left of the tick of an entity that crossed an end
//! portal block, run in the End (a cactus and fire in the destination, a mob whose death throes end in the tick it touches the portal,
//! an arrow stuck in the end portal block). `np7enddead` / `np7endsleep`: a dead and a sleeping player on an end portal. Every packet,
//! the player's state, and the entities and Randoms of both worlds match the original's.

mod common;
use common::end::run_end;

#[test]
fn np7_end_tails_match_oracle() {
    let total = run_end("worldnp7endtail.golden", 110, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("np7endtail: {total} packets in 110 ticks identical");
}

#[test]
fn np7_dead_player_on_an_end_portal_matches_oracle() {
    let total = run_end("worldnp7enddead.golden", 50, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("np7enddead: {total} packets in 50 ticks identical");
}

#[test]
fn np7_sleeping_player_on_an_end_portal_matches_oracle() {
    let total = run_end("worldnp7endsleep.golden", 60, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("np7endsleep: {total} packets in 60 ticks identical");
}
