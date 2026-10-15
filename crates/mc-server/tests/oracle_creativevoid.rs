//! Differential test (D230): a creative player is killed by the void and by `/kill` (`DamageSource.OUT_OF_WORLD` passes
//! `abilities.invulnerable`; `PlayerEntity.applyDamage` only looks at the entity's own `invulnerable` flag), then respawns
//! (oracle/golden/worldcreativevoid.golden, ScenarioCreativevoid).

mod common;
mod stage;

#[test]
fn creativevoid_matches_oracle() {
    stage::run_stage("worldcreativevoid.golden", 200, "creativevoid", |_run, _t| {});
}
