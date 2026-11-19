//! VOX guard combat (playtest 0.7.17 items 17, 19-22; branch vox-guard-combat): a scripted siege of a village at night from two sides, measured end to end
//! (villager and guard deaths, the time to clear, guards per target, target switches and look-aways per second, gear toggles), and the single rules behind it.

use super::walk_tests::{at, bed, flat, put, run, spawn, vox_of};
use super::*;
use crate::vox_ext::types::duty;

/// A vanilla village record around the origin (the villagers' `village` is found from it), beside the VOX one.
fn arena_village(w: &mut World) {
    let a = w.villages.new_village();
    w.villages.list.push(a);
    w.villages.arena[a].center = (0, 61, 0);
    w.villages.arena[a].radius = 32;
}

fn village_world() -> World {
    let mut w = flat(VoxConfig::default());
    w.vox.as_mut().unwrap().villages.push(crate::vox_ext::VoxVillage { id: 1, center: (0, 61, 0), radius: 32, ..Default::default() });
    arena_village(&mut w);
    w
}

fn guard_at(w: &mut World, post: [i32; 3], x: f64, z: f64, level: i32, bed_at: Option<[i32; 3]>) -> u64 {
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

fn villager_at(w: &mut World, x: f64, z: f64, child: bool, bed_at: [i32; 3]) -> u64 {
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

fn zombie_at(w: &mut World, x: f64, z: f64) -> u64 {
    let mut m = w.new_animal(MobKind::Zombie, x, 61.0, z);
    World::set_position_and_angles(&mut m.base, &mut m.living, x, 61.0, z, 0.0, 0.0);
    // (a helmet: the test world's sky would not burn them anyway, the night is the scenario)
    m.living.equipment[4] = Some(ItemStack::new(298, 1, 0));
    w.add_loaded_entity(Entity::PathMob(m));
    w.next_entity_id
}

fn alive(w: &World, id: u64) -> bool {
    matches!(w.entity_map.get(&id), Some(Entity::PathMob(m)) if !m.base.removed && m.living.health > 0.0)
}

fn zombies(w: &World) -> Vec<u64> {
    let mut v: Vec<u64> = w.entity_map.iter().filter(|(_, e)| matches!(e, Entity::PathMob(m) if m.kind == MobKind::Zombie && !m.base.removed && m.living.health > 0.0)).map(|(id, _)| *id).collect();
    v.sort_unstable();
    v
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
}

/// The siege: `guards` guards (levels 1-3) round the bell of a flat village, 8 adults and 3 children in their beds near the heart, `zombies` zombies coming
/// from the east and the west at night (half each side). Runs until the last zombie dies or `limit` ticks.
pub(super) fn siege(guards: usize, zombie_count: usize, limit: i64) -> Siege {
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
    // the evening: the muster, the gear, the watches
    run(&mut w, 11990, 1500);
    let start = 13490;
    for k in 0..zombie_count {
        let side = if k % 2 == 0 { 1.0 } else { -1.0 };
        zombie_at(&mut w, side * 27.5, -6.5 + (k / 2) as f64 * 4.0);
    }
    let mut s = Siege::default();
    let mut last_target: std::collections::HashMap<u64, Option<u64>> = Default::default();
    let mut looking: std::collections::HashMap<u64, bool> = Default::default();
    let mut last_duty: std::collections::HashMap<u64, u8> = gids.iter().map(|&g| (g, vox_of(&w, g).duty)).collect();
    let mut toggles: std::collections::HashMap<u64, u32> = Default::default();
    let (mut fight_ticks, mut switches, mut aways) = (0u64, 0u64, 0u64);
    let (mut samples, mut max_sum, mut eng_sum) = (0u32, 0.0, 0.0);
    for t in 0..limit {
        run(&mut w, start + t, 1);
        let zs = zombies(&w);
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
    for (g, z) in [(6, 6), (6, 10), (4, 8)] {
        let s = siege(g, z, 3600);
        eprintln!("SIEGE guards {g} zombies {z}: {s:?}");
    }
}
