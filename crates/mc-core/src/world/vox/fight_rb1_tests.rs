//! VOX-FIGHT-RB1 (combat rebuild slice 1, `vox-combat-review.md` sections 4.3 and 5): the fight record owns a fighting guard's movement and look; the schedule goal
//! yields to it.

use super::combat_tests::{alive, guard_at, run, scene_dump, village_world, villager_at};
use super::defend_tests::{mob, monster, target_of};
use super::menace_tests::NIGHT;
use super::tactics::Intent;
use super::walk_tests::at;
use super::*;
use crate::entity::Goal;

/// An armed guard of level 3 on duty at (x, z) with its own post.
fn armed_at(w: &mut World, post: [i32; 3], x: f64, z: f64) -> u64 {
    let g = guard_at(w, post, x, z, 3, None);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&g) {
        let v = std::sync::Arc::make_mut(m.vil.vox.as_mut().unwrap());
        v.duty = crate::vox_ext::types::duty::ON;
        v.guard.as_mut().unwrap().weapon_tier = 1;
        m.living.equipment = [Some(ItemStack::new(272, 1, 0)), Some(ItemStack::new(301, 1, 0)), Some(ItemStack::new(300, 1, 0)), Some(ItemStack::new(299, 1, 0)), Some(ItemStack::new(298, 1, 0))];
        m.living.attack_damage = None;
    }
    g
}

/// Keeps mob `id` standing at (x, y, z).
fn hold(w: &mut World, id: u64, x: f64, y: f64, z: f64) {
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, 0.0, 0.0);
        (m.base.velocity_x, m.base.velocity_y, m.base.velocity_z) = (0.0, 0.0, 0.0);
    }
}

fn schedule_runs(w: &World, g: u64) -> bool {
    mob(w, g).is_some_and(|m| m.goals.active.iter().any(|&i| matches!(m.goals.goals[i].1, Goal::VoxSchedule { .. })))
}

fn melee_runs(w: &World, g: u64) -> bool {
    mob(w, g).is_some_and(|m| m.goals.active.iter().any(|&i| matches!(m.goals.goals[i].1, Goal::MeleeAttack { .. })))
}

/// Review R1: three guards and a crowd of five zombies. On no tick does a guard with a target run the schedule goal (its walk and look are the fight's), and every
/// guard with a target has its attack goal running within a goal-selector beat.
#[test]
fn rb1_a_guard_with_a_target_never_runs_the_schedule_goal() {
    let mut w = village_world();
    w.ambient_darkness = 11;
    let gs = [armed_at(&mut w, [2, 61, -4], 0.5, -2.5), armed_at(&mut w, [2, 61, 4], 0.5, 2.5), armed_at(&mut w, [-2, 61, 0], -1.5, 0.5)];
    run(&mut w, NIGHT - 20, 20);
    let zs: Vec<u64> = (0..5).map(|i| monster(&mut w, MobKind::Zombie, 14.5 + f64::from(i % 2) * 1.5, 61.0, -2.5 + f64::from(i) * 1.5, true)).collect();
    let (mut fighting, mut without_goal) = (0, 0);
    for t in 0..900 {
        run(&mut w, NIGHT + t, 1);
        for &g in &gs {
            if target_of(&w, g).is_some_and(|z| zs.contains(&z) && alive(&w, z)) {
                fighting += 1;
                assert!(!schedule_runs(&w, g), "t{t}: guard {g} runs its schedule with a target");
                if !melee_runs(&w, g) {
                    without_goal += 1;
                }
            }
        }
        if zs.iter().all(|&z| !alive(&w, z)) {
            break;
        }
    }
    assert!(fighting > 50, "the guards fought ({fighting} guard-ticks)");
    // (the goal selector looks at a waiting goal every third tick: a target taken between two looks waits for the next one)
    assert!(without_goal * 10 <= fighting, "the attack goal runs while the guard has a target: {without_goal} of {fighting} ticks without it");
    assert!(zs.iter().all(|&z| !alive(&w, z)), "the crowd is dead");
}

/// Review R1: a target beyond the leash (the village radius + 16, + 8 for a target already taken) is let go at once: the guard does not stand with a target its attack goal will not chase, and goes back
/// to its schedule.
#[test]
fn rb1_a_target_beyond_the_leash_is_let_go() {
    let mut w = village_world();
    w.ambient_darkness = 11;
    let g = armed_at(&mut w, [2, 61, -4], 0.5, -2.5);
    run(&mut w, NIGHT - 20, 20);
    let z = monster(&mut w, MobKind::Zombie, 60.5, 61.0, 0.5, true);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&g) {
        m.mob.attack_target = Some(z);
    }
    let mut let_go = None;
    for t in 0..60 {
        hold(&mut w, z, 60.5, 61.0, 0.5);
        run(&mut w, NIGHT + t, 1);
        if target_of(&w, g).is_none() {
            let_go = Some(t);
            break;
        }
        assert!(!schedule_runs(&w, g), "t{t}: the schedule ran with the target set");
    }
    assert!(let_go.is_some_and(|t| t <= 5), "the target 60 blocks off (leash 48 + slack 8) is let go at once: {let_go:?}");
    for t in 60..80 {
        hold(&mut w, z, 60.5, 61.0, 0.5);
        run(&mut w, NIGHT + t, 1);
    }
    assert!(target_of(&w, g).is_none_or(|t| t != z), "it is not taken again");
    assert!(schedule_runs(&w, g), "back on its schedule");
}

/// The idle executor (P19-V5 rule: a guard with no target keeps 6.5 blocks from an unlit creeper): a guard with no target backs out of an idle creeper's range
/// by its fight record (`Fight::back`, intent `Evade`), and never takes it as a target (no bow).
#[test]
fn rb1_a_guard_with_no_target_steps_back_from_an_idle_creeper() {
    let mut w = village_world();
    w.ambient_darkness = 11;
    let g = armed_at(&mut w, [2, 61, -4], 0.5, -2.5);
    run(&mut w, NIGHT - 20, 20);
    let (cx, cz) = (4.5, -2.5);
    let c = monster(&mut w, MobKind::Creeper, cx, 61.0, cz, false);
    let mut evaded = false;
    for t in 0..80 {
        hold(&mut w, c, cx, 61.0, cz);
        run(&mut w, NIGHT + t, 1);
        assert_ne!(target_of(&w, g), Some(c), "a swordsman never takes a creeper");
        let f = w.vox.as_ref().unwrap().rt.tactics.fights.get(&g).copied();
        evaded |= f.is_some_and(|f| f.back.is_some() && f.intent == Intent::Evade);
    }
    assert!(evaded, "the step-out is the fight record's");
    let p = at(&w, g);
    let d = (p.0 - cx).hypot(p.2 - cz);
    assert!(d >= super::menace::KEEP - 0.5, "out of the creeper's range: {d:.1}");
}

/// The screenshot scenes of this slice (`tools/scripts/voxcombat_shots.py --siege FILE`): `RB1_SCENE=1` prints the SCENE lines of three guards fighting a crowd of six
/// zombies beside four villagers (the start of the contact, the middle, the end), as the failure.
#[test]
fn rb1_scene_dump_of_a_crowd_fight() {
    if std::env::var("RB1_SCENE").is_err() {
        return;
    }
    let mut w = village_world();
    w.ambient_darkness = 11;
    let gs = [armed_at(&mut w, [2, 61, -4], 0.5, -2.5), armed_at(&mut w, [2, 61, 4], 0.5, 2.5), armed_at(&mut w, [-2, 61, 0], -1.5, 0.5)];
    let folk: Vec<u64> = (0..4).map(|i| villager_at(&mut w, -6.0 - f64::from(i % 2) * 2.0, -3.0 + f64::from(i) * 2.0, i == 3, [-8, 61, -3 + i * 2])).collect();
    run(&mut w, NIGHT - 20, 20);
    let zs: Vec<u64> = (0..6).map(|i| monster(&mut w, MobKind::Zombie, 14.5 + f64::from(i % 2) * 1.5, 61.0, -3.5 + f64::from(i) * 1.5, true)).collect();
    let ids: Vec<u64> = gs.iter().chain(folk.iter()).chain(zs.iter()).copied().collect();
    let mut lines = vec![];
    let mut contact = None;
    for t in 0..1200 {
        run(&mut w, NIGHT + t, 1);
        let left = zs.iter().filter(|&&z| alive(&w, z)).count();
        let near = gs.iter().any(|&g| zs.iter().any(|&z| alive(&w, z) && { let (a, b) = (at(&w, g), at(&w, z)); (a.0 - b.0).hypot(a.2 - b.2) < 2.5 }));
        if contact.is_none() && near {
            contact = Some(t);
            lines.push(format!("START SCENE t{t} {}", scene_dump(&w, &ids)));
        }
        if contact.is_some_and(|c| t == c + 60) {
            lines.push(format!("MID SCENE t{t} {}", scene_dump(&w, &ids)));
        }
        if left <= 1 {
            lines.push(format!("END SCENE t{t} {}", scene_dump(&w, &ids)));
            break;
        }
    }
    panic!("RB1 SCENES\n{}", lines.join("\n"));
}
