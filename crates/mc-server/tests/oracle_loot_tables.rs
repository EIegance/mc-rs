//! ST-6: the oracle's mob drops again, with every drop rolled through the vanilla loot tables instead of the 1.6.4 code (`mc_core::loot`, the switch
//! `force_vanilla_tables`). The tables must draw the same numbers in the same order, so the original's drops of every kind (Looting 0 to 3: the
//! zombie's flesh, the spider's eyes, the slime, the ghast, the horse's draw ... and the witch's three-step roll) come out identical, packet for
//! packet. (The chest tables have `mc-core/tests/loot_tables_exact.rs`; `MC_LOOT_FORCE_TABLES=1` runs any other oracle test this way.)

mod common;
mod mob_run;
use mob_run::Opts;

fn forced() {
    mc_core::loot::force_vanilla_tables(true);
}

#[test]
fn looting0_through_the_tables_matches_oracle() {
    forced();
    mob_run::run("worldlooting0.golden", Opts { ticks: 3260, ..Default::default() });
}

#[test]
fn looting1_through_the_tables_matches_oracle() {
    forced();
    mob_run::run("worldlooting1.golden", Opts { ticks: 3260, ..Default::default() });
}

#[test]
fn looting2_through_the_tables_matches_oracle() {
    forced();
    mob_run::run("worldlooting2.golden", Opts { ticks: 3260, ..Default::default() });
}

#[test]
fn looting3_through_the_tables_matches_oracle() {
    forced();
    mob_run::run("worldlooting3.golden", Opts { ticks: 3260, ..Default::default() });
}

#[test]
fn witch_through_the_tables_matches_oracle() {
    forced();
    mob_run::run("worldwitch.golden", Opts { ticks: 420, limit: Some(419), time_of_day: Some(16000), ..Default::default() });
}
