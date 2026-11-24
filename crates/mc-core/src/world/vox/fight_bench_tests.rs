//! VOX-FIGHT-BENCH (combat rebuild slice 0; `docs/decisions/pending/vox-combat-review.md` section 6, baseline in
//! `docs/extensions/villagers/COMBAT-BENCH.md`): small deterministic fight scenes on the flat village arena, each isolating one class of the
//! guards' combat faults, measured per seed (1-5) and asserted against bands set around the baseline. A band only bounds the WORSE side: a slice
//! may improve any number, and it lands only when no band gets worse (a band that must move changes in the same commit, with the reason).
//!
//! The table of every scene: `FIGHT_BENCH=1` on `voxfight_bench_table` (prints as the failure, a passing test's output is hidden):
//! `python -I tools/scripts/remote.py test --summary -- --profile release -p mc-core -k voxfight_bench_table --env FIGHT_BENCH=1`.
//! `FIGHT_BENCH=2` adds one trace line per scene (seed `FIGHT_SEED`, default 1).

use super::combat_tests::{house, run, village_world, villager_at};
use super::fletcher::{ARROW, BOW};
use super::walk_tests::put;
use super::*;
use crate::entity::{PathMob, TargetGoal, TargetKind};
use crate::vox_ext::types::{duty, flag};
use std::collections::{HashMap, HashSet};

const NIGHT: i64 = 13_000;
/// A creeper's blast reaches twice its power (3): the damage radius of `explode`.
const BLAST_R: f64 = 6.0;
/// A monster within this many blocks (flat, 2.5 up or down) of a guard is "in contact"; a hit from within it is a sword hit (the melee reach is 1.43 blocks,
/// the rest is the knock-back of the blow).
const CONTACT: f64 = 3.5;

struct Lcg(u64);
impl Lcg {
    fn new(seed: u64) -> Self {
        Lcg(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03)
    }
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as f64) / f64::from(1u32 << 31)
    }
    /// A jitter in -a..a.
    fn j(&mut self, a: f64) -> f64 {
        a * (2.0 * self.next() - 1.0)
    }
}

/// How a monster picks its targets: vanilla (players only: idle without one), a raider (the villagers too, as `defend_tests::monster` makes it), or a
/// siege mob (the director's `apply_focus` on release: zombies and skeletons get the villagers, spiders and witches are left as they are).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Aim {
    Vanilla,
    Raider,
    Siege,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Scene {
    A1,
    A2,
    A3,
    A4,
    A5,
    A6,
    A7,
    A8a,
    A8b,
    A8c,
    A9,
    A10,
    A11,
}

impl Scene {
    const ALL: [Scene; 13] = [Scene::A1, Scene::A2, Scene::A3, Scene::A4, Scene::A5, Scene::A6, Scene::A7, Scene::A8a, Scene::A8b, Scene::A8c, Scene::A9, Scene::A10, Scene::A11];

    fn limit(self) -> i64 {
        match self {
            Scene::A1 | Scene::A5 => 600,
            Scene::A9 => 800,
            Scene::A3 | Scene::A4 | Scene::A11 => 1500,
            _ => 1200,
        }
    }

    fn name(self) -> String {
        format!("{self:?}")
    }

    fn what(self) -> &'static str {
        match self {
            Scene::A1 => "1 guard, 1 zombie",
            Scene::A2 => "1 guard, crowd of 5",
            Scene::A3 => "4 guards, 8 zombies one side",
            Scene::A4 => "3+3 zombies, folk far side",
            Scene::A5 => "zombie + idle creeper 5 off",
            Scene::A6 => "creeper hunts, no archer",
            Scene::A7 => "creeper hunts, 1 archer",
            Scene::A8a => "ledge skeleton, archer near",
            Scene::A8b => "ledge skeleton, archer away",
            Scene::A8c => "ledge skeleton, no archer",
            Scene::A9 => "hit from behind",
            Scene::A10 => "6 guards, door, zombie in",
            Scene::A11 => "siege: spiders+witch",
        }
    }

    /// The playtest items whose fault the scene shows today (`U:/mcwt/reports/playtest-0716-villagers.md`, review section 3).
    fn known_bad(self) -> &'static str {
        match self {
            Scene::A2 | Scene::A3 => "P19-V1",
            Scene::A5 => "P19-V5",
            Scene::A6 => "P19-V2",
            Scene::A8b | Scene::A8c => "P19-V3",
            Scene::A9 => "item 26",
            Scene::A11 => "P19-V4",
            _ => "",
        }
    }
}

/// One scene, built: the world, who is who, the monsters held in place each tick.
struct Built {
    w: World,
    guards: Vec<u64>,
    folk: Vec<u64>,
    mons: Vec<u64>,
    holds: Vec<(u64, f64, f64, f64)>,
}

/// An armed guard of level 3 on duty with its own post (`post`); `archer`: a bow and 64 arrows in that post's store (what the fletcher delivers).
fn guard(w: &mut World, post: [i32; 3], x: f64, z: f64, archer: bool) -> u64 {
    let g = super::combat_tests::guard_at(w, post, x, z, 3, None);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&g) {
        let v = std::sync::Arc::make_mut(m.vil.vox.as_mut().unwrap());
        v.duty = duty::ON;
        v.guard.as_mut().unwrap().weapon_tier = 1;
        m.living.equipment = [Some(ItemStack::new(272, 1, 0)), Some(ItemStack::new(301, 1, 0)), Some(ItemStack::new(300, 1, 0)), Some(ItemStack::new(299, 1, 0)), Some(ItemStack::new(298, 1, 0))];
        m.living.attack_damage = None;
    }
    if archer {
        let v = w.vox.as_mut().unwrap();
        v.store_put(post, Prof::Guard.id(), &ItemStack::new(BOW, 1, 0));
        v.store_put(post, Prof::Guard.id(), &ItemStack::new(ARROW, 64, 0));
    }
    g
}

fn spawn_mon(w: &mut World, kind: MobKind, x: f64, y: f64, z: f64, aim: Aim) -> u64 {
    let mut m = w.new_animal(kind, x, y, z);
    World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, 0.0, 0.0);
    if kind == MobKind::Zombie {
        // (a helmet: the night is the scenario, not the sun)
        m.living.equipment[4] = Some(ItemStack::new(298, 1, 0));
    }
    match aim {
        Aim::Vanilla => {}
        Aim::Raider => {
            if !m.targets.goals.iter().any(|(_, g)| matches!(g, TargetGoal::ActiveTarget { kind: TargetKind::Villager, .. })) {
                m.targets.goals.push((2, TargetGoal::ActiveTarget { kind: TargetKind::Villager, chance: 0, check_visibility: true, target: None, time_without_visibility: 0 }));
            }
        }
        Aim::Siege => super::threat::siege::apply_focus(&mut m, crate::vox_ext::threat::siege::Focus::Raider),
    }
    w.add_loaded_entity(Entity::PathMob(Box::new(m)));
    w.next_entity_id
}

/// Posts in a row north of the arena (distinct cells: a guard's gear store is its post's).
fn post(i: usize) -> [i32; 3] {
    [-12 + 3 * i as i32, 61, -24]
}

fn set_target(w: &mut World, g: u64, t: u64) {
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&g) {
        m.mob.attack_target = Some(t);
    }
}

/// A mound 7 x 7, 4 high around (0, -14): no way up for a swordsman (`vantage_tests::pillar`).
fn pillar(w: &mut World) {
    for x in -3..=3 {
        for z in -17..=-11 {
            for y in 61..=64 {
                put(w, x, y, z, 1, 0);
            }
        }
    }
}

fn folk_row(w: &mut World, n: usize, x: f64, z0: f64) -> Vec<u64> {
    (0..n)
        .map(|i| {
            let z = z0 + 2.0 * i as f64;
            villager_at(w, x, z, false, [x.floor() as i32 - 3, 61, z.floor() as i32 + 1])
        })
        .collect()
}

fn build(scene: Scene, seed: u64) -> Built {
    let mut r = Lcg::new(seed);
    let mut w = village_world();
    w.ambient_darkness = 11;
    let (mut guards, mut folk, mut mons, mut holds) = (vec![], vec![], vec![], vec![]);
    match scene {
        Scene::A1 => {
            guards.push(guard(&mut w, post(0), 0.5, 0.5, false));
            mons.push(spawn_mon(&mut w, MobKind::Zombie, 8.5 + r.j(1.0), 61.0, 0.5 + r.j(1.0), Aim::Raider));
        }
        Scene::A2 => {
            guards.push(guard(&mut w, post(0), 0.5, 0.5, false));
            for (x, z) in [(9.0, 0.0), (10.0, -2.0), (10.0, 2.0), (11.5, -1.0), (11.5, 1.0)] {
                mons.push(spawn_mon(&mut w, MobKind::Zombie, x + 0.5 + r.j(0.4), 61.0, z + 0.5 + r.j(0.4), Aim::Raider));
            }
        }
        Scene::A3 => {
            for i in 0..4 {
                guards.push(guard(&mut w, post(i), 2.5, -2.5 + 2.0 * i as f64, false));
            }
            folk = folk_row(&mut w, 3, -6.5, -1.5);
            for k in 0..8 {
                mons.push(spawn_mon(&mut w, MobKind::Zombie, 19.5 + f64::from(k % 2) * 2.0 + r.j(0.5), 61.0, -6.5 + f64::from(k / 2) * 4.0 + r.j(0.5), Aim::Raider));
            }
        }
        Scene::A4 => {
            for i in 0..4 {
                guards.push(guard(&mut w, post(i), 6.5, -3.5 + 2.0 * i as f64, false));
            }
            folk = folk_row(&mut w, 3, -8.5, -1.5);
            for side in [1.0, -1.0] {
                for k in 0..3 {
                    mons.push(spawn_mon(&mut w, MobKind::Zombie, side * 21.5 + r.j(0.5), 61.0, -3.5 + 4.0 * f64::from(k) + r.j(0.5), Aim::Raider));
                }
            }
        }
        Scene::A5 => {
            let g = guard(&mut w, post(0), 0.5, 0.5, false);
            guards.push(g);
            // (A1's zombie, and an idle creeper 5 blocks off the guard beside its way to it: any delay against A1 is the creeper's)
            let z = spawn_mon(&mut w, MobKind::Zombie, 8.5 + r.j(1.0), 61.0, 0.5 + r.j(1.0), Aim::Raider);
            mons.push(z);
            mons.push(spawn_mon(&mut w, MobKind::Creeper, 4.5 + r.j(0.3), 61.0, 3.5 + r.j(0.3), Aim::Vanilla));
            set_target(&mut w, g, z);
        }
        Scene::A6 | Scene::A7 => {
            guards.push(guard(&mut w, post(0), 0.5, 0.5, false));
            guards.push(guard(&mut w, post(1), 0.5, 3.5, false));
            if scene == Scene::A7 {
                guards.push(guard(&mut w, post(2), -3.5, 1.5, true));
            }
            mons.push(spawn_mon(&mut w, MobKind::Creeper, 12.5 + r.j(1.0), 61.0, 0.5 + r.j(1.0), Aim::Raider));
        }
        Scene::A8a | Scene::A8b | Scene::A8c => {
            pillar(&mut w);
            guards.push(guard(&mut w, post(0), 4.5 + r.j(0.5), -3.5, false));
            match scene {
                Scene::A8a => guards.push(guard(&mut w, post(1), 0.5 + r.j(0.5), -3.5, true)),
                // (on its rounds on the far side of the village: 40 blocks from the skeleton, out of its own detection)
                Scene::A8b => guards.push(guard(&mut w, post(1), 0.5 + r.j(0.5), 26.5, true)),
                _ => {}
            }
            let s = spawn_mon(&mut w, MobKind::Skeleton, 0.5, 65.0, -13.5, Aim::Raider);
            mons.push(s);
            holds.push((s, 0.5, 65.0, -13.5));
        }
        Scene::A9 => {
            let g = guard(&mut w, post(0), 0.5, 0.5, false);
            guards.push(g);
            let a = spawn_mon(&mut w, MobKind::Zombie, 9.5 + r.j(0.5), 61.0, 0.5 + r.j(0.5), Aim::Raider);
            let b = spawn_mon(&mut w, MobKind::Zombie, -2.0 + r.j(0.3), 61.0, 0.5 + r.j(0.3), Aim::Raider);
            mons.extend([a, b]);
            set_target(&mut w, g, a);
        }
        Scene::A10 => {
            house(&mut w);
            for i in 0..6 {
                guards.push(guard(&mut w, post(i), 11.5 + f64::from(i as i32 % 2) * 2.0, -4.5 + 3.0 * f64::from(i as i32 / 2), false));
            }
            mons.push(spawn_mon(&mut w, MobKind::Zombie, 23.5 + r.j(1.0), 61.0, 0.5 + r.j(1.5), Aim::Vanilla));
        }
        Scene::A11 => {
            for i in 0..4 {
                let a = i as f64 * std::f64::consts::FRAC_PI_2;
                guards.push(guard(&mut w, post(i), a.cos() * 8.0 + 0.5, a.sin() * 8.0 + 0.5, i == 1));
            }
            folk = folk_row(&mut w, 4, -1.5, -3.5);
            let wave = [MobKind::Zombie, MobKind::Zombie, MobKind::Skeleton, MobKind::Spider, MobKind::Spider, MobKind::Witch];
            for (k, kind) in wave.into_iter().enumerate() {
                mons.push(spawn_mon(&mut w, kind, 24.5 + f64::from(k as i32 % 2) * 2.0 + r.j(0.5), 61.0, -5.5 + 2.0 * k as f64 + r.j(0.5), Aim::Siege));
            }
        }
    }
    Built { w, guards, folk, mons, holds }
}

/// The numbers of one run (one scene, one seed).
#[derive(Clone, Debug, Default)]
pub(super) struct Run {
    pub mons: usize,
    pub kills: usize,
    /// The tick the last monster died (or blew up), else the limit.
    pub clear: i64,
    pub cleared: bool,
    /// The tick the last monster other than a creeper died (the limit if one lived; 0 with none): a creeper no guard may sword does not hold it up.
    pub kill_time: i64,
    pub folk_dead: usize,
    pub guards_dead: usize,
    /// Health the guards lost.
    pub dmg_taken: f64,
    /// Hits by guards on monsters: all, and those struck from within reach (3.5 blocks: the sword).
    pub hits: u32,
    pub melee_hits: u32,
    /// Guard-ticks with a monster in contact (`CONTACT`).
    pub contact: u64,
    /// Blocks the guards walked (flat).
    pub path: f64,
    /// Changes of a guard's attack target from one monster to another.
    pub switches: u32,
    /// Guard-ticks with a monster within 16 blocks, none in contact, not moved 0.5 block in 40 ticks, not drawing a bow on a target.
    pub idle: u64,
    /// Guard-ticks with a target within 8 blocks / with the head more than 60 degrees off it.
    pub facing_n: u64,
    pub facing_bad: u64,
    /// Creepers that blew up; guards within the blast radius at those moments.
    pub booms: u32,
    pub in_blast: u32,
    /// Hits on a creeper by a guard with no bow in hand (user decision D1: never the sword); guard-ticks a guard without a kit has a creeper as its target.
    pub sword_on_creeper: u32,
    pub creeper_sword_target: u64,
    /// Ticks a monster within 6 blocks of a villager has no guard within 8 blocks of it.
    pub uncovered: u64,
    /// Monsters never seen with a villager or a guard as their target before their first hurt (P19-V4).
    pub passive: usize,
    /// Ticks with two or more guards in the door cell of the house (item 19).
    pub door_jam: u64,
    /// Guards that ever carried the archer flag (a fletcher kit in their post's store).
    pub archers_flagged: usize,
    pub trace: String,
    pub sched_fighting: u32,
}

fn raw(w: &World, id: u64) -> Option<&PathMob> {
    match w.entity_map.get(&id) {
        Some(Entity::PathMob(m)) => Some(m),
        _ => None,
    }
}

fn live(w: &World, id: u64) -> Option<&PathMob> {
    raw(w, id).filter(|m| !m.base.removed && m.living.health > 0.0)
}

fn flat_d(a: &PathMob, b: &PathMob) -> f64 {
    (a.base.x - b.base.x).hypot(a.base.z - b.base.z)
}

pub(super) fn bench(scene: Scene, seed: u64) -> Run {
    let Built { mut w, guards, folk, mons, holds } = build(scene, seed);
    super::combat::ab::LOG.with(|l| l.borrow_mut().clear());
    let limit = scene.limit();
    let guard_set: HashSet<u64> = guards.iter().copied().collect();
    let people: HashSet<u64> = guards.iter().chain(folk.iter()).copied().collect();
    let mut out = Run { mons: mons.len(), clear: limit, kill_time: limit, ..Default::default() };
    let mut hp: HashMap<u64, f32> = HashMap::new();
    let mut last_pos: HashMap<u64, (f64, f64, f64)> = HashMap::new();
    let mut hist: HashMap<u64, std::collections::VecDeque<(f64, f64)>> = HashMap::new();
    let mut last_target: HashMap<u64, u64> = HashMap::new();
    let mut gone: HashSet<u64> = HashSet::new();
    let mut aimed: HashSet<u64> = HashSet::new();
    let mut hurt_first: HashSet<u64> = HashSet::new();
    let mut flagged: HashSet<u64> = HashSet::new();
    let creepers: HashSet<u64> = mons.iter().copied().filter(|&i| raw(&w, i).is_some_and(|m| m.kind == MobKind::Creeper)).collect();
    let mut trace = vec![];
    let mut sw_trace: Vec<String> = vec![];
    for &id in guards.iter().chain(folk.iter()).chain(mons.iter()) {
        if let Some(m) = live(&w, id) {
            hp.insert(id, m.living.health);
            last_pos.insert(id, (m.base.x, m.base.y, m.base.z));
        }
    }
    for t in 0..limit {
        for &(id, x, y, z) in &holds {
            if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
                if !m.base.removed && m.living.health > 0.0 {
                    World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, 0.0, 0.0);
                    (m.base.velocity_x, m.base.velocity_y, m.base.velocity_z) = (0.0, 0.0, 0.0);
                }
            }
        }
        run(&mut w, NIGHT + t, 1);
        // the monsters: deaths, blasts, hits
        for &id in &mons {
            if gone.contains(&id) {
                continue;
            }
            let m = raw(&w, id);
            if let Some(m) = m.filter(|m| !m.base.removed && m.living.health > 0.0) {
                // (a spider of the old AI aims through its walk target: vox-guard-fight-3)
                if m.mob.attack_target.or(m.mob.walk_target).is_some_and(|x| people.contains(&x)) && !hurt_first.contains(&id) {
                    aimed.insert(id);
                }
            }
            let before = hp.get(&id).copied().unwrap_or(0.0);
            let now = m.map_or(before, |m| m.living.health);
            if now < before {
                hurt_first.insert(id);
                if let Some(by) = m.and_then(|m| m.living.attacker).filter(|b| guard_set.contains(b)) {
                    out.hits += 1;
                    if sw_trace.len() < 24 && std::env::var("FIGHT_HIT").is_ok() {
                        sw_trace.push(format!("hit t{t} g{by} m{id} -{:.0}", before - now));
                    }
                    let gm = live(&w, by);
                    let near = gm.zip(m).is_some_and(|(g, o)| flat_d(g, o) <= CONTACT);
                    if near {
                        out.melee_hits += 1;
                    }
                    let bow = gm.is_some_and(|g| g.living.equipment[0].as_ref().is_some_and(|s| s.id == BOW));
                    if m.is_some_and(|o| o.kind == MobKind::Creeper) && !bow {
                        out.sword_on_creeper += 1;
                    }
                }
            }
            hp.insert(id, now);
            if let Some(m) = m.filter(|m| !m.base.removed && m.living.health > 0.0) {
                last_pos.insert(id, (m.base.x, m.base.y, m.base.z));
                continue;
            }
            gone.insert(id);
            // (a creeper gone with health left blew up; anything else gone died)
            if creepers.contains(&id) && m.is_none_or(|m| m.living.health > 0.0) {
                out.booms += 1;
                let p = last_pos[&id];
                out.in_blast += guards.iter().filter(|g| last_pos.get(g).is_some_and(|q| ((q.0 - p.0).powi(2) + (q.1 - p.1).powi(2) + (q.2 - p.2).powi(2)).sqrt() <= BLAST_R)).count() as u32;
            } else {
                out.kills += 1;
            }
        }
        let live_mons: Vec<&PathMob> = mons.iter().filter_map(|&i| live(&w, i)).collect();
        if out.kill_time == limit && live_mons.iter().all(|m| m.kind == MobKind::Creeper) {
            out.kill_time = t;
        }
        // the guards
        let mut in_door = 0;
        for &g in &guards {
            let Some(m) = live(&w, g) else { continue };
            let pos = (m.base.x, m.base.y, m.base.z);
            let h = hp.get(&g).copied().unwrap_or(m.living.health);
            if m.living.health < h {
                out.dmg_taken += f64::from(h - m.living.health);
                if sw_trace.len() < 24 && std::env::var("FIGHT_HIT").is_ok() {
                    let near: Vec<String> = live_mons.iter().map(|o| format!("{:.1}", flat_d(m, o))).collect();
                    let it = w.vox.as_ref().and_then(|v| v.rt.tactics.fights.get(&g)).map(|f| f.intent);
                    sw_trace.push(format!("hurt t{t} g{g} -{:.0} d[{}] {it:?}", h - m.living.health, near.join(",")));
                }
            }
            hp.insert(g, m.living.health);
            if let Some(p) = last_pos.insert(g, pos) {
                out.path += (pos.0 - p.0).hypot(pos.2 - p.2);
            }
            let v = m.vil.vox.as_deref();
            let archer = v.is_some_and(|v| v.flags & flag::ARCHER != 0);
            if archer {
                flagged.insert(g);
            }
            if scene == Scene::A10 && pos.0.floor() as i32 == 19 && pos.2.floor() as i32 == 0 {
                in_door += 1;
            }
            let tgt = m.mob.attack_target.and_then(|x| live(&w, x).map(|o| (x, o)));
            if let Some((tid, o)) = tgt {
                if mons.contains(&tid) {
                    if m.goals.active.iter().any(|&i| matches!(m.goals.goals[i].1, crate::entity::Goal::VoxSchedule { .. })) {
                        out.sched_fighting += 1;
                    }
                    if let Some(prev) = last_target.insert(g, tid) {
                        if prev != tid && live(&w, prev).is_some() {
                            out.switches += 1;
                            if sw_trace.len() < 24 {
                                let dp = live(&w, prev).map_or(-1.0, |p| flat_d(m, p));
                                sw_trace.push(format!("sw t{t} g{g} {prev}({dp:.1})->{tid}({:.1}) hp{:.0}", flat_d(m, o), m.living.health));
                            }
                        }
                    }
                    if o.kind == MobKind::Creeper && !archer {
                        out.creeper_sword_target += 1;
                    }
                    let (dx, dz) = (o.base.x - m.base.x, o.base.z - m.base.z);
                    if dx * dx + dz * dz < 64.0 {
                        out.facing_n += 1;
                        let want = (dz.atan2(dx).to_degrees() - 90.0) as f32;
                        if crate::math_helper::wrap_degrees_f(m.living.head_yaw - want).abs() > 60.0 {
                            out.facing_bad += 1;
                            if sw_trace.len() < 24 && std::env::var("FIGHT_FAC").is_ok() {
                                let it = w.vox.as_ref().and_then(|v| v.rt.tactics.fights.get(&g)).map(|f| f.intent);
                                sw_trace.push(format!("fac t{t} g{g} d{:.1} hy{:.0} by{:.0} want{want:.0} {it:?}", (dx * dx + dz * dz).sqrt(), m.living.head_yaw, m.living.body_yaw));
                            }
                        }
                    }
                }
            }
            let contact = live_mons.iter().any(|o| flat_d(m, o) <= CONTACT && (o.base.y - m.base.y).abs() < 2.5);
            if contact {
                out.contact += 1;
            }
            let hq = hist.entry(g).or_default();
            hq.push_back((pos.0, pos.2));
            if hq.len() > 41 {
                hq.pop_front();
            }
            let still = hq.len() == 41 && (pos.0 - hq[0].0).hypot(pos.2 - hq[0].1) <= 0.5;
            // (VOX-FIGHT-POLISH3: a guard idles when it could act and does not. Not counted: a guard in the air (A4: the blow that met a killing one throws the
            // guard up for 9 ticks, no path search finds a way off the ground, nothing to decide) and a swordsman with only creepers about (user rule: no sword
            // on a creeper; A7: the shaken guard stands at its spot while the archer shoots the creeper 12-14 blocks off))
            let near = m.base.on_ground && live_mons.iter().any(|o| flat_d(m, o) <= 16.0 && (o.base.y - m.base.y).abs() < 8.0 && (archer || o.kind != MobKind::Creeper));
            let drawing = tgt.is_some() && m.living.equipment[0].as_ref().is_some_and(|s| s.id == BOW);
            if still && near && !contact && !drawing {
                out.idle += 1;
                if std::env::var("FIGHT_IDLE").is_ok() && sw_trace.len() < 60 {
                    let it = w.vox.as_ref().and_then(|v| v.rt.tactics.fights.get(&g)).map(|f| f.intent);
                    let nd = live_mons.iter().map(|o| flat_d(m, o)).fold(f64::MAX, f64::min);
                    let td = tgt.map(|(_, o)| flat_d(m, o));
                    let gl: Vec<String> = m.goals.active.iter().map(|&i| format!("{:?}", m.goals.goals[i].1).chars().take(60).collect()).collect();
                    let f = w.vox.as_ref().and_then(|v| v.rt.tactics.fights.get(&g)).map(|f| (f.back, f.shake, f.seen));
                    sw_trace.push(format!("IDLE t{t} g{g} tg{:?} td{td:?} nd{nd:.1} {it:?} path{} gr{} f{f:?} goals{gl:?}", m.mob.attack_target, m.nav.path.is_some(), m.base.on_ground));
                } else if sw_trace.len() < 24 && out.idle % 20 == 1 {
                    sw_trace.push(format!("idle t{t} g{g} {:.0},{:.0} tg{:?}", pos.0, pos.2, m.mob.attack_target));
                }
            }
        }
        if in_door >= 2 {
            out.door_jam += 1;
            if sw_trace.len() < 24 {
                sw_trace.push(format!("jam t{t}"));
            }
        }
        // the villagers' cover
        let lg: Vec<&PathMob> = guards.iter().filter_map(|&g| live(&w, g)).collect();
        let lf: Vec<&PathMob> = folk.iter().filter_map(|&f| live(&w, f)).collect();
        if live_mons.iter().any(|o| lf.iter().any(|f| flat_d(f, o) <= 6.0) && !lg.iter().any(|g| flat_d(g, o) <= 8.0)) {
            out.uncovered += 1;
        }
        // (VOX-FIGHT-RB23B: `FIGHT_SCENE_AT=<tick>`: the scene line of the screenshot tool, `tools/scripts/voxcombat_shots.py` `--siege`, at that tick)
        if std::env::var("FIGHT_SCENE_AT").ok().and_then(|v| v.parse::<i64>().ok()) == Some(t) {
            let all: Vec<u64> = guards.iter().chain(folk.iter()).chain(mons.iter()).copied().collect();
            trace.insert(0, format!("SCENE t{t} {}", super::combat_tests::scene_dump(&w, &all)));
        }
        if t == 4 || t == 12 || t == 32 {
            let v = w.vox.as_ref().unwrap();
            let bs: Vec<String> = v.rt.combat.boards.iter().map(|b| format!("rec{} g{:?} a{:?} t{:?}", b.rec, b.guards.iter().map(|g| (g.id, g.target, g.range as i32)).collect::<Vec<_>>(), b.assign, b.threats.iter().map(|x| (x.id, x.vill_d.min(999.0) as i32, x.leash_out as i32)).collect::<Vec<_>>())).collect();
            trace.push(format!("t{t} boards[{}] patrol{:?}", bs.join(" "), v.rt.assign));
        }
        // (`FIGHT_EVERY=<ticks>`: the trace's step, default 100)
        let every: i64 = std::env::var("FIGHT_EVERY").ok().and_then(|v| v.parse().ok()).unwrap_or(100);
        // (`FIGHT_FROM=<tick>`: the trace starts there)
        let from: i64 = std::env::var("FIGHT_FROM").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
        if t >= from && t % every == 0 && trace.len() < 60 {
            let gs: Vec<String> = guards
                .iter()
                .map(|&g| match live(&w, g) {
                    Some(m) if std::env::var("FIGHT_FINE").is_ok() => format!("{:.1},{:.1}{}{}", m.base.x, m.base.z, m.mob.attack_target.map_or(String::new(), |x| format!("*{x}")), if w.vox.as_ref().is_some_and(|v| v.rt.combat.doors.values().any(|d| d.0 == g)) { "D" } else { "" }),
                    Some(m) => format!("{:.0},{:.0}h{:.0}{}", m.base.x, m.base.z, m.living.health, m.mob.attack_target.map_or(String::new(), |x| format!("*{x}"))),
                    None => "dead".into(),
                })
                .collect();
            let c = &w.vox.as_ref().unwrap().rt;
            let ms: Vec<String> = live_mons.iter().map(|o| format!("{:.0},{:.0}{}", o.base.x, o.base.z, o.mob.attack_target.map_or(String::new(), |x| format!(">{x}")))).collect();
            trace.push(format!("t{t} m{} g[{}] M[{}] s{} u{} cv{}", live_mons.len(), gs.join(" "), ms.join(" "), c.combat.searches, c.combat.unreach.len(), c.vantage.cover_taken));
        }
        if live_mons.is_empty() {
            out.clear = t;
            out.cleared = true;
            break;
        }
    }
    // (only the siege's mobs are meant to go for the village by themselves: a vanilla creeper or zombie in the other scenes has nobody to hunt)
    out.passive = if scene == Scene::A11 { mons.iter().filter(|m| !aimed.contains(m)).count() } else { 0 };
    out.folk_dead = folk.iter().filter(|&&f| live(&w, f).is_none()).count();
    out.guards_dead = guards.iter().filter(|&&g| live(&w, g).is_none()).count();
    out.archers_flagged = flagged.len();
    trace.extend(sw_trace);
    super::combat::ab::LOG.with(|l| trace.extend(l.borrow_mut().drain(..)));
    out.trace = trace.join(" | ");
    out
}

/// The sums over the seeds.
#[derive(Clone, Debug, Default)]
pub(super) struct Agg {
    pub runs: Vec<Run>,
}

#[derive(Clone, Copy, Debug)]
enum M {
    /// Monsters killed (by anyone), out of all the seeds' monsters.
    Kills,
    /// Seeds in which every monster was dealt with (killed or blown).
    Cleared,
    /// Mean ticks to clear (the limit for a seed that did not).
    Clear,
    /// Mean ticks until every monster but the creepers is dead.
    KillTime,
    FolkDead,
    GuardsDead,
    DmgPerKill,
    /// Sword hits per 20 contact ticks, percent.
    Uptime,
    PathPerKill,
    Switches,
    Idle,
    FacingPct,
    InBlast,
    Booms,
    SwordOnCreeper,
    CreeperSwordTarget,
    Uncovered,
    Passive,
    DoorJam,
    /// Guard-ticks with a monster as target while the schedule goal ran (VOX-FIGHT-RB1: the fight record owns a fighting guard, always 0).
    Sched,
}

impl Agg {
    fn sum<T: Into<f64>>(&self, f: impl Fn(&Run) -> T) -> f64 {
        self.runs.iter().map(|r| f(r).into()).sum()
    }

    fn get(&self, m: M) -> f64 {
        let kills = self.sum(|r| r.kills as f64);
        match m {
            M::Kills => kills,
            M::Cleared => self.sum(|r| f64::from(u8::from(r.cleared))),
            M::Clear => self.sum(|r| r.clear as f64) / self.runs.len().max(1) as f64,
            M::KillTime => self.sum(|r| r.kill_time as f64) / self.runs.len().max(1) as f64,
            M::FolkDead => self.sum(|r| r.folk_dead as f64),
            M::GuardsDead => self.sum(|r| r.guards_dead as f64),
            M::DmgPerKill => self.sum(|r| r.dmg_taken) / kills.max(1.0),
            M::Uptime => 100.0 * 20.0 * self.sum(|r| r.melee_hits) / self.sum(|r| r.contact as f64).max(1.0),
            M::PathPerKill => self.sum(|r| r.path) / kills.max(1.0),
            M::Switches => self.sum(|r| r.switches),
            M::Idle => self.sum(|r| r.idle as f64),
            M::FacingPct => 100.0 * self.sum(|r| r.facing_bad as f64) / self.sum(|r| r.facing_n as f64).max(1.0),
            M::InBlast => self.sum(|r| r.in_blast),
            M::Booms => self.sum(|r| r.booms),
            M::SwordOnCreeper => self.sum(|r| r.sword_on_creeper),
            M::CreeperSwordTarget => self.sum(|r| r.creeper_sword_target as f64),
            M::Uncovered => self.sum(|r| r.uncovered as f64),
            M::Passive => self.sum(|r| r.passive as f64),
            M::DoorJam => self.sum(|r| r.door_jam as f64),
            M::Sched => self.sum(|r| r.sched_fighting as f64),
        }
    }
}

const SEEDS: [u64; 5] = [1, 2, 3, 4, 5];

fn agg(scene: Scene) -> Agg {
    Agg { runs: SEEDS.iter().map(|&s| bench(scene, s)).collect() }
}

/// One row of the table.
fn row(scene: Scene, a: &Agg) -> String {
    let mons: usize = a.runs.iter().map(|r| r.mons).sum();
    format!(
        "{:<4} {:<28} {:>2}/{:<2} {}/5 {:>5.0} {:>5.0} {:>2} {:>2} {:>5.1} {:>4.0} {:>6.1} {:>3.0} {:>5.0} {:>4.0} {:>2}/{:<2} {:>3.0} {:>4.0} {:>5.0} {:>2.0} {:>4.0} {:>3.0} {}",
        scene.name(),
        scene.what(),
        a.get(M::Kills),
        mons,
        a.get(M::Cleared),
        a.get(M::Clear),
        a.get(M::KillTime),
        a.get(M::FolkDead),
        a.get(M::GuardsDead),
        a.get(M::DmgPerKill),
        a.get(M::Uptime),
        a.get(M::PathPerKill),
        a.get(M::Switches),
        a.get(M::Idle),
        a.get(M::FacingPct),
        a.get(M::InBlast),
        a.get(M::Booms),
        a.get(M::SwordOnCreeper),
        a.get(M::CreeperSwordTarget),
        a.get(M::Uncovered),
        a.get(M::Passive),
        a.get(M::DoorJam),
        a.get(M::Sched),
        scene.known_bad()
    )
}

const HEADER: &str = "scn  what                         kills clr clear  kill vd gd dmg/k up% path/k sw  idle fac% blast  swC swCt uncov pas jam sch known-bad";

/// A band: the metric may not get worse than `limit` (`Hi`: at most, `Lo`: at least).
#[derive(Clone, Copy)]
enum B {
    Hi(M, f64),
    Lo(M, f64),
}

/// The bands of a scene: the baseline of 2026-11-22 (vox-guard-tactics + main b2b1a9dc9) with room on the worse side (COMBAT-BENCH.md). The user's
/// decisions are bands of their own: no sword on a creeper (D1, 2026-11-21) is 0 everywhere.
fn bands(scene: Scene) -> Vec<B> {
    // (VOX-FIGHT-RB1: the schedule goal never runs for a guard with a target, in every scene)
    let mut b = vec![B::Hi(M::SwordOnCreeper, 0.0), B::Hi(M::CreeperSwordTarget, 0.0), B::Hi(M::Sched, 0.0)];
    // (known-bad scenes: the band holds today's bad number; the goal of the rebuild is in COMBAT-BENCH.md)
    let extra: Vec<B> = match scene {
        Scene::A1 => vec![B::Lo(M::Kills, 5.0), B::Hi(M::Clear, 95.0), B::Hi(M::GuardsDead, 0.0), B::Hi(M::DmgPerKill, 5.5), B::Hi(M::Switches, 1.0), B::Hi(M::Idle, 20.0), B::Hi(M::FacingPct, 10.0)],
        Scene::A2 => vec![B::Lo(M::Kills, 8.0), B::Hi(M::GuardsDead, 5.0), B::Hi(M::DmgPerKill, 16.0), B::Lo(M::Uptime, 40.0), B::Hi(M::Switches, 12.0), B::Hi(M::FacingPct, 16.0)],
        Scene::A3 => vec![
            B::Lo(M::Kills, 38.0),
            B::Lo(M::Cleared, 5.0),
            B::Hi(M::Clear, 250.0),
            B::Hi(M::FolkDead, 0.0),
            B::Hi(M::GuardsDead, 0.0),
            B::Hi(M::DmgPerKill, 9.0),
            B::Lo(M::Uptime, 50.0),
            B::Hi(M::Switches, 6.0),
            B::Hi(M::Idle, 30.0),
        ],
        Scene::A4 => vec![B::Lo(M::Kills, 30.0), B::Lo(M::Cleared, 5.0), B::Hi(M::Clear, 290.0), B::Hi(M::FolkDead, 0.0), B::Hi(M::GuardsDead, 0.0), B::Hi(M::Uncovered, 160.0), B::Hi(M::Switches, 6.0), B::Hi(M::Idle, 25.0)],
        // (VOX-FIGHT-POLISH2: dmg/k 6.0 -> 4.3, a creeper is no crowd for the receive)
        Scene::A5 => vec![B::Lo(M::Kills, 5.0), B::Hi(M::KillTime, 90.0), B::Hi(M::DmgPerKill, 5.5), B::Hi(M::PathPerKill, 25.0), B::Hi(M::FacingPct, 10.0), B::Hi(M::GuardsDead, 0.0), B::Hi(M::Booms, 0.0), B::Hi(M::Idle, 10.0)],
        // (user decision 2026-11-23: on a lit fuse every guard steps out: nobody in the blast)
        Scene::A6 => vec![B::Hi(M::GuardsDead, 0.0), B::Hi(M::InBlast, 0.0), B::Hi(M::Booms, 0.0), B::Hi(M::PathPerKill, 1000.0), B::Hi(M::Idle, 10.0)],
        Scene::A7 => vec![B::Lo(M::Kills, 5.0), B::Hi(M::Clear, 240.0), B::Hi(M::Booms, 0.0), B::Hi(M::InBlast, 0.0), B::Hi(M::GuardsDead, 0.0), B::Hi(M::FacingPct, 3.0), B::Hi(M::Idle, 10.0)],
        // (VOX-FIGHT-POLISH2: the swordsman holds out of the skeleton's range also with a bow guard on the board: A8a idle 746 -> 15, A8b 2005 -> 0)
        Scene::A8a => vec![B::Lo(M::Kills, 5.0), B::Hi(M::Clear, 400.0), B::Hi(M::GuardsDead, 0.0), B::Hi(M::DmgPerKill, 2.0), B::Hi(M::Idle, 100.0)],
        Scene::A8b => vec![B::Lo(M::Kills, 5.0), B::Hi(M::Clear, 760.0), B::Hi(M::GuardsDead, 0.0), B::Hi(M::Idle, 100.0)],
        Scene::A8c => vec![B::Hi(M::GuardsDead, 0.0), B::Hi(M::Idle, 100.0)],
        Scene::A9 => vec![B::Lo(M::Kills, 10.0), B::Hi(M::Clear, 165.0), B::Hi(M::GuardsDead, 0.0), B::Hi(M::DmgPerKill, 8.0), B::Hi(M::Switches, 8.0), B::Hi(M::FacingPct, 16.0)],
        Scene::A10 => vec![B::Lo(M::Kills, 5.0), B::Hi(M::Clear, 90.0), B::Hi(M::GuardsDead, 0.0), B::Hi(M::DoorJam, 0.0), B::Hi(M::Idle, 30.0)],
        Scene::A11 => vec![B::Lo(M::Kills, 28.0), B::Lo(M::Cleared, 5.0), B::Hi(M::Clear, 260.0), B::Hi(M::FolkDead, 0.0), B::Hi(M::GuardsDead, 0.0), B::Hi(M::Passive, 2.0), B::Hi(M::Switches, 10.0)],
    };
    b.extend(extra);
    b
}

fn check(scene: Scene, a: &Agg) {
    let mut bad = vec![];
    for band in bands(scene) {
        match band {
            B::Hi(m, lim) if a.get(m) > lim => bad.push(format!("{m:?} {:.1} > {lim}", a.get(m))),
            B::Lo(m, lim) if a.get(m) < lim => bad.push(format!("{m:?} {:.1} < {lim}", a.get(m))),
            _ => {}
        }
    }
    assert!(bad.is_empty(), "{scene:?} ({}) got worse than its band: {}\n{HEADER}\n{}\nseed 1: {}", scene.what(), bad.join(", "), row(scene, a), a.runs[0].trace);
}

fn scene_test(scene: Scene) {
    let a = agg(scene);
    check(scene, &a);
}

#[test]
fn voxfight_a1_one_guard_one_zombie() {
    scene_test(Scene::A1);
}

#[test]
fn voxfight_a2_one_guard_a_crowd_of_five() {
    scene_test(Scene::A2);
}

#[test]
fn voxfight_a3_four_guards_eight_zombies_from_one_side() {
    scene_test(Scene::A3);
}

#[test]
fn voxfight_a4_zombies_on_two_sides_villagers_on_the_far_one() {
    scene_test(Scene::A4);
}

#[test]
fn voxfight_a5_a_zombie_with_an_idle_creeper_near() {
    scene_test(Scene::A5);
}

#[test]
fn voxfight_a6_a_creeper_hunting_a_guard_with_no_archer() {
    scene_test(Scene::A6);
}

#[test]
fn voxfight_a7_a_creeper_hunting_a_guard_with_an_archer() {
    let a = agg(Scene::A7);
    // (user decision: any guard with a fletcher-supplied bow counts as an archer)
    assert!(a.runs.iter().all(|r| r.archers_flagged >= 1), "the guard with the kit in its post's store is an archer");
    check(Scene::A7, &a);
}

#[test]
fn voxfight_a8a_a_ledge_skeleton_with_an_archer_near() {
    let a = agg(Scene::A8a);
    assert!(a.runs.iter().all(|r| r.archers_flagged >= 1), "the guard with the kit in its post's store is an archer");
    check(Scene::A8a, &a);
}

#[test]
fn voxfight_a8b_a_ledge_skeleton_with_the_archer_away() {
    scene_test(Scene::A8b);
}

#[test]
fn voxfight_a8c_a_ledge_skeleton_with_no_archer() {
    scene_test(Scene::A8c);
}

#[test]
fn voxfight_a9_a_guard_hit_from_behind() {
    scene_test(Scene::A9);
}

#[test]
fn voxfight_a10_six_guards_one_door_a_zombie_inside() {
    scene_test(Scene::A10);
}

#[test]
fn voxfight_a11_a_siege_wave_with_spiders_and_a_witch() {
    scene_test(Scene::A11);
}

/// The same scene and seed twice: the same numbers (the bench is worth nothing otherwise).
#[test]
fn voxfight_bench_is_deterministic() {
    let (a, b) = (bench(Scene::A2, 3), bench(Scene::A2, 3));
    assert_eq!(format!("{a:?}"), format!("{b:?}"));
}

/// A scene's row and its rows with parts off (mask, numbers).
type AbRow = (Scene, Agg, Vec<(u32, Agg)>);

/// The whole table (`FIGHT_BENCH=1`; `=2` adds a trace per scene): every scene on its own thread.
#[test]
fn voxfight_bench_table() {
    let Ok(rep) = std::env::var("FIGHT_BENCH") else { return };
    let seed: usize = std::env::var("FIGHT_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    // (VOX-FIGHT-RB23: `FIGHT_AB=<mask>` adds each scene again with the parts of `combat::ab` in the mask off, on the same thread)
    // (a comma list: one more row per mask)
    let masks: Vec<u32> = std::env::var("FIGHT_AB").map(|v| v.split(',').filter_map(|m| m.trim().parse().ok()).collect()).unwrap_or_default();
    let rows: Vec<AbRow> = std::thread::scope(|s| {
        // (`FIGHT_SCENES=A2,A4`: only those)
        let only: Option<Vec<String>> = std::env::var("FIGHT_SCENES").ok().map(|v| v.split(',').map(|x| x.trim().to_string()).collect());
        let hs: Vec<_> = Scene::ALL
            .iter()
            .filter(|sc| only.as_ref().is_none_or(|o| o.contains(&sc.name())))
            .map(|&sc| {
                let masks = masks.clone();
                s.spawn(move || {
                    let a = agg(sc);
                    let b: Vec<(u32, Agg)> = masks
                        .iter()
                        .map(|&mask| {
                            super::combat::ab::OFF.with(|o| o.set(mask));
                            let b = agg(sc);
                            super::combat::ab::OFF.with(|o| o.set(0));
                            (mask, b)
                        })
                        .collect();
                    (sc, a, b)
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().expect("a scene")).collect()
    });
    let mut lines = vec![HEADER.to_string()];
    for (sc, a, b) in &rows {
        lines.push(row(*sc, a));
        for (mask, b) in b {
            lines.push(format!("{} (off {mask})", row(*sc, b)));
        }
    }
    if rep == "3" {
        // (per seed: clear, damage, switches, idle, jam, uncovered, kills)
        let ps = |a: &Agg| a.runs.iter().map(|r| format!("{}/{:.0}/{}/{}/{}/{}/{}", r.clear, r.dmg_taken, r.switches, r.idle, r.door_jam, r.uncovered, r.kills)).collect::<Vec<_>>().join(" ");
        for (sc, a, b) in &rows {
            lines.push(format!("{sc:?} seeds: {}", ps(a)));
            for (mask, b) in b {
                lines.push(format!("{sc:?} (off {mask}) seeds: {}", ps(b)));
            }
        }
    }
    if rep == "2" {
        for (sc, a, b) in &rows {
            let r = &a.runs[seed.saturating_sub(1).min(4)];
            lines.push(format!("{sc:?} seed {seed}: {}", r.trace.chars().take(6000).collect::<String>()));
            // (the rows with parts off: their trace too)
            for (mask, b) in b {
                let r = &b.runs[seed.saturating_sub(1).min(4)];
                lines.push(format!("{sc:?} (off {mask}) seed {seed}: {}", r.trace.chars().take(6000).collect::<String>()));
            }
        }
    }
    panic!("FIGHT BENCH\n{}", lines.join("\n"));
}
