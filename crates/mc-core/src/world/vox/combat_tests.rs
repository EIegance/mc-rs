//! VOX guard combat (playtest 0.7.17 items 17, 19-22; branch vox-guard-combat): a scripted siege of a village at night from two sides, measured end to end
//! (villager and guard deaths, the time to clear, guards per target, target switches and look-aways per second, gear toggles), and the single rules behind it.

use super::walk_tests::{at, bed, flat, put, spawn, vox_of};
use super::*;
use crate::entity::{EntityBase, LivingBase, MobBase};
use crate::vox_ext::types::duty;
use crate::world::ai::Navigation;

/// `walk_tests::run`, with the no-player idle count held at 0 (vanilla stops ticking the entities 1200 ticks after the last player left; the siege runs longer).
pub(super) fn run(w: &mut World, from: i64, ticks: i64) {
    for t in from..from + ticks {
        w.idle_timeout = 0;
        super::walk_tests::run(w, t, 1);
    }
}

/// A vanilla village record around the origin (the villagers' `village` is found from it), beside the VOX one.
pub(super) fn arena_village(w: &mut World) {
    let a = w.villages.new_village();
    w.villages.list.push(a);
    w.villages.arena[a].center = (0, 61, 0);
    w.villages.arena[a].radius = 32;
}

pub(super) fn village_world() -> World {
    let mut w = flat(VoxConfig::default());
    // (air chunks around the stone: the long detection ranges reach their path searches further than the flat test world)
    for cx in -14..=14 {
        for cz in -14..=14 {
            if !w.chunks.contains_key(&(cx, cz)) {
                w.insert_chunk(crate::chunk::Chunk::empty(cx, cz));
            }
        }
    }
    w.vox.as_mut().unwrap().villages.push(crate::vox_ext::VoxVillage { id: 1, center: (0, 61, 0), radius: 32, ..Default::default() });
    arena_village(&mut w);
    w
}

pub(super) fn guard_at(w: &mut World, post: [i32; 3], x: f64, z: f64, level: i32, bed_at: Option<[i32; 3]>) -> u64 {
    let cfg = w.vox.as_ref().unwrap().cfg.clone();
    put(w, post[0], post[1], post[2], crate::bp_ext::vox_blocks::GUARD_POST, 0);
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Guard;
    v.job = Some(post);
    v.locked = true;
    v.level = level;
    v.bell = Some([0, 61, 0]);
    v.guard = Some(super::guards::new_guard(&cfg, 0));
    if let Some(b) = bed_at {
        bed(w, b[0], b[2]);
        v.bed = Some(b);
    }
    spawn(w, x, z, v)
}

pub(super) fn villager_at(w: &mut World, x: f64, z: f64, child: bool, bed_at: [i32; 3]) -> u64 {
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Farmer;
    bed(w, bed_at[0], bed_at[2]);
    v.bed = Some(bed_at);
    let id = spawn(w, x, z, v);
    if child {
        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
            m.age = -20000;
        }
    }
    id
}

pub(super) fn zombie_at(w: &mut World, x: f64, z: f64) -> u64 {
    let mut m = w.new_animal(MobKind::Zombie, x, 61.0, z);
    World::set_position_and_angles(&mut m.base, &mut m.living, x, 61.0, z, 0.0, 0.0);
    // (a helmet: the test world's sky would not burn them anyway, the night is the scenario)
    m.living.equipment[4] = Some(ItemStack::new(298, 1, 0));
    w.add_loaded_entity(Entity::PathMob(Box::new(m)));
    w.next_entity_id
}

pub(super) fn alive(w: &World, id: u64) -> bool {
    matches!(w.entity_map.get(&id), Some(Entity::PathMob(m)) if !m.base.removed && m.living.health > 0.0)
}

pub(super) fn zombies(w: &World) -> Vec<u64> {
    let mut v: Vec<u64> = w.entity_map.iter().filter(|(_, e)| matches!(e, Entity::PathMob(m) if m.kind == MobKind::Zombie && !m.base.removed && m.living.health > 0.0)).map(|(id, _)| *id).collect();
    v.sort_unstable();
    v
}

/// One line per mob for the screenshot scene (`tools/scripts/voxcombat_shots.py`): kind, x, y, z, body yaw, head yaw, fighting, child.
pub(super) fn scene_dump(w: &World, ids: &[u64]) -> String {
    ids.iter()
        .filter_map(|&id| match w.entity_map.get(&id) {
            Some(Entity::PathMob(m)) if !m.base.removed && m.living.health > 0.0 => {
                let kind = match (m.kind, m.vil.vox.as_deref().map(|v| v.prof)) {
                    (MobKind::Zombie, _) => "zombie",
                    (_, Some(Prof::Guard)) => "guard",
                    _ => "villager",
                };
                Some(format!("{kind} {:.2} {:.2} {:.2} {:.0} {:.0} {} {}", m.base.x, m.base.y, m.base.z, m.base.yaw, m.living.head_yaw, u8::from(m.mob.attack_target.is_some()), u8::from(m.age < 0)))
            }
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(";")
}

#[derive(Debug, Default)]
pub(super) struct Siege {
    pub villagers_dead: usize,
    pub guards_dead: usize,
    pub cleared_at: Option<i64>,
    pub zombies_left: usize,
    /// Mean over the samples of the most guards on one zombie; the mean share of the living zombies with at least one guard on them.
    pub max_on_one: f64,
    pub engaged_share: f64,
    /// Attack-target changes (one monster to another) per fighting guard-second; look-aways (the head more than 60 degrees off a target within 8 blocks) per
    /// fighting guard-second.
    pub switches_per_s: f64,
    pub look_aways_per_s: f64,
    /// The most duty changes (gear on / gear off) of one guard during the siege.
    pub gear_toggles_max: u32,
    /// The scene of the moment the guards fought on both sides at once (the most guards fighting east and west both).
    pub scene: String,
    /// Every 100 ticks: the living zombies, and per guard its duty, health, phase and target (a diagnosis line).
    pub timeline: Vec<String>,
}

/// The siege: `guards` guards (levels 1-3) round the bell of a flat village, 8 adults and 3 children in their beds near the heart, `zombies` zombies coming
/// from the east and the west at night (half each side). Runs until the last zombie dies or `limit` ticks.
pub(super) fn siege(guards: usize, zombie_count: usize, limit: i64, start: i64) -> Siege {
    siege_from(guards, zombie_count, limit, start, 27.5)
}

/// [`siege`] with the zombies starting `dist` blocks east and west of the heart (H1: at the village edge, beyond the vanilla home of 0.6 x the radius).
pub(super) fn siege_from(guards: usize, zombie_count: usize, limit: i64, start: i64, dist: f64) -> Siege {
    let mut w = village_world();
    let mut gids = vec![];
    for i in 0..guards {
        let a = i as f64 * std::f64::consts::TAU / guards as f64;
        let (px, pz) = ((a.cos() * 9.0).round() as i32, (a.sin() * 9.0).round() as i32);
        let bed_at = [px + 2, 61, pz + 3];
        gids.push(guard_at(&mut w, [px, 61, pz], f64::from(px) + 1.5, f64::from(pz) + 0.5, 1 + (i as i32 % 3), Some(bed_at)));
    }
    let mut vids = vec![];
    for i in 0..11 {
        let a = i as f64 * std::f64::consts::TAU / 11.0 + 0.3;
        let (bx, bz) = ((a.cos() * 5.0).round() as i32, (a.sin() * 5.0).round() as i32);
        vids.push(villager_at(&mut w, f64::from(bx) + 0.5, f64::from(bz) - 1.5, i >= 8, [bx, 61, bz]));
    }
    w.ambient_darkness = 11;
    // the evening: the muster, the gear, the watches
    run(&mut w, 11990, start - 11990);
    for k in 0..zombie_count {
        let side = if k % 2 == 0 { 1.0 } else { -1.0 };
        zombie_at(&mut w, side * dist, -6.5 + (k / 2) as f64 * 4.0);
    }
    let mut s = Siege::default();
    let mut last_target: std::collections::HashMap<u64, Option<u64>> = Default::default();
    let mut looking: std::collections::HashMap<u64, bool> = Default::default();
    let mut last_duty: std::collections::HashMap<u64, u8> = gids.iter().map(|&g| (g, vox_of(&w, g).duty)).collect();
    let mut toggles: std::collections::HashMap<u64, u32> = Default::default();
    let (mut fight_ticks, mut switches, mut aways) = (0u64, 0u64, 0u64);
    let (mut samples, mut max_sum, mut eng_sum) = (0u32, 0.0, 0.0);
    let mut best_both = 0;
    for t in 0..limit {
        run(&mut w, start + t, 1);
        let zs = zombies(&w);
        if t % 40 == 0 && t <= 400 {
            let gs: Vec<String> = gids
                .iter()
                .map(|&g| match w.entity_map.get(&g) {
                    Some(Entity::PathMob(m)) if !m.base.removed && m.living.health > 0.0 => {
                        let ph = m.goals.active.iter().find_map(|&i| if let crate::entity::Goal::VoxSchedule { phase, .. } = &m.goals.goals[i].1 { Some(i32::from(*phase)) } else { None }).unwrap_or(-1);
                        let tg: String = m.targets.active.iter().map(|&i| match &m.targets.goals[i].1 {
                            crate::entity::TargetGoal::Revenge { .. } => 'R',
                            crate::entity::TargetGoal::ActiveMonster { .. } => 'M',
                            _ => 'o',
                        }).collect();
                        format!("d{}h{:.0}p{}{tg}t{}@{:.0},{:.0}", m.vil.vox.as_ref().map_or(9, |v| v.duty), m.living.health, ph, m.mob.attack_target.map_or(0, |x| x % 1000), m.base.x, m.base.z)
                    }
                    _ => "dead".into(),
                })
                .collect();
            let alert = w.vox.as_ref().is_some_and(|v| v.rt.guard_alert.values().any(|a| a.0 > w.time));
            let c = &w.vox.as_ref().unwrap().rt.combat;
            s.timeline.push(format!("t{t} z{} alert{} checks{} handovers{} {}", zs.len(), u8::from(alert), c.checks, c.handovers, gs.join(" ")));
        }
        let mut on: std::collections::HashMap<u64, u32> = Default::default();
        for &g in &gids {
            let Some(Entity::PathMob(m)) = w.entity_map.get(&g) else { continue };
            if m.base.removed || m.living.health <= 0.0 {
                continue;
            }
            let d = m.vil.vox.as_ref().map_or(0, |v| v.duty);
            if last_duty.insert(g, d) != Some(d) && matches!(d, duty::ON | duty::OFF) {
                *toggles.entry(g).or_default() += 1;
            }
            let tg = m.mob.attack_target.filter(|t| zs.contains(t));
            if let Some(t) = tg {
                *on.entry(t).or_default() += 1;
                fight_ticks += 1;
                if let Some(Some(prev)) = last_target.get(&g) {
                    if *prev != t {
                        switches += 1;
                    }
                }
                let (tx, _, tz) = at(&w, t);
                let (dx, dz) = (tx - m.base.x, tz - m.base.z);
                if dx * dx + dz * dz < 64.0 {
                    let want = (dz.atan2(dx).to_degrees() - 90.0) as f32;
                    let off = (crate::math_helper::wrap_degrees_f(m.living.head_yaw - want)).abs();
                    let ok = off <= 60.0;
                    if looking.insert(g, ok) == Some(true) && !ok {
                        aways += 1;
                    }
                } else {
                    looking.remove(&g);
                }
            }
            last_target.insert(g, tg);
        }
        if t % 20 == 0 && !zs.is_empty() {
            // (the frame for the screenshot: guards fighting on both sides, the most of them)
            // (a guard fights on a side when its target is 2.5+ blocks east or west of the heart)
            let side = |east: bool| {
                let on = |x: f64| if east { x > 2.5 } else { x < -2.5 };
                gids.iter()
                    .filter(|&&g| match w.entity_map.get(&g) {
                        Some(Entity::PathMob(m)) => m.mob.attack_target.filter(|t| zs.contains(t)).is_some_and(|t| on(at(&w, t).0)),
                        _ => false,
                    })
                    .count()
            };
            let (e, wst) = (side(true), side(false));
            let both = 10 * e.min(wst) + e + wst;
            if both > best_both {
                best_both = both;
                let all: Vec<u64> = gids.iter().chain(vids.iter()).chain(zs.iter()).copied().collect();
                s.scene = format!("t{} {}", start + t, scene_dump(&w, &all));
            }
            samples += 1;
            max_sum += f64::from(on.values().copied().max().unwrap_or(0));
            eng_sum += on.len() as f64 / zs.len() as f64;
        }
        if zs.is_empty() {
            s.cleared_at = Some(t);
            break;
        }
    }
    s.zombies_left = zombies(&w).len();
    s.villagers_dead = vids.iter().filter(|&&v| !alive(&w, v)).count();
    s.guards_dead = gids.iter().filter(|&&g| !alive(&w, g)).count();
    s.max_on_one = if samples > 0 { max_sum / f64::from(samples) } else { 0.0 };
    s.engaged_share = if samples > 0 { eng_sum / f64::from(samples) } else { 0.0 };
    let secs = fight_ticks as f64 / 20.0;
    s.switches_per_s = if secs > 0.0 { switches as f64 / secs } else { 0.0 };
    s.look_aways_per_s = if secs > 0.0 { aways as f64 / secs } else { 0.0 };
    s.gear_toggles_max = toggles.values().copied().max().unwrap_or(0);
    s
}

/// The end-to-end siege (the numbers are in the report and GUARDS-DESIGN.md section 10).
#[test]
fn voxcombat_siege_of_a_village_from_two_sides_at_night() {
    let report = std::env::var("VOXCOMBAT_REPORT").ok();
    // (VOX-FIGHT-RB23B: `FIGHT_AB=<mask>,...` with the report: the siege again with those parts of `combat::ab` off)
    let masks: Vec<u32> = if report.is_some() { std::env::var("FIGHT_AB").map(|v| v.split(',').filter_map(|m| m.trim().parse().ok()).collect()).unwrap_or_default() } else { Vec::new() };
    let (mut lines, mut tail) = (vec![], vec![]);
    // (13490: the night patrol is out at the ring; 12290: the guards are at the muster by the bell, in the heart of the village)
    let runs = std::iter::once(0).chain(masks).flat_map(|m| [(6, 6, 13490, m), (6, 10, 13490, m), (4, 8, 13490, m), (6, 10, 12290, m)]);
    for (g, z, start, mask) in runs {
        super::combat::ab::OFF.with(|o| o.set(mask));
        let s = siege(g, z, 3600, start);
        super::combat::ab::OFF.with(|o| o.set(0));
        lines.push(format!("SIEGE (off {mask}) guards {g} zombies {z} at {start}: villagers dead {} guards dead {} cleared {:?} left {} max-on-one {:.2} engaged {:.2} switches/s {:.3} look-aways/s {:.3} gear-toggles-max {}",
            s.villagers_dead, s.guards_dead, s.cleared_at, s.zombies_left, s.max_on_one, s.engaged_share, s.switches_per_s, s.look_aways_per_s, s.gear_toggles_max));
        if report.as_deref() == Some("2") && start == 12290 && mask == 0 {
            tail.push(s.timeline.join("\n"));
        }
        if start == 12290 && mask == 0 {
            tail.push(format!("SCENE {}", s.scene));
        }
        if report.is_none() {
            let l = lines.last().expect("a line");
            assert_eq!(s.villagers_dead, 0, "no villager dies: {l}");
            assert!(s.cleared_at.is_some(), "the guards clear the village: {l}");
            assert!(s.gear_toggles_max <= 2, "no gear loop: {l}");
            assert!(s.switches_per_s < 0.1 && s.look_aways_per_s < 0.25, "the guards keep their focus (vox-guard-defend: a hit guard turns on its attacker, so the look-aways rose from 0.15 to 0.25 at most): {l}");
        }
    }
    // (the numbers of the report: `--env VOXCOMBAT_REPORT=1` prints them as the failure, the test harness hides a passing test's output; 2 adds a timeline)
    if report.is_some() {
        lines.append(&mut tail);
        panic!("REPORT\n{}", lines.join("\n"));
    }
}

/// A closed plank house, interior x 20..=26, z -3..=3, with one door in its west wall at (19, 61..=62, 0).
pub(super) fn house(w: &mut World) {
    for x in 19..=27 {
        for z in -4..=4 {
            for y in 61..=64 {
                if y == 64 || x == 19 || x == 27 || z == -4 || z == 4 {
                    put(w, x, y, z, 5, 0);
                }
            }
        }
    }
    put(w, 19, 61, 0, 64, 0);
    put(w, 19, 62, 0, 64, 8);
    let a = w.villages.list[0];
    let d = w.villages.new_door(crate::village::VillageDoor::new(19, 61, 0, 1, 0, 0));
    w.villages.village_add_door(a, d);
}

/// Item 19, the door: two zombies inside a house with one door, four armed guards outside. They go in one at a time (never two in the door cell at once, a guard
/// waits behind the one passing), the monsters die, and nobody is jammed.
#[test]
fn voxcombat_guards_pass_a_door_in_single_file() {
    let mut w = village_world();
    house(&mut w);
    w.ambient_darkness = 11;
    let mut gids = vec![];
    for i in 0..4 {
        let g = guard_at(&mut w, [6, 61, -6 + 4 * i], 14.5, -3.5 + 2.0 * f64::from(i), 3, None);
        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&g) {
            let v = std::sync::Arc::make_mut(m.vil.vox.as_mut().unwrap());
            v.duty = duty::ON;
            v.guard.as_mut().unwrap().weapon_tier = 1;
            m.living.equipment = [Some(ItemStack::new(272, 1, 0)), Some(ItemStack::new(301, 1, 0)), Some(ItemStack::new(300, 1, 0)), Some(ItemStack::new(299, 1, 0)), Some(ItemStack::new(298, 1, 0))];
            m.living.attack_damage = None;
        }
        gids.push(g);
    }
    let zs = [zombie_at(&mut w, 21.5, -1.5), zombie_at(&mut w, 21.5, 1.5)];
    let mut most_in_door = 0;
    let mut waited = 0;
    let mut cleared = None;
    let mut trace = vec![];
    let mut scene = (0, String::new());
    for t in 0..1200 {
        run(&mut w, 14000 + t, 1);
        // (the frame for the screenshot: a guard in the doorway with the most guards standing behind it)
        let passing = gids.iter().any(|&g| alive(&w, g) && { let p = at(&w, g); (p.0 - 19.5).abs() < 1.2 && (p.2 - 0.5).abs() < 0.8 });
        let queue = w.vox.as_ref().unwrap().rt.combat.door_wait.len() + if passing { 10 } else { 0 };
        if queue > scene.0 {
            let all: Vec<u64> = gids.iter().chain(zs.iter()).copied().collect();
            scene = (queue, format!("t{} {}", 14000 + t, scene_dump(&w, &all)));
        }
        let in_door = gids.iter().filter(|&&g| alive(&w, g) && { let p = at(&w, g); p.0.floor() as i32 == 19 && p.2.floor() as i32 == 0 }).count();
        most_in_door = most_in_door.max(in_door);
        waited += w.vox.as_ref().unwrap().rt.combat.door_wait.len();
        if t % 20 == 0 {
            trace.push(format!("t{t} {}", gids.iter().map(|&g| { let p = at(&w, g); format!("({:.1},{:.1})", p.0, p.2) }).collect::<Vec<_>>().join(" ")));
        }
        if zs.iter().all(|&z| !alive(&w, z)) {
            cleared = Some(t);
            break;
        }
    }
    eprintln!("DOOR most in the door cell {most_in_door}, guard-ticks waiting {waited}, cleared {cleared:?}\nDOORSCENE {}", scene.1);
    let trace = trace.join("\n");
    if std::env::var_os("VOXCOMBAT_REPORT").is_some() {
        panic!("REPORT DOOR most in the door cell {most_in_door}, guard-ticks waiting {waited}, cleared {cleared:?}\nDOORSCENE {}", scene.1);
    }
    assert!(most_in_door <= 1, "two guards in the 1-wide door cell at once\n{trace}");
    assert!(waited > 0, "nobody queued at the door\n{trace}");
    assert!(cleared.is_some(), "the guards got in and killed both zombies\n{trace}");
}

pub(super) fn ctx(m: &crate::entity::PathMob) -> AnimalCtx {
    AnimalCtx { kind: MobKind::Villager, age: m.age, in_love: 0, attack_target: None, safe_fall: 3, tame: m.tame.clone(), vil: m.vil.clone(), witch_aggressive: false, dmd: None, hunter: false, hunt_cd: std::cell::Cell::new(0) }
}

/// Item 17, the cause of the armour loop: the vanilla village lookup of a guard at the edge of its village (its post, its rounds, a chase) comes and goes every
/// 70-120 ticks. Without it the guard read an empty watch list (a "new" guard: on duty, no rest), with it its real watch: the wanted duty flipped with each lookup,
/// and each flip was a gear visit. The guard's own record (by its post) now answers both ways alike; and a gear change is committed for `GEAR_COMMIT` ticks.
#[test]
fn voxcombat_a_guard_outside_the_village_lookup_keeps_its_watch_and_its_gear() {
    let mut w = village_world();
    let a = guard_at(&mut w, [8, 61, 0], 8.5, 1.5, 1, None);
    let b = guard_at(&mut w, [-8, 61, 0], -8.5, 1.5, 1, None);
    let hash = |w: &World, g: u64| crate::vox_ext::beats::uuid_hash(w.entity_map[&g].base().uuid);
    let mut list = vec![hash(&w, a), hash(&w, b)];
    list.sort_unstable();
    w.vox.as_mut().unwrap().villages[0].guard_watch = list.clone();
    let day_watch = if hash(&w, a) == list[1] { a } else { b };
    run(&mut w, 13000, 3);
    let cfg = w.vox.as_ref().unwrap().cfg.clone();
    let Some(Entity::PathMob(m)) = w.entity_map.get(&day_watch) else { panic!() };
    let (e, inside, mut outside, mut fighting) = (m.base.clone(), ctx(m), ctx(m), ctx(m));
    let v = vox_of(&w, day_watch);
    outside.vil.village = None;
    fighting.attack_target = Some(a);
    assert!(inside.vil.village.is_some(), "the lookup found the village");
    let mut off = 0;
    for tod in (0..24000).step_by(250) {
        let (i, o) = (w.vox_duty_wanted(&cfg, &e, &v, &inside, tod), w.vox_duty_wanted(&cfg, &e, &v, &outside, tod));
        assert_eq!(i, o, "the guard wants the same duty in and out of the lookup at {tod}");
        off += usize::from(!i);
    }
    // (the old code answered "on duty" all day out of the lookup: the times off duty are where it flipped)
    assert!(off > 0, "the guard has times off duty");
    // the commitment: no change back within GEAR_COMMIT ticks, but arming for an alert at once; no gear off in a fight
    w.vox_gear_changed(day_watch);
    let t0 = w.time;
    assert!(!w.vox_gear_change_allowed(&e, &inside, true, false, false));
    assert!(!w.vox_gear_change_allowed(&e, &inside, false, true, false));
    assert!(w.vox_gear_change_allowed(&e, &inside, false, true, true), "an alert arms at once");
    w.time = t0 + super::combat::GEAR_COMMIT;
    assert!(w.vox_gear_change_allowed(&e, &inside, true, false, false));
    assert!(!w.vox_gear_change_allowed(&e, &fighting, true, false, false), "no gear comes off in a fight");
    assert!(!w.vox_gear_change_allowed(&e, &inside, true, false, true), "nor under an alert");
}

/// A guard's live state for the single-rule tests: its body, living and mob parts, navigation and context.
pub(super) fn parts(w: &World, id: u64) -> (EntityBase, LivingBase, MobBase, Navigation, AnimalCtx) {
    let Some(Entity::PathMob(m)) = w.entity_map.get(&id) else { panic!("a mob") };
    // (on the ground: a path search from a guard that has not landed yet finds nothing)
    let mut base = m.base.clone();
    base.on_ground = true;
    (base, m.living.clone(), m.mob.clone(), (*m.nav).clone(), ctx(m))
}

fn kill(w: &mut World, id: u64) {
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        m.living.health = 0.0;
    }
}

/// Review 0.7.18 finding 2: the path verdict is per candidate. A zombie in a sealed stone room (the nearest, so the first choice) is unreachable; the one in the open
/// behind it is picked in the same pick, not turned down by the first one's cached "cannot reach".
#[test]
fn voxcombat_an_unreachable_first_choice_does_not_turn_the_reachable_ones_down() {
    let mut w = village_world();
    // a sealed room, interior x 29..=33, z -2..=2, the walls one block thick
    for x in 28..=34 {
        for z in -3..=3 {
            for y in 61..=64 {
                if y == 64 || x == 28 || x == 34 || z == -3 || z == 3 {
                    put(&mut w, x, y, z, 1, 0);
                }
            }
        }
    }
    let g = guard_at(&mut w, [26, 61, 4], 26.5, 0.5, 3, None);
    w.time = 14000;
    let free = zombie_at(&mut w, 26.5, -5.5);
    let (e, mut l, m, nav, ax) = parts(&w, g);
    let (mut f, mut cd) = (0, 0);
    assert_eq!(w.vox_guard_target_pick(&e, &mut l, &m, &nav, &ax, &mut f, &mut cd), Some(free), "control: the zombie in the open alone is picked (follow range {})", l.follow_range());
    w.mob_visibility.clear();
    let trapped = zombie_at(&mut w, 31.5, 0.5);
    let (e, mut l, m, nav, ax) = parts(&w, g);
    let (mut f, mut cd) = (0, 0);
    assert_eq!(w.vox_guard_target_pick(&e, &mut l, &m, &nav, &ax, &mut f, &mut cd), Some(free), "the zombie in the open is picked at once (the trapped one is {trapped})");
}

/// Review 0.7.18 finding 3: a guard standing in a doorway with no walk ahead of it (posted, napping) does not keep the door claimed; one walking through it does.
#[test]
fn voxcombat_a_guard_standing_at_a_door_does_not_hold_its_claim() {
    let mut w = village_world();
    house(&mut w);
    let g = guard_at(&mut w, [14, 61, 0], 19.5, 0.5, 3, None);
    let (e, _, _, mut nav, ax) = parts(&w, g);
    let door = (19, 61, 0);
    let now = w.time;
    w.vox.as_mut().unwrap().rt.combat.doors.insert(door, (g, now));
    nav.path = None;
    w.vox_door_queue(&e, &nav, &ax);
    assert!(!w.vox.as_ref().unwrap().rt.combat.doors.contains_key(&door), "a guard that stands still lets the door go");
    // walking: a path that goes on past the door keeps the claim
    w.vox.as_mut().unwrap().rt.combat.doors.insert(door, (g, now));
    nav.path = Some(crate::world::ai::Path { nodes: vec![(19, 61, 0), (20, 61, 0), (21, 61, 0), (22, 61, 0)], current: 1, length: 4 });
    w.vox_door_queue(&e, &nav, &ax);
    assert_eq!(w.vox.as_ref().unwrap().rt.combat.doors.get(&door).map(|d| d.0), Some(g), "a guard on its way through keeps it");
    // a finished path: let go again
    nav.path = Some(crate::world::ai::Path { nodes: vec![(19, 61, 0)], current: 1, length: 1 });
    w.vox_door_queue(&e, &nav, &ax);
    assert!(!w.vox.as_ref().unwrap().rt.combat.doors.contains_key(&door));
}

/// Review 0.7.18 finding 4: a guard that died going to an attack cell no longer counts as going there.
#[test]
fn voxcombat_dead_guards_do_not_count_on_an_attack_cell() {
    let mut w = village_world();
    let (east, west) = ((20, 61, 0), (-20, 61, 0));
    w.time = 14000;
    let until = w.time + 1000;
    w.vox_alert_cell_add(1, until, east);
    w.vox_alert_cell_add(1, until, west);
    let goers: Vec<u64> = (0..3).map(|i| guard_at(&mut w, [6, 61, -6 + 4 * i], 6.5, -5.5 + 4.0 * f64::from(i), 3, None)).collect();
    let picker = guard_at(&mut w, [2, 61, 8], 2.5, 0.5, 3, None);
    let t = w.time;
    for &g in &goers {
        w.vox.as_mut().unwrap().rt.combat.alert_goers.insert(g, (1, east, t));
    }
    let (e, ..) = parts(&w, picker);
    // three live guards already on the east: the picker takes the west
    assert_eq!(w.vox_alert_cell_for(&e, 1, east), west);
    w.vox.as_mut().unwrap().rt.combat.alert_goers.remove(&e.id);
    // they die: the east is the nearer side again
    for &g in &goers {
        kill(&mut w, g);
    }
    assert_eq!(w.vox_alert_cell_for(&e, 1, east), east);
}

/// Audit H1: the vanilla home of a villager is 0.6 x the village radius (19 blocks of 32): a guard turned down every monster beyond it. At the village edge
/// (34 blocks out, still inside radius + 16) the guards defend: no villager dies, the zombies are cleared.
#[test]
fn voxaudit_a_siege_at_the_village_edge_costs_no_villager() {
    for (g, z, start) in [(6, 6, 13490), (6, 10, 12290)] {
        let s = siege_from(g, z, 3600, start, 34.5);
        let l = format!("guards {g} zombies {z} at {start}: villagers dead {} guards dead {} cleared {:?} left {}", s.villagers_dead, s.guards_dead, s.cleared_at, s.zombies_left);
        assert_eq!(s.villagers_dead, 0, "no villager dies: {l}");
        assert!(s.cleared_at.is_some(), "the guards clear the zombies: {l}");
    }
}

/// Audit H1: a zombie hits a farmer in a field 25 blocks from the centre at night (the vanilla home reaches 19): the guards walk out, take it and kill it; the
/// farmer lives. The target check accepts it where the vanilla one does not.
#[test]
fn voxaudit_guards_defend_a_farmer_25_blocks_out() {
    let mut w = village_world();
    w.ambient_darkness = 11;
    let gids: Vec<u64> = (0..4)
        .map(|i| {
            let a = f64::from(i) * std::f64::consts::TAU / 4.0;
            let (px, pz) = ((a.cos() * 9.0).round() as i32, (a.sin() * 9.0).round() as i32);
            guard_at(&mut w, [px, 61, pz], f64::from(px) + 1.5, f64::from(pz) + 0.5, 1 + (i % 3), Some([px + 2, 61, pz + 3]))
        })
        .collect();
    let farmer = villager_at(&mut w, 25.5, 0.5, false, [24, 61, 4]);
    run(&mut w, 11990, 12290 - 11990);
    let zid = zombie_at(&mut w, 25.5, 2.5);
    let mut checked = false;
    for t in 0..1200 {
        run(&mut w, 12290 + t, 1);
        if !checked && t == 30 {
            // (a live guard's own context: the vanilla check says no for the zombie's place, the guard's check says yes)
            let (e, mut l, m, nav, ax) = parts(&w, gids[0]);
            let (x, y, z) = at(&w, zid);
            assert!(!ax.vil.is_valid_goal_target(floor_d(x), floor_d(y), floor_d(z)), "the zombie stands beyond the vanilla home ({:?} {})", ax.vil.home, ax.vil.home_radius);
            assert!(w.vox_goal_target_ok(&ax, floor_d(x), floor_d(y), floor_d(z)));
            assert!(w.track_can_target(&e, &mut l, &m, &nav, &ax, Some(zid), false, None), "a guard may take it as its target (a hit guard hits back)");
            checked = true;
        }
        if !alive(&w, zid) {
            break;
        }
    }
    assert!(!alive(&w, zid), "the guards killed the zombie");
    assert!(alive(&w, farmer), "the farmer lives");
}

/// Audit H1: beyond the village record's radius + 16 a guard still takes no monster (the leash is the record's, not gone).
#[test]
fn voxaudit_a_guard_takes_no_monster_far_beyond_the_village() {
    let mut w = village_world();
    let g = guard_at(&mut w, [9, 61, 0], 10.5, 0.5, 3, None);
    run(&mut w, 11990, 40);
    let (_, _, _, _, ax) = parts(&w, g);
    assert!(w.vox_goal_target_ok(&ax, 47, 61, 0), "inside radius + 16");
    assert!(!w.vox_goal_target_ok(&ax, 49, 61, 0), "outside it");
    assert!(w.vox_goal_target_ok(&ax, 0, 90, 20), "(horizontal: the height does not count)");
}

/// The sealed room of the unreachable-monster tests: interior x 29..=33, z -2..=2.
fn sealed_room(w: &mut World) {
    for x in 28..=34 {
        for z in -3..=3 {
            for y in 61..=64 {
                if y == 64 || x == 28 || x == 34 || z == -3 || z == 3 {
                    put(w, x, y, z, 1, 0);
                }
            }
        }
    }
}

/// Audit M1: a guard with an unreachable monster close by (sensed through the walls) searches a path once, then not again for `UNREACH_TICKS`; the picks every
/// 3 ticks stay cheap.
#[test]
fn voxaudit_an_unreachable_monster_costs_one_path_search_per_40_ticks() {
    let mut w = village_world();
    sealed_room(&mut w);
    let g = guard_at(&mut w, [26, 61, 4], 26.5, 0.5, 3, None);
    w.time = 14000;
    let trapped = zombie_at(&mut w, 31.5, 0.5);
    for i in 0..40 {
        w.time += 3;
        let (e, mut l, m, nav, ax) = parts(&w, g);
        let (mut f, mut cd) = (0, 0);
        assert_eq!(w.vox_guard_target_pick(&e, &mut l, &m, &nav, &ax, &mut f, &mut cd), None, "pick {i}: the trapped zombie ({trapped}) is no target");
    }
    let searches = w.vox.as_ref().unwrap().rt.combat.searches;
    assert!((1..=4).contains(&searches), "120 ticks of picks: {searches} searches (40 before the cache)");
    // when the monster is let out the guard takes it at once (the verdict expires; here: the cache is cleared with the wall gone)
    w.vox.as_mut().unwrap().rt.combat.unreach.clear();
    for y in 61..=63 {
        put(&mut w, 28, y, 0, 0, 0);
    }
    let (e, mut l, m, nav, ax) = parts(&w, g);
    let (mut f, mut cd) = (0, 0);
    assert_eq!(w.vox_guard_target_pick(&e, &mut l, &m, &nav, &ax, &mut f, &mut cd), Some(trapped));
}

/// Audit L1: two guards share a zombie; another zombie sits at a villager inside a sealed room (sensed through the walls, no path). The guard's spread check
/// does not hand its target over to it, 200 ticks long.
#[test]
fn voxaudit_the_spread_check_does_not_hand_over_to_an_unreachable_monster() {
    let mut w = village_world();
    sealed_room(&mut w);
    let a = guard_at(&mut w, [26, 61, 4], 26.5, 0.5, 3, None);
    let b = guard_at(&mut w, [24, 61, 4], 24.5, 0.5, 3, None);
    w.time = 14000;
    let free = zombie_at(&mut w, 26.5, -6.5);
    let trapped = zombie_at(&mut w, 31.5, 0.5);
    let villager = villager_at(&mut w, 32.5, 1.5, false, [32, 61, 2]);
    assert!(alive(&w, villager) && alive(&w, trapped));
    for g in [a, b] {
        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&g) {
            m.mob.attack_target = Some(free);
        }
    }
    let mut blind = 0;
    for _ in 0..200 {
        w.time += 1;
        w.mob_visibility.clear();
        let (e, mut l, m, nav, ax) = parts(&w, a);
        assert!(w.vox_guard_target_keep(&e, &mut l, &m, &nav, &ax, &mut blind), "the guard keeps its zombie");
    }
    let c = &w.vox.as_ref().unwrap().rt.combat;
    assert_eq!(c.handovers, 0, "no hand-over to the trapped zombie ({} checks, {} searches)", c.checks, c.searches);
    assert!(c.checks >= 9, "the spread check ran ({})", c.checks);
    assert!(c.searches <= 6, "and cost few searches ({})", c.searches);
}
