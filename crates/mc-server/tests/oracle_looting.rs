//! Differential test (S5, G8): mobs killed with a Looting 0 .. 3 sword (oracle/golden/worldlooting{0..3}.golden, LootingBase): the drops of
//! every kind (`dropItems(hitByPlayer, looting)`), the equipment drops (`nextFloat() - looting * 0.01F`), the rare drop (`nextInt(200) -
//! looting < 5`, pinned) and the experience, with both connections and every entity's state.

mod common;
mod mob_run;
use mob_run::Opts;

#[test]
fn looting0_matches_oracle() {
    mob_run::run("worldlooting0.golden", Opts { ticks: 3260, ..Default::default() });
}

#[test]
fn looting1_matches_oracle() {
    mob_run::run("worldlooting1.golden", Opts { ticks: 3260, ..Default::default() });
}

#[test]
fn looting2_matches_oracle() {
    mob_run::run("worldlooting2.golden", Opts { ticks: 3260, ..Default::default() });
}

#[test]
fn looting3_matches_oracle() {
    mob_run::run("worldlooting3.golden", Opts { ticks: 3260, ..Default::default() });
}
