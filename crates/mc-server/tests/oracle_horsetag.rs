//! Differential test (parity read 2026-11-12, animals rows 1 and 2): the held item's own `interact` on a horse and the lead's
//! `isTameable` (ScenarioHorsetag, oracle/golden/worldhorsetag.golden). A name tag names a wild horse (no anger), a tame adult horse
//! (the player is not put on its back) and a wild zombie horse (its interactMob is false); an unnamed tag angers a wild horse; a
//! lead ties a rearing horse (`isTameable` is `!isAngryHorse()`: the zombie and skeleton horse types only) and is refused by the
//! zombie and the skeleton horse. Every packet of both connections and every entity's state match the original's.

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

#[test]
fn horsetag_matches_oracle() {
    d164::run_scenario("worldhorsetag.golden", 60, "horsetag", d164::Hooks::none());
}
