//! Differential test (B2, mutation campaign): the end of a wither's 220 ticks of invulnerability (oracle/golden/worldwitherinv.golden,
//! ScenarioWitherinv). The player hits the wither on every tick from 285 to 315: refused while the counter is above 0 (the mutant
//! "above 1" lets the blow of the very last tick through), then 7 damage and the hurt resistance window. The packets and every entity's state
//! (with its Random) match the original's.

mod common;
mod stage;

use mc_core::entity::{Entity, MobKind};

#[test]
fn witherinv_matches_oracle() {
    let mut nbts = 0usize;
    let mut over_at = None;
    let mut hurt_at = None;
    stage::run_stage("worldwitherinv.golden", 340, "witherinv", |run, t| {
        nbts += stage::wither::check_nbt(run, t);
        for e in run.server.world.entity_map.values() {
            if let Entity::PathMob(m) = e {
                if m.kind == MobKind::Wither {
                    let inv = m.living.wither.as_ref().map_or(1, |x| x.invulnerability);
                    if inv == 0 && over_at.is_none() {
                        over_at = Some(t);
                    }
                    if inv == 0 && m.living.health < 299.0 && t >= 285 && hurt_at.is_none() {
                        hurt_at = Some(t);
                    }
                }
            }
        }
    });
    let (over, hurt) = (over_at.expect("the summoning ended"), hurt_at.expect("the wither was hurt once the summoning was over"));
    assert!((285..=315).contains(&over), "the summoning ended inside the window of blows: {over}");
    assert!(hurt >= over);
    eprintln!("witherinv: summoning over at {over}, hurt at {hurt}, {nbts} saved");
}
