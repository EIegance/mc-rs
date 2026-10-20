//! Differential test (NP8, batch B6): arms of the ender dragon's parts that were left unported - a saddle used on the dragon (`SaddleItem.attack`
//! counts as the item used), the parts in lava (`takeLavaDamage`: `LAVA` for 4, which turns the dragon, and burning for 15 s) and below y -64
//! (`voidTick` -> `remove()`), all in the `Entity.baseTick` order water, fire timer, lava, void (oracle/golden/worldnp8end.golden,
//! ScenarioNp8end). Every packet, the player's state and the entities, the dragon's fields and the Randoms of both worlds match the original's.

mod common;
use common::end::run_end;

#[test]
fn np8end_matches_oracle() {
    let total = run_end("worldnp8end.golden", 200, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("np8end: {total} packets in 200 ticks identical");
}
