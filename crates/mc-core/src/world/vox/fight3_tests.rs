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
            let yaw = m.base.yaw;
            World::set_position_and_angles(&mut m.base, &mut m.living, 0.5, 65.0, -13.5, yaw, 0.0);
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

// ---------------------------------------------------------------- the scene tests

/// The blocks a guard walked (horizontal), tick by tick.
struct Walked {
    last: Vec<(f64, f64, f64)>,
    pub total: Vec<f64>,
}

impl Walked {
    fn new(w: &World, gs: &[u64]) -> Self {
        Walked { last: gs.iter().map(|&g| at(w, g)).collect(), total: vec![0.0; gs.len()] }
    }

    fn step(&mut self, w: &World, gs: &[u64]) {
        for (i, &g) in gs.iter().enumerate() {
            if alive(w, g) {
                let p = at(w, g);
                self.total[i] += (p.0 - self.last[i].0).hypot(p.2 - self.last[i].2);
                self.last[i] = p;
            }
        }
    }
}

fn trace(w: &World, t: i64, gs: &[u64], out: &mut Vec<String>) {
    if t % 20 == 0 {
        for (i, &g) in gs.iter().enumerate() {
            out.push(format!("t{t} G{i} {}", line(w, g)));
        }
    }
}

/// P19-V1: three guards meet a crowd of six zombies. They kill them all, nobody dies, and nobody runs in circles: the blocks each guard walks stay within `PATH_MAX`
/// (the zombies start 16 blocks off; a guard that orbits the crowd walks hundreds).
#[test]
fn fight3_three_guards_kill_a_crowd_of_six_zombies_without_circling() {
    const PATH_MAX: f64 = 90.0;
    let mut w = village_world();
    w.ambient_darkness = 11;
    let gs = [armed_at(&mut w, [2, 61, -4], 0.5, -2.5), armed_at(&mut w, [2, 61, 4], 0.5, 2.5), armed_at(&mut w, [-2, 61, 0], -1.5, 0.5)];
    run(&mut w, NIGHT - 200, 200);
    let zs: Vec<u64> = (0..6).map(|i| monster(&mut w, MobKind::Zombie, 16.5 + f64::from(i % 2) * 1.5, 61.0, -2.5 + f64::from(i / 2) * 2.0, true)).collect();
    let mut walked = Walked::new(&w, &gs);
    let mut out = vec![];
    let mut cleared = None;
    for t in 0..1200 {
        run(&mut w, NIGHT + t, 1);
        walked.step(&w, &gs);
        trace(&w, t, &gs, &mut out);
        if zs.iter().all(|&z| !alive(&w, z)) {
            cleared = Some(t);
            break;
        }
    }
    let tail = out.iter().rev().take(60).rev().cloned().collect::<Vec<_>>().join("\n");
    assert!(cleared.is_some(), "all six zombies dead: {} left\n{tail}", zs.iter().filter(|&&z| alive(&w, z)).count());
    assert!(gs.iter().all(|&g| alive(&w, g)), "no guard died\n{tail}");
    assert!(walked.total.iter().all(|p| *p <= PATH_MAX), "no circling: walked {:?} (cleared at {cleared:?})\n{tail}", walked.total);
}

/// P19-V2 / V5 (user 2026-11-22: creepers never the sword; a lit fuse sends every guard out of the blast and back): three zombies come at the guards, then a creeper that hunts
/// the villagers. The swordsmen kill the zombies (the creeper beside them does not stop them), never take the creeper; the guard with a bow leaves its zombie for the creeper and
/// shoots it; no guard is within the blast radius (6) when it blows, if it blows.
#[test]
fn fight3_guards_keep_killing_zombies_beside_a_creeper_and_the_bow_guard_shoots_it() {
    let mut w = village_world();
    w.ambient_darkness = 11;
    let a = armed_at(&mut w, [-6, 61, -6], -3.5, -3.5);
    give_kit(&mut w, [-6, 61, -6]);
    let swords = [armed_at(&mut w, [2, 61, -4], 0.5, -2.5), armed_at(&mut w, [2, 61, 4], 0.5, 2.5)];
    let gs = [a, swords[0], swords[1]];
    let folk: Vec<u64> = (0..3).map(|i| villager_at(&mut w, -8.0 + f64::from(i) * 2.0, 6.5, false, [-8 + i * 2, 61, 9])).collect();
    run(&mut w, NIGHT - 200, 200);
    let zs: Vec<u64> = (0..3).map(|i| monster(&mut w, MobKind::Zombie, 14.5, 61.0, -2.5 + f64::from(i) * 2.0, true)).collect();
    let mut c = 0;
    let mut out = vec![];
    let (mut bow_on_creeper, mut sword_on_creeper, mut shot) = (false, false, false);
    let mut blast_min: Option<f64> = None;
    let mut zombies_done = None;
    for t in 0..1400 {
        if t == 60 {
            c = monster(&mut w, MobKind::Creeper, 15.5, 61.0, 0.5, true);
        }
        run(&mut w, NIGHT + t, 1);
        trace(&w, t, &gs, &mut out);
        if c != 0 {
            if let Some(m) = mob(&w, c) {
                bow_on_creeper |= target_of(&w, a) == Some(c);
                sword_on_creeper |= swords.iter().any(|&s| target_of(&w, s) == Some(c));
                shot |= m.living.health < 20.0;
                if m.living.creeper_fuse.unwrap_or(0) >= m.creeper_fuse_time - 1 {
                    let near = gs.iter().filter(|&&g| alive(&w, g)).map(|&g| (at(&w, g).0 - m.base.x).hypot(at(&w, g).2 - m.base.z)).fold(f64::MAX, f64::min);
                    blast_min = Some(blast_min.map_or(near, |b: f64| b.min(near)));
                }
            }
        }
        if zombies_done.is_none() && zs.iter().all(|&z| !alive(&w, z)) {
            zombies_done = Some(t);
        }
        if zombies_done.is_some() && c != 0 && !alive(&w, c) {
            break;
        }
    }
    let tail = out.iter().rev().take(60).rev().cloned().collect::<Vec<_>>().join("\n");
    assert!(zombies_done.is_some(), "the zombies are dead: {} left\n{tail}", zs.iter().filter(|&&z| alive(&w, z)).count());
    assert!(!sword_on_creeper, "no swordsman takes the creeper");
    assert!(bow_on_creeper && shot, "the bow guard took the creeper and shot it (target {bow_on_creeper}, hit {shot})\n{tail}");
    if let Some(d) = blast_min {
        assert!(d >= 6.0, "no guard inside the blast radius when it blew: {d:.1}\n{tail}");
    }
    assert!(gs.iter().chain(folk.iter()).all(|&g| alive(&w, g)), "nobody died\n{tail}");
}

/// P19-V3: a skeleton on a 4-high pillar no swordsman can climb, a zombie on the ground. The guard with a bow shoots up at the skeleton, the swordsman takes the zombie.
#[test]
fn fight3_the_bow_guard_shoots_up_at_a_skeleton_on_a_pillar_and_the_swordsman_takes_the_zombie() {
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
    let sw = armed_at(&mut w, [2, 61, -4], 0.5, -2.5);
    run(&mut w, NIGHT - 200, 200);
    let s = monster(&mut w, MobKind::Skeleton, 0.5, 65.0, -13.5, true);
    let z = monster(&mut w, MobKind::Zombie, 12.5, 61.0, 6.5, true);
    let mut out = vec![];
    let mut sword_under = 0;
    let mut hit_at = None;
    for t in 0..900 {
        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&s) {
            let yaw = m.base.yaw;
            World::set_position_and_angles(&mut m.base, &mut m.living, 0.5, 65.0, -13.5, yaw, 0.0);
            (m.base.velocity_x, m.base.velocity_z) = (0.0, 0.0);
        }
        run(&mut w, NIGHT + t, 1);
        trace(&w, t, &[a, sw], &mut out);
        if target_of(&w, sw) == Some(s) {
            sword_under += 1;
        }
        if hit_at.is_none() && hp(&w, s) < 20.0 {
            hit_at = Some(t);
        }
        if hit_at.is_some() && !alive(&w, z) {
            break;
        }
    }
    let tail = out.iter().rev().take(60).rev().cloned().collect::<Vec<_>>().join("\n");
    assert!(hit_at.is_some(), "the bow guard shot the skeleton on the pillar\n{tail}");
    assert!(!alive(&w, z), "the swordsman killed the zombie\n{tail}");
    assert!(sword_under <= 100, "the swordsman did not stand under the pillar: {sword_under} ticks on the skeleton\n{tail}");
    assert!(alive(&w, a) && alive(&w, sw));
}

/// P19-V1 (review R2): a guard whose target is out of reach strikes the monster in its reach; never a creeper.
#[test]
fn fight3_a_guard_strikes_the_monster_in_its_reach_on_the_way_but_never_a_creeper() {
    let reach2 = f64::from(0.6f32 * 2.0 * (0.6f32 * 2.0));
    for kind in [MobKind::Zombie, MobKind::Creeper] {
        let mut w = village_world();
        let g = armed_at(&mut w, [2, 61, -4], 0.5, 0.5);
        let near = monster(&mut w, kind, 1.7, 61.0, 0.5, false);
        let far = monster(&mut w, MobKind::Zombie, 12.5, 61.0, 0.5, false);
        let Some(Entity::PathMob(m)) = w.entity_map.get(&g) else { panic!() };
        let e = m.base.clone();
        let ax = AnimalCtx { kind: MobKind::Villager, age: m.age, in_love: 0, attack_target: Some(far), safe_fall: 3, tame: m.tame.clone(), vil: m.vil.clone(), witch_aggressive: false, dmd: None, hunter: false, hunt_cd: std::cell::Cell::new(0) };
        let got = (0..4).find_map(|t| {
            w.time = NIGHT + t;
            w.vox_guard_reach_strike(&e, &ax, far, reach2)
        });
        assert_eq!(got, (kind == MobKind::Zombie).then_some(near), "{kind:?}");
    }
}
