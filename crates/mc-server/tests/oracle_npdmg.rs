//! Differential test (NP3, the damage matrix; oracle/golden/worldnpdmg.golden, ScenarioNpdmg): the combat paths that stopped the
//! port, in one run. A wither is hit by an arrow with no shooter (an attacker that is no living entity) and by one a removed
//! (undead) skeleton shot, a player in thorns armour shoots an arrow straight up and it falls back on him (the thorns hurt the
//! victim itself), a skeleton in thorns armour is hit by its own arrow, a wither skull with no shooter hits a ghast's fireball with
//! no shooter (magic damage to a fireball), and a lightning bolt strikes an ender crystal (`takeDamage(FIRE, 5)`: it explodes). The
//! packets and every entity's state match the original's.

mod common;
mod stage;

use mc_core::entity::{Entity, MobKind};

#[test]
fn npdmg_matches_oracle() {
    let (mut own_player, mut own_mob, mut wither_hits, mut crystals) = (0, 0, 0, 0);
    let mut last_health = 20.0f32;
    let mut wither_hp = 300.0f32;
    let mut crystal_seen = false;
    stage::run_stage("worldnpdmg.golden", 380, "npdmg", |run, t| {
        let w = &run.server.world;
        // the player hurt by his own arrow (124 to 210)
        if let Some(Entity::Player(p)) = w.entity_map.get(&run.eid) {
            if p.living.health < last_health && (124..210).contains(&t) {
                own_player += 1;
            }
            last_health = p.living.health;
        }
        for e in w.entity_map.values() {
            match e {
                // the skeleton in thorns armour hurt by its own arrows (210 to 275)
                Entity::PathMob(m) if m.kind == MobKind::Skeleton && (210..275).contains(&t) && m.living.health < 20.0 => own_mob += 1,
                // the wither hit by the arrows with no shooter (30, 55) and not hurt by the removed skeleton's (62)
                Entity::PathMob(m) if m.kind == MobKind::Wither => {
                    if m.living.health < wither_hp {
                        wither_hits += 1;
                    }
                    wither_hp = m.living.health;
                }
                Entity::Crystal(c) if !c.base.removed => crystal_seen = true,
                _ => {}
            }
        }
        if t > 332 && crystal_seen && !w.entity_map.values().any(|e| matches!(e, Entity::Crystal(c) if !c.base.removed)) {
            crystals += 1;
        }
    });
    eprintln!("npdmg: the player hurt {own_player} times, the skeleton {own_mob} ticks, the wither {wither_hits} times, the crystal gone {crystals} ticks");
    assert!(own_player >= 1, "the player was never hurt by his own arrow");
    assert!(own_mob >= 1, "the skeleton was never hurt");
    assert!(wither_hits >= 1, "the wither was never hurt");
    assert!(crystals >= 1, "the crystal never exploded");
}
