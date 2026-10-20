//! Differential test (NP6, mob AI states; oracle/golden/worldnpmob.golden, ScenarioNpmob): the horse states the port stopped at, in
//! one run. A player rides a tame saddled horse with Jump Boost II and jumps it twice (the effect adds `(amplifier + 1) * 0.1F` to
//! the jump), then kills a tame chested donkey with a sword and clicks the dying animal while sneaking (`die` clears the chest flag
//! and keeps the 17 slots: the horse menu opens over a chest that does not fit the animal), three pens hold a bred foal that looks
//! for the nearest bred horse (its path is the old AI's field, which a horse never reads), two a leashed horse eating hay
//! (`updateForLeashLength` stops it beyond 6 blocks only). The packets and every entity's state match the original's.

mod common;
mod stage;

use mc_core::entity::{Entity, MobKind};
use std::collections::HashMap;

#[test]
fn npmob_matches_oracle() {
    let (mut boosted_jumps, mut stopped_eating, mut kept_eating, mut menu_ticks) = (0, 0, 0, 0);
    let mut in_air: HashMap<i32, bool> = HashMap::new();
    let mut seen: HashMap<i32, i32> = HashMap::new();
    stage::run_stage("worldnpmob.golden", 230, "npmob", |run, t| {
        let w = &run.server.world;
        for e in w.entity_map.values() {
            let Entity::PathMob(m) = e else { continue };
            if m.kind != MobKind::Horse {
                continue;
            }
            let (nid, h) = (m.base.network_id, m.living.horse.as_ref().expect("a horse"));
            // the ridden horse leaves the ground with the effect on
            if m.base.rider.is_some() && m.living.has_effect(8) && h.in_air && in_air.insert(nid, true) != Some(true) {
                boosted_jumps += 1;
            }
            // the leashed horse made with `EatingHaystack`: its first tick (leash 8 blocks: stops, 5 blocks: keeps)
            if m.living.leashed && !seen.contains_key(&nid) {
                if h.flag(32) {
                    kept_eating += 1;
                } else {
                    stopped_eating += 1;
                }
            }
            seen.entry(nid).or_insert(t);
        }
        if let Some(Entity::Player(p)) = w.entity_map.get(&run.eid) {
            if let Some(menu) = p.open_menu.as_ref() {
                if let mc_core::menu::MenuKind::Horse(c) = &menu.kind {
                    if let Some(Entity::PathMob(m)) = w.entity_map.get(&c.horse) {
                        if !m.living.horse.as_ref().expect("a horse").flag(8) && c.size == 17 {
                            menu_ticks += 1;
                        }
                    }
                }
            }
        }
    });
    eprintln!("npmob: {boosted_jumps} boosted jumps, {stopped_eating} leashed horses stopped eating, {kept_eating} kept eating, {menu_ticks} ticks of a horse menu over a dead chested donkey");
    assert!(boosted_jumps >= 1, "no ridden horse with the effect ever jumped");
    assert!(stopped_eating >= 1, "no leashed horse stopped eating");
    assert!(kept_eating >= 1, "no leashed horse kept eating");
    assert!(menu_ticks >= 1, "the horse menu never opened over the dead chested donkey");
}
