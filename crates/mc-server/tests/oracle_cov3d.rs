//! Differential test (COV3d; oracle/golden/worldcov3d.golden, ScenarioCov3d): pets, horses and spawners in one run. Wolves fed meat, bread
//! and dye, tamed with bones, bred, teleported to their owner from a sealed cell, wet in the rain and shaking once it stops; a wild horse
//! given horse armour; a ridden horse falling into a pit; spawners of a silverfish, a witch, an enderman, a blaze, a lava slime, a slime, a
//! ghast, a squid, an ocelot, horses (donkeys among them), a wolf with `SpawnData`, an ender dragon and of a name no entity has. The packets
//! and every entity's state match the original's.

#[allow(dead_code)]
mod common;
mod stage;

use mc_core::entity::{Entity, MobKind};
use std::collections::{BTreeMap, BTreeSet};

/// A wolf: the tick it was first seen tame, its last position, whether it was ever in love.
type Seen = (Option<i32>, (f64, f64), bool);
/// A wolf's traced state: tamed, sitting, love, health, age, wet.
type Trace = (bool, bool, i32, i32, i32, bool);

#[test]
fn cov3d_matches_oracle() {
    // per wolf (network id): the first tick it was seen tame (None: wild), its last position, whether it ever was in love
    let mut seen: BTreeMap<i32, Seen> = BTreeMap::new();
    let (mut shook, mut teleports, mut pups, mut donkeys, mut horses, mut dragons) = (0, 0, 0, 0, 0, 0);
    let (mut tamed_late, mut loves, mut min_health, mut angry_early) = (0, 0, 20.0f32, 0);
    let mut kinds = BTreeSet::new();
    let mut trace: BTreeMap<i32, Trace> = BTreeMap::new();
    stage::run_stage("worldcov3d.golden", 320, "cov3d", |run, t| {
        let w = &run.server.world;
        let (mut shaking, mut pup, mut donkey, mut horse) = (0, 0, 0, 0);
        for e in w.entity_map.values() {
            if let Entity::Player(p) = e {
                // (the fall of the ridden horse, before the dragon)
                if t < 200 {
                    min_health = min_health.min(p.living.health);
                }
                continue;
            }
            let Entity::PathMob(m) = e else { continue };
            kinds.insert(format!("{:?}", m.kind));
            match m.kind {
                MobKind::Wolf => {
                    let nid = m.base.network_id;
                    // (a trace of the first thirteen wolves' states, to read the scenario by)
                    if std::env::var("COV3D_TRACE").is_ok() {
                        let st = (m.tame.tamed, m.tame.sitting, m.in_love, m.living.health as i32, m.age, m.tame.wet);
                        let idx = trace.keys().position(|k| *k == nid).unwrap_or(trace.len());
                        if idx < 13 && trace.get(&nid) != Some(&st) {
                            eprintln!("tick {t}: wolf #{idx} (nid {nid}) tamed {} sitting {} love {} health {} age {} wet {}", st.0, st.1, st.2, st.3, st.4, st.5);
                            trace.insert(nid, st);
                        }
                    }
                    let at = (m.base.x, m.base.z);
                    let first = !seen.contains_key(&nid);
                    let entry = seen.entry(nid).or_insert((None, at, false));
                    if m.tame.tamed && entry.0.is_none() {
                        entry.0 = Some(t);
                        // (a wolf that was wild when it was first seen and is tame now)
                        if !first && t < 150 {
                            tamed_late += 1;
                        }
                    }
                    // a jump of more than 6 blocks in one tick: the teleport to the owner
                    if (entry.1 .0 - at.0).abs() + (entry.1 .1 - at.1).abs() > 6.0 {
                        teleports += 1;
                    }
                    entry.1 = at;
                    if m.in_love > 0 && !entry.2 {
                        entry.2 = true;
                        loves += 1;
                    }
                    shaking += m.tame.shaking as i32;
                    pup += m.living.baby as i32;
                }
                MobKind::Horse => {
                    horse += 1;
                    // the wild horse that was given horse armour at tick 8 rears (the angry sound)
                    angry_early += (t <= 12 && m.living.horse.as_ref().is_some_and(|h| h.angry_ticks > 0)) as i32;
                    donkey += m.living.horse.as_ref().is_some_and(|h| h.htype == 1) as i32;
                }
                MobKind::EnderDragon => dragons += 1,
                _ => {}
            }
        }
        shook += (shaking > 0) as i32;
        pups += (pup > 0) as i32;
        donkeys = donkeys.max(donkey);
        horses = horses.max(horse);
    });
    eprintln!(
        "cov3d: kinds {kinds:?}; {shook} ticks with a wolf shaking, {} wolves seen, {tamed_late} tamed with bones, {loves} in love, {teleports} teleports, {pups} ticks with a puppy, up to {horses} horses ({donkeys} donkeys), {dragons} ticks with a dragon, the player's health fell to {min_health}",
        seen.len()
    );
    assert!(shook >= 20, "no wolf shook");
    assert!(tamed_late >= 1, "no wild wolf was tamed");
    assert!(loves >= 1, "no wolf was in love");
    assert!(teleports >= 1, "no wolf was teleported to its owner");
    assert!(donkeys >= 1, "no horse spawned as a donkey");
    assert!(dragons >= 1, "no dragon spawned");
    assert!(min_health < 20.0, "the rider took no fall damage");
    assert!(angry_early >= 1, "the wild horse never reared after the horse armour");
    for k in ["Silverfish", "Witch", "Enderman", "Blaze", "MagmaCube", "Squid", "Ocelot"] {
        assert!(kinds.contains(k), "no {k} spawned");
    }
}
