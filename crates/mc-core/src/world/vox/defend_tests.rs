//! VOX-GUARD-DEFEND (playtest 0.7.18: "guards just die or stand still in a complex scenario"): scripted nights with mixed monsters from several sides, a per-tick log of
//! every guard, and the idle / stuck detector that found the causes (see docs/decisions/pending/vox-guard-defend.md). The report test prints the deaths per scenario
//! and seed (`DEFEND_REPORT=1`, run as a failing test like `voxcombat_siege_...`).

use super::combat_tests::{alive, guard_at, house, run, village_world, villager_at};
use super::fletcher::{ARROW, BOW};
use super::threat::debug::Variant;
use super::walk_tests::{at, put};
use super::*;
use crate::entity::{Goal, PathMob, TargetGoal, TargetKind};
use crate::vox_ext::threat::Kind;
use crate::vox_ext::types::{duty, flag};

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as f64) / f64::from(1u32 << 31)
    }
    fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.next()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Scn {
    /// A regular night: a mixed trickle of monsters from every side.
    Night,
    /// Zombies and skeletons from several sides at once: skeletons on a hill and across water, a zombie in a house, a spider, a creeper.
    Complex,
    /// The real director's siege (`/village siege start`).
    Siege,
    /// A zombie spawns in a house whose three villagers are on their way to bed there (the house is empty at that moment), two more zombies outside (VOX-GUARD-DEFEND-2).
    House,
    /// Three creepers that hunt the villagers from three sides, with zombies, beside two houses (VOX-GUARD-DEFEND-2).
    Creeper,
}

#[derive(Debug, Default)]
pub(super) struct Out {
    pub villagers_dead: usize,
    pub guards_dead: usize,
    /// Villagers or guards that were down to 1 HP or less at any time (a siege's loss caps leave them at 1 HP).
    pub near_dead: usize,
    pub left: Vec<String>,
    pub cleared_at: Option<i64>,
    /// Guard-ticks with a monster within 20 blocks, no target, and not moved for 40 ticks (idle).
    pub idle_no_target: u64,
    /// Guard-ticks with a target out of reach, not moved for 40 ticks (stuck).
    pub stuck_target: u64,
    pub examples: Vec<String>,
    pub timeline: Vec<String>,
    /// Idle / stuck guard-ticks by cause (`idle <nearest monster>` / `stuck <goals> <target kind>`), and the deaths (who, where, the nearest monster and guard).
    pub causes: std::collections::BTreeMap<String, u64>,
    pub deaths: Vec<String>,
    /// Blocks the creeper blasts recorded for the masons.
    pub crater: u64,
    /// Creepers that blew up / that were killed first.
    pub exploded: usize,
    pub shot: usize,
    /// VOX-HOUSE-SAFETY counters at the end: refuges chosen, door-break alerts, swings, far-side cells.
    pub house: [u64; 4],
}

pub(super) fn monster(w: &mut World, kind: MobKind, x: f64, y: f64, z: f64, raid_skeletons: bool) -> u64 {
    let mut m = w.new_animal(kind, x, y, z);
    World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, 0.0, 0.0);
    if kind == MobKind::Zombie {
        m.living.equipment[4] = Some(ItemStack::new(298, 1, 0));
    }
    // (a raider, as the siege makes it: it goes for the villagers; a creeper, a spider and a regular night's skeleton are vanilla: players only)
    if kind == MobKind::Zombie || (raid_skeletons && matches!(kind, MobKind::Skeleton | MobKind::Creeper)) {
        let has = m.targets.goals.iter().any(|(_, g)| matches!(g, TargetGoal::ActiveTarget { kind: TargetKind::Villager, .. }));
        if !has {
            m.targets.goals.push((2, TargetGoal::ActiveTarget { kind: TargetKind::Villager, chance: 0, check_visibility: true, target: None, time_without_visibility: 0 }));
        }
    }
    w.add_loaded_entity(Entity::PathMob(Box::new(m)));
    w.next_entity_id
}

pub(super) fn mob(w: &World, id: u64) -> Option<&PathMob> {
    match w.entity_map.get(&id) {
        Some(Entity::PathMob(m)) if !m.base.removed && m.living.health > 0.0 => Some(m),
        _ => None,
    }
}

fn is_monster(m: &PathMob) -> bool {
    super::super::targets::is_monster_kind(m.kind)
}

fn goals_of(m: &PathMob) -> String {
    m.goals
        .active
        .iter()
        .map(|&i| match &m.goals.goals[i].1 {
            Goal::VoxSchedule { phase, .. } => format!("S{phase}"),
            Goal::MeleeAttack { .. } => "M".to_string(),
            Goal::ProjectileAttack { .. } => "P".to_string(),
            _ => "o".to_string(),
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// 7 guards (levels 1-4, two with a bow kit) round the bell on posts, 8 adults and 3 children in beds near the heart.
fn populate(w: &mut World, guards: usize) -> (Vec<u64>, Vec<u64>) {
    let mut gids = vec![];
    for i in 0..guards {
        let a = i as f64 * std::f64::consts::TAU / guards as f64;
        let (px, pz) = ((a.cos() * 9.0).round() as i32, (a.sin() * 9.0).round() as i32);
        let bed_at = [px + 2, 61, pz + 3];
        let post = [px, 61, pz];
        let g = guard_at(w, post, f64::from(px) + 1.5, f64::from(pz) + 0.5, 1 + (i as i32 % 4), Some(bed_at));
        if i % 3 == 2 {
            let v = w.vox.as_mut().unwrap();
            v.store_put(post, Prof::Guard.id(), &ItemStack::new(BOW, 1, 0));
            v.store_put(post, Prof::Guard.id(), &ItemStack::new(ARROW, 64, 0));
        }
        gids.push(g);
    }
    let mut vids = vec![];
    for i in 0..11 {
        let a = i as f64 * std::f64::consts::TAU / 11.0 + 0.3;
        let (bx, bz) = ((a.cos() * 5.0).round() as i32, (a.sin() * 5.0).round() as i32);
        vids.push(villager_at(w, f64::from(bx) + 0.5, f64::from(bz) - 1.5, i >= 8, [bx, 61, bz]));
    }
    (gids, vids)
}

/// Terrain of the complex scenario: a 4-high hill at z -23..-17, a water moat at z 17..19 (x -60..60), the plank house (interior x 20..26).
fn complex_terrain(w: &mut World) {
    for x in -3..=3 {
        for z in -23..=-17 {
            for y in 61..=64 {
                put(w, x, y, z, 1, 0);
            }
        }
    }
    for x in -60..=60 {
        for z in 17..=19 {
            for y in 59..=60 {
                put(w, x, y, z, 9, 0);
            }
        }
    }
    house(w);
}

thread_local! {
    /// The second house of VOX-HOUSE-SAFETY for the tests of this thread (the `*_with_a_refuge` reports).
    static HOUSE2: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

thread_local! {
    /// (no first answer, no refuge) of VOX-HOUSE-SAFETY for the scenarios of this thread (the A/B of its parts).
    static VARIANT: std::cell::Cell<(bool, bool)> = const { std::cell::Cell::new((false, false)) };
}

/// A second plank house (interior x -26..-20, z -3..3) with a registered door at (-19, 61, 0) that opens east, to the village (VOX-HOUSE-SAFETY, `DEFEND_HOUSE2=1`).
fn house_west(w: &mut World) {
    for x in -27..=-19 {
        for z in -4..=4 {
            for y in 61..=64 {
                if y == 64 || x == -19 || x == -27 || z == -4 || z == 4 {
                    put(w, x, y, z, 5, 0);
                }
            }
        }
    }
    put(w, -19, 61, 0, 64, 0);
    put(w, -19, 62, 0, 64, 8);
    let a = w.villages.list[0];
    let d = w.villages.new_door(crate::village::VillageDoor::new(-19, 61, 0, -1, 0, 0));
    w.villages.village_add_door(a, d);
}

pub(super) fn scenario(scn: Scn, seed: u64, limit: i64) -> Out {
    let mut rng = Lcg(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03);
    let mut w = village_world();
    if scn == Scn::Siege {
        // (a smaller village: the horde musters outside the radius, inside the flat world's ground)
        w.vox.as_mut().unwrap().villages[0].radius = 20;
        let a = w.villages.list[0];
        w.villages.arena[a].radius = 20;
    }
    if scn == Scn::Complex {
        complex_terrain(&mut w);
    }
    if scn == Scn::Creeper {
        creeper_terrain(&mut w);
    }
    if scn == Scn::House {
        house(&mut w);
    }
    // (`DEFEND_HOUSE2=1`: VOX-HOUSE-SAFETY, a second plank house west of the village with a registered door: the refuge of the villagers of the east house)
    if std::env::var("DEFEND_HOUSE2").is_ok() || HOUSE2.with(std::cell::Cell::get) {
        house_west(&mut w);
    }
    VARIANT.with(|v| {
        let (na, nr) = v.get();
        let m = &mut w.vox.as_mut().unwrap().rt.menace;
        (m.no_answer, m.no_refuge) = (na, nr);
    });
    // (`DEFEND_OFF=1`: the A/B run, every rule of vox-guard-defend-2 off)
    if std::env::var("DEFEND_OFF").is_ok() {
        w.vox.as_mut().unwrap().rt.menace.off = true;
    }
    let (gids, vids) = populate(&mut w, if scn == Scn::Siege { 4 + (seed as usize) % 4 } else { 7 });
    w.ambient_darkness = 11;
    let start = if scn == Scn::Siege { 13990 } else { 13490 };
    if scn == Scn::House {
        // (three villagers sleep in the house: their beds are in it, and they are outside its door when the night begins)
        for (k, &v) in vids.iter().take(3).enumerate() {
            let z = -1 + 2 * k as i32;
            put(&mut w, 22, 61, z, 26, 8);
            put(&mut w, 22, 61, z - 1, 26, 0);
            if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&v) {
                std::sync::Arc::make_mut(m.vil.vox.as_mut().unwrap()).bed = Some([22, 61, z]);
            }
        }
    }
    run(&mut w, 11990, start - 11990);
    if scn == Scn::House {
        for (k, &v) in vids.iter().take(3).enumerate() {
            if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&v) {
                World::set_position_and_angles(&mut m.base, &mut m.living, 16.5, 61.0, -1.0 + k as f64, 0.0, 0.0);
            }
        }
    }
    // (tick, kind, x, y, z)
    let mut spawns: Vec<(i64, MobKind, f64, f64, f64)> = vec![];
    match scn {
        Scn::Night => {
            let kinds = [MobKind::Zombie, MobKind::Zombie, MobKind::Zombie, MobKind::Zombie, MobKind::Zombie, MobKind::Skeleton, MobKind::Skeleton, MobKind::Spider, MobKind::Creeper];
            for k in kinds {
                let (a, r) = (rng.range(0.0, std::f64::consts::TAU), rng.range(30.0, 44.0));
                spawns.push((rng.range(0.0, 1500.0) as i64, k, a.cos() * r, 61.0, a.sin() * r));
            }
        }
        Scn::Complex => {
            let j = |r: &mut Lcg| r.range(-4.0, 4.0);
            // zombies from east and west, one inside the house, skeleton on the hill, skeleton across the moat, a spider and a creeper
            for (i, side) in [1.0, -1.0, 1.0, -1.0, 1.0].iter().enumerate() {
                spawns.push((i as i64 * 40, MobKind::Zombie, side * 33.0, 61.0, j(&mut rng)));
            }
            spawns.push((0, MobKind::Zombie, 23.5, 61.0, 0.5));
            spawns.push((0, MobKind::Skeleton, 0.5 + j(&mut rng) / 4.0, 65.0, -20.5));
            spawns.push((0, MobKind::Skeleton, 3.5 + j(&mut rng), 61.0, 25.0));
            spawns.push((60, MobKind::Skeleton, -12.0 + j(&mut rng), 61.0, 25.0));
            spawns.push((100, MobKind::Spider, -30.0, 61.0, 4.0 + j(&mut rng)));
            spawns.push((200, MobKind::Creeper, 4.0 + j(&mut rng), 61.0, -30.0));
        }
        Scn::House => {
            let j = |r: &mut Lcg| r.range(-4.0, 4.0);
            spawns.push((0, MobKind::Zombie, 23.5, 61.0, 0.5));
            spawns.push((0, MobKind::Zombie, 33.0, 61.0, j(&mut rng)));
            spawns.push((80, MobKind::Zombie, -33.0, 61.0, j(&mut rng)));
        }
        Scn::Creeper => {
            let j = |r: &mut Lcg| r.range(-4.0, 4.0);
            spawns.push((0, MobKind::Creeper, 30.0, 61.0, j(&mut rng)));
            spawns.push((40, MobKind::Creeper, -28.0, 61.0, j(&mut rng)));
            spawns.push((120, MobKind::Creeper, j(&mut rng), 61.0, -30.0));
            spawns.push((0, MobKind::Zombie, 33.0, 61.0, j(&mut rng)));
            spawns.push((60, MobKind::Zombie, -33.0, 61.0, j(&mut rng)));
            spawns.push((200, MobKind::Zombie, j(&mut rng), 61.0, 33.0));
            spawns.push((0, MobKind::Zombie, 23.5, 61.0, 0.5));
        }
        Scn::Siege => {}
    }
    let last_spawn = spawns.iter().map(|s| s.0).max().unwrap_or(0);
    let mut out = Out::default();
    let mut mons: Vec<u64> = vec![];
    let mut hist: std::collections::HashMap<u64, std::collections::VecDeque<(f64, f64)>> = Default::default();
    let mut low: std::collections::HashSet<u64> = Default::default();
    let mut ex_seen: std::collections::HashSet<(u64, u8)> = Default::default();
    let mut siege_started = false;
    let home_limit = f64::from(w.vox.as_ref().unwrap().villages[0].radius + 16);
    let mut last_pos: std::collections::HashMap<u64, (f64, f64, f64)> = Default::default();
    let mut trail: std::collections::HashMap<u64, Vec<String>> = Default::default();
    let mut seen_mons: std::collections::HashSet<u64> = Default::default();
    let mut prev_live: Vec<u64> = vec![];
    let mut creeper_ids: std::collections::HashSet<u64> = Default::default();
    for t in 0..limit {
        if scn == Scn::Siege && !siege_started && t == 5 {
            siege_started = true;
            match w.vox_debug_start(0, Kind::Siege, Variant::Auto) {
                Err(e) => out.examples.push(format!("siege start refused: {e}")),
                Ok(m) => out.examples.push(m),
            }
        }
        for s in spawns.iter().filter(|s| s.0 == t) {
            let id = monster(&mut w, s.1, s.2, s.3, s.4, scn != Scn::Night);
            if s.1 == MobKind::Creeper {
                creeper_ids.insert(id);
            }
            mons.push(id);
        }
        run(&mut w, start + t, 1);
        if scn == Scn::Siege {
            // (the director's mobs: every monster in the world)
            mons = w.entity_map.iter().filter(|(_, e)| matches!(e, Entity::PathMob(m) if is_monster(m))).map(|(i, _)| *i).collect();
        }
        for &i in &prev_live {
            if mob(&w, i).is_none() && seen_mons.insert(i) {
                match w.entity_map.get(&i) {
                    Some(Entity::PathMob(m)) if m.kind == MobKind::Creeper && m.living.health <= 0.0 => out.shot += 1,
                    Some(Entity::PathMob(m)) if m.kind == MobKind::Creeper => out.exploded += 1,
                    None if creeper_ids.contains(&i) => out.exploded += 1,
                    _ => {}
                }
            }
        }
        let live: Vec<u64> = mons.iter().copied().filter(|&i| mob(&w, i).is_some()).collect();
        prev_live.clone_from(&live);
        for &i in vids.iter().chain(gids.iter()) {
            match mob(&w, i) {
                Some(m) => {
                    if m.living.health <= 1.0 {
                        low.insert(i);
                    }
                    last_pos.insert(i, (m.base.x, m.base.y, m.base.z));
                    if t % 20 == 0 {
                        let tr = trail.entry(i).or_default();
                        tr.push(format!("{:.0},{:.0}[{}]", m.base.x, m.base.z, goals_of(m)));
                        if tr.len() > 5 {
                            tr.remove(0);
                        }
                    }
                }
                None => {
                    if let Some(p) = last_pos.remove(&i) {
                        let kind = if gids.contains(&i) { "GUARD" } else { "villager" };
                        let near_m = live.iter().filter_map(|&k| mob(&w, k)).map(|o| ((o.base.x - p.0).powi(2) + (o.base.z - p.2).powi(2), o)).min_by(|a, b| a.0.total_cmp(&b.0));
                        let near_g = gids.iter().filter(|&&g| g != i).filter_map(|&g| mob(&w, g)).map(|o| ((o.base.x - p.0).powi(2) + (o.base.z - p.2).powi(2)).sqrt()).fold(f64::MAX, f64::min);
                        out.deaths.push(format!("t{t} {kind} died @{:.0},{:.0},{:.0}; nearest monster {:?}; nearest guard {:.0} away", p.0, p.1, p.2, near_m.map(|(d, o)| format!("{:?}@{:.0} away", o.kind, d.sqrt())), near_g));
                        if let Some(d) = out.deaths.last_mut() {
                            d.push_str(&format!(" trail {}", trail.get(&i).map_or(String::new(), |t| t.join(" "))));
                        }
                    }
                }
            }
        }
        for &g in &gids {
            let Some(m) = mob(&w, g) else { continue };
            let pos = (m.base.x, m.base.z);
            let h = hist.entry(g).or_default();
            h.push_back(pos);
            if h.len() > 41 {
                h.pop_front();
            }
            if h.len() < 41 {
                continue;
            }
            let old = h[0];
            let moved = ((pos.0 - old.0).powi(2) + (pos.1 - old.1).powi(2)).sqrt();
            if moved > 0.5 {
                continue;
            }
            let v = m.vil.vox.as_deref();
            if v.is_some_and(|v| v.flags & flag::SLEEPING_NOW != 0) {
                continue;
            }
            let near = live.iter().filter_map(|&i| mob(&w, i).map(|o| (i, o))).filter(|(_, o)| ((o.base.x - m.base.x).powi(2) + (o.base.z - m.base.z).powi(2)).sqrt() <= 16.0 && (o.base.y - m.base.y).abs() < 8.0 && o.base.x.hypot(o.base.z) <= home_limit).min_by(|a, b| {
                let d = |o: &PathMob| (o.base.x - m.base.x).powi(2) + (o.base.z - m.base.z).powi(2);
                d(a.1).total_cmp(&d(b.1))
            });
            let desc = |tag: &str| {
                let tg = m.mob.attack_target.and_then(|x| mob(&w, x).map(|o| format!("{:?}@{:.0},{:.0},{:.0} hp{:.0}", o.kind, o.base.x, o.base.y, o.base.z, o.living.health)));
                let nm = near.map(|(_, o)| format!("{:?}@{:.0},{:.0},{:.0}", o.kind, o.base.x, o.base.y, o.base.z));
                format!(
                    "t{t} {tag} guard{} L{} duty{} @{:.0},{:.0},{:.0} hp{:.0} goals[{}] arch{} target {:?} nearest {:?} nav_done {}",
                    g % 1000,
                    v.map_or(0, |v| v.level),
                    v.map_or(9, |v| v.duty),
                    m.base.x,
                    m.base.y,
                    m.base.z,
                    m.living.health,
                    goals_of(m),
                    u8::from(v.is_some_and(|v| v.flags & flag::ARCHER != 0)),
                    tg,
                    nm,
                    u8::from(m.nav.is_done())
                )
            };
            match (m.mob.attack_target, near) {
                (None, Some((_, o))) => {
                    out.idle_no_target += 1;
                    *out.causes.entry(format!("idle near {:?} {}", o.kind, goals_of(m))).or_default() += 1;
                    if ex_seen.insert((g, 0)) {
                        out.examples.push(desc("IDLE"));
                    }
                }
                (Some(tg), _) => {
                    if let Some(o) = mob(&w, tg) {
                        let d = ((o.base.x - m.base.x).powi(2) + (o.base.z - m.base.z).powi(2)).sqrt();
                        let archer = v.is_some_and(|v| v.flags & flag::ARCHER != 0);
                        if d > 3.5 && !(archer && d <= 20.0) && d <= 30.0 {
                            out.stuck_target += 1;
                            *out.causes.entry(format!("stuck [{}] on {:?}", goals_of(m), o.kind)).or_default() += 1;
                            if ex_seen.insert((g, 1)) {
                                out.examples.push(desc("STUCK"));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if scn == Scn::Siege && t % 300 == 100 {
            let act = w.vox.as_ref().map(|v| (v.villages[0].threat.act, v.villages[0].threat.points_left, v.rt.threat.live.contains_key(&1)));
            out.examples.push(format!("t{t} threat {act:?} day_time {}", w.day_time));
        }
        if std::env::var("DEFEND_TRACE").is_ok() && t < 220 && t % 20 == 0 {
            let gs: Vec<String> = gids
                .iter()
                .map(|&g| match mob(&w, g) {
                    Some(m) => format!(
                        "{}@{:.0},{:.0}->{}[{}]{}",
                        g % 1000,
                        m.base.x,
                        m.base.z,
                        m.mob.attack_target.and_then(|x| mob(&w, x)).map_or("-".to_string(), |o| format!("{:?}{:.0},{:.0}", o.kind, o.base.x, o.base.z).chars().take(14).collect()),
                        goals_of(m),
                        u8::from(m.living.equipment[0].is_some())
                    ),
                    None => "dead".into(),
                })
                .collect();
            let vs: Vec<String> = vids.iter().filter_map(|&v| mob(&w, v)).filter(|m| m.base.x > 15.0).map(|m| format!("V@{:.0},{:.0}[{}]", m.base.x, m.base.z, goals_of(m))).collect();
            out.timeline.push(format!("t{t} {} {}", gs.join(" "), vs.join(" ")));
        }
        if t % 300 == 0 {
            let gs: Vec<String> = gids
                .iter()
                .map(|&g| match mob(&w, g) {
                    Some(m) => format!("h{:.0}@{:.0},{:.0}t{}", m.living.health, m.base.x, m.base.z, m.mob.attack_target.and_then(|x| mob(&w, x)).map_or("-".to_string(), |o| format!("{:?}", o.kind).chars().take(2).collect())),
                    None => "dead".into(),
                })
                .collect();
            out.timeline.push(format!("t{t} mobs{} {}", live.len(), gs.join(" ")));
        }
        if t > last_spawn + 5 && live.is_empty() && (scn != Scn::Siege || t > 400) {
            out.cleared_at = Some(t);
            break;
        }
    }
    out.crater = w.vox.as_ref().map_or(0, |v| v.rt.menace.recorded);
    out.house = w.vox.as_ref().map_or([0; 4], |v| [v.rt.menace.refuged, v.rt.menace.door_breaks, v.rt.menace.swings, v.rt.menace.fled_far]);
    out.villagers_dead = vids.iter().filter(|&&v| !alive(&w, v)).count();
    out.guards_dead = gids.iter().filter(|&&g| !alive(&w, g)).count();
    out.near_dead = low.len();
    out.left = mons.iter().filter_map(|&i| mob(&w, i).map(|o| format!("{:?}@{:.0},{:.0},{:.0}", o.kind, o.base.x, o.base.y, o.base.z))).collect();
    let _ = (at, duty::ON);
    out
}

fn line(name: &str, seed: u64, o: &Out) -> String {
    format!(
        "{name} seed {seed}: villagers dead {} guards dead {} near-dead {} cleared {:?} left {} idle {} stuck {} crater {} boom {} shot {} hs {:?} | {}",
        o.villagers_dead,
        o.guards_dead,
        o.near_dead,
        o.cleared_at,
        o.left.len(),
        o.idle_no_target,
        o.stuck_target,
        o.crater,
        o.exploded,
        o.shot,
        o.house,
        o.deaths.iter().take(3).map(|d| d.replace(" died @", "@").replace("nearest monster ", "m ").replace("nearest guard ", "g ").replace(" away", "")).collect::<Vec<_>>().join(" | ")
    )
}

/// The numbers of one scenario for the report: five seeds, one line each and the total; `DEFEND_REPORT=2` adds the examples and the timeline of seed `DEFEND_SEED`
/// (default 1), cut to what the test summary keeps. Prints as the failure, like `voxcombat_siege_...` (a passing test's output is hidden).
fn report(name: &str, scn: Scn, limit: i64) {
    let Ok(rep) = std::env::var("DEFEND_REPORT") else { return };
    let want: u64 = std::env::var("DEFEND_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    let mut lines = vec![];
    let mut extra = vec![];
    let (mut vd, mut gd, mut nd, mut idle, mut stuck) = (0, 0, 0, 0, 0);
    for seed in 1..=5u64 {
        let o = scenario(scn, seed, limit);
        vd += o.villagers_dead;
        gd += o.guards_dead;
        nd += o.near_dead;
        idle += o.idle_no_target;
        stuck += o.stuck_target;
        lines.push(line(name, seed, &o));
        if (rep == "2" || rep == "3") && seed == want {
            let mut cs: Vec<_> = o.causes.iter().collect();
            cs.sort_by(|a, b| b.1.cmp(a.1));
            extra.extend(cs.iter().take(8).map(|(k, v)| format!("  cause {v} {k}")));
            extra.extend(o.deaths.iter().take(6).map(|e| format!("  {e}")));
            extra.extend(o.examples.iter().take(4).map(|e| format!("  {e}")));
            extra.extend(o.left.iter().map(|e| format!("  left {e}")));
            if rep == "3" {
                extra.extend(o.timeline.iter().map(|e| format!("  {e}")));
            } else {
                extra.extend(o.timeline.iter().step_by(2).map(|e| format!("  {e}")));
            }
        }
    }
    lines.push(format!("TOTAL {name}: villagers dead {vd} guards dead {gd} near-dead {nd} idle {idle} stuck {stuck}"));
    extra.truncate(if rep == "3" { 48 } else { 30 });
    lines.extend(extra);
    let text: Vec<String> = lines.iter().map(|l| l.chars().take(if rep == "3" { 420 } else { 330 }).collect()).collect();
    panic!("REPORT\n{}", text.join("\n"));
}

#[test]
fn voxdefend_report_night() {
    report("night", Scn::Night, 4500);
}

#[test]
fn voxdefend_report_complex() {
    report("complex", Scn::Complex, 4500);
}

/// VOX-HOUSE-SAFETY: the same scenarios with a second house for the villagers of the infested one to go to.
#[test]
fn voxdefend_report_house_with_a_refuge() {
    HOUSE2.with(|c| c.set(true));
    report("house+refuge", Scn::House, 3000);
}

#[test]
fn voxdefend_report_complex_with_a_refuge() {
    HOUSE2.with(|c| c.set(true));
    report("complex+refuge", Scn::Complex, 4500);
}

/// VOX-HOUSE-SAFETY: which part of it moves the numbers: the scenarios with the first answer off, the refuge off, both off (5 seeds each).
#[test]
fn voxdefend_report_house_safety_parts() {
    let Ok(_) = std::env::var("DEFEND_REPORT") else { return };
    let mut lines = vec![];
    for (scn_name, scn, limit, h2) in [("creeper", Scn::Creeper, 4500, false), ("complex", Scn::Complex, 4500, false), ("complex+refuge", Scn::Complex, 4500, true), ("house+refuge", Scn::House, 3000, true)] {
        for (name, na, nr) in [("all", false, false), ("no-answer", true, false), ("no-refuge", false, true), ("neither", true, true)] {
            HOUSE2.with(|c| c.set(h2));
            VARIANT.with(|v| v.set((na, nr)));
            let (mut vd, mut left, mut boom) = (0, 0, 0);
            for seed in 1..=5u64 {
                let o = scenario(scn, seed, limit);
                vd += o.villagers_dead;
                left += o.left.len();
                boom += o.exploded;
            }
            lines.push(format!("{scn_name} {name}: villagers dead {vd} left {left} boom {boom}"));
        }
    }
    panic!("REPORT\n{}", lines.join("\n"));
}

#[test]
fn voxdefend_report_siege() {
    report("siege", Scn::Siege, 5000);
}

#[test]
fn voxdefend_report_house() {
    report("house", Scn::House, 3000);
}

#[test]
fn voxdefend_report_creeper() {
    report("creeper", Scn::Creeper, 4500);
}

/// The creeper scenario's terrain: the plank house (interior x 20..26) and a second one west of the village, both with a registered door (the structures a blast is recorded for).
fn creeper_terrain(w: &mut World) {
    house(w);
    for x in -27..=-19 {
        for z in -4..=4 {
            for y in 61..=64 {
                if y == 64 || x == -19 || x == -27 || z == -4 || z == 4 {
                    put(w, x, y, z, 5, 0);
                }
            }
        }
    }
    put(w, -19, 61, 0, 64, 0);
    put(w, -19, 62, 0, 64, 8);
    let a = w.villages.list[0];
    let d = w.villages.new_door(crate::village::VillageDoor::new(-19, 61, 0, -1, 0, 0));
    w.villages.village_add_door(a, d);
    // a hut beside the villagers' beds (x 8..12, z 8..12), its door on the north side
    for x in 8..=12 {
        for z in 8..=12 {
            for y in 61..=64 {
                if y == 64 || x == 8 || x == 12 || z == 8 || z == 12 {
                    put(w, x, y, z, 5, 0);
                }
            }
        }
    }
    put(w, 10, 61, 8, 64, 0);
    put(w, 10, 62, 8, 64, 8);
    let d = w.villages.new_door(crate::village::VillageDoor::new(10, 61, 8, 0, 1, 0));
    w.villages.village_add_door(a, d);
}

// ---- the rules ---------------------------------------------------------------------------------------------------------------------------------------

/// An armed guard of level 3 on duty at `(x, z)` (the village around the origin, alerted by nothing).
pub(super) fn armed_guard(w: &mut World, x: f64, z: f64) -> u64 {
    let g = guard_at(w, [6, 61, -6], x, z, 3, None);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&g) {
        let v = std::sync::Arc::make_mut(m.vil.vox.as_mut().unwrap());
        v.duty = duty::ON;
        v.guard.as_mut().unwrap().weapon_tier = 1;
        m.living.equipment = [Some(ItemStack::new(272, 1, 0)), Some(ItemStack::new(301, 1, 0)), Some(ItemStack::new(300, 1, 0)), Some(ItemStack::new(299, 1, 0)), Some(ItemStack::new(298, 1, 0))];
        m.living.attack_damage = None;
    }
    g
}

/// Holds a monster in place (no move, no health change).
pub(super) fn hold(w: &mut World, id: u64, x: f64, z: f64) {
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        World::set_position_and_angles(&mut m.base, &mut m.living, x, 61.0, z, 0.0, 0.0);
        (m.base.velocity_x, m.base.velocity_y, m.base.velocity_z) = (0.0, 0.0, 0.0);
    }
}

/// `by` hits the guard `g` (the attacker and the time of the blow, as `living_attacked` sets them).
fn blow(w: &mut World, g: u64, by: u64) {
    let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&g) else { panic!() };
    m.living.attacker = Some(by);
    m.living.last_attacked_time = m.base.ticks + 1;
}

pub(super) fn target_of(w: &World, g: u64) -> Option<u64> {
    mob(w, g).and_then(|m| m.mob.attack_target)
}

fn hurt(w: &mut World, id: u64, hp: f32) {
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        m.living.health = hp;
    }
}

fn duel() -> (World, u64, u64, u64) {
    // (the D1 special cases: the rules with the `Contact` rule off, VOX-FIGHT-RB23's A/B switch)
    super::combat::ab::OFF.with(|o| o.set(super::combat::ab::CONTACT | super::combat::ab::BOARD | super::combat::ab::STRIKE));
    duel_at(3.5, -3.5)
}

fn duel_at(ax: f64, bx: f64) -> (World, u64, u64, u64) {
    let mut w = village_world();
    w.ambient_darkness = 11;
    let g = armed_guard(&mut w, 0.5, 0.5);
    let a = monster(&mut w, MobKind::Zombie, ax, 61.0, 0.5, true);
    let b = monster(&mut w, MobKind::Zombie, bx, 61.0, 0.5, true);
    // (the guard has a on its mind: it is the one at its feet)
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&g) {
        m.mob.attack_target = Some(a);
    }
    (w, g, a, b)
}

fn settle(w: &mut World, a: u64, b: u64, from: i64, ticks: i64) {
    for t in from..from + ticks {
        hold(w, a, 3.5, 0.5);
        hold(w, b, -3.5, 0.5);
        run(w, t, 1);
    }
}

#[test]
fn voxdefend_a_guard_hit_by_a_second_zombie_turns_on_it() {
    let (mut w, g, a, b) = duel();
    blow(&mut w, g, b);
    settle(&mut w, a, b, 13000, 8);
    assert_eq!(target_of(&w, g), Some(b), "the guard answers the blow");
    assert_eq!(w.vox.as_ref().unwrap().rt.combat.retargets, 1);
}

#[test]
fn voxdefend_a_nearly_dead_target_is_finished_first_and_a_blow_inside_the_commitment_does_not_turn_it_again() {
    let (mut w, g, a, b) = duel();
    hurt(&mut w, a, 3.0);
    blow(&mut w, g, b);
    settle(&mut w, a, b, 13000, 8);
    assert_eq!(target_of(&w, g), Some(a), "a is nearly dead and within reach: finished first");
    // the committed turn: a healthy a is dropped for b, and a's own blow within the window does not turn the guard back
    let (mut w, g, a, b) = duel();
    blow(&mut w, g, b);
    settle(&mut w, a, b, 13000, 8);
    assert_eq!(target_of(&w, g), Some(b));
    blow(&mut w, g, a);
    settle(&mut w, a, b, 13008, 12);
    assert_eq!(target_of(&w, g), Some(b), "no ping-pong inside the window");
    settle(&mut w, a, b, 13020, 60);
    blow(&mut w, g, a);
    settle(&mut w, a, b, 13080, 8);
    assert_eq!(target_of(&w, g), Some(a), "after the window the next blow turns it");
}

/// VOX-FIGHT-RB23 (the `Contact` rule): the guard holds `g` in place, the zombies stand where they are put.
fn settle_at(w: &mut World, g: u64, at: [(u64, f64); 2], from: i64, ticks: i64) {
    for t in from..from + ticks {
        for (id, x) in at {
            hold(w, id, x, 0.5);
        }
        hold(w, g, 0.5, 0.5);
        run(w, t, 1);
    }
}

#[test]
fn voxfight_rb23_a_blow_at_the_feet_turns_a_guard_whose_target_is_not_at_its_feet() {
    let (mut w, g, a, b) = duel_at(9.5, -1.5);
    blow(&mut w, g, b);
    settle_at(&mut w, g, [(a, 9.5), (b, -1.5)], 13000, 8);
    assert_eq!(target_of(&w, g), Some(b), "the zombie at its feet hit it: the guard turns");
    assert_eq!(w.vox.as_ref().unwrap().rt.combat.retargets, 1);
    // (no commitment window: the far zombie's blow, inside 30 ticks, does not turn it back; neither does it after)
    blow(&mut w, g, a);
    settle_at(&mut w, g, [(a, 9.5), (b, -1.5)], 13008, 8);
    assert_eq!(target_of(&w, g), Some(b), "the one at its feet is fought on");
    assert!(w.vox.as_ref().unwrap().rt.combat.switched.is_empty(), "no commitment map");
}

#[test]
fn voxfight_rb23_the_target_at_the_feet_is_fought_until_it_is_dead_or_four_blocks_off() {
    // a healthy target 3 blocks off, a blow from behind 2 blocks off: the target is kept
    let (mut w, g, a, b) = duel_at(3.5, -1.5);
    blow(&mut w, g, b);
    settle_at(&mut w, g, [(a, 3.5), (b, -1.5)], 13000, 8);
    assert_eq!(target_of(&w, g), Some(a), "the one at its feet is fought on");
    // the same blow with the target 5 blocks off (knocked back): the guard turns
    let (mut w, g, a, b) = duel_at(5.5, -1.5);
    blow(&mut w, g, b);
    settle_at(&mut w, g, [(a, 5.5), (b, -1.5)], 13000, 8);
    assert_eq!(target_of(&w, g), Some(b), "past 4 blocks the contact ends");
    // a blow from 6 blocks off (no contact) turns nobody with a target
    let (mut w, g, a, b) = duel_at(8.5, -5.5);
    blow(&mut w, g, b);
    settle_at(&mut w, g, [(a, 8.5), (b, -5.5)], 13000, 8);
    assert_eq!(target_of(&w, g), Some(a), "a blow from out of contact: the target stays");
}

#[test]
fn voxdefend_a_target_that_strikes_a_villager_beside_the_guard_is_kept() {
    let (mut w, g, a, b) = duel();
    let v = villager_at(&mut w, 4.5, 1.5, true, [12, 61, 12]);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&a) {
        m.mob.attack_target = Some(v);
    }
    blow(&mut w, g, b);
    settle(&mut w, a, b, 13000, 8);
    assert_eq!(target_of(&w, g), Some(a), "a is on the child: the guard does not turn");
}
