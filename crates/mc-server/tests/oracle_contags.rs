//! Differential test (D196): stacks with tags scatter when their container is broken, and a player skull keeps its owner
//! (oracle/golden/worldcontags.golden, ScenarioContags). A chest, a furnace, a dispenser and a hopper holding an enchanted
//! sword and a named stack of cobblestone throw them out as pieces that all carry the tag (`onRemoved` copies it); the
//! brewing stand's pieces do not; a skull of "Notch" drops a player head with `SkullOwner`, a skull without an owner a plain
//! one. The packets of both connections and every entity's state match the original's.

mod common;
mod stage;

#[test]
fn contags_matches_oracle() {
    stage::run_stage("worldcontags.golden", 60, "contags", |_run, _t| {});
}
