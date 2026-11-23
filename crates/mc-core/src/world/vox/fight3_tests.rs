//! VOX-GUARD-FIGHT-3 (playtest 0.7.19, P19-V1..V5): scenes of the guard fight.

use super::combat_tests::{alive, guard_at, run, village_world, villager_at};
use super::defend_tests::{mob, monster, target_of};
use super::fletcher::BOW;
use super::menace_tests::{give_kit, NIGHT};
use super::walk_tests::{at, put};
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

fn line(w: &World, g: u64) -> String {
    let Some(m) = mob(w, g) else { return "dead".into() };
    let goals: String = m
        .goals
        .active
        .iter()
        .map(|&i| match &m.goals.goals[i].1 {
            Goal::VoxSchedule { phase, .. } => format!("S{phase}"),
            Goal::MeleeAttack { .. } => "M".into(),
            Goal::ProjectileAttack { .. } => "P".into(),
            _ => "o".into(),
        })
        .collect::<Vec<_>>()
        .join("");
    let tgt = m.mob.attack_target;
    let d = tgt.and_then(|t| mob(w, t)).map_or(-1.0, |t| (t.base.x - m.base.x).hypot(t.base.z - m.base.z));
    let vx = w.vox.as_ref().unwrap();
    let st = vx.rt.tactics.of.get(&g).map(|t| format!("{:?}", t.stance)).unwrap_or_default();
    let nav = m.nav.path.as_ref().map(|p| format!("{}/{}{:?}", p.current, p.length, p.nodes.get((p.length as usize).saturating_sub(1)))).unwrap_or_default();
    let back = vx.rt.menace.back.get(&g).map(|b| format!("{:?}", b.0)).unwrap_or_default();
    let bow = m.living.equipment[0].as_ref().is_some_and(|s| s.id == BOW);
    format!(
        "({:.1},{:.1},{:.1}) h{:.0} tg{} d{d:.1} {goals} {st} nav{nav} back{back} bow{} att{}",
        m.base.x,
        m.base.y,
        m.base.z,
        m.living.health,
        tgt.map_or(0, |t| t % 1000),
        u8::from(bow),
        m.living.attacker.map_or(0, |a| a % 1000)
    )
}

fn hp(w: &World, id: u64) -> f32 {
    mob(w, id).map_or(0.0, |m| m.living.health)
}

#[test]
fn fight3diag_crowd() {
    let mut w = village_world();
    w.ambient_darkness = 11;
    let gs = [armed_at(&mut w, [2, 61, -4], 0.5, -2.5), armed_at(&mut w, [2, 61, 4], 0.5, 2.5), armed_at(&mut w, [-2, 61, 0], -1.5, 0.5)];
    run(&mut w, NIGHT - 200, 200);
    let zs: Vec<u64> = (0..6).map(|i| monster(&mut w, MobKind::Zombie, 16.5 + f64::from(i % 2) * 1.5, 61.0, -2.5 + f64::from(i / 2) * 2.0, true)).collect();
    let mut out = vec![];
    let mut path = [0.0f64; 3];
    let mut last: Vec<(f64, f64, f64)> = gs.iter().map(|&g| at(&w, g)).collect();
    for t in 0..1200 {
        run(&mut w, NIGHT + t, 1);
        for (i, &g) in gs.iter().enumerate() {
            if alive(&w, g) {
                let p = at(&w, g);
                path[i] += (p.0 - last[i].0).hypot(p.2 - last[i].2);
                last[i] = p;
            }
        }
        if t % 10 == 0 {
            let zl: Vec<String> = zs.iter().filter(|&&z| alive(&w, z)).map(|&z| {
                let p = at(&w, z);
                format!("{}:({:.1},{:.1})h{:.0}t{}", z % 1000, p.0, p.2, hp(&w, z), target_of(&w, z).map_or(0, |x| x % 1000))
            }).collect();
            out.push(format!("t{t} Z[{}]", zl.join(" ")));
            for (i, &g) in gs.iter().enumerate() {
                out.push(format!("  G{i}:{} {}", g % 1000, line(&w, g)));
            }
        }
        if zs.iter().all(|&z| !alive(&w, z)) {
            out.push(format!("cleared t{t}"));
            break;
        }
    }
    panic!("TRACE path {path:?}\n{}", out.join("\n"));
}

#[test]
fn fight3diag_creeper() {
    let mut w = village_world();
    w.ambient_darkness = 11;
    let a = armed_at(&mut w, [-6, 61, -6], -3.5, -3.5);
    give_kit(&mut w, [-6, 61, -6]);
    let gs = [a, armed_at(&mut w, [2, 61, -4], 0.5, -2.5), armed_at(&mut w, [2, 61, 4], 0.5, 2.5)];
    let folk: Vec<u64> = (0..3).map(|i| villager_at(&mut w, -8.0 + f64::from(i) * 2.0, 6.5, false, [-8 + i * 2, 61, 9])).collect();
    run(&mut w, NIGHT - 200, 200);
    let c = monster(&mut w, MobKind::Creeper, 15.5, 61.0, 0.5, true);
    let zs: Vec<u64> = (0..3).map(|i| monster(&mut w, MobKind::Zombie, 16.5, 61.0, -2.5 + f64::from(i) * 2.0, true)).collect();
    let mut out = vec![];
    for t in 0..1200 {
        run(&mut w, NIGHT + t, 1);
        if t % 10 == 0 {
            let mut zl: Vec<String> = zs.iter().filter(|&&z| alive(&w, z)).map(|&z| {
                let p = at(&w, z);
                format!("{}:({:.1},{:.1})h{:.0}t{}", z % 1000, p.0, p.2, hp(&w, z), target_of(&w, z).map_or(0, |x| x % 1000))
            }).collect();
            if let Some(m) = mob(&w, c) {
                zl.push(format!("C:({:.1},{:.1})h{:.0}t{} fuse{:?}/{}", m.base.x, m.base.z, m.living.health, target_of(&w, c).map_or(0, |x| x % 1000), m.living.creeper_fuse, m.living.creeper_dir));
            }
            out.push(format!("t{t} Z[{}] folk{}", zl.join(" "), folk.iter().filter(|&&f| alive(&w, f)).count()));
            for (i, &g) in gs.iter().enumerate() {
                out.push(format!("  G{i}:{} {}", g % 1000, line(&w, g)));
            }
        }
        if zs.iter().all(|&z| !alive(&w, z)) && !alive(&w, c) {
            out.push(format!("cleared t{t}"));
            break;
        }
    }
    panic!("TRACE\n{}", out.join("\n"));
}

#[test]
fn fight3diag_pillar() {
    let mut w = village_world();
    w.ambient_darkness = 11;
    for x in -1..=1 {
        for z in -15..=-13 {
            for y in 61..=64 {
                put(&mut w, x, y, z, 1, 0);
            }
        }
    }
    let a = armed_at(&mut w, [-6, 61, -6], -3.5, -3.5);
    give_kit(&mut w, [-6, 61, -6]);
    let gs = [a, armed_at(&mut w, [2, 61, -4], 0.5, -2.5)];
    run(&mut w, NIGHT - 200, 200);
    let s = monster(&mut w, MobKind::Skeleton, 0.5, 65.0, -13.5, true);
    let mut out = vec![];
    for t in 0..900 {
        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&s) {
            World::set_position_and_angles(&mut m.base, &mut m.living, 0.5, 65.0, -13.5, m.base.yaw, 0.0);
            (m.base.velocity_x, m.base.velocity_z) = (0.0, 0.0);
        }
        run(&mut w, NIGHT + t, 1);
        if t % 10 == 0 {
            out.push(format!("t{t} S h{:.0} t{}", hp(&w, s), target_of(&w, s).map_or(0, |x| x % 1000)));
            for (i, &g) in gs.iter().enumerate() {
                out.push(format!("  G{i}:{} {}", g % 1000, line(&w, g)));
            }
        }
        if !alive(&w, s) {
            out.push(format!("dead t{t}"));
            break;
        }
    }
    panic!("TRACE\n{}", out.join("\n"));
}
