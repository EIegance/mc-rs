//! DMD-2 off-gate (design section 9, item 2): the extension ON, in the ways that leave every mob vanilla (players exempt; every curve starting at level 10000), against the goldens of `oracle_cavespider.rs` and `oracle_crowdsoak.rs`. The probe players earn experience in these
//! runs, so the default config would (rightly) scale them; here no mob gets a modifier, no Packet 44 changes, nothing moves: the packets, every entity's state and the player's state are the
//! original's, byte for byte, as with the extension off.

mod common;
mod mob_run;
use mob_run::{Dmd, Opts};

const SOAK: &[(u8, usize)] = &[(60, 10), (24, 30), (38, 150), (29, 80), (62, 400), (8, 10)];
const SOAK3: &[(u8, usize)] = &[(60, 8), (24, 30), (38, 50), (29, 30), (62, 400)];
const SOAK2: &[(u8, usize)] = &[(60, 3), (24, 30), (38, 100), (29, 60), (62, 300)];

#[test]
fn dmd_exempt_cavespider_matches_oracle() {
    mob_run::run("worldcavespider.golden", Opts { ticks: 500, limit: Some(499), dmd: Dmd::Exempt, ..Default::default() });
}

#[test]
fn dmd_nothing_unlocked_cavespider_matches_oracle() {
    mob_run::run("worldcavespider.golden", Opts { ticks: 500, limit: Some(499), dmd: Dmd::NothingUnlocked, ..Default::default() });
}

#[test]
fn dmd_exempt_crowdsoak_matches_oracle() {
    mob_run::run("worldcrowdsoak.golden", Opts { ticks: 900, min_packets: SOAK, dmd: Dmd::Exempt, ..Default::default() });
}

#[test]
fn dmd_nothing_unlocked_crowdsoak_matches_oracle() {
    mob_run::run("worldcrowdsoak.golden", Opts { ticks: 900, min_packets: SOAK, dmd: Dmd::NothingUnlocked, ..Default::default() });
}

#[test]
fn dmd_exempt_crowdsoak3_matches_oracle() {
    mob_run::run("worldcrowdsoak3.golden", Opts { ticks: 900, min_packets: SOAK3, dmd: Dmd::Exempt, ..Default::default() });
}

#[test]
fn dmd_nothing_unlocked_crowdsoak3_matches_oracle() {
    mob_run::run("worldcrowdsoak3.golden", Opts { ticks: 900, min_packets: SOAK3, dmd: Dmd::NothingUnlocked, ..Default::default() });
}

#[test]
fn dmd_exempt_crowdsoak2_matches_oracle() {
    mob_run::run("worldcrowdsoak2.golden", Opts { ticks: 900, min_packets: SOAK2, dmd: Dmd::Exempt, ..Default::default() });
}

#[test]
fn dmd_nothing_unlocked_crowdsoak2_matches_oracle() {
    mob_run::run("worldcrowdsoak2.golden", Opts { ticks: 900, min_packets: SOAK2, dmd: Dmd::NothingUnlocked, ..Default::default() });
}
