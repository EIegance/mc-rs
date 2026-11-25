//! VOX-CLERIC-SUMMON tests (`minions.rs`): the cast only in a village fight, the mix, the cooldown, the end of a minion, who a minion fights, nothing saved, nothing dropped.

use super::combat_tests::{guard_at, run, village_world, zombie_at};
use super::minions::*;
use super::walk_tests::spawn;
use super::*;
use crate::vox_ext::types::{duty, flag};
use std::sync::Arc;

fn cleric_at(w: &mut World, x: f64, z: f64, level: i32) -> u64 {
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Cleric;
    v.level = level;
    v.bell = Some([0, 61, 0]);
    spawn(w, x, z, v)
}

/// A village with an armed guard on duty at (8, 0) and a master cleric at (-6, 0); no cleric splashes (they are another part).
fn scene() -> (World, u64, u64) {
    let mut w = village_world();
    Arc::make_mut(&mut w.vox.as_mut().unwrap().cfg).parts.cleric_magic = false;
    let g = guard_at(&mut w, [8, 61, 0], 8.5, 0.5, 3, None);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&g) {
        let v = Arc::make_mut(m.vil.vox.as_mut().unwrap());
        v.duty = duty::ON;
        v.guard.as_mut().unwrap().weapon_tier = 1;
    }
    let c = cleric_at(&mut w, -6.5, 0.5, 5);
    (w, g, c)
}

fn summon_cd(w: &World, id: u64) -> i64 {
    match w.entity_map.get(&id) {
        Some(Entity::PathMob(m)) => m.vil.vox.as_ref().map_or(0, |v| v.summon_cd),
        _ => 0,
    }
}

fn minions(w: &World) -> Vec<u64> {
    let mut v: Vec<u64> = w.entity_map.iter().filter(|(_, e)| matches!(e, Entity::PathMob(m) if m.living.minion && !m.base.removed)).map(|(id, _)| *id).collect();
    v.sort_unstable();
    v
}

fn player_at(w: &mut World, name: &str, x: f64, z: f64) -> u64 {
    let mut p = w.new_server_player(name, (0, 60, 0), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, x, 61.0, z, 0.0, 0.0);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    let id = w.add_player_entity(Entity::Player(Box::new(p)));
    w.player_ids.push(id);
    w.players.push((x, 61.0, z));
    id
}

#[test]
fn the_mix_follows_the_threat() {
    let t = |enemies, melee, skeletons, high, runners| Threat { enemies, melee, skeletons, high, runners };
    // a melee crowd: brutes, three of them against six or more
    assert_eq!(mix(&t(3, 3, 0, 0, 0)), [MinionKind::Brute, MinionKind::Brute]);
    assert_eq!(mix(&t(6, 6, 0, 0, 0)), [MinionKind::Brute, MinionKind::Brute, MinionKind::Brute]);
    // skeletons, or an enemy up high: an archer first
    assert_eq!(mix(&t(2, 0, 2, 0, 0))[0], MinionKind::Archer);
    assert_eq!(mix(&t(1, 1, 0, 1, 0))[0], MinionKind::Archer);
    // a fast runner: a spider
    assert!(mix(&t(1, 1, 0, 0, 1)).contains(&MinionKind::Spider));
    // everything at once: an archer, a spider, a brute
    assert_eq!(mix(&t(7, 4, 1, 0, 1)), [MinionKind::Archer, MinionKind::Spider, MinionKind::Brute]);
    // a lone zombie: two brutes
    assert_eq!(mix(&t(1, 1, 0, 0, 0)), [MinionKind::Brute, MinionKind::Brute]);
}

#[test]
fn no_minions_without_a_village_fight() {
    // a hostile near but no guard fighting it and no siege: no cast
    let mut w = village_world();
    Arc::make_mut(&mut w.vox.as_mut().unwrap().cfg).parts.cleric_magic = false;
    let c = cleric_at(&mut w, -6.5, 0.5, 5);
    zombie_at(&mut w, 14.5, 0.5);
    for t in 0..300 {
        run(&mut w, t, 1);
        assert!(minions(&w).is_empty(), "tick {t}");
    }
    assert_eq!(summon_cd(&w, c), 0);
}

#[test]
fn only_a_master_cleric_casts_and_only_with_the_switch_on() {
    for (level, switch) in [(4, true), (5, false)] {
        let (mut w, _g, c) = scene();
        Arc::make_mut(&mut w.vox.as_mut().unwrap().cfg).parts.summon = switch;
        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&c) {
            Arc::make_mut(m.vil.vox.as_mut().unwrap()).level = level;
        }
        zombie_at(&mut w, 14.5, 0.5);
        for t in 0..400 {
            run(&mut w, t, 1);
            assert!(minions(&w).is_empty(), "level {level}, switch {switch}, tick {t}");
        }
    }
}

#[test]
fn the_casting_arms_come_down_when_the_switch_goes_off_in_the_middle_of_a_cast() {
    let (mut w, _g, c) = scene();
    zombie_at(&mut w, 14.5, 0.5);
    let casting = |w: &World| matches!(w.entity_map.get(&c), Some(Entity::PathMob(m)) if m.vil.vox.as_ref().is_some_and(|v| v.flags & flag::CASTING_NOW != 0));
    let mut t = 0;
    while !casting(&w) {
        run(&mut w, t, 1);
        t += 1;
        assert!(t < 200, "the cleric never started to cast");
    }
    Arc::make_mut(&mut w.vox.as_mut().unwrap().cfg).parts.summon = false;
    for _ in 0..3 {
        run(&mut w, t, 1);
        t += 1;
    }
    assert!(!casting(&w), "the arms are down");
}

#[test]
fn a_master_cleric_conjures_spectral_minions_when_guards_fight() {
    let (mut w, g, c) = scene();
    let z = zombie_at(&mut w, 14.5, 0.5);
    let (mut most, mut cast_seen, mut first) = (0usize, false, None);
    for t in 0..400 {
        run(&mut w, t, 1);
        if let Some(Entity::PathMob(m)) = w.entity_map.get(&c) {
            cast_seen |= m.vil.vox.as_ref().is_some_and(|v| v.flags & flag::CASTING_NOW != 0);
        }
        let n = minions(&w).len();
        if n > 0 && first.is_none() {
            first = Some(t);
        }
        most = most.max(n);
    }
    assert!(cast_seen, "the cleric raised its arms (the cast bit)");
    assert!((2..=3).contains(&most), "two or three minions, got {most}");
    let t0 = first.expect("minions appeared");
    // (the cast is 30 ticks and the cleric acts every 10th: not before the cast is over)
    assert!(t0 >= CAST_TICKS, "conjured at {t0}");
    // the cooldown is set from the conjuring
    let cd = summon_cd(&w, c);
    assert_ne!(cd, 0, "cooldown");
    assert!(cd >= t0 + COOLDOWN - 10 && cd <= t0 + COOLDOWN + 10, "cooldown {cd} for a conjuring at {t0}");
    let _ = (g, z);
}

#[test]
fn a_minion_is_spectral_half_health_no_pickup_not_saved_and_leaves_nothing() {
    let (mut w, _g, _c) = scene();
    let m = w.vox_minion_build(MinionKind::Brute, (0.5, 61.0, 6.5), 0.0);
    let full = w.new_animal(MobKind::Zombie, 0.0, 61.0, 0.0).living.max_health;
    assert!(m.living.minion && m.living.persistent && !m.living.pickup_loot);
    assert_eq!(m.living.max_health, full * 0.5);
    assert_eq!(m.living.health, m.living.max_health);
    assert!(m.targets.goals.is_empty(), "no vanilla targets");
    assert!(m.goals.goals.iter().all(|(_, g)| !matches!(g, crate::entity::Goal::AvoidSunlight | crate::entity::Goal::BreakDoor { .. })));
    let id = w.add_entity_id(Entity::PathMob(Box::new(m))).expect("added");
    // not a monster for any scan, never saved
    assert_eq!(super::super::entities::section_class::of(&w.entity_map[&id]) & super::super::entities::section_class::MONSTER, 0);
    assert!(crate::entity_nbt::write_entity_for_chunk(&w, &w.entity_map[&id]).is_none());
    // dies without drops or experience
    let before = w.entity_map.len();
    assert!(w.kill_entity(id));
    for t in 0..60 {
        run(&mut w, t, 1);
    }
    assert!(!w.entity_map.values().any(|e| matches!(e, Entity::Item(_) | Entity::XpOrb(_))), "nothing dropped");
    assert!(w.entity_map.len() <= before);
}

#[test]
fn a_minion_fights_hostiles_and_listed_aggressors_only() {
    let (mut w, g, c) = scene();
    let vil = w.vox_minion_build(MinionKind::Brute, (0.5, 61.0, 0.5), 0.0);
    let id = w.add_entity_id(Entity::PathMob(Box::new(vil))).expect("added");
    let other = w.vox_minion_build(MinionKind::Archer, (1.5, 61.0, 0.5), 0.0);
    w.add_entity_id(Entity::PathMob(Box::new(other))).expect("added");
    let centre = (0, 61, 0);
    let golem = {
        let mut gm = w.new_animal(MobKind::IronGolem, 2.5, 61.0, 0.5);
        World::set_position_and_angles(&mut gm.base, &mut gm.living, 2.5, 61.0, 0.5, 0.0, 0.0);
        w.add_loaded_entity(Entity::PathMob(Box::new(gm)));
        w.next_entity_id
    };
    let innocent = player_at(&mut w, "Innocent", 3.5, 0.5);
    let pos = (0.5, 61.0, 0.5);
    // the guard, the cleric (a villager), the golem, the other minion and an innocent player: none is a target
    assert!(w.vox_minion_pick(id, pos, centre).is_none(), "guard {g}, cleric {c}, golem {golem}, player {innocent} are no targets");
    // a hostile mob is
    let z = zombie_at(&mut w, 8.5, 6.5);
    assert_eq!(w.vox_minion_pick(id, pos, centre), Some(z));
    // a player that hit a villager is, when there is no hostile left
    w.kill_entity(z);
    for t in 0..40 {
        run(&mut w, t, 1);
    }
    assert!(w.vox_minion_pick(id, pos, centre).is_none() || w.vox_minion_pick(id, pos, centre) != Some(innocent));
    let now = w.time;
    w.vox.as_mut().unwrap().rt.aggressors.insert((innocent, centre), now);
    assert_eq!(w.vox_minion_pick(id, pos, centre), Some(innocent), "the village's aggressor");
    // (the grudge of another village does not count)
    assert_eq!(w.vox_minion_pick(id, pos, (500, 61, 500)), None);
}

#[test]
fn minions_end_after_half_a_minute_or_when_nothing_is_left_to_fight() {
    let (mut w, _g, _c) = scene();
    let mk = |w: &mut World, x: f64| {
        let m = w.vox_minion_build(MinionKind::Brute, (x, 61.0, 6.5), 0.0);
        w.add_entity_id(Entity::PathMob(Box::new(m))).expect("added")
    };
    let (a, b) = (mk(&mut w, 0.5), mk(&mut w, 2.5));
    let now = w.time;
    let rt = &mut w.vox.as_mut().unwrap().rt.minions;
    rt.live.insert(a, Minion { owner: 0, centre: (0, 61, 0), expiry: now + LIFETIME, idle_since: None });
    rt.live.insert(b, Minion { owner: 0, centre: (0, 61, 0), expiry: now + 20, idle_since: None });
    // nothing to fight: both are gone after the idle wait, `b` already by its half minute
    let mut t = now;
    while t < now + IDLE_END + 30 {
        run(&mut w, t, 1);
        t += 1;
    }
    assert!(minions(&w).is_empty(), "no minion is left");
    assert!(w.vox.as_ref().unwrap().rt.minions.live.is_empty());
}

#[test]
fn a_minion_killed_by_a_player_drops_no_experience() {
    let (mut w, _g, _c) = scene();
    let m = w.vox_minion_build(MinionKind::Brute, (0.5, 61.0, 6.5), 0.0);
    let id = w.add_entity_id(Entity::PathMob(Box::new(m))).expect("added");
    // (the last blow was a player's: a real zombie drops its experience at the 20th tick of its death)
    let hit = |w: &mut World| {
        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
            m.living.player_hit_timer = 100;
        }
    };
    hit(&mut w);
    assert!(w.kill_entity(id));
    for t in 0..60 {
        hit(&mut w);
        run(&mut w, t, 1);
    }
    assert!(!w.entity_map.values().any(|e| matches!(e, Entity::XpOrb(_) | Entity::Item(_))), "no experience, no items");
}

#[test]
fn a_minion_calls_no_reinforcements_on_hard() {
    let (mut w, _g, _c) = scene();
    w.difficulty = 3;
    let attacker = crate::world::mobs::Attacker { id: 99, x: 3.0, y: 61.0, z: 3.0, player: true, living: true, looting: 0 };
    let zombies = |w: &World| w.entity_map.values().filter(|e| matches!(e, Entity::PathMob(m) if m.kind == MobKind::Zombie && !m.living.minion)).count();
    // a minion is built with the reinforcement chance at 0, and even with it forced up it returns first
    let mut m = w.vox_minion_build(MinionKind::Brute, (0.5, 61.0, 6.5), 0.0);
    assert_eq!(m.living.reinforcements, 0.0);
    m.living.reinforcements = 1.0;
    let before = zombies(&w);
    for _ in 0..40 {
        w.zombie_reinforcements_targets(&m.base, &mut m.living, (None, Some(99)), Some(attacker), None);
    }
    assert_eq!(zombies(&w), before, "no real zombie appeared");
}

#[test]
fn a_spider_minion_does_not_turn_on_the_player_who_hits_it() {
    let (mut w, _g, _c) = scene();
    let m = w.vox_minion_build(MinionKind::Spider, (0.5, 61.0, 2.5), 0.0);
    let id = w.add_entity_id(Entity::PathMob(Box::new(m))).expect("added");
    let pid = player_at(&mut w, "Innocent", 0.5, 4.0);
    let Some(Entity::Player(mut p)) = w.entity_map.remove(&pid) else { panic!("a player") };
    w.player_attack(&mut p, id);
    w.entity_map.insert(pid, Entity::Player(p));
    let Some(Entity::PathMob(m)) = w.entity_map.get(&id) else { panic!("the minion") };
    assert!(m.living.health < m.living.max_health, "the blow landed");
    assert_eq!(m.mob.walk_target, None, "no revenge on an innocent player");
}

#[test]
fn a_spider_minion_does_not_turn_on_a_shooter_through_the_generic_damage_path() {
    // arrows, thrown items and mob blows reach a monster through `pathmob_take_damage` (not `player_attack`)
    let (mut w, _g, _c) = scene();
    let m = w.vox_minion_build(MinionKind::Spider, (0.5, 61.0, 2.5), 0.0);
    let id = w.add_entity_id(Entity::PathMob(Box::new(m))).expect("added");
    let Some(Entity::PathMob(mut m)) = w.entity_map.remove(&id) else { panic!("the minion") };
    let atk = crate::world::mobs::Attacker { id: 777, x: 0.5, y: 61.0, z: 4.0, player: true, living: true, looting: 0 };
    assert!(w.pathmob_take_damage(&mut m, atk, 1.0), "the arrow landed");
    assert_eq!(m.mob.walk_target, None, "no revenge on the shooter");
    // control: the same hit on a real spider still sets the walk target
    m.living.minion = false;
    m.living.invulnerable_timer = 0;
    m.living.damaged_timer = 0;
    assert!(w.pathmob_take_damage(&mut m, atk, 1.0), "the second hit landed");
    assert_eq!(m.mob.walk_target, Some(777), "a plain spider does");
    w.entity_map.insert(id, Entity::PathMob(m));
}

#[test]
fn a_minions_arrow_flies_through_friends_and_stops_at_its_target() {
    let (mut w, g, c) = scene();
    let m = w.vox_minion_build(MinionKind::Archer, (0.5, 61.0, 2.5), 0.0);
    let id = w.add_entity_id(Entity::PathMob(Box::new(m))).expect("added");
    let player = player_at(&mut w, "Innocent", 0.5, 8.0);
    let z = zombie_at(&mut w, 0.5, 12.0);
    assert!(w.vox_arrow_passes(Some(id), g), "a guard");
    assert!(w.vox_arrow_passes(Some(id), c), "a villager");
    assert!(w.vox_arrow_passes(Some(id), player), "a player that is not its target");
    assert!(!w.vox_arrow_passes(Some(id), z), "a hostile mob");
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        m.mob.attack_target = Some(player);
    }
    assert!(!w.vox_arrow_passes(Some(id), player), "a player it is shooting at (a village attacker)");
}

#[test]
fn the_books_forget_the_casts_of_clerics_that_are_gone() {
    let (mut w, _g, _c) = scene();
    let now = w.time;
    w.vox.as_mut().unwrap().rt.minions.casting.insert(987_654, now + 5000);
    run(&mut w, 200, 1);
    assert!(!w.vox.as_ref().unwrap().rt.minions.casting.contains_key(&987_654));
}

/// Audit leftovers 1125 (S4 of 1124): the summoning cooldown is saved with the cleric, so a world reload (the entity written and read back, with a new entity id)
/// does not give a fresh cast at once.
#[test]
fn the_summon_cooldown_survives_a_save_and_a_reload() {
    use crate::world::vox::nbt::{vox_from_nbt, vox_to_nbt};
    let (mut w, _g, c) = scene();
    let until = w.time + COOLDOWN;
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&c) {
        Arc::make_mut(m.vil.vox.as_mut().unwrap()).summon_cd = until;
    }
    let saved = match w.entity_map.get(&c) {
        Some(Entity::PathMob(m)) => vox_to_nbt(m.vil.vox.as_ref().unwrap()),
        _ => unreachable!(),
    };
    let back = vox_from_nbt(&saved).expect("reads");
    assert_eq!(back.summon_cd, until, "the cooldown is in the record");
    // a V6 record (no key) loads ready
    let mut old = saved.clone();
    old.remove("Summon");
    assert_eq!(vox_from_nbt(&old).unwrap().summon_cd, 0);
    // and a cleric loaded with it does not cast while it runs
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&c) {
        *Arc::make_mut(m.vil.vox.as_mut().unwrap()) = back;
    }
    zombie_at(&mut w, 14.5, 0.5);
    for t in 0..400 {
        run(&mut w, t, 1);
        assert!(minions(&w).is_empty(), "tick {t}: the cooldown has not run out");
    }
}

/// Audit 1124 M1: a minion in a nether or end portal poofs; nothing crosses (a copy would be a real, saved mob). A real zombie in the nether portal does cross.
#[test]
fn a_minion_in_a_portal_poofs_and_nothing_crosses() {
    for (portal, minion) in [(90, true), (119, true), (90, false)] {
        let (mut w, _g, _c) = scene();
        let mut m = w.vox_minion_build(MinionKind::Brute, (20.5, 61.0, 0.5), 0.0);
        m.living.minion = minion;
        let id = w.add_entity_id(Entity::PathMob(Box::new(m))).expect("added");
        let now = w.time;
        if minion {
            w.vox.as_mut().unwrap().rt.minions.live.insert(id, Minion { owner: 0, centre: (0, 61, 0), expiry: now + LIFETIME, idle_since: None });
        }
        super::walk_tests::put(&mut w, 20, 61, 0, portal, 0);
        let mut sent = false;
        for t in 0..6 {
            if let Some(e) = w.entity_map.get_mut(&id) {
                e.base_mut().in_portal = portal == 90;
            }
            run(&mut w, t, 1);
            sent |= !w.pending_transfers.is_empty();
            if minion {
                assert!(w.pending_transfers.is_empty(), "portal {portal}: nothing crosses (tick {t})");
            }
        }
        if minion {
            assert!(w.entity_map.get(&id).is_none_or(|e| e.base().removed), "portal {portal}: the minion is gone");
            assert!(w.vox.as_ref().unwrap().rt.minions.live.is_empty());
        } else {
            assert!(sent, "control: a real zombie in a portal block does cross");
        }
    }
}

/// Audit 1124 M1: a minion has no saved form, whoever asks (the dimension copy asks `write_entity`).
#[test]
fn a_minion_has_no_nbt_at_all() {
    let (mut w, _g, _c) = scene();
    let m = w.vox_minion_build(MinionKind::Brute, (0.5, 61.0, 6.5), 0.0);
    let id = w.add_entity_id(Entity::PathMob(Box::new(m))).expect("added");
    assert!(crate::entity_nbt::write_entity(&w.entity_map[&id]).is_none());
    assert!(crate::entity_nbt::write_entity_with_rider(&w.entity_map[&id]).is_none());
}

/// Audit 1124 S1: the revenge of a hit zombie calls the idle zombies of 40 blocks, and no idle minion among them (it would turn on the guard or the player).
#[test]
fn a_hit_zombies_call_does_not_turn_an_idle_minion_on_the_attacker() {
    for minion in [true, false] {
        let (mut w, _g, _c) = scene();
        let hit = zombie_at(&mut w, 24.5, 0.5);
        let mut m = w.vox_minion_build(MinionKind::Brute, (26.5, 61.0, 0.5), 0.0);
        m.living.minion = minion;
        let idle = w.add_entity_id(Entity::PathMob(Box::new(m))).expect("added");
        let p = player_at(&mut w, "Hitter", 24.5, 3.5);
        if let Some(Entity::PathMob(z)) = w.entity_map.get_mut(&hit) {
            z.living.attacker = Some(p);
            z.living.last_attacked_time = 3;
        }
        for t in 0..4 {
            run(&mut w, t, 1);
        }
        let Some(Entity::PathMob(i)) = w.entity_map.get(&idle) else { panic!("the idle mob") };
        assert_eq!(i.mob.attack_target.is_none(), minion, "minion {minion}: the zombie's call reaches only real zombies ({:?})", i.mob.attack_target);
    }
}

/// Audit 1124 S2: a brute or a spider minion never melees a creeper (it would blow up in the village); an archer minion shoots one.
#[test]
fn only_an_archer_minion_takes_a_creeper() {
    let (mut w, _g, _c) = scene();
    let mut make = |k: MinionKind| {
        let m = w.vox_minion_build(k, (0.5, 61.0, 0.5), 0.0);
        w.add_entity_id(Entity::PathMob(Box::new(m))).expect("added")
    };
    let (brute, archer, spider) = (make(MinionKind::Brute), make(MinionKind::Archer), make(MinionKind::Spider));
    let c = super::fight_polish_tests::creeper_at(&mut w, 8.5, 0.5);
    let pos = (0.5, 61.0, 0.5);
    assert_eq!(w.vox_minion_pick(archer, pos, (0, 61, 0)), Some(c));
    assert_eq!(w.vox_minion_pick(brute, pos, (0, 61, 0)), None, "a brute leaves the creeper");
    assert_eq!(w.vox_minion_pick(spider, pos, (0, 61, 0)), None, "a spider too");
    // (the creeper it already has is let go as well)
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&brute) {
        m.mob.attack_target = Some(c);
    }
    assert_eq!(w.vox_minion_pick(brute, pos, (0, 61, 0)), None);
    let z = zombie_at(&mut w, 8.5, 2.5);
    assert_eq!(w.vox_minion_pick(brute, pos, (0, 61, 0)), Some(z), "a zombie it takes");
}

/// Audit 1124 S3: a minion takes hostiles near its village (radius + 24 of the centre) and does not chain-chase mobs out into the wild.
#[test]
fn a_minion_does_not_chase_a_hostile_beyond_the_villages_edge() {
    let (mut w, _g, _c) = scene();
    // (the village: radius 32 at the origin: the edge reach is 56)
    let m = w.vox_minion_build(MinionKind::Brute, (50.5, 61.0, 0.5), 0.0);
    let id = w.add_entity_id(Entity::PathMob(Box::new(m))).expect("added");
    let wild = zombie_at(&mut w, 62.5, 0.5);
    let near = zombie_at(&mut w, 54.5, 0.5);
    let pos = (50.5, 61.0, 0.5);
    assert_eq!(w.vox_minion_pick(id, pos, (0, 61, 0)), Some(near), "the one at the edge");
    w.entity_map.remove(&near);
    assert!(w.entity_map.contains_key(&wild));
    assert_eq!(w.vox_minion_pick(id, pos, (0, 61, 0)), None, "nothing beyond the edge");
}

/// Audit 1124 S5: a minion's arrow flies through animals, pets and livestock; only its target and the hostile mobs stop it.
#[test]
fn a_minions_arrow_flies_through_animals_and_pets() {
    let (mut w, _g, _c) = scene();
    let m = w.vox_minion_build(MinionKind::Archer, (0.5, 61.0, 2.5), 0.0);
    let id = w.add_entity_id(Entity::PathMob(Box::new(m))).expect("added");
    for k in [MobKind::Wolf, MobKind::Pig, MobKind::Ocelot, MobKind::Horse, MobKind::Cow] {
        let a = w.new_animal(k, 0.5, 61.0, 6.5);
        w.add_loaded_entity(Entity::PathMob(Box::new(a)));
        let a = w.next_entity_id;
        assert!(w.vox_arrow_passes(Some(id), a), "{k:?}");
    }
    let z = zombie_at(&mut w, 0.5, 8.5);
    assert!(!w.vox_arrow_passes(Some(id), z), "a hostile mob stops it");
}

/// Audit 1124 S6: a minion pushed into a moving empty minecart does not climb in (a cart with a minion rider would not be saved).
#[test]
fn a_minion_does_not_mount_a_minecart() {
    for minion in [true, false] {
        let (mut w, _g, _c) = scene();
        let mut m = w.vox_minion_build(MinionKind::Brute, (10.5, 61.0, 0.5), 0.0);
        m.living.minion = minion;
        let id = w.add_entity_id(Entity::PathMob(Box::new(m))).expect("added");
        let cart_e = w.new_minecart(0, 10.5, 61.0, 0.5);
        let cart = w.add_entity_id(cart_e).expect("a cart");
        for t in 0..6 {
            if let Some(c) = w.entity_map.get_mut(&cart) {
                c.base_mut().velocity_x = 0.5;
            }
            run(&mut w, t, 1);
        }
        assert_eq!(w.entity_map[&id].base().vehicle.is_some(), !minion, "minion {minion}");
    }
}
