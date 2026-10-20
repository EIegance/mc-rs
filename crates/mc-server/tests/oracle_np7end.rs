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
fn np7_end_tails_cases_match_oracle() {
    // T10b: an armoured mob pricked by a cactus (the armour softens it), a mob that meets the End's fire on a column of its own, a burning
    // mob that is in water when it crosses (the fizz)
    let total = run_end("worldnp7endtail2.golden", 80, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("np7endtail2: {total} packets in 80 ticks identical");
}

#[test]
fn np7_burning_mobs_from_the_end_in_the_rain_match_oracle() {
    // T10b: the rest of the move of a burning mob that crossed an end portal block in the End runs in the overworld, in the rain, where a second
    // player hears it: the rain on the feet and the head, or on the head only (a half slab in the cell the feet are in), puts it out with the
    // fizz; a fire block in the cell the feet are in hurts it
    let total = run_end("worldnp7endrain.golden", 100, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("np7endrain: {total} packets in 100 ticks identical");
}

#[test]
fn np7_player_with_almost_no_health_on_an_end_portal_matches_oracle() {
    // T10b: alive with 0.05 health, the End's platform stops his motion as for a healthy player
    let total = run_end("worldnp7endlow.golden", 50, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("np7endlow: {total} packets in 50 ticks identical");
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
