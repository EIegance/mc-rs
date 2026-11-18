//! VOX village threats, the world side. Rules: `vox_ext/threat/` (pure). Design: `docs/extensions/villagers/THREATS.md`.
//!
//! Status: written on `vox-threats`, NOT compiled, NOT run (code-only job; a builder compiles it).
//!
//! No settings: threats are part of the villager overhaul's village life (`parts.village_life`). With the overhaul off no function here is
//! reached (every hook is behind `self.vox` and the switch), so vanilla draws no Random more or less. Nothing here draws a Random: every choice
//! is a hash of (seed, village, day) or an order (entity ids, positions).
//!
//! The hooks in shared files, each marked `VOX-THREATS hook`:
//!  1. `village_data.rs` dawn slots: `vox_threat_dawn`; 1b. the village pass: the dawn of a village with no villager loaded.
//!  2. `village_data.rs` `vox_tick`: every 20th tick `vox_threat_tick`.
//!  3. `mobs.rs` `living_take_damage_from`: 3a the sapper blast's half damage on villagers (`vox_threat_blast_scale`), 3 a threat mob's lethal blow
//!     beyond the loss cap leaves 1 HP (`vox_threat_spare`); 3b `golems.rs` `villager_die_hook`: the loss count (`vox_threat_died`).
//!  4. `mobs.rs` creeper fuse: a sapper's blast is `vox_sapper_blast_by` instead of `explode_ext` (any other creeper: vanilla).
//!  5. `zombies.rs` `break_door_tick`: a siege zombie breaks the door on every difficulty, through the ledger (`vox_threat_break_door`).
//!  6. `events.rs` `vox_alarm_look`: the automatic ring and its "nearest awake adult" ringer are gone; 6b `bell.rs` `bell_ring`: the player's ring.
//!  7. `schedule.rs` `vox_override_pick`: the Consul's run to the bell, a villager's flight from a threat it sees (`vox_threat_pick`); 7b
//!     `events.rs` `vox_event_tick`: the Consul at the rope; 7c `guards.rs` `vox_guard_pick`: the watch's look and the fetching guard.
//!  8. `schedule.rs` the mason's work pick (`vox_threat_repair_pick`) and 8b the `PHASE_REPAIR` goal tick; `rules.rs`: its class.
//!  9. (no chunk-load hook: the 20-tick step applies off-screen results and credited repairs once the centre chunk is loaded)
//! 10. `poi.rs` `vox_poi_hook_slow` (every block write): a block written into a ledger cell (`vox_threat_block_changed`).
//!
//! Client: nothing new. A ramping zombie holds dirt (its vanilla held item, synced by the vanilla equipment packet); a sapper looks like a creeper
//! and hisses longer (its own fuse time). No text, no GUI.

use super::super::ai::{LookControl, Navigation};
use super::schedule::{dist2, PHASE_EVENT, PHASE_REPAIR, PHASE_SLEEP};
use super::walk::unreach;
use super::*;
use crate::entity::{Goal, GoalSelector, PathMob, TargetSelector};
use crate::vox_ext::threat::{self as th, aware, damage, Act, Entry, Kind};
use crate::vox_ext::types::{act, flag};
use std::collections::{HashMap, HashSet};

// VOX-SIEGE: the siege's logistics (`threat/siege.rs`: the plan, musters, waves, targeting, the siege works)
pub mod siege;

/// Times of day: the siege musters at dusk (the tell: the horde gathers at the tree line), strikes after dark and is over by dawn; the wolves pace
/// at the fields in the morning and strike at midday.
const SIEGE_MUSTER_TOD: i64 = 13_000;
const SIEGE_STRIKE_TOD: i64 = 14_000;
const SIEGE_END_TOD: i64 = 23_000;
const WOLVES_TELL_TOD: i64 = 4_000;
const WOLVES_STRIKE_TOD: i64 = 6_000;
const WOLVES_END_TOD: i64 = 11_000;
/// The muster point: this far outside the village's radius (first try), else nearer.
const MUSTER_FAR: (i32, i32) = (24, 40);
const MUSTER_NEAR: (i32, i32) = (8, 20);
/// The pack's field edge, outside the radius.
const PACK_EDGE: (i32, i32) = (8, 14);
/// Mobs spawned per 20-tick step at most (no burst of path searches).
const SPAWN_PER_STEP: i32 = 4;
/// Where the rest of the horde waits while the sapper walks at the wall (blocks outside the wall), and where archers and witches wait at a gate.
const BREACH_WAIT: i32 = 8;
const SUPPORT_WAIT: i32 = 6;
/// A ramping zombie places one block per this many ticks; a worker counts within this of its cell.
const RAMP_PLACE_TICKS: i64 = 60;
const WORK_REACH: f64 = 2.5;
const RAMP_REACH: f64 = 4.5;
/// Ticks of work for a wooden door (vanilla's break time).
const DOOR_TICKS: i32 = 240;
/// Off-screen results and credited repairs are looked at this often per village.
const PENDING_EVERY: i64 = 200;
/// A Consul position older than this is not used for a fetch.
const CONSUL_STALE: i64 = 400;
/// The bell block (`vb::BELL`) and the beds: a threat never breaks them (the workstations come with `poi::is_poi_id`).
const BED: i32 = 26;

/// The part a threat mob plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Zombie = 0,
    /// A zombie with dirt in the hand, for the ramp.
    Ramper = 1,
    Skeleton = 2,
    Spider = 3,
    Sapper = 4,
    Witch = 5,
    Wolf = 6,
}

impl Role {
    const ALL: [Role; 7] = [Role::Zombie, Role::Ramper, Role::Skeleton, Role::Spider, Role::Sapper, Role::Witch, Role::Wolf];

    fn kind(self) -> MobKind {
        match self {
            Role::Zombie | Role::Ramper => MobKind::Zombie,
            Role::Skeleton => MobKind::Skeleton,
            Role::Spider => MobKind::Spider,
            Role::Sapper => MobKind::Creeper,
            Role::Witch => MobKind::Witch,
            Role::Wolf => MobKind::Wolf,
        }
    }

    fn cost(self) -> i32 {
        match self {
            Role::Zombie | Role::Ramper => th::COST_ZOMBIE,
            Role::Skeleton => th::COST_SKELETON,
            Role::Spider => th::COST_SPIDER,
            Role::Sapper => th::COST_CREEPER,
            Role::Witch => th::COST_WITCH,
            Role::Wolf => 1,
        }
    }
}

/// How many of each role the assault plans (indexed by `Role as usize`).
pub fn planned(a: &th::Assault) -> [i32; 7] {
    [(a.zombies - a.rampers).max(0), a.rampers.min(a.zombies), a.skeletons, a.spiders, a.creepers, a.witches, a.wolves]
}

/// The next mob to spawn: the role with the most still to come (ties: the lower role), sappers only once the strike runs (they lead it).
pub fn next_role(a: &th::Assault, spawned: &[i32; 7], strike: bool) -> Option<Role> {
    let plan = planned(a);
    if strike && spawned[Role::Sapper as usize] < plan[Role::Sapper as usize] {
        return Some(Role::Sapper);
    }
    Role::ALL
        .iter()
        .copied()
        .filter(|r| *r != Role::Sapper && spawned[*r as usize] < plan[*r as usize])
        .max_by_key(|r| (plan[*r as usize] - spawned[*r as usize], -(*r as i32)))
}

/// One threat mob (runtime).
#[derive(Clone, Copy, Debug)]
pub struct MobRt {
    pub vid: i32,
    pub role: Role,
    /// It has its vanilla goals back (inside, or a spider, or the pack at the strike); else the threat steers it.
    pub released: bool,
}

/// One of the 16 ring probes of the defence measurement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Probe {
    /// A wall column (2+ high, or a fence, wall or gate) stood between the outside and the centre.
    pub closed: bool,
    /// The first wall cell at foot level (outside ground + 1), its height and thickness, and the outward axis step.
    pub wall: [i32; 3],
    pub height: u8,
    pub thick: u8,
    pub out: (i32, i32),
    /// A fence gate or wooden door in the wall line near the wall cell (lower half), and whether it is a door.
    pub gate: Option<[i32; 3]>,
    pub door: bool,
    /// For an open probe: the cell on the ring at foot level (a gap to walk through).
    pub open_cell: [i32; 3],
}

/// A live threat of a loaded village (runtime; after a reload it is set up again from the record).
#[derive(Clone, Debug, Default)]
pub struct Live {
    pub kind: Kind,
    /// The anchor the watchers look for (the muster point, the pack's place), and the objective inside (the bell, else the centre).
    pub anchor: [i32; 3],
    pub objective: [i32; 3],
    pub entry: Entry,
    pub probe: Probe,
    /// The cell outside the entry where the work is done, the place the rest wait, the cell beyond the entry.
    pub front: [i32; 3],
    pub wait: [i32; 3],
    pub inside: [i32; 3],
    /// The cells to break (gate, door, weak wall; the breach's hole to test) or to fill (the ramp), in order; how many are done; ticks of work on
    /// the current one.
    pub work: Vec<[i32; 3]>,
    pub done: usize,
    pub progress: i32,
    pub opened: bool,
    pub retreat: bool,
    pub struck: bool,
    pub spawned: [i32; 7],
    /// The threat mobs' positions at the last step (the civilians' look; the watchers' anchor in the strike).
    pub positions: Vec<[f64; 3]>,
    /// The pack: the livestock at the strike's start, wolves dead.
    pub herd: Vec<u64>,
    pub dead_wolves: i32,
    /// Sappers that blew.
    pub fired: i32,
}

/// The threats' runtime (`VoxRuntime::threat`, never saved).
#[derive(Clone, Debug, Default)]
pub struct ThreatRt {
    /// Live threats by village id, and the threat mobs by entity id.
    pub live: HashMap<i32, Live>,
    pub mobs: HashMap<u64, MobRt>,
    /// The awareness by village id; the guard on its way to the Consul (guard, the Consul's cell then); the Consul's last pick (id, cell, tick); the
    /// villages whose Consul gave up the bell.
    pub aware: HashMap<i32, aware::Aware>,
    pub fetch: HashMap<i32, (u64, [i32; 3])>,
    pub consul: HashMap<i32, (u64, [i32; 3], i64)>,
    pub consul_hide: HashSet<i32>,
    /// The tick a monster was last seen inside each village (the alarm look), the players' false rings (day, count) and the look-around's end.
    pub seen: HashMap<i32, i64>,
    pub false_rings: HashMap<i32, (i64, u8)>,
    pub look_until: HashMap<i32, i64>,
    /// The masons: claimed cells (mason, until), the day's repairs per mason (day, count), the tick each began work at its cell.
    pub claims: HashMap<[i32; 3], (u64, i64)>,
    pub quota: HashMap<u64, (i64, i32)>,
    pub work_from: HashMap<u64, i64>,
    /// A sapper's blast is being applied (villagers take half).
    pub blast: bool,
    /// Every ledger cell of every village (`None`: rebuild at the next block write).
    pub cells: Option<HashSet<[i32; 3]>>,
    /// The last tick each village's pending results were looked at.
    pub pending_at: HashMap<i32, i64>,
    /// VOX-SIEGE: the live sieges' logistics by village id, and every siege-works cell of every village (`None`: rebuild at the next block write).
    pub siege: HashMap<i32, siege::SiegeRt>,
    pub works_cells: Option<HashSet<[i32; 3]>>,
}

/// A block that stands in a mob's way (a wall).
fn blocking(id: i32) -> bool {
    id > 0 && !damage::junk(id) && !matches!(id, 27 | 28 | 50 | 55 | 63 | 65 | 66 | 68 | 69 | 70 | 72 | 75 | 76 | 77 | 93 | 94 | 131 | 132 | 140 | 143 | 147 | 148 | 157 | 171)
}

/// A block a mob stands in (air, a plant, a torch; not a liquid, not fire).
fn passable(id: i32) -> bool {
    id >= 0 && !blocking(id) && !(8..=11).contains(&id) && id != 51
}

/// Fences, walls and gates: 1.5 high, a wall even when only one block.
fn tall(id: i32) -> bool {
    matches!(id, 85 | 107 | 113 | 139)
}

/// The unit vector of compass side `s` (0 north = -z, clockwise) or of probe `i` of 16.
fn dir_of(sixteenth: u8) -> (f64, f64) {
    let a = f64::from(sixteenth) * std::f64::consts::PI / 8.0;
    (a.sin(), -a.cos())
}

fn axis((fx, fz): (f64, f64)) -> (i32, i32) {
    if fx.abs() >= fz.abs() {
        (if fx >= 0.0 { 1 } else { -1 }, 0)
    } else {
        (0, if fz >= 0.0 { 1 } else { -1 })
    }
}

fn step(c: [i32; 3], o: (i32, i32), k: i32) -> [i32; 3] {
    [c[0] + o.0 * k, c[1], c[2] + o.1 * k]
}

fn d2p(a: [f64; 3], b: [i32; 3]) -> f64 {
    let (dx, dy, dz) = (a[0] - (b[0] as f64 + 0.5), a[1] - b[1] as f64, a[2] - (b[2] as f64 + 0.5));
    dx * dx + dy * dy + dz * dz
}

/// The assault with only `left` of its `total` points still to come (a strike the players left in the middle).
fn scaled(a: &th::Assault, left: i32, total: i32) -> th::Assault {
    if total <= 0 || left >= total {
        return *a;
    }
    let f = |n: i32| n * left.max(0) / total;
    th::Assault { zombies: f(a.zombies), skeletons: f(a.skeletons), spiders: f(a.spiders), creepers: f(a.creepers), witches: f(a.witches), wolves: f(a.wolves), rampers: f(a.rampers), ..*a }
}

/// Clears a mob's goals and targets but swimming: the threat steers it (the muster stands, the horde walks to its entry).
fn strip(m: &mut PathMob) {
    *m.goals = GoalSelector::default();
    m.goals.goals.push((0, Goal::Swim));
    *m.targets = TargetSelector::default();
    m.mob.attack_target = None;
    m.nav.path = None;
}

fn times(kind: Kind) -> Option<(i64, i64, i64)> {
    match kind {
        Kind::Siege => Some((SIEGE_MUSTER_TOD, SIEGE_STRIKE_TOD, SIEGE_END_TOD)),
        Kind::Wolves => Some((WOLVES_TELL_TOD, WOLVES_STRIKE_TOD, WOLVES_END_TOD)),
        Kind::None => None,
    }
}

impl World {
    fn vox_threat_seed(&self) -> i64 {
        self.source.as_ref().map_or(0, |s| s.seed)
    }

    fn vox_threat_vi(&self, vid: i32) -> Option<usize> {
        self.vox.as_ref()?.villages.iter().position(|r| r.id == vid)
    }

    /// The ledgers changed: the block-write hook's cell set is rebuilt at its next look.
    fn vox_threat_dirty(&mut self) {
        if let Some(v) = self.vox.as_mut() {
            v.rt.threat.cells = None;
        }
    }

    /// Whether the village's centre chunk is loaded (a loaded village fights live; an unloaded one is resolved by `th::resolve_offscreen`).
    fn vox_threat_loaded(&self, vi: usize) -> bool {
        self.vox.as_ref().and_then(|v| v.villages.get(vi)).is_some_and(|r| self.chunks.get(&(r.center.0 >> 4, r.center.2 >> 4)).is_some())
    }

    // ---------------------------------------------------------------- the director

    /// The director, once per village per dawn (the dawn slots, and the pass for villages with nobody loaded). Cost: one hash per idle village per
    /// day; a measurement of the walls (about 600 block reads) only on the day a threat is rolled for a loaded village.
    pub(in crate::world) fn vox_threat_dawn(&mut self, _cfg: &std::sync::Arc<VoxConfig>, vi: usize, day: i64) {
        let seed = self.vox_threat_seed();
        let (loaded, now) = (self.vox_threat_loaded(vi), self.time);
        {
            let Some(rec) = self.vox.as_ref().and_then(|v| v.villages.get(vi)) else { return };
            // (`dawn_day` holds the day + 1: 0 is "never")
            if rec.threat.dawn_day == day + 1 {
                return;
            }
        }
        if loaded {
            self.vox_threat_count(vi);
        }
        let input = self.vox_threat_input(vi, day);
        let mut measured = None;
        let idle = self.vox.as_ref().is_some_and(|v| v.villages[vi].threat.act == Act::Idle && v.villages[vi].threat.last_end_day != 0);
        if idle && loaded {
            // (the walls are measured only when today's roll hits: the roll is pure and cheap, so it is asked first, and again below)
            let (id, last) = self.vox.as_ref().map(|v| (v.villages[vi].id, v.villages[vi].threat.last_end_day)).unwrap_or_default();
            if th::roll(seed, id, day, last, &input) != Kind::None {
                let side = th::side(seed, id, day);
                measured = self.vox_threat_measure(vi, side).map(|m| m.0);
            }
        }
        let Some(rec) = self.vox.as_mut().and_then(|v| v.villages.get_mut(vi)) else { return };
        let t = &mut rec.threat;
        t.dawn_day = day + 1;
        let dirty = t.ledger.expire(now) > 0;
        if !loaded {
            t.ledger.credit_day(t.masons);
        }
        if measured.is_some() {
            t.defences = measured;
        }
        match t.act {
            Act::Idle => {
                if t.last_end_day == 0 {
                    // a new record: the month's clock starts now (no threat on a village's first days)
                    t.last_end_day = day.max(1);
                    t.born_day = day.max(1);
                    return;
                }
                let kind = th::roll(seed, rec.id, day, t.last_end_day, &input);
                if kind != Kind::None {
                    let a = th::assess(kind, &input, &t.defences.unwrap_or_default(), seed, rec.id, day);
                    *t = t.next(kind, day, th::side(seed, rec.id, day), a);
                }
            }
            // a threat that outlived its day (a time jump, a sleep through the strike): it is over; the repairs go on
            Act::Tell | Act::Strike if day > t.day => {
                t.act = Act::Aftermath;
            }
            // the aftermath ends when the off-screen results are applied. The repairs do NOT hold it open: the ledger lives on beside the next threat
            Act::Aftermath => {
                if t.pending_blocks + t.pending_villagers + t.pending_guards + t.pending_livestock == 0 {
                    *t = t.ended(day);
                }
            }
            _ => {}
        }
        if dirty {
            self.vox_threat_dirty();
        }
    }

    /// What the director knows: the dawn's counts on the record and the threat record's own (masons, livestock, wealth).
    fn vox_threat_input(&self, vi: usize, day: i64) -> th::DirectorInput {
        let Some(rec) = self.vox.as_ref().and_then(|v| v.villages.get(vi)) else { return th::DirectorInput::default() };
        let t = &rec.threat;
        th::DirectorInput {
            tier: rec.tier,
            adults: rec.adults,
            guards: rec.guards,
            wealth: t.wealth,
            livestock: t.livestock,
            hostile: rec.hostile,
            young: t.born_day == 0 || day - t.born_day < th::YOUNG_DAYS,
        }
    }

    /// The counts of a loaded village at its dawn, kept on the threat record (saved, so an unloaded village is judged and credited by them): adult
    /// masons, adult livestock within the radius, wealth 0..=100 from the bell chests' food and the workstation stores' items.
    fn vox_threat_count(&mut self, vi: usize) {
        let Some(vox) = self.vox.as_ref() else { return };
        let Some(rec) = vox.villages.get(vi) else { return };
        let (c, r) = (rec.center, f64::from(rec.radius.max(16) + 8));
        let food = rec.bell_food;
        let (mut masons, mut livestock) = (0, 0);
        for e in self.entity_map.values() {
            let Entity::PathMob(m) = e else { continue };
            if m.base.removed || m.living.health <= 0.0 || m.age < 0 {
                continue;
            }
            let (dx, dz) = (m.base.x - f64::from(c.0), m.base.z - f64::from(c.2));
            if dx * dx + dz * dz > r * r {
                continue;
            }
            match m.kind {
                MobKind::Villager if m.vil.vox.as_deref().is_some_and(|v| v.prof == Prof::Mason) => masons += 1,
                MobKind::Cow | MobKind::Sheep | MobKind::Pig | MobKind::Chicken => livestock += 1,
                _ => {}
            }
        }
        let ri = r as i32;
        let items: i32 = vox
            .stores
            .iter()
            .filter(|(p, _)| (p[0] - c.0).abs() <= ri && (p[2] - c.2).abs() <= ri)
            .map(|(_, s)| s.items.iter().map(|i| i.size).sum::<i32>())
            .sum();
        let wealth = (food / 2 + items / 32).clamp(0, 100) as u8;
        if let Some(rec) = self.vox.as_mut().and_then(|v| v.villages.get_mut(vi)) {
            (rec.threat.masons, rec.threat.livestock, rec.threat.wealth) = (masons, livestock, wealth);
        }
    }

    // ---------------------------------------------------------------- the 20-tick step

    /// Every 20th tick (hook 2). Cost with no threat anywhere: one pass over the village records comparing a few fields, two empty map checks.
    pub(in crate::world) fn vox_threat_tick(&mut self) {
        let Some(vox) = self.vox.as_ref() else { return };
        if !vox.cfg.parts.village_life {
            return;
        }
        let (day, tod, now) = (self.day_time / 24000, self.day_time.rem_euclid(24000), self.time);
        self.vox_threat_aware_tick(now);
        let Some(vox) = self.vox.as_ref() else { return };
        let mut live = Vec::new();
        let mut pending = Vec::new();
        for (i, r) in vox.villages.iter().enumerate() {
            let t = &r.threat;
            if matches!(t.act, Act::Tell | Act::Strike) && t.day == day {
                live.push(i);
            } else if t.act != Act::Strike && (t.pending_villagers + t.pending_guards + t.pending_blocks + t.pending_livestock > 0 || t.ledger.credit > 0) {
                pending.push(i);
            }
        }
        // runtime threats whose record moved on: the retreat walks till the end of its window, then the rest are ordinary monsters
        let mut stale: Vec<i32> = vox.rt.threat.live.keys().copied().filter(|vid| !live.iter().any(|&i| vox.villages[i].id == *vid)).collect();
        stale.sort_unstable();
        for vid in stale {
            self.vox_threat_wind_down(vid, day, tod);
        }
        for vi in live {
            let Some((kind, act)) = self.vox.as_ref().map(|v| (v.villages[vi].threat.kind, v.villages[vi].threat.act)) else { return };
            let Some((tell, strike, end)) = times(kind) else { continue };
            let loaded = self.vox_threat_loaded(vi);
            match act {
                Act::Tell if tod >= strike => {
                    if loaded {
                        self.vox_threat_strike_start(vi);
                    } else {
                        self.vox_threat_offscreen(vi, day);
                    }
                }
                Act::Tell if tod >= tell && loaded => self.vox_threat_tell_tick(vi),
                Act::Strike if !loaded => {
                    // the players left in the middle: the rest of the points is fought off-screen, the losses so far stand
                    self.vox_threat_offscreen(vi, day);
                }
                Act::Strike if tod >= end => {
                    let vid = self.vox.as_ref().map_or(0, |v| v.villages[vi].id);
                    self.vox_threat_finish(vid);
                    self.vox_threat_set_act(vi, Act::Aftermath);
                }
                Act::Strike => self.vox_threat_strike_tick(vi),
                _ => {}
            }
        }
        for vi in pending {
            let vid = self.vox.as_ref().map_or(0, |v| v.villages[vi].id);
            let due = self.vox.as_ref().is_some_and(|v| v.rt.threat.pending_at.get(&vid).is_none_or(|&t| now - t >= PENDING_EVERY || t > now));
            if !due || !self.vox_threat_loaded(vi) {
                continue;
            }
            if let Some(v) = self.vox.as_mut() {
                v.rt.threat.pending_at.insert(vid, now);
            }
            self.vox_threat_apply_pending(vi);
            self.vox_threat_apply_credit(vi);
        }
        // VOX-SIEGE hook h: the works of a finished siege crumble
        self.vox_siege_works_tick(day, now);
    }

    fn vox_threat_set_act(&mut self, vi: usize, a: Act) {
        if let Some(rec) = self.vox.as_mut().and_then(|v| v.villages.get_mut(vi)) {
            rec.threat.act = a;
        }
    }

    /// The off-screen fight (strike time with the centre chunk unloaded, or the players left mid-strike): the stored assessment, what is left of it,
    /// resolved; the result waits as pending work for the next load. Nothing touches a chunk here.
    fn vox_threat_offscreen(&mut self, vi: usize, day: i64) {
        let seed = self.vox_threat_seed();
        // VOX-SIEGE hook i: the off-screen fight reads the same plan the live siege would have followed
        let pressure = self.vox_siege_pressure(vi);
        let vid = self.vox.as_ref().and_then(|v| v.villages.get(vi)).map_or(0, |r| r.id);
        self.vox_threat_finish(vid);
        let Some(rec) = self.vox.as_mut().and_then(|v| v.villages.get_mut(vi)) else { return };
        let t = &mut rec.threat;
        let caps = th::LossCaps::of(t.kind, rec.adults, rec.guards, t.livestock);
        let a = scaled(&t.assault, t.points_left, t.points);
        let out = th::resolve_offscreen_with(t.kind, &a, &t.defences.unwrap_or_default(), &caps, seed, rec.id, day, pressure);
        t.pending_villagers = (out.villagers - t.lost_villagers).max(0);
        t.pending_guards = (out.guards - t.lost_guards).max(0);
        t.pending_livestock = (out.livestock - t.lost_livestock).max(0);
        t.pending_blocks = out.blocks.min(t.ledger.room(t.day) as i32);
        t.points_left = 0;
        t.act = Act::Aftermath;
        // TODO(threats, later): a chronicle row (kind, grade) so the Ledger's history shows the night nobody saw (needs a chronicle code).
    }

    /// The pending results of an off-screen fight, applied once the centre chunk is loaded. Each unit decrements its counter in the same step, so a
    /// save in the middle neither repeats nor loses one; a unit that cannot be applied now (its villager not loaded) waits for a later look.
    fn vox_threat_apply_pending(&mut self, vi: usize) {
        let Some(rec) = self.vox.as_ref().and_then(|v| v.villages.get(vi)) else { return };
        let t = &rec.threat;
        let (side, a, blocks, people, stock) = (t.side, t.assault, t.pending_blocks, t.pending_villagers + t.pending_guards, t.pending_livestock);
        let (c, r, adults) = (rec.center, f64::from(rec.radius.max(16) + 8), rec.adults);
        if blocks > 0 {
            if let Some((_, probe, _)) = self.vox_threat_measure(vi, side) {
                let cells = self.vox_threat_entry_cells(a.entry, &probe, &a);
                let mut left = blocks;
                for cell in cells {
                    if left == 0 {
                        break;
                    }
                    if self.vox_threat_break(vi, cell[0], cell[1], cell[2], damage::Cause::Offscreen) {
                        left -= 1;
                        if let Some(rec) = self.vox.as_mut().and_then(|v| v.villages.get_mut(vi)) {
                            rec.threat.pending_blocks = left;
                        }
                    }
                }
                // (what could not be broken is not owed)
                if let Some(rec) = self.vox.as_mut().and_then(|v| v.villages.get_mut(vi)) {
                    rec.threat.pending_blocks = 0;
                }
            }
        }
        if people > 0 {
            if adults <= th::SAFE_ADULTS {
                if let Some(rec) = self.vox.as_mut().and_then(|v| v.villages.get_mut(vi)) {
                    (rec.threat.pending_villagers, rec.threat.pending_guards) = (0, 0);
                }
            } else {
                // the loaded adults of the village, never the Consul, in a stable order
                let mut list: Vec<(u64, u64, bool)> = self
                    .entity_map
                    .iter()
                    .filter_map(|(id, e)| match e {
                        Entity::PathMob(m) if m.kind == MobKind::Villager && m.age >= 0 && !m.base.removed && m.living.health > 0.0 => {
                            let v = m.vil.vox.as_deref()?;
                            let (dx, dz) = (m.base.x - f64::from(c.0), m.base.z - f64::from(c.2));
                            (dx * dx + dz * dz <= r * r && !matches!(v.prof, Prof::Consul | Prof::Bandit)).then(|| (crate::vox_ext::beats::uuid_hash(m.base.uuid), *id, v.prof == Prof::Guard))
                        }
                        _ => None,
                    })
                    .collect();
                list.sort_unstable();
                // (a kind with nobody of it loaded in the radius is not owed: else the aftermath, and with it the director, would wait forever)
                let (any_guard, any_civ) = (list.iter().any(|x| x.2), list.iter().any(|x| !x.2));
                if let Some(rec) = self.vox.as_mut().and_then(|v| v.villages.get_mut(vi)) {
                    if !any_guard {
                        rec.threat.pending_guards = 0;
                    }
                    if !any_civ {
                        rec.threat.pending_villagers = 0;
                    }
                }
                let mut alive = adults;
                for (_, id, guard) in list {
                    if alive <= th::SAFE_ADULTS {
                        break;
                    }
                    let owed = self.vox.as_ref().and_then(|v| v.villages.get(vi)).map_or(0, |r| if guard { r.threat.pending_guards } else { r.threat.pending_villagers });
                    if owed == 0 || !self.vox_threat_kill(id) {
                        continue;
                    }
                    alive -= 1;
                    if let Some(rec) = self.vox.as_mut().and_then(|v| v.villages.get_mut(vi)) {
                        if guard {
                            rec.threat.pending_guards -= 1;
                            rec.threat.lost_guards += 1;
                        } else {
                            rec.threat.pending_villagers -= 1;
                            rec.threat.lost_villagers += 1;
                        }
                    }
                }
                // (the village is down to its safe size: the rest is not owed, as at the top)
                if alive <= th::SAFE_ADULTS {
                    if let Some(rec) = self.vox.as_mut().and_then(|v| v.villages.get_mut(vi)) {
                        (rec.threat.pending_villagers, rec.threat.pending_guards) = (0, 0);
                    }
                }
            }
        }
        if stock > 0 {
            let mut list: Vec<u64> = self
                .entity_map
                .iter()
                .filter(|(_, e)| match e {
                    Entity::PathMob(m) => {
                        let (dx, dz) = (m.base.x - f64::from(c.0), m.base.z - f64::from(c.2));
                        matches!(m.kind, MobKind::Cow | MobKind::Sheep | MobKind::Pig | MobKind::Chicken) && m.age >= 0 && m.living.health > 0.0 && dx * dx + dz * dz <= r * r
                    }
                    _ => false,
                })
                .map(|(id, _)| *id)
                .collect();
            list.sort_unstable();
            // (no animal loaded in the radius: nothing to take, not owed)
            if list.is_empty() {
                if let Some(rec) = self.vox.as_mut().and_then(|v| v.villages.get_mut(vi)) {
                    rec.threat.pending_livestock = 0;
                }
            }
            for id in list {
                if self.vox.as_ref().and_then(|v| v.villages.get(vi)).is_none_or(|r| r.threat.pending_livestock == 0) {
                    break;
                }
                if self.vox_threat_kill(id) {
                    if let Some(rec) = self.vox.as_mut().and_then(|v| v.villages.get_mut(vi)) {
                        rec.threat.pending_livestock -= 1;
                        rec.threat.lost_livestock += 1;
                    }
                }
            }
        }
    }

    /// Kills a loaded mob through the normal damage and death path (mourning, chronicle, funeral for a villager). `false`: it did not die now.
    fn vox_threat_kill(&mut self, id: u64) -> bool {
        self.vox_threat_with_mob(id, |w, m| {
            World::living_take_damage_from(w, &mut m.base, &mut m.living, 1000.0, true, false, None, None);
            m.living.health <= 0.0
        })
        .unwrap_or(false)
    }

    /// Runs `f` on a loaded path mob taken out of the entity map (as the probe helpers do), then puts it back. `None`: not a loaded path mob.
    fn vox_threat_with_mob<R>(&mut self, id: u64, f: impl FnOnce(&mut World, &mut PathMob) -> R) -> Option<R> {
        if !matches!(self.entity_map.get(&id), Some(Entity::PathMob(_))) {
            return None;
        }
        let Some(Entity::PathMob(mut m)) = self.entity_map.remove(&id) else { return None };
        let r = f(self, &mut m);
        self.entity_map.insert(id, Entity::PathMob(m));
        Some(r)
    }

    // ---------------------------------------------------------------- measuring the defences

    /// The ground's foot cell (the first standable cell from `hint + 16` down to `hint - 16`) of a column; `None` when unloaded or nothing to stand on.
    fn vox_threat_ground(&mut self, x: i32, z: i32, hint: i32) -> Option<i32> {
        let mut above = (self.vox_block(x, hint + 18, z), self.vox_block(x, hint + 17, z));
        for y in (hint - 16..=hint + 16).rev() {
            let id = self.vox_block(x, y, z);
            if id < 0 {
                return None;
            }
            if blocking(id) && passable(above.1) && passable(above.0) {
                return Some(y + 1);
            }
            above = (above.1, id);
        }
        None
    }

    /// One ring probe: from 6 outside the radius inwards to 10 inside, at foot level, following the ground up one-block steps and down slopes.
    /// `None`: a cell on the way is not loaded. Cost: about 20 x 3 block reads, a wall about 20 more.
    fn vox_threat_probe(&mut self, c: (i32, i32, i32), radius: i32, i: u8) -> Option<Probe> {
        let (fx, fz) = dir_of(i);
        let out = axis((fx, fz));
        let perp = (-out.1, out.0);
        let at = |r: i32| (c.0 + (fx * f64::from(r)).round() as i32, c.2 + (fz * f64::from(r)).round() as i32);
        let (r_out, r_in) = (radius + 6, (radius - 10).max(4));
        let (sx, sz) = at(r_out);
        let mut y0 = self.vox_threat_ground(sx, sz, c.1)? - 1;
        let mut p = Probe { out, ..Default::default() };
        let mut last = (sx, sz);
        let mut r = r_out;
        while r > r_in {
            r -= 1;
            let (x, z) = at(r);
            if (x, z) == last {
                continue;
            }
            last = (x, z);
            let (f, h) = (self.vox_block(x, y0 + 1, z), self.vox_block(x, y0 + 2, z));
            if f < 0 || h < 0 {
                return None;
            }
            let door = f == 64 && self.get_block_metadata(x, y0 + 1, z) & 8 == 0;
            if blocking(f) && (blocking(h) || tall(f)) || door {
                p.closed = true;
                p.wall = [x, y0 + 1, z];
                let mut height = 0u8;
                while height < 12 && blocking(self.vox_block(x, y0 + 1 + height as i32, z)) {
                    height += 1;
                }
                p.height = height.max(if tall(f) || door { 2 } else { 1 });
                let mut thick = 1u8;
                let mut rr = r;
                while thick < 6 {
                    rr -= 1;
                    let (ix, iz) = at(rr);
                    if (ix, iz) == (x, z) {
                        continue;
                    }
                    if !(blocking(self.vox_block(ix, y0 + 1, iz)) && blocking(self.vox_block(ix, y0 + 2, iz))) {
                        break;
                    }
                    thick += 1;
                }
                p.thick = thick;
                // a gate or a door in the wall line, nearest first
                for k in [0, 1, -1, 2, -2, 3, -3, 4, -4] {
                    let (gx, gz) = (x + perp.0 * k, z + perp.1 * k);
                    let id = self.vox_block(gx, y0 + 1, gz);
                    if id == 107 || (id == 64 && self.get_block_metadata(gx, y0 + 1, gz) & 8 == 0) {
                        p.gate = Some([gx, y0 + 1, gz]);
                        p.door = id == 64;
                        break;
                    }
                }
                return Some(p);
            }
            if blocking(f) {
                // a one-block step up
                y0 += 1;
                continue;
            }
            let mut k = 0;
            while k < 3 && !blocking(self.vox_block(x, y0, z)) {
                y0 -= 1;
                k += 1;
            }
        }
        let (ox, oz) = at(radius);
        p.open_cell = [ox, y0 + 1, oz];
        Some(p)
    }

    /// The hole through a wall at a probe's wall cell: two cells high, through its thickness, the blocking ones.
    fn vox_threat_hole(&mut self, p: &Probe) -> Vec<[i32; 3]> {
        let mut v = Vec::new();
        if !p.closed {
            return v;
        }
        for t in 0..i32::from(p.thick.max(1)) {
            for dy in 0..2 {
                let c = [p.wall[0] - p.out.0 * t, p.wall[1] + dy, p.wall[2] - p.out.1 * t];
                if blocking(self.vox_block(c[0], c[1], c[2])) {
                    v.push(c);
                }
            }
        }
        v
    }

    /// The defences, measured once per threat (at the roll of a loaded village, and again when the muster starts): 16 ring probes (the wall's
    /// cover, gaps, height, thickness, material at the entry, a gate or a wall door near the threat's side), the guards, archers and high posts.
    /// Returns the defences, the entry probe and the gap cell nearest the side. `None`: no record.
    pub(in crate::world) fn vox_threat_measure(&mut self, vi: usize, side: u8) -> Option<(th::Defences, Probe, Option<[i32; 3]>)> {
        let rec = self.vox.as_ref()?.villages.get(vi)?;
        let (c, radius, guards, gear, morale) = (rec.center, rec.radius.max(16), rec.guards, rec.forge_armour.min(3), rec.guard_morale.clamp(0, 100) as u8);
        let mut probes: [Option<Probe>; 16] = [None; 16];
        let mut closed = 0;
        for i in 0..16u8 {
            let p = self.vox_threat_probe(c, radius, i);
            closed += p.is_some_and(|p| p.closed) as i32;
            probes[i as usize] = p;
        }
        let s = (side as usize * 2) % 16;
        let mut near: Vec<usize> = (0..16).collect();
        near.sort_by_key(|&i| {
            let d = (i as i32 - s as i32).rem_euclid(16);
            (d.min(16 - d), i)
        });
        let wall_pct = (closed * 100 / 16) as u8;
        let walled = wall_pct >= 50;
        let gaps = if walled { (16 - closed) as u8 } else { 0 };
        let gap = if walled && gaps > 0 { near.iter().find_map(|&i| probes[i].filter(|p| !p.closed).map(|p| p.open_cell)) } else { None };
        let gate_probe = near.iter().take(5).find_map(|&i| probes[i].filter(|p| p.closed && p.gate.is_some()));
        let wall_probe = near.iter().find_map(|&i| probes[i].filter(|p| p.closed));
        let probe = gate_probe.or(wall_probe).or(probes[s]).unwrap_or_default();
        let hole = self.vox_threat_hole(&probe);
        let weak = !hole.is_empty()
            && hole.iter().all(|c| {
                let id = self.vox_block(c[0], c[1], c[2]);
                damage::siege_ticks(id).is_some_and(|t| t <= damage::WEAK_TICKS)
            });
        let (r2, mut archers, mut high) = (f64::from(radius + 8).powi(2), 0, 0);
        for e in self.entity_map.values() {
            let Entity::PathMob(m) = e else { continue };
            let Some(v) = m.vil.vox.as_deref() else { continue };
            let (dx, dz) = (m.base.x - f64::from(c.0), m.base.z - f64::from(c.2));
            if v.prof != Prof::Guard || m.living.health <= 0.0 || dx * dx + dz * dz > r2 {
                continue;
            }
            archers += (v.flags & flag::ARCHER != 0) as i32;
            high += (m.base.y >= f64::from(c.1) + 3.0) as i32;
        }
        let d = th::Defences {
            wall_pct,
            gaps,
            wall_height: probe.height,
            wall_thick: probe.thick,
            weak_wall: weak,
            gate: gate_probe.is_some_and(|p| !p.door),
            outer_doors: gate_probe.is_some_and(|p| p.door) as u8,
            guards,
            archers,
            high_posts: high,
            gear,
            morale,
        };
        Some((d, gate_probe.unwrap_or(probe), gap))
    }

    /// The cells an entry's damage takes, in order (the off-screen results; the live siege breaks the same ones): the gate or door; the weak
    /// wall's hole (capped); a breach's blast cells (as `vox_sapper_blast` picks them). Ramps, gaps, open villages and a hold break nothing.
    fn vox_threat_entry_cells(&mut self, entry: Entry, p: &Probe, a: &th::Assault) -> Vec<[i32; 3]> {
        if !p.closed {
            return Vec::new();
        }
        match entry {
            Entry::Gate | Entry::Door => vec![p.gate.unwrap_or(p.wall)],
            Entry::WeakWall => {
                let mut h = self.vox_threat_hole(p);
                h.truncate(a.beaten_blocks as usize);
                h
            }
            Entry::Breach => {
                let n = a.breach_blocks as usize * a.creepers.max(1) as usize;
                self.vox_threat_blast_cells(p.wall, a.sapper_power(), n).into_iter().map(|e| e.pos).collect()
            }
            _ => Vec::new(),
        }
    }

    // ---------------------------------------------------------------- setting a live threat up

    /// A standable cell on the threat's side between `from` and `to` blocks outside the radius, far first.
    fn vox_threat_anchor(&mut self, c: (i32, i32, i32), radius: i32, side: u8, (from, to): (i32, i32)) -> Option<[i32; 3]> {
        let (fx, fz) = dir_of(side * 2);
        let mut d = radius + to;
        while d >= radius + from {
            let (x, z) = (c.0 + (fx * f64::from(d)).round() as i32, c.2 + (fz * f64::from(d)).round() as i32);
            if let Some(y) = self.vox_threat_ground(x, z, c.1) {
                return Some([x, y, z]);
            }
            d -= 4;
        }
        None
    }

    /// Sets up the live threat of a loaded village: the walls measured and the siege judged again with them (the record keeps what the live
    /// siege spends), the muster point, the entry's cells. `false`: it cannot be fought here (the muster ground is not loaded): it goes off-screen.
    fn vox_threat_setup(&mut self, vi: usize) -> bool {
        let seed = self.vox_threat_seed();
        let Some(rec) = self.vox.as_ref().and_then(|v| v.villages.get(vi)) else { return false };
        let (vid, c, radius, t_day, side, kind) = (rec.id, rec.center, rec.radius.max(16), rec.threat.day, rec.threat.side, rec.threat.kind);
        let objective = self.vox_nearest_bell(c.0, c.1, c.2, radius + 8).unwrap_or([c.0, c.1, c.2]);
        let mut live = Live { kind, objective, ..Default::default() };
        match kind {
            Kind::None => return false,
            Kind::Wolves => {
                let Some(anchor) = self.vox_threat_anchor(c, radius, side, PACK_EDGE) else { return false };
                live.anchor = anchor;
            }
            Kind::Siege => {
                let Some(anchor) = self.vox_threat_anchor(c, radius, side, MUSTER_FAR).or_else(|| self.vox_threat_anchor(c, radius, side, MUSTER_NEAR)) else { return false };
                live.anchor = anchor;
                let Some((d, probe, gap)) = self.vox_threat_measure(vi, side) else { return false };
                let day = self.day_time / 24000;
                let input = self.vox_threat_input(vi, day);
                let a = th::assess(Kind::Siege, &input, &d, seed, vid, t_day);
                let Some(rec) = self.vox.as_mut().and_then(|v| v.villages.get_mut(vi)) else { return false };
                let t = &mut rec.threat;
                t.defences = Some(d);
                // nothing spawned yet: today's walls decide; else (a reload mid-night) what is left is kept, never more than the new judgement
                t.points_left = if t.points_left >= t.points { a.points() } else { t.points_left.min(a.points()) };
                t.points = a.points();
                t.assault = a;
                live.probe = probe;
                // VOX-SIEGE hook a: the siege's plan and its groups' muster points (the main one becomes the anchor)
                self.vox_siege_setup(vi, &mut live);
                self.vox_threat_plan_entry(&mut live, a.entry, gap, &a);
            }
        }
        if let Some(v) = self.vox.as_mut() {
            v.rt.threat.live.insert(vid, live);
        }
        true
    }

    /// The entry's cells and stand points for `entry` (also after a fallback). A planned way in that the walls do not allow after all (a weak wall
    /// thicker than the horde may beat, a ramp the horde cannot build or whose top is closed) becomes a hold.
    fn vox_threat_plan_entry(&mut self, live: &mut Live, entry: Entry, gap: Option<[i32; 3]>, a: &th::Assault) {
        let p = live.probe;
        let (w, o) = (p.wall, p.out);
        let thick = i32::from(p.thick.max(1));
        live.entry = entry;
        live.work.clear();
        live.done = 0;
        live.progress = 0;
        live.inside = live.objective;
        live.front = live.objective;
        live.wait = live.anchor;
        let needs_wall = !matches!(entry, Entry::Open | Entry::Gap);
        if needs_wall && !p.closed {
            // (the walls changed since the judgement: the side is open after all)
            live.entry = Entry::Open;
            return;
        }
        match entry {
            Entry::Open => {}
            Entry::Gap => {
                live.front = gap.unwrap_or(live.objective);
            }
            Entry::Gate | Entry::Door => {
                let g = p.gate.unwrap_or(w);
                live.work = vec![g];
                live.front = step(g, o, 1);
                live.wait = step(g, o, SUPPORT_WAIT);
                live.inside = step(g, o, -1);
            }
            Entry::WeakWall => {
                let hole = self.vox_threat_hole(&p);
                if hole.is_empty() || hole.len() > a.beaten_blocks as usize {
                    return self.vox_threat_plan_entry(live, Entry::Hold, gap, a);
                }
                live.work = hole;
                live.front = step(w, o, 1);
                live.wait = step(w, o, SUPPORT_WAIT);
                live.inside = step(w, o, -thick);
            }
            Entry::Ramp => {
                let h = i32::from(p.height.max(2));
                let mut cells = Vec::new();
                for k in 1..h {
                    for d in 1..=(h - k) {
                        cells.push([w[0] + o.0 * d, w[1] - 1 + k, w[2] + o.1 * d]);
                    }
                }
                let top_free = passable(self.vox_block(w[0], w[1] + h, w[2])) && passable(self.vox_block(w[0], w[1] + h + 1, w[2]));
                if cells.len() > a.ramp_blocks as usize || !top_free {
                    return self.vox_threat_plan_entry(live, Entry::Hold, gap, a);
                }
                live.work = cells;
                live.front = step(w, o, h);
                live.wait = step(w, o, h + 4);
                live.inside = step(w, o, -thick);
            }
            Entry::Breach => {
                live.work = self.vox_threat_hole(&p);
                live.front = step(w, o, 1);
                live.wait = step(w, o, BREACH_WAIT);
                live.inside = step(w, o, -thick);
            }
            Entry::Hold => {
                live.front = step(w, o, 1);
                live.wait = step(w, o, 4);
            }
        }
    }

    // ---------------------------------------------------------------- the tell

    /// The tell (loaded villages only; visible behaviour, no text). Siege: from dusk the horde gathers at the muster point, standing, facing the
    /// village (no goals: they do not wander or attack). Wolves: the pack paces at the field edge.
    fn vox_threat_tell_tick(&mut self, vi: usize) {
        let Some(vid) = self.vox.as_ref().and_then(|v| v.villages.get(vi)).map(|r| r.id) else { return };
        if !self.vox.as_ref().is_some_and(|v| v.rt.threat.live.contains_key(&vid)) && !self.vox_threat_setup(vi) {
            return;
        }
        let alive = self.vox_threat_census(vid);
        self.vox_threat_spawn_wave(vi, vid, alive.len() as i32, false);
        let Some(live) = self.vox.as_ref().and_then(|v| v.rt.threat.live.get(&vid)).cloned() else { return };
        if live.kind == Kind::Wolves {
            let now = self.time;
            for &(id, _, p) in &alive {
                let k = now / 20 + id as i64;
                let to = [live.anchor[0] + (k % 13) as i32 - 6, live.anchor[1], live.anchor[2] + ((k * 7) % 13) as i32 - 6];
                if d2p(p, to) > 4.0 {
                    self.vox_threat_walk(id, to, 0.8, now, true);
                }
            }
        }
    }

    /// Spawns up to `SPAWN_PER_STEP` of the planned mobs at the anchor while fewer than the assault's live budget are alive and points are left.
    fn vox_threat_spawn_wave(&mut self, vi: usize, vid: i32, alive: i32, strike: bool) {
        // VOX-SIEGE hook b: a siege spawns by its plan (waves, groups, never in a player's view)
        if self.vox_siege_spawn_wave(vi, vid, alive, strike) {
            return;
        }
        let Some(rec) = self.vox.as_ref().and_then(|v| v.villages.get(vi)) else { return };
        let (a, mut left) = (rec.threat.assault, rec.threat.points_left);
        let Some(mut live) = self.vox.as_ref().and_then(|v| v.rt.threat.live.get(&vid)).cloned() else { return };
        if live.retreat {
            return;
        }
        let (mut n, mut k) = (alive, 0);
        while left > 0 && n < a.live.max(1) && k < SPAWN_PER_STEP {
            let Some(role) = next_role(&a, &live.spawned, strike) else { break };
            if role.cost() > left {
                break;
            }
            let idx: i32 = live.spawned.iter().sum();
            if self.vox_threat_spawn(vid, role, live.anchor, live.objective, idx).is_none() {
                break;
            }
            live.spawned[role as usize] += 1;
            left -= role.cost();
            n += 1;
            k += 1;
        }
        if let Some(v) = self.vox.as_mut() {
            v.villages[vi].threat.points_left = left;
            if let Some(l) = v.rt.threat.live.get_mut(&vid) {
                l.spawned = live.spawned;
            }
        }
    }

    /// One threat mob near `at` (spread over a few cells), facing `face`, steered by the threat (no goals but swimming), never despawning while the
    /// threat lasts. A skeleton gets its bow, a ramper dirt in the hand, a sapper its longer fuse.
    fn vox_threat_spawn(&mut self, vid: i32, role: Role, at: [i32; 3], face: [i32; 3], n: i32) -> Option<u64> {
        const SPREAD: [(i32, i32); 13] = [(0, 0), (1, 0), (0, 1), (-1, 0), (0, -1), (1, 1), (-1, -1), (1, -1), (-1, 1), (2, 0), (0, 2), (-2, 0), (0, -2)];
        let (dx, dz) = SPREAD[n.rem_euclid(13) as usize];
        let (cx, cz) = (at[0] + dx, at[2] + dz);
        let cy = self.vox_threat_ground(cx, cz, at[1]).unwrap_or(at[1]);
        let (x, y, z) = (f64::from(cx) + 0.5, f64::from(cy), f64::from(cz) + 0.5);
        let mut m = self.new_animal(role.kind(), x, y, z);
        let yaw = ((f64::from(face[2]) + 0.5 - z).atan2(f64::from(face[0]) + 0.5 - x).to_degrees() - 90.0) as f32;
        m.base.yaw = yaw;
        m.living.head_yaw = yaw;
        m.living.body_yaw = yaw;
        m.living.can_despawn = false;
        match role {
            Role::Skeleton => World::mob_set_equipment(&mut m, 0, Some(ItemStack::new(261, 1, 0))),
            Role::Ramper => {
                m.living.equipment[0] = Some(ItemStack::new(3, 1, 0));
                m.living.drop_chances[0] = 0.0;
            }
            Role::Sapper => m.creeper_fuse_time = th::sapper::FUSE,
            _ => {}
        }
        strip(&mut m);
        let id = self.add_entity_id(Entity::PathMob(m))?;
        if let Some(v) = self.vox.as_mut() {
            v.rt.threat.mobs.insert(id, MobRt { vid, role, released: false });
        }
        Some(id)
    }

    /// The village's threat mobs that are alive, in id order; the dead ones leave the runtime (a wolf's death is counted). Updates the positions.
    fn vox_threat_census(&mut self, vid: i32) -> Vec<(u64, MobRt, [f64; 3])> {
        let Some(vox) = self.vox.as_ref() else { return Vec::new() };
        let mut ids: Vec<(u64, MobRt)> = vox.rt.threat.mobs.iter().filter(|(_, m)| m.vid == vid).map(|(i, m)| (*i, *m)).collect();
        ids.sort_unstable_by_key(|x| x.0);
        let (mut alive, mut dead) = (Vec::new(), Vec::new());
        for (id, mr) in ids {
            match self.entity_map.get_mut(&id) {
                Some(Entity::PathMob(m)) if !m.base.removed && m.living.health > 0.0 => {
                    // (a steered mob never despawns while the threat lasts: zombies and wolves recompute `can_despawn` every tick, so the
                    // far-from-player counter is held at 0 here instead; `persistent` would be saved and outlive a reload)
                    m.living.far_from_player_ticks = 0;
                    alive.push((id, mr, [m.base.x, m.base.y, m.base.z]));
                }
                _ => dead.push((id, mr)),
            }
        }
        let Some(vox) = self.vox.as_mut() else { return alive };
        let rt = &mut vox.rt.threat;
        for (id, mr) in &dead {
            rt.mobs.remove(id);
            if mr.role == Role::Wolf {
                if let Some(l) = rt.live.get_mut(&vid) {
                    l.dead_wolves += 1;
                }
            }
        }
        if let Some(l) = rt.live.get_mut(&vid) {
            l.positions = alive.iter().map(|a| a.2).collect();
        }
        alive
    }

    /// Walks a steered mob towards `to` (a waypoint at most 24 blocks ahead: the path search's range). Only when its path ran out or on its third
    /// step (`lazy`), so 24 mobs make a few searches per step, not 24.
    fn vox_threat_walk(&mut self, id: u64, to: [i32; 3], speed: f64, now: i64, lazy: bool) {
        self.vox_threat_with_mob(id, |w, m| {
            if lazy && !m.nav.is_done() && (now / 20 + id as i64) % 3 != 0 {
                return;
            }
            let (x, y, z) = (m.base.x, m.base.y, m.base.z);
            let (mut tx, mut ty, mut tz) = (f64::from(to[0]) + 0.5, f64::from(to[1]), f64::from(to[2]) + 0.5);
            let (dx, dz) = (tx - x, tz - z);
            let d = (dx * dx + dz * dz).sqrt();
            if d > 24.0 {
                (tx, ty, tz) = (x + dx / d * 24.0, y, z + dz / d * 24.0);
            }
            w.nav_move_to(&m.base, &m.living, &mut m.nav, tx, ty, tz, speed, 6);
        });
    }

    /// Gives a steered mob its vanilla goals and targets back (a fresh set of its kind; a skeleton's bow attack again), optionally with a first walk.
    fn vox_threat_release(&mut self, id: u64, to: Option<[i32; 3]>) {
        // VOX-SIEGE hook f: a siege mob's focus (a raider takes no player target; nobody's revenge calls the horde)
        let focus = self.vox_siege_focus_of(id);
        self.vox_threat_with_mob(id, |w, m| {
            let fresh = w.new_animal(m.kind, m.base.x, m.base.y, m.base.z);
            m.goals = fresh.goals;
            m.targets = fresh.targets;
            if let Some(f) = focus {
                siege::apply_focus(m, f);
            }
            if m.kind == MobKind::Skeleton {
                World::skeleton_update_attack_type(&mut m.goals, &mut m.nav, m.living.equipment[0].as_ref());
            }
            if m.kind == MobKind::Zombie && m.living.equipment[0].as_ref().is_some_and(|s| s.id == 3) {
                m.living.equipment[0] = None;
            }
            if let Some(t) = to {
                w.nav_move_to(&m.base, &m.living, &mut m.nav, f64::from(t[0]) + 0.5, f64::from(t[1]), f64::from(t[2]) + 0.5, 1.0, 6);
            }
        });
        if let Some(r) = self.vox.as_mut().and_then(|v| v.rt.threat.mobs.get_mut(&id)) {
            r.released = true;
        }
    }

    // ---------------------------------------------------------------- the strike

    /// The strike begins in a loaded village: the pack is set on the livestock; the siege's spiders climb (vanilla) and an open village is walked
    /// into; else the horde goes for its entry (`vox_threat_strike_tick`).
    fn vox_threat_strike_start(&mut self, vi: usize) {
        let Some((vid, c, r)) = self.vox.as_ref().and_then(|v| v.villages.get(vi)).map(|r| (r.id, r.center, f64::from(r.radius.max(16) + 8))) else { return };
        if !self.vox.as_ref().is_some_and(|v| v.rt.threat.live.contains_key(&vid)) && !self.vox_threat_setup(vi) {
            let day = self.day_time / 24000;
            self.vox_threat_offscreen(vi, day);
            return;
        }
        self.vox_threat_set_act(vi, Act::Strike);
        let alive = self.vox_threat_census(vid);
        let Some(live) = self.vox.as_ref().and_then(|v| v.rt.threat.live.get(&vid)).cloned() else { return };
        if live.kind == Kind::Wolves {
            let mut herd: Vec<u64> = self
                .entity_map
                .iter()
                .filter(|(_, e)| match e {
                    Entity::PathMob(m) => {
                        let (dx, dz) = (m.base.x - f64::from(c.0), m.base.z - f64::from(c.2));
                        matches!(m.kind, MobKind::Cow | MobKind::Sheep | MobKind::Pig | MobKind::Chicken) && m.living.health > 0.0 && dx * dx + dz * dz <= r * r
                    }
                    _ => false,
                })
                .map(|(id, _)| *id)
                .collect();
            herd.sort_unstable();
            if let Some(l) = self.vox.as_mut().and_then(|v| v.rt.threat.live.get_mut(&vid)) {
                l.herd = herd;
                l.struck = true;
            }
            for &(id, _, _) in &alive {
                self.vox_threat_release(id, None);
            }
            return;
        }
        for &(id, mr, _) in &alive {
            if mr.role == Role::Spider || live.entry == Entry::Open {
                self.vox_threat_release(id, Some(live.objective));
            }
        }
        if let Some(l) = self.vox.as_mut().and_then(|v| v.rt.threat.live.get_mut(&vid)) {
            l.struck = true;
        }
    }

    /// One 20-tick step of a live strike. All group-level: the census, a wave, the entry's work, the steered mobs' walks (lazy path searches).
    fn vox_threat_strike_tick(&mut self, vi: usize) {
        let Some(rec) = self.vox.as_ref().and_then(|v| v.villages.get(vi)) else { return };
        let (vid, kind) = (rec.id, rec.threat.kind);
        let caps = th::LossCaps::of(kind, rec.adults, rec.guards, rec.threat.livestock);
        if !self.vox.as_ref().is_some_and(|v| v.rt.threat.live.contains_key(&vid)) {
            // (a reload in the middle of the strike: set up again from the record, the strike goes on with what is left)
            if !self.vox_threat_setup(vi) {
                let day = self.day_time / 24000;
                self.vox_threat_offscreen(vi, day);
                return;
            }
            if let Some(l) = self.vox.as_mut().and_then(|v| v.rt.threat.live.get_mut(&vid)) {
                l.struck = true;
            }
        }
        let alive = self.vox_threat_census(vid);
        match kind {
            Kind::Wolves => self.vox_threat_wolves_tick(vi, vid, &alive, &caps),
            Kind::Siege => self.vox_threat_siege_tick(vi, vid, &alive, &caps),
            Kind::None => {}
        }
    }

    fn vox_threat_wolves_tick(&mut self, vi: usize, vid: i32, alive: &[(u64, MobRt, [f64; 3])], caps: &th::LossCaps) {
        let Some(live) = self.vox.as_ref().and_then(|v| v.rt.threat.live.get(&vid)).cloned() else { return };
        let herd: Vec<(u64, [f64; 3])> = live
            .herd
            .iter()
            .filter_map(|id| match self.entity_map.get(id) {
                Some(Entity::PathMob(m)) if !m.base.removed && m.living.health > 0.0 => Some((*id, [m.base.x, m.base.y, m.base.z])),
                _ => None,
            })
            .collect();
        let lost = (live.herd.len() - herd.len()) as i32;
        let Some(rec) = self.vox.as_mut().and_then(|v| v.villages.get_mut(vi)) else { return };
        rec.threat.lost_livestock = lost;
        let pack = rec.threat.assault.wolves.max(1);
        let spent = lost >= caps.livestock || caps.spent(&rec.threat);
        // the pack runs when its cap is eaten, or when half the pack (two at least) is dead
        let broken = live.dead_wolves >= 2 || live.dead_wolves * 2 >= pack;
        if alive.is_empty() {
            self.vox_threat_finish(vid);
            self.vox_threat_set_act(vi, Act::Aftermath);
            return;
        }
        if spent || broken || herd.is_empty() {
            self.vox_threat_retreat(vid);
            self.vox_threat_set_act(vi, Act::Aftermath);
            return;
        }
        for &(id, _, p) in alive {
            let Some(&(t, _)) = herd.iter().min_by(|a, b| {
                let da = (a.1[0] - p[0]).powi(2) + (a.1[2] - p[2]).powi(2);
                let db = (b.1[0] - p[0]).powi(2) + (b.1[2] - p[2]).powi(2);
                da.total_cmp(&db)
            }) else {
                continue;
            };
            self.vox_threat_with_mob(id, |_, m| m.mob.attack_target = Some(t));
        }
    }

    fn vox_threat_siege_tick(&mut self, vi: usize, vid: i32, alive: &[(u64, MobRt, [f64; 3])], caps: &th::LossCaps) {
        let now = self.time;
        let Some(rec) = self.vox.as_ref().and_then(|v| v.villages.get(vi)) else { return };
        let (spent, left, a, d) = (caps.spent(&rec.threat), rec.threat.points_left, rec.threat.assault, rec.threat.defences.unwrap_or_default());
        let Some(spawned_any) = self.vox.as_ref().and_then(|v| v.rt.threat.live.get(&vid)).map(|l| l.spawned.iter().sum::<i32>() > 0) else { return };
        // VOX-SIEGE hook d: the leash of peeled mobs; the rout on losses and the withdrawal before the sun
        let spent = spent || self.vox_siege_step(vi, vid, alive);
        if spent {
            // every cap used up (or the horde broke): it turns back towards its muster point
            self.vox_threat_retreat(vid);
            self.vox_threat_set_act(vi, Act::Aftermath);
            return;
        }
        if left == 0 && alive.is_empty() && spawned_any {
            // all fought, all dead
            self.vox_threat_finish(vid);
            self.vox_threat_set_act(vi, Act::Aftermath);
            return;
        }
        self.vox_threat_spawn_wave(vi, vid, alive.len() as i32, true);
        let Some(mut live) = self.vox.as_ref().and_then(|v| v.rt.threat.live.get(&vid)).cloned() else { return };
        self.vox_threat_entry_work(vi, &mut live, alive, &a, &d, now);
        for &(id, mr, p) in alive {
            if mr.released {
                continue;
            }
            self.vox_threat_steer(&live, id, mr, p, now);
        }
        if let Some(v) = self.vox.as_mut() {
            if let Some(l) = v.rt.threat.live.get_mut(&vid) {
                // (keep what happened outside this step: a sapper that blew while the step ran is counted by the blast hook)
                let fired = l.fired.max(live.fired);
                *l = live;
                l.fired = fired;
            }
        }
    }

    /// Where a steered mob of a siege goes now, by its role and the entry.
    fn vox_threat_steer(&mut self, live: &Live, id: u64, mr: MobRt, p: [f64; 3], now: i64) {
        // VOX-SIEGE hook c: the peel on a player, the feint, the ranks at the wait point
        if self.vox_siege_steer(live, id, mr, p, now) {
            return;
        }
        let walk = |w: &mut World, to: [i32; 3]| {
            if d2p(p, to) > 4.0 {
                w.vox_threat_walk(id, to, 1.0, now, true);
            }
        };
        match mr.role {
            Role::Spider => self.vox_threat_release(id, Some(live.objective)),
            Role::Sapper => {
                if live.entry != Entry::Breach || live.opened {
                    // nothing to blow: it stays back with the support
                    walk(self, live.wait);
                    return;
                }
                let to_entry = d2p(p, live.front).sqrt();
                let blocker = if self.nearest_player(p[0], p[1], p[2], th::sapper::DISTRACT_RANGE).is_some() {
                    Some(0.0)
                } else {
                    self.vox_villagers_near(p[0], p[1], p[2], th::sapper::DISTRACT_RANGE, 2.0)
                        .into_iter()
                        .any(|g| matches!(self.entity_map.get(&g), Some(Entity::PathMob(m)) if m.vil.vox.as_deref().is_some_and(|v| v.prof == Prof::Guard)))
                        .then_some(0.0)
                };
                if th::sapper::may_ignite(to_entry, blocker) {
                    // the hiss: the fuse burns up (its ignite goal is gone, nothing turns it down again)
                    self.vox_threat_with_mob(id, |_, m| {
                        m.living.creeper_dir = 1;
                        m.nav.path = None;
                    });
                } else {
                    walk(self, live.front);
                }
            }
            _ if live.opened || live.entry == Entry::Open => self.vox_threat_release(id, Some(live.inside)),
            _ if live.entry == Entry::Gap => {
                if d2p(p, live.front) <= 9.0 {
                    self.vox_threat_release(id, Some(live.objective));
                } else {
                    walk(self, live.front);
                }
            }
            Role::Zombie | Role::Ramper if matches!(live.entry, Entry::Gate | Entry::Door | Entry::WeakWall | Entry::Ramp | Entry::Hold) => walk(self, live.front),
            _ => walk(self, live.wait),
        }
    }

    /// The work at the entry: zombies beat the gate, door or weak wall (shared progress, the crack and the knocks); rampers pile the dirt; the
    /// breach is checked after a blast and falls back when every sapper is gone.
    fn vox_threat_entry_work(&mut self, vi: usize, live: &mut Live, alive: &[(u64, MobRt, [f64; 3])], a: &th::Assault, d: &th::Defences, now: i64) {
        if live.opened {
            return;
        }
        match live.entry {
            Entry::Gate | Entry::Door | Entry::WeakWall => {
                let Some(&cell) = live.work.get(live.done) else {
                    live.opened = true;
                    return;
                };
                let id = self.vox_block(cell[0], cell[1], cell[2]);
                if id < 0 {
                    return;
                }
                if !blocking(id) {
                    // (already open: the player, a creeper, the zombies' last blow)
                    live.done += 1;
                    live.progress = 0;
                    live.opened = live.done >= live.work.len();
                    return;
                }
                let workers: Vec<u64> = alive
                    .iter()
                    .filter(|(_, mr, p)| !mr.released && matches!(mr.role, Role::Zombie | Role::Ramper) && d2p(*p, cell) <= (WORK_REACH + 1.0).powi(2))
                    .map(|x| x.0)
                    .take(3)
                    .collect();
                if workers.is_empty() {
                    return;
                }
                let need = if id == 64 { DOOR_TICKS } else { damage::siege_ticks(id).map_or(i32::MAX, |t| t as i32) };
                if need == i32::MAX {
                    // not something a zombie can beat: they hold at it
                    self.vox_threat_plan_entry(live, Entry::Hold, None, a);
                    return;
                }
                live.progress += 20 * workers.len() as i32;
                let first = match self.entity_map.get(&workers[0]) {
                    Some(Entity::PathMob(m)) => m.base.network_id,
                    _ => 0,
                };
                for w in &workers {
                    if let Some(Entity::PathMob(m)) = self.entity_map.get(w) {
                        let nid = m.base.network_id;
                        self.entity_notify(EntityEvent::Swing { entity: nid });
                    }
                }
                if (now / 20) % 2 == 0 {
                    let wood = matches!(id, 5 | 17 | 47 | 53 | 64 | 85 | 96 | 107 | 126 | 134..=136);
                    self.entity_notify(EntityEvent::WorldEvent { event: if wood { 1010 } else { 1011 }, x: cell[0], y: cell[1], z: cell[2], data: 0, except: None });
                }
                if live.progress < need {
                    let stage = (live.progress * 10 / need.max(1)).min(9);
                    self.entity_notify(EntityEvent::MiningProgress { id: first, x: cell[0], y: cell[1], z: cell[2], progress: stage });
                    return;
                }
                self.entity_notify(EntityEvent::MiningProgress { id: first, x: cell[0], y: cell[1], z: cell[2], progress: -1 });
                if self.vox_threat_break(vi, cell[0], cell[1], cell[2], damage::Cause::Beaten) {
                    self.entity_notify(EntityEvent::WorldEvent { event: 1012, x: cell[0], y: cell[1], z: cell[2], data: 0, except: None });
                    self.entity_notify(EntityEvent::WorldEvent { event: 2001, x: cell[0], y: cell[1], z: cell[2], data: id, except: None });
                    live.done += 1;
                    live.progress = 0;
                    live.opened = live.done >= live.work.len();
                } else {
                    // the ledger refused (its cap, a protected block): nothing breaks that cannot be rebuilt; they hold
                    self.vox_threat_plan_entry(live, Entry::Hold, None, a);
                }
            }
            Entry::Ramp => {
                if now % RAMP_PLACE_TICKS != 0 {
                    return;
                }
                // VOX-SIEGE hook g: a block a player dug out of the ramp is placed again (while the dirt lasts)
                live.done = self.vox_siege_ramp_rewind(&live.work);
                let Some(&cell) = live.work.get(live.done) else {
                    self.vox_threat_ramp_done(live, alive);
                    return;
                };
                let id = self.vox_block(cell[0], cell[1], cell[2]);
                if id < 0 {
                    return;
                }
                let worker = alive.iter().find(|(_, mr, p)| !mr.released && mr.role == Role::Ramper && d2p(*p, cell) <= RAMP_REACH * RAMP_REACH).or_else(|| {
                    alive.iter().find(|(_, mr, p)| !mr.released && mr.role == Role::Zombie && d2p(*p, cell) <= RAMP_REACH * RAMP_REACH)
                });
                let Some(&(wid, _, _)) = worker else { return };
                if blocking(id) {
                    // (the ground already stands there)
                    live.done += 1;
                } else if self.vox_threat_ramp_place(vi, cell[0], cell[1], cell[2]) {
                    if let Some(Entity::PathMob(m)) = self.entity_map.get(&wid) {
                        let nid = m.base.network_id;
                        self.entity_notify(EntityEvent::Swing { entity: nid });
                    }
                    self.entity_notify(EntityEvent::Sound { name: "dig.gravel", x: f64::from(cell[0]) + 0.5, y: f64::from(cell[1]) + 0.5, z: f64::from(cell[2]) + 0.5, volume: 1.0, pitch: 0.8, except: None });
                    live.done += 1;
                } else {
                    self.vox_threat_plan_entry(live, Entry::Hold, None, a);
                    return;
                }
                if live.done >= live.work.len() {
                    self.vox_threat_ramp_done(live, alive);
                }
            }
            Entry::Breach => {
                let open = |w: &mut World, cells: &[[i32; 3]]| cells.iter().all(|c| !blocking(w.vox_block(c[0], c[1], c[2])));
                let cells = live.work.clone();
                if live.fired > 0 && open(self, &cells) {
                    live.opened = true;
                    return;
                }
                let sappers_left = alive.iter().any(|(_, mr, _)| mr.role == Role::Sapper) || live.spawned[Role::Sapper as usize] < a.creepers;
                if !sappers_left {
                    // every sapper is gone and the wall stands: ramp it if this horde can, else hold till dawn
                    let next = th::fallback_entry(d, a);
                    self.vox_threat_plan_entry(live, next, None, a);
                }
            }
            Entry::Open | Entry::Gap | Entry::Hold => {}
        }
    }

    /// The ramp stands: the rampers drop their dirt (the hand goes empty) and the horde goes over.
    fn vox_threat_ramp_done(&mut self, live: &mut Live, alive: &[(u64, MobRt, [f64; 3])]) {
        live.opened = true;
        for &(id, mr, _) in alive {
            if mr.role == Role::Ramper {
                self.vox_threat_with_mob(id, |_, m| m.living.equipment[0] = None);
            }
        }
    }

    /// The horde or the pack turns back: steered again, towards the anchor, free to despawn.
    fn vox_threat_retreat(&mut self, vid: i32) {
        let ids: Vec<u64> = self.vox.as_ref().map(|v| v.rt.threat.mobs.iter().filter(|(_, m)| m.vid == vid).map(|(i, _)| *i).collect()).unwrap_or_default();
        // VOX-SIEGE hook e: the rearguard fights on
        let stay = self.vox_siege_rearguard(vid);
        for id in ids {
            if stay.contains(&id) {
                continue;
            }
            self.vox_threat_with_mob(id, |_, m| {
                strip(m);
                m.living.can_despawn = true;
                if m.kind == MobKind::Zombie && m.living.equipment[0].as_ref().is_some_and(|s| s.id == 3) {
                    m.living.equipment[0] = None;
                }
                if m.kind == MobKind::Creeper {
                    m.living.creeper_dir = -1;
                }
            });
            if let Some(r) = self.vox.as_mut().and_then(|v| v.rt.threat.mobs.get_mut(&id)) {
                r.released = false;
            }
        }
        if let Some(l) = self.vox.as_mut().and_then(|v| v.rt.threat.live.get_mut(&vid)) {
            l.retreat = true;
        }
    }

    /// A runtime threat whose record moved on: a retreat walks to the anchor until the end of its window, then everything left is an ordinary monster.
    fn vox_threat_wind_down(&mut self, vid: i32, day: i64, tod: i64) {
        let rec = self.vox_threat_vi(vid).and_then(|vi| self.vox.as_ref().map(|v| (v.villages[vi].threat.kind, v.villages[vi].threat.day)));
        let retreat = self.vox.as_ref().and_then(|v| v.rt.threat.live.get(&vid)).is_some_and(|l| l.retreat);
        let walking = match rec {
            Some((kind, d)) => retreat && d == day && times(kind).is_some_and(|(_, _, end)| tod < end),
            None => false,
        };
        if !walking {
            self.vox_threat_finish(vid);
            return;
        }
        let now = self.time;
        let alive = self.vox_threat_census(vid);
        let Some(anchor) = self.vox.as_ref().and_then(|v| v.rt.threat.live.get(&vid)).map(|l| l.anchor) else { return };
        for (id, _, p) in alive {
            if d2p(p, anchor) <= 9.0 {
                // home: an ordinary monster again (a zombie burns at dawn)
                self.vox_threat_release(id, None);
                if let Some(v) = self.vox.as_mut() {
                    v.rt.threat.mobs.remove(&id);
                }
            } else {
                self.vox_threat_walk(id, anchor, 1.0, now, true);
            }
        }
    }

    /// The end of a village's live threat: what is left of it are ordinary monsters (vanilla goals, free to despawn), the runtime goes.
    fn vox_threat_finish(&mut self, vid: i32) {
        let mut ids: Vec<(u64, bool)> = self.vox.as_ref().map(|v| v.rt.threat.mobs.iter().filter(|(_, m)| m.vid == vid).map(|(i, m)| (*i, m.released)).collect()).unwrap_or_default();
        ids.sort_unstable();
        for (id, released) in ids {
            // VOX-SIEGE hook e: a left-over sapper is never released as an ordinary creeper
            if self.vox_siege_straggler(id) {
                if let Some(v) = self.vox.as_mut() {
                    v.rt.threat.mobs.remove(&id);
                }
                continue;
            }
            if !released {
                self.vox_threat_release(id, None);
            }
            self.vox_threat_with_mob(id, |_, m| m.living.can_despawn = true);
            if let Some(v) = self.vox.as_mut() {
                v.rt.threat.mobs.remove(&id);
            }
        }
        if let Some(v) = self.vox.as_mut() {
            v.rt.threat.live.remove(&vid);
            v.rt.threat.siege.remove(&vid);
            v.rt.threat.fetch.remove(&vid);
        }
    }

    // ---------------------------------------------------------------- the damage and the ledger

    /// A threat is about to break the block at (x, y, z): records it and, only if the ledger took it, removes it WITHOUT a block drop (the ledger is
    /// where the block is). A container's contents drop as items, as vanilla does when its block goes (`block_entity_on_removed`); the container
    /// comes back empty. Returns whether the block was removed. A protected block, a full ledger, an unloaded cell: `false`, and the caller's mob
    /// gives up on that block.
    pub(in crate::world) fn vox_threat_break(&mut self, vi: usize, x: i32, y: i32, z: i32, cause: damage::Cause) -> bool {
        let id = self.vox_block(x, y, z);
        if id <= 0 {
            return false;
        }
        let meta = self.get_block_metadata(x, y, z);
        // a door is recorded and removed by its lower half
        let (y, id, meta) = if damage::upper_door(id, meta) { (y - 1, self.get_block(x, y - 1, z), self.get_block_metadata(x, y - 1, z)) } else { (y, id, meta) };
        if damage::protected(id, self.vox_threat_station(id, x, y, z)) {
            return false;
        }
        let (now, day) = (self.time, self.day_time / 24000);
        let Some(rec) = self.vox.as_mut().and_then(|v| v.villages.get_mut(vi)) else { return false };
        let event = if rec.threat.act == Act::Idle { day } else { rec.threat.day };
        if !rec.threat.ledger.record(damage::Entry::broken([x, y, z], id, meta, cause), event, now) {
            return false;
        }
        self.vox_threat_dirty();
        // flags 2 then 3: the upper half of a door goes first (no update order can make an item; the door item drops from the lower half only)
        if matches!(id, 64 | 71) {
            self.set_block_with_metadata(x, y + 1, z, 0, 0, 2);
        }
        self.set_block_with_metadata(x, y, z, 0, 0, 3);
        true
    }

    /// Ramp dirt: recorded as an ADDED block, then placed. `false`: the cell is not free or the ramp is at its cap.
    pub(in crate::world) fn vox_threat_ramp_place(&mut self, vi: usize, x: i32, y: i32, z: i32) -> bool {
        // VOX-SIEGE hook g: the ramp's dirt is the horde's own list (the siege works), NOT a ledger entry: the masons never dig it away, it
        // crumbles when the siege is over (`damage::Entry::ramp` and `added` entries are only read from older saves now)
        self.vox_siege_ramp_place(vi, x, y, z)
    }

    /// The blocks a blast of `power` at `c` would take (a sphere of radius `power * 1.3`, never larger than vanilla's rays reach at that power),
    /// filtered by `damage::filter_blast` (protected blocks, air, plants out; nearest first; at most `max`).
    fn vox_threat_blast_cells(&mut self, c: [i32; 3], power: f32, max: usize) -> Vec<damage::Entry> {
        let r = (power * 1.3).ceil() as i32;
        let mut cells = Vec::new();
        for dx in -r..=r {
            for dy in -r..=r {
                for dz in -r..=r {
                    if dx * dx + dy * dy + dz * dz > r * r {
                        continue;
                    }
                    let (bx, by, bz) = (c[0] + dx, c[1] + dy, c[2] + dz);
                    let id = self.vox_block(bx, by, bz);
                    if id > 0 {
                        let meta = self.get_block_metadata(bx, by, bz);
                        cells.push(([bx, by, bz], id, meta, self.vox_threat_station(id, bx, by, bz)));
                    }
                }
            }
        }
        damage::filter_blast(&cells, c, max)
    }

    /// Hook 4: the creeper `id` blows at (x, y, z). A sapper of a live siege: its planned blast (`vox_sapper_blast`), `true`. Anything else: `false`
    /// (the caller's vanilla explosion).
    pub(in crate::world) fn vox_sapper_blast_by(&mut self, id: u64, x: f64, y: f64, z: f64) -> bool {
        let Some(mr) = self.vox.as_ref().and_then(|v| v.rt.threat.mobs.get(&id)).copied() else { return false };
        if mr.role != Role::Sapper {
            return false;
        }
        let Some(vi) = self.vox_threat_vi(mr.vid) else { return false };
        let a = self.vox.as_ref().map(|v| v.villages[vi].threat.assault).unwrap_or_default();
        self.vox_sapper_blast(vi, Some(id), x, y, z, a.sapper_power().max(1.0), (a.breach_blocks as usize).clamp(1, th::sapper::MAX_BLOCKS));
        if let Some(v) = self.vox.as_mut() {
            v.rt.threat.mobs.remove(&id);
            if let Some(l) = v.rt.threat.live.get_mut(&mr.vid) {
                l.fired += 1;
            }
        }
        true
    }

    /// A SAPPER's blast at (x, y, z), instead of `explode`. Order (user 2026-11-17: recorded BEFORE the explosion; no item duplication; chests):
    ///  1. the candidate blocks of the blast's reach, filtered (`vox_threat_blast_cells`), at most `max` and the ledger's room;
    ///  2. each is recorded, then set to air with no block drop; a container's contents drop as items (vanilla), it comes back empty;
    ///  3. the vanilla explosion with `destructive = false`: sound, particles, knockback and entity damage (villagers take half), no block change,
    ///     no fire.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::world) fn vox_sapper_blast(&mut self, vi: usize, source: Option<u64>, x: f64, y: f64, z: f64, power: f32, max: usize) {
        let c = [x.floor() as i32, y.floor() as i32, z.floor() as i32];
        let room = self.vox.as_ref().and_then(|v| v.villages.get(vi)).map_or(0, |r| r.threat.ledger.room(r.threat.day)).min(max);
        for e in self.vox_threat_blast_cells(c, power, room) {
            self.vox_threat_break(vi, e.pos[0], e.pos[1], e.pos[2], damage::Cause::Blast);
        }
        if let Some(v) = self.vox.as_mut() {
            v.rt.threat.blast = true;
        }
        self.explode_ext(source, x, y, z, power, false);
        if let Some(v) = self.vox.as_mut() {
            v.rt.threat.blast = false;
        }
    }

    /// Hook 3a: the damage a villager takes while a sapper's blast is applied (`sapper::VILLAGER_DAMAGE_PCT`); else unchanged.
    pub(in crate::world) fn vox_threat_blast_scale(&self, amount: f32) -> f32 {
        if self.vox.as_ref().is_some_and(|v| v.rt.threat.blast) {
            amount * th::sapper::VILLAGER_DAMAGE_PCT as f32 / 100.0
        } else {
            amount
        }
    }

    /// Hook 3: may this lethal hit on a villager land? `true` = spare it (the caller leaves it at 1 HP; it flees with the vanilla panic). Only hits
    /// from THREAT mobs are asked (ordinary monsters kill as before); a guard is known by its last snapshot.
    pub(in crate::world) fn vox_threat_spare(&self, e: &EntityBase, attacker: u64) -> bool {
        let Some(vox) = self.vox.as_ref() else { return false };
        let Some(mr) = vox.rt.threat.mobs.get(&attacker) else { return false };
        let Some(rec) = vox.villages.iter().find(|r| r.id == mr.vid) else { return false };
        let guard = vox.snap.get(&e.network_id).is_some_and(|s| s.prof == Prof::Guard);
        let t = &rec.threat;
        !th::LossCaps::of(t.kind, rec.adults, rec.guards, t.livestock).may_kill(guard, t)
    }

    /// Hook 3b: a villager died; by a threat mob it counts against the threat's caps.
    pub(in crate::world) fn vox_threat_died(&mut self, e: &EntityBase, attacker: Option<super::super::mobs::Attacker>) {
        let Some(a) = attacker else { return };
        let Some(vox) = self.vox.as_mut() else { return };
        let Some(mr) = vox.rt.threat.mobs.get(&a.id).copied() else { return };
        let guard = vox.snap.get(&e.network_id).is_some_and(|s| s.prof == Prof::Guard);
        if let Some(rec) = vox.villages.iter_mut().find(|r| r.id == mr.vid) {
            if guard {
                rec.threat.lost_guards += 1;
            } else {
                rec.threat.lost_villagers += 1;
            }
        }
    }

    /// Hook 5: whether a zombie is a siege zombie (it breaks doors on every difficulty).
    pub(in crate::world) fn vox_threat_breaker(&self, id: u64) -> bool {
        self.vox.as_ref().is_some_and(|v| v.rt.threat.mobs.get(&id).is_some_and(|m| matches!(m.role, Role::Zombie | Role::Ramper)))
    }

    /// Hook 5: a siege zombie's door break is done: through the ledger (the masons rebuild it), with the vanilla break sound and particles. A full
    /// ledger leaves the door standing.
    pub(in crate::world) fn vox_threat_break_door(&mut self, id: u64, x: i32, y: i32, z: i32) {
        let Some(vid) = self.vox.as_ref().and_then(|v| v.rt.threat.mobs.get(&id)).map(|m| m.vid) else { return };
        let Some(vi) = self.vox_threat_vi(vid) else { return };
        let block = self.get_block(x, y, z);
        if self.vox_threat_break(vi, x, y, z, damage::Cause::Beaten) {
            self.entity_notify(EntityEvent::WorldEvent { event: 1012, x, y, z, data: 0, except: None });
            self.entity_notify(EntityEvent::WorldEvent { event: 2001, x, y, z, data: block, except: None });
        }
    }

    /// The bell, a bed or a VOX workstation: never broken by a threat (their stores are not items).
    fn vox_threat_station(&self, id: i32, x: i32, y: i32, z: i32) -> bool {
        id == BED || super::poi::is_poi_id(id) || self.vox.as_ref().is_some_and(|v| v.stores.contains_key(&[x, y, z]))
    }

    /// Hook 10: a block was written at (x, y, z). If the cell is in a village's ledger and what stands there now is somebody's build (the player's
    /// repair or another block), the entry is deleted: the cell is the player's, the masons never touch it. Ramp dirt that is no longer the
    /// threat's dirt is deleted the same way. Cost: one set lookup per block write while any ledger holds entries; nothing else.
    pub(in crate::world) fn vox_threat_block_changed(&mut self, x: i32, y: i32, z: i32) {
        // VOX-SIEGE hook h: a block written into a siege-works cell
        self.vox_siege_block_changed(x, y, z);
        let Some(vox) = self.vox.as_deref_mut() else { return };
        if vox.rt.threat.cells.is_none() {
            let s: HashSet<[i32; 3]> = vox.villages.iter().flat_map(|r| r.threat.ledger.entries.iter().map(|e| e.pos)).collect();
            vox.rt.threat.cells = Some(s);
        }
        let hit = vox.rt.threat.cells.as_ref().is_some_and(|s| !s.is_empty() && (s.contains(&[x, y, z]) || s.contains(&[x, y - 1, z])));
        if !hit {
            return;
        }
        let id = self.get_block(x, y, z);
        let Some(vox) = self.vox.as_deref_mut() else { return };
        let mut changed = false;
        for rec in vox.villages.iter_mut() {
            let l = &mut rec.threat.ledger;
            if let Some(e) = l.entries.iter().find(|e| e.pos == [x, y, z]).copied() {
                let theirs = if e.added { id != e.id } else { !damage::junk(id) };
                if theirs {
                    changed |= l.remove(e.pos);
                }
            } else if let Some(e) = l.entries.iter().find(|e| e.pos == [x, y - 1, z] && !e.added && matches!(e.id, 64 | 71)).copied() {
                // the upper half of a recorded door: the player built there
                if !damage::junk(id) {
                    changed |= l.remove(e.pos);
                }
            }
        }
        if changed {
            vox.rt.threat.cells = None;
        }
    }

    // ---------------------------------------------------------------- the masons

    /// Whether a mason has repairs to do now: its village's ledger holds entries, no strike and no alarm, and its day's quota is not used up.
    pub(in crate::world) fn vox_threat_repair_wanted(&self, e: &EntityBase, ax: &AnimalCtx) -> bool {
        let Some(vox) = self.vox.as_ref() else { return false };
        if vox.villages.iter().all(|r| r.threat.ledger.is_empty()) {
            return false;
        }
        let Some(ri) = ax.vil.village.and_then(|a| self.vox_rec_of_arena(a)) else { return false };
        let rec = &vox.villages[ri];
        if rec.threat.act == Act::Strike || rec.threat.ledger.is_empty() || crate::vox_ext::events::alarm_active(vox.rt.alarm.get(&rec.id).copied(), self.time) {
            return false;
        }
        let day = self.day_time / 24000;
        vox.rt.threat.quota.get(&e.id).is_none_or(|&(d, n)| d != day || n < damage::PER_MASON_PER_DAY)
    }

    /// Hook 8: the mason's repair pick: its claimed entry, else the next in repair order that no other mason holds (claims are runtime: after a
    /// load, an alarm or the mason's death the entry is free again). Only masons repair; no materials are fetched or used.
    pub(in crate::world) fn vox_threat_repair_pick(&mut self, e: &EntityBase, ax: &AnimalCtx) -> Option<(u8, (i32, i32, i32))> {
        let now = self.time;
        let ri = ax.vil.village.and_then(|a| self.vox_rec_of_arena(a))?;
        let vox = self.vox.as_deref_mut()?;
        let (villages, rt) = (&mut vox.villages, &mut vox.rt.threat);
        let rec = villages.get_mut(ri)?;
        let mine = rt.claims.iter().filter(|(p, (m, until))| *m == e.id && *until > now && rec.threat.ledger.has(**p)).map(|(p, _)| *p).min();
        let pos = match mine {
            Some(p) => p,
            None => {
                let bell = [rec.center.0, rec.center.1, rec.center.2];
                let claims = &rt.claims;
                rec.threat.ledger.next(bell, &|p| claims.get(&p).is_some_and(|(m, until)| *m != e.id && *until > now))?.pos
            }
        };
        rt.claims.retain(|p, (m, _)| *m != e.id || *p == pos);
        rt.claims.insert(pos, (e.id, now + damage::CLAIM_TICKS));
        rec.threat.ledger.set_state(pos, damage::State::InRepair);
        Some((PHASE_REPAIR, (pos[0], pos[1], pos[2])))
    }

    /// Hook 8b: the `PHASE_REPAIR` goal tick. The walk to a stand cell beside the damaged cell, then the work pose there for `damage::PLACE_TICKS`
    /// (the arm swings), then the block appears (`vox_threat_repair_do`). An unreachable cell is given up for the job's wait (`unreach`).
    #[allow(clippy::too_many_arguments)]
    pub(in crate::world) fn vox_threat_repair_tick(
        &mut self,
        e: &EntityBase,
        l: &mut LivingBase,
        nav: &mut Navigation,
        look: &mut LookControl,
        ax: &mut AnimalCtx,
        target: (i32, i32, i32),
        stand: &mut Option<(i32, i32, i32)>,
        timer: &mut i32,
    ) {
        let (tx, ty, tz) = target;
        let pos = [tx, ty, tz];
        let now = self.time;
        if dist2(e, f64::from(tx) + 0.5, f64::from(ty) + 0.5, f64::from(tz) + 0.5) > 3.5 * 3.5 {
            let s = match *stand {
                Some(s) => s,
                None => {
                    let s = self.vox_approach(target);
                    *stand = Some(s);
                    s
                }
            };
            *timer -= 1;
            if *timer <= 0 || nav.is_done() {
                *timer = 40;
                if !self.vox_walk_to(e, l, nav, (f64::from(s.0) + 0.5, f64::from(s.1), f64::from(s.2) + 0.5), self.vox_pace(e, ax), ax.safe_fall) && self.vox_walk_gave_up(e.id) {
                    self.vox_unreach_set(e.id, unreach::JOB);
                    if let Some(v) = self.vox.as_mut() {
                        v.rt.threat.claims.remove(&pos);
                    }
                }
            }
            super::show::set_activity(ax, act::IDLE);
            if let Some(v) = self.vox.as_mut() {
                v.rt.threat.work_from.remove(&e.id);
            }
            return;
        }
        nav.path = None;
        look.look_at(f64::from(tx) + 0.5, f64::from(ty) + 0.5, f64::from(tz) + 0.5, 10.0, 30.0);
        super::show::set_activity(ax, act::WORK);
        let Some(started) = self.vox.as_mut().map(|v| *v.rt.threat.work_from.entry(e.id).or_insert(now)) else { return };
        if (now - started) % 10 == 0 {
            self.entity_notify(EntityEvent::Swing { entity: e.network_id });
        }
        if now - started < i64::from(damage::PLACE_TICKS) {
            return;
        }
        let ri = ax.vil.village.and_then(|a| self.vox_rec_of_arena(a));
        let entry = ri.and_then(|ri| self.vox.as_ref().and_then(|v| v.villages[ri].threat.ledger.entries.iter().find(|e| e.pos == pos).copied()));
        let finished = match (ri, entry) {
            (Some(ri), Some(en)) => self.vox_threat_repair_do(ri, en),
            _ => true,
        };
        let day = self.day_time / 24000;
        if let Some(v) = self.vox.as_mut() {
            let rt = &mut v.rt.threat;
            rt.work_from.remove(&e.id);
            rt.claims.remove(&pos);
            if finished {
                let q = rt.quota.entry(e.id).or_insert((day, 0));
                if q.0 != day {
                    *q = (day, 0);
                }
                q.1 += 1;
            }
        }
    }

    /// The mason's work time at the entry is over: do it now. The world decides (`damage::check`), so the player always wins: the player's own
    /// repair, a different block the player put there, or a demolished surrounding all delete the entry and change nothing. Returns whether the
    /// entry is finished (done or dropped); `false` = not now (unloaded, or its footing is not rebuilt yet).
    pub(in crate::world) fn vox_threat_repair_do(&mut self, vi: usize, e: damage::Entry) -> bool {
        let [x, y, z] = e.pos;
        let now_id = self.vox_block(x, y, z);
        if now_id < 0 {
            return false;
        }
        let ledger_has = |w: &World, p: [i32; 3]| w.vox.as_ref().and_then(|v| v.villages.get(vi)).is_some_and(|r| r.threat.ledger.has(p));
        let below = ledger_has(self, [x, y - 1, z]) && damage::junk(self.vox_block(x, y - 1, z));
        let mut orphan = true;
        for (dx, dy, dz) in [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)] {
            let p = [x + dx, y + dy, z + dz];
            if !damage::junk(self.vox_block(p[0], p[1], p[2])) || ledger_has(self, p) {
                orphan = false;
                break;
            }
        }
        match damage::check(&e, now_id, below, orphan) {
            damage::Action::Wait => {
                if let Some(rec) = self.vox.as_mut().and_then(|v| v.villages.get_mut(vi)) {
                    rec.threat.ledger.set_state(e.pos, damage::State::Waiting);
                }
                return false;
            }
            damage::Action::Drop => {}
            damage::Action::Remove => {
                self.set_block_with_metadata(x, y, z, 0, 0, 3);
            }
            damage::Action::Place => {
                if matches!(e.id, 64 | 71) {
                    if damage::junk(self.vox_block(x, y + 1, z)) {
                        self.set_block_with_metadata(x, y, z, e.id, e.meta, 2);
                        self.set_block_with_metadata(x, y + 1, z, e.id, 8, 3);
                    }
                    // else: the player built where the upper half was; the door is dropped, the player's block stays
                } else {
                    // a container comes back EMPTY: a fresh block entity (TODO(threats, verify at the compile): that `set_block_with_metadata`
                    // creates it for 54 / 61 / 23 / 158 / 154 / 117 as the placement path does)
                    self.set_block_with_metadata(x, y, z, e.id, e.meta, 3);
                }
            }
        }
        if let Some(rec) = self.vox.as_mut().and_then(|v| v.villages.get_mut(vi)) {
            rec.threat.ledger.remove(e.pos);
        }
        self.vox_threat_dirty();
        true
    }

    /// The masons' credited work of the days the village was unloaded, applied once its centre chunk is loaded: `credit` entries in repair order,
    /// each through the same `vox_threat_repair_do` (so the player's edits made since count here too). An entry in a chunk that is still unloaded
    /// keeps its credit for the next look.
    pub(in crate::world) fn vox_threat_apply_credit(&mut self, vi: usize) {
        let Some(rec) = self.vox.as_ref().and_then(|v| v.villages.get(vi)) else { return };
        if rec.threat.ledger.credit <= 0 {
            return;
        }
        let bell = [rec.center.0, rec.center.1, rec.center.2];
        let mut left = rec.threat.ledger.credit;
        let mut skipped: Vec<[i32; 3]> = Vec::new();
        while left > 0 {
            let next = self.vox.as_ref().and_then(|v| v.villages.get(vi)).and_then(|r| r.threat.ledger.next(bell, &|p| skipped.contains(&p)));
            let Some(e) = next else { break };
            if self.vox_threat_repair_do(vi, e) {
                left -= 1;
            } else {
                skipped.push(e.pos);
            }
        }
        if let Some(rec) = self.vox.as_mut().and_then(|v| v.villages.get_mut(vi)) {
            rec.threat.ledger.credit = left.min(rec.threat.ledger.entries.len() as i32);
        }
    }

    // ---------------------------------------------------------------- who knows, and the bell

    /// The awareness runs out (`aware::step`): a rung alarm after its time, a Consul who hid after an alarm's length.
    fn vox_threat_aware_tick(&mut self, now: i64) {
        let Some(vox) = self.vox.as_mut() else { return };
        let t = &mut vox.rt.threat;
        if t.aware.is_empty() {
            return;
        }
        let mut quiet = Vec::new();
        for (vid, a) in t.aware.iter_mut() {
            *a = aware::step(*a, now, false, None, 0);
            if *a == aware::Aware::Quiet {
                quiet.push(*vid);
            }
        }
        for vid in quiet {
            t.aware.remove(&vid);
            t.consul_hide.remove(&vid);
            t.fetch.remove(&vid);
        }
    }

    /// The Consul learned of a threat (his eyes, or the fetching guard reached him).
    fn vox_threat_consul_learns(&mut self, vid: i32, fetcher: u64) {
        let now = self.time;
        let Some(vox) = self.vox.as_mut() else { return };
        let a = vox.rt.threat.aware.get(&vid).copied().unwrap_or_default();
        let n = aware::step(a, now, true, None, fetcher);
        if n != aware::Aware::Quiet {
            vox.rt.threat.aware.insert(vid, n);
        }
    }

    /// Whether the eyes at `e` see the point `p` (a mob's feet; its body's middle is looked at).
    fn vox_threat_los(&mut self, e: &EntityBase, p: [f64; 3]) -> bool {
        self.ray_trace((e.x, e.y + 1.62, e.z), (p[0], p[1] + 1.5, p[2])).is_none()
    }

    /// Hook 6: a monster is inside the village and no alarm rings: the Consul knows if he sees one within `aware::CIVILIAN_RANGE`.
    pub(in crate::world) fn vox_threat_hostile_seen(&mut self, ri: usize) {
        let now = self.time;
        let Some(vox) = self.vox.as_ref() else { return };
        let Some(vid) = vox.villages.get(ri).map(|r| r.id) else { return };
        let Some(&(_, cell, at)) = vox.rt.threat.consul.get(&vid) else { return };
        if now - at > CONSUL_STALE || vox.rt.threat.aware.contains_key(&vid) {
            return;
        }
        let r2 = f64::from(aware::CIVILIAN_RANGE).powi(2);
        let eye = [f64::from(cell[0]) + 0.5, f64::from(cell[1]) + 1.62, f64::from(cell[2]) + 0.5];
        let near: Vec<(f64, f64, f64)> = vox
            .rt
            .hostiles
            .as_ref()
            .map(|h| h.2.iter().copied().filter(|&(x, y, z)| (x - eye[0]).powi(2) + (y - eye[1]).powi(2) + (z - eye[2]).powi(2) <= r2).collect())
            .unwrap_or_default();
        for (x, y, z) in near {
            if self.ray_trace((eye[0], eye[1], eye[2]), (x, y + 1.5, z)).is_none() {
                self.vox_threat_consul_learns(vid, 0);
                return;
            }
        }
    }

    /// Hook 7: the threat part of a villager's pick. The Consul who knows runs to the bell (or, cut off, home); a villager that sees a threat mob
    /// within `aware::CIVILIAN_RANGE` runs home (it tells nobody); after a false ring at night the villagers near the bell stop and look around.
    pub(in crate::world) fn vox_threat_pick(&mut self, v: &VoxVillager, ax: &AnimalCtx, e: &EntityBase) -> Option<(u8, (i32, i32, i32))> {
        if ax.age < 0 {
            return None;
        }
        let now = self.time;
        let consul = v.prof == Prof::Consul;
        let (vid, near, look, spotted, hide) = {
            let vox = self.vox.as_ref()?;
            let rt = &vox.rt.threat;
            if !consul && rt.live.is_empty() && rt.look_until.is_empty() {
                return None;
            }
            let ri = self.vox_rec_of_arena(ax.vil.village?)?;
            let vid = vox.villages.get(ri)?.id;
            let r2 = f64::from(aware::CIVILIAN_RANGE).powi(2);
            let d = |p: &[f64; 3]| (p[0] - e.x).powi(2) + (p[1] - e.y).powi(2) + (p[2] - e.z).powi(2);
            let near = rt.live.get(&vid).filter(|l| l.struck).and_then(|l| l.positions.iter().filter(|p| d(*p) <= r2).min_by(|a, b| d(*a).total_cmp(&d(*b))).copied());
            (vid, near, rt.look_until.get(&vid).is_some_and(|&t| t > now), matches!(rt.aware.get(&vid), Some(aware::Aware::Spotted { .. })), rt.consul_hide.contains(&vid))
        };
        let pos = |p: [i32; 3]| (p[0], p[1], p[2]);
        let here = [floor_d(e.x), floor_d(e.y), floor_d(e.z)];
        if consul {
            if let Some(vox) = self.vox.as_mut() {
                vox.rt.threat.consul.insert(vid, (e.id, here, now));
            }
            let mut knows = spotted;
            if !knows {
                if let Some(p) = near {
                    if self.vox_threat_los(e, p) {
                        self.vox_threat_consul_learns(vid, 0);
                        knows = true;
                    }
                }
            }
            if knows {
                let unreachable = hide || self.vox_unreach_mask(e.id) & unreach::bit(unreach::EVENT) != 0;
                let facts = aware::ConsulFacts { knows: true, bell_dist: v.bell.map(|b| dist2(e, f64::from(b[0]) + 0.5, f64::from(b[1]), f64::from(b[2]) + 0.5).sqrt()), unreachable, wounded: false, already_rung: false };
                match aware::consul_step(&facts) {
                    aware::ConsulStep::ToBell | aware::ConsulStep::Ring => return v.bell.map(|b| (PHASE_EVENT, pos(b))),
                    aware::ConsulStep::Hide => return v.bed.map(|b| (PHASE_EVENT, pos(b))),
                    aware::ConsulStep::Unaware => {}
                }
            }
        }
        if v.prof != Prof::Guard {
            if let (Some(p), Some(bed)) = (near, v.bed) {
                if self.vox_threat_los(e, p) {
                    // home, indoors: in bed at night, standing at it by day
                    let tod = self.day_time.rem_euclid(24000);
                    let phase = if (13_000..23_000).contains(&tod) { PHASE_SLEEP } else { PHASE_EVENT };
                    return Some((phase, pos(bed)));
                }
            }
        }
        if look && v.bell.is_some_and(|b| dist2(e, f64::from(b[0]) + 0.5, f64::from(b[1]), f64::from(b[2]) + 0.5) <= 16.0 * 16.0) {
            return Some((PHASE_EVENT, pos(here)));
        }
        None
    }

    /// Hook 7c: the guard part. The one guard sent for the Consul goes on to him (at night to his bed) and, there, he knows; any other on-duty guard
    /// looks for the threat's anchor every `aware::LOOK_EVERY` ticks (staggered) while a live threat is near: a first sighting far out sends it
    /// for the Consul when he does not know yet (`aware::guard_move`); else the guard fights as before (`None`).
    pub(in crate::world) fn vox_threat_guard_pick(&mut self, e: &EntityBase, v: &VoxVillager, ax: &AnimalCtx, tod: i32) -> Option<(u8, (i32, i32, i32))> {
        let now = self.time;
        let (vid, center_y, fetch, consul, anchor, knows) = {
            let vox = self.vox.as_ref()?;
            let rt = &vox.rt.threat;
            if rt.live.is_empty() && rt.fetch.is_empty() {
                return None;
            }
            let ri = self.vox_rec_of_arena(ax.vil.village?)?;
            let rec = vox.villages.get(ri)?;
            let vid = rec.id;
            let consul = rt.consul.get(&vid).filter(|c| now - c.2 <= CONSUL_STALE).map(|c| c.1);
            let anchor = rt.live.get(&vid).map(|l| match l.positions.first() {
                Some(p) if l.struck => [floor_d(p[0]), floor_d(p[1]), floor_d(p[2])],
                _ => l.anchor,
            });
            let knows = rt.aware.contains_key(&vid);
            (vid, rec.center.1, rt.fetch.get(&vid).copied(), consul, anchor, knows)
        };
        let pos = |p: [i32; 3]| (p[0], p[1], p[2]);
        if let Some((gid, cell)) = fetch {
            if gid != e.id {
                // another guard is on the way; this one fights
                return None;
            }
            let target = consul.unwrap_or(cell);
            let given_up = self.vox_unreach_mask(e.id) & unreach::bit(unreach::EVENT) != 0;
            if knows || given_up || dist2(e, f64::from(target[0]) + 0.5, f64::from(target[1]), f64::from(target[2]) + 0.5) <= 3.5 * 3.5 {
                if !given_up && !knows {
                    self.vox_threat_consul_learns(vid, e.id);
                }
                if let Some(v) = self.vox.as_mut() {
                    v.rt.threat.fetch.remove(&vid);
                }
                return None;
            }
            return Some((PHASE_EVENT, pos(target)));
        }
        let anchor = anchor?;
        if (now / 10 + e.id as i64) % (aware::LOOK_EVERY / 10) != 0 {
            return None;
        }
        let high = e.y >= f64::from(center_y) + 3.0;
        let night = (13_000..23_000).contains(&tod);
        let ap = [f64::from(anchor[0]) + 0.5, f64::from(anchor[1]), f64::from(anchor[2]) + 0.5];
        let d2 = dist2(e, ap[0], ap[1], ap[2]);
        if !aware::sees(d2, aware::spot_range(high, night), || self.vox_threat_los(e, ap)) {
            return None;
        }
        let consul_dist = consul.map(|c| dist2(e, f64::from(c[0]) + 0.5, f64::from(c[1]), f64::from(c[2]) + 0.5).sqrt());
        let on_wall = high && v.flags & flag::ARCHER != 0;
        match (aware::guard_move(d2.sqrt(), consul_dist, knows, false, on_wall), consul) {
            (aware::GuardMove::Fetch, Some(c)) => {
                if let Some(v) = self.vox.as_mut() {
                    v.rt.threat.fetch.insert(vid, (e.id, c));
                }
                Some((PHASE_EVENT, pos(c)))
            }
            _ => None,
        }
    }

    /// Hook 7b: the Consul's `PHASE_EVENT` at his bell while he knows of a threat: he rings (the alarm; the existing ringer show tolls on), or, below
    /// 35 % health, gives up and goes home. `true`: the caller's tick ends here.
    pub(in crate::world) fn vox_threat_consul_at_bell(&mut self, _e: &EntityBase, l: &LivingBase, ax: &AnimalCtx, ri: usize, target: (i32, i32, i32)) -> bool {
        let Some(v) = ax.vil.vox.as_deref() else { return false };
        if v.prof != Prof::Consul || v.bell.map(|b| (b[0], b[1], b[2])) != Some(target) {
            return false;
        }
        let Some(vid) = self.vox.as_ref().and_then(|x| x.villages.get(ri)).map(|r| r.id) else { return false };
        if !self.vox.as_ref().is_some_and(|x| matches!(x.rt.threat.aware.get(&vid), Some(aware::Aware::Spotted { .. }))) {
            return false;
        }
        if l.health < l.max_health * 0.35 {
            if let Some(x) = self.vox.as_mut() {
                x.rt.threat.consul_hide.insert(vid);
            }
            return true;
        }
        let bed = v.bed;
        self.vox_threat_bell_rung(ri, [target.0, target.1, target.2], false, true, bed);
        false
    }

    /// Hook 6b and the Consul's ring: the bell at `bell` of village record `ri` was rung. `aware::ring` decides: `Alarm` sets the alarm (today's
    /// alarm behaviour for `aware::ALARM_TICKS`; the Consul tolls on as the ringer, a player's ring has no ringer) and the awareness `Rung` with the
    /// threat's side; `LookAround` (a player's false ring at night) the short show; `Plain` / `Ignored` change nothing.
    pub(in crate::world) fn vox_threat_bell_rung(&mut self, ri: usize, bell: [i32; 3], by_player: bool, by_consul: bool, ringer_bed: Option<[i32; 3]>) {
        let (now, day, tod) = (self.time, self.day_time / 24000, self.day_time.rem_euclid(24000));
        let Some(vox) = self.vox.as_ref() else { return };
        let Some(rec) = vox.villages.get(ri) else { return };
        let vid = rec.id;
        let rt = &vox.rt.threat;
        let ar = f64::from(aware::ANCHOR_RANGE).powi(2);
        let near_anchor = matches!(rec.threat.act, Act::Tell | Act::Strike) && rt.live.get(&vid).is_some_and(|l| d2p([f64::from(bell[0]), f64::from(bell[1]), f64::from(bell[2])], l.anchor) <= ar);
        let seen = rt.seen.get(&vid).is_some_and(|&t| now - t <= 40 && t <= now);
        let fr = rt.false_rings.get(&vid).filter(|x| x.0 == day).map_or(0, |x| x.1);
        let (side, cooldown) = (rec.threat.side, i64::from(vox.cfg.events_alarm_cooldown));
        match aware::ring(by_player, by_consul, near_anchor || seen, fr) {
            aware::Ring::Alarm => {
                let until = now + aware::ALARM_TICKS;
                let Some(vox) = self.vox.as_mut() else { return };
                vox.rt.alarm.insert(vid, (until, until + cooldown));
                vox.rt.threat.aware.insert(vid, aware::Aware::Rung { until, side });
                vox.rt.threat.consul_hide.remove(&vid);
                vox.rt.threat.fetch.remove(&vid);
                self.vox_alarm_set_ringer(vid, if by_consul { ringer_bed } else { None });
                if by_consul {
                    self.vox_sound_at((bell[0], bell[1], bell[2]), super::events::BELL_RING, 3.0, 0.9);
                }
            }
            // (a ring by day is the gather's call, not a false alarm: it is not counted)
            aware::Ring::LookAround | aware::Ring::Ignored if (13_000..23_000).contains(&tod) => {
                let Some(vox) = self.vox.as_mut() else { return };
                let n = fr.saturating_add(1);
                vox.rt.threat.false_rings.insert(vid, (day, n));
                if fr == 0 {
                    vox.rt.threat.look_until.insert(vid, now + aware::LOOK_TICKS);
                }
            }
            aware::Ring::LookAround | aware::Ring::Ignored | aware::Ring::Plain => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block_entity::BlockEntity;
    use crate::vox_ext::types::tier;
    use crate::vox_ext::{VoxVillage, VoxWorld};
    use std::sync::Arc;

    /// Stone up to y 63 (feet at 64) over chunks -4..=4, a VOX village at (8, 64, 8) with radius 16.
    fn world() -> World {
        let mut w = World::new(true);
        let mut blocks = vec![0u8; 16 * 16 * 256];
        for bx in 0..16 {
            for bz in 0..16 {
                for y in 0..64 {
                    blocks[bx << 11 | bz << 7 | y] = 1;
                }
            }
        }
        for cx in -4..=4 {
            for cz in -4..=4 {
                w.insert_chunk(crate::chunk::Chunk::from_blocks(&blocks, cx, cz, true));
            }
        }
        let cfg = Arc::new(VoxConfig::default());
        let mut vox = VoxWorld::new(cfg);
        vox.villages.push(VoxVillage { id: 1, center: (8, 64, 8), radius: 16, adults: 24, guards: 4, tier: tier::TOWN, ..Default::default() });
        w.vox = Some(Box::new(vox));
        w.time = 1_000;
        w.day_time = 24_000 * 20 + 100;
        w
    }

    fn rec(w: &World) -> &VoxVillage {
        &w.vox.as_ref().expect("VOX").villages[0]
    }

    fn items(w: &World) -> i32 {
        w.entity_map.values().filter_map(|e| match e {
            Entity::Item(i) if !i.base.removed => Some(i.stack.size),
            _ => None,
        }).sum()
    }

    fn put(w: &mut World, x: i32, y: i32, z: i32, id: i32, meta: i32) {
        w.set_block_with_metadata(x, y, z, id, meta, 3);
    }

    /// A ring wall of `id`, `h` high, around the village at radius 14 (a square), with an optional gate on the north side.
    fn wall(w: &mut World, id: i32, h: i32, gate: bool) {
        for k in -14..=14 {
            for y in 64..64 + h {
                for (x, z) in [(8 + k, 8 - 14), (8 + k, 8 + 14), (8 - 14, 8 + k), (8 + 14, 8 + k)] {
                    put(w, x, y, z, id, 0);
                }
            }
        }
        if gate {
            put(w, 8, 64, 8 - 14, 107, 0);
            for y in 65..64 + h {
                put(w, 8, y, 8 - 14, 0, 0);
            }
        }
    }

    #[test]
    fn a_fresh_record_starts_its_clock_and_a_threat_comes_within_the_moon_month() {
        let mut w = world();
        let cfg = w.vox.as_ref().unwrap().cfg.clone();
        let first = 20;
        w.vox_threat_dawn(&cfg, 0, first);
        assert_eq!((rec(&w).threat.last_end_day, rec(&w).threat.born_day, rec(&w).threat.act), (first, first, Act::Idle));
        // a second call the same day changes nothing
        w.vox_threat_dawn(&cfg, 0, first);
        assert_eq!(rec(&w).threat.dawn_day, first + 1);
        let mut struck = None;
        for day in first + 1..=first + 9 {
            w.day_time = day * 24_000 + 100;
            w.vox_threat_dawn(&cfg, 0, day);
            if rec(&w).threat.act == Act::Tell {
                struck = Some(day);
                break;
            }
        }
        let day = struck.expect("a threat within the moon month");
        assert!(day - first >= 3, "never in the first two days");
        let t = &rec(&w).threat;
        assert!(t.points > 0 && t.points == t.assault.points() && t.points_left == t.points);
        assert!(t.defences.is_some(), "a loaded village is measured when the roll hits");
    }

    #[test]
    fn the_overhaul_off_has_no_threat_state() {
        let mut w = world();
        w.vox = None;
        w.vox_threat_tick();
        w.vox_threat_block_changed(0, 64, 0);
        assert!(w.vox.is_none());
    }

    #[test]
    fn the_measurement_sees_an_open_village_a_wall_and_its_gate() {
        let mut w = world();
        let (d, _, _) = w.vox_threat_measure(0, 0).expect("measured");
        assert_eq!((d.wall_pct, d.gaps, d.gate), (0, 0, false));
        wall(&mut w, 98, 3, true);
        let (d, p, gap) = w.vox_threat_measure(0, 0).expect("measured");
        assert_eq!(d.wall_pct, 100, "{d:?}");
        assert!(d.gate && gap.is_none());
        assert_eq!(p.gate, Some([8, 64, 8 - 14]));
        assert_eq!(p.out, (0, -1), "north is -z");
        let (d, p, _) = w.vox_threat_measure(0, 2).expect("measured");
        assert_eq!((d.wall_height, d.wall_thick, d.weak_wall), (3, 1, false), "{p:?}");
        // a dirt wall is weak
        let mut w = world();
        wall(&mut w, 3, 2, false);
        let (d, _, _) = w.vox_threat_measure(0, 4).expect("measured");
        assert!(d.weak_wall && !d.gate);
    }

    #[test]
    fn a_broken_block_is_recorded_once_drops_nothing_and_a_door_goes_whole() {
        let mut w = world();
        w.entities_ticked = true;
        put(&mut w, 2, 64, 2, 98, 0);
        assert!(w.vox_threat_break(0, 2, 64, 2, damage::Cause::Beaten));
        assert_eq!(w.get_block(2, 64, 2), 0);
        assert_eq!(items(&w), 0, "the ledger is where the block is");
        assert_eq!(rec(&w).threat.ledger.entries.len(), 1);
        put(&mut w, 4, 64, 4, 64, 1);
        put(&mut w, 4, 65, 4, 64, 8);
        assert!(w.vox_threat_break(0, 4, 65, 4, damage::Cause::Beaten), "by its upper half");
        assert_eq!((w.get_block(4, 64, 4), w.get_block(4, 65, 4)), (0, 0));
        let e = rec(&w).threat.ledger.entries[1];
        assert_eq!((e.pos, e.id, e.meta), ([4, 64, 4], 64, 1));
        assert_eq!(items(&w), 0);
        // the bell and a bed are never broken
        put(&mut w, 6, 65, 6, 1, 0);
        put(&mut w, 6, 64, 6, 216, 1);
        assert!(!w.vox_threat_break(0, 6, 64, 6, damage::Cause::Blast));
        assert_eq!(w.get_block(6, 64, 6), 216);
    }

    #[test]
    fn a_chest_in_a_blast_drops_its_contents_once_and_the_mason_brings_it_back_empty() {
        let mut w = world();
        w.entities_ticked = true;
        put(&mut w, 2, 64, 2, 54, 3);
        if let Some(BlockEntity::Chest(c)) = w.get_block_entity(2, 64, 2) {
            c.inventory[0] = Some(ItemStack::new(264, 5, 0));
        }
        assert!(w.vox_threat_break(0, 2, 64, 2, damage::Cause::Blast));
        assert_eq!(items(&w), 5, "the contents lie on the ground, once");
        let e = rec(&w).threat.ledger.entries[0];
        assert_eq!((e.id, e.meta), (54, 3));
        assert!(w.vox_threat_repair_do(0, e));
        assert_eq!((w.get_block(2, 64, 2), w.get_block_metadata(2, 64, 2)), (54, 3));
        match w.get_block_entity(2, 64, 2) {
            Some(BlockEntity::Chest(c)) => assert!(c.inventory.iter().all(|s| s.is_none()), "back empty"),
            other => panic!("a chest block entity: {other:?}"),
        }
        assert_eq!(items(&w), 5, "nothing doubled");
        assert!(rec(&w).threat.ledger.is_empty());
    }

    #[test]
    fn a_sapper_blast_takes_at_most_its_blocks_and_leaves_the_rest() {
        let mut w = world();
        w.entities_ticked = true;
        for x in 0..10 {
            for y in 64..68 {
                put(&mut w, x, y, 0, 98, 0);
            }
        }
        w.vox.as_mut().unwrap().villages[0].threat.day = 20;
        w.vox_sapper_blast(0, None, 5.5, 65.0, -0.5, 2.0, 8);
        let gone = (0..10).flat_map(|x| (64..68).map(move |y| (x, y))).filter(|&(x, y)| w.get_block(x, y, 0) == 0).count();
        assert_eq!(gone, 8);
        assert_eq!(rec(&w).threat.ledger.entries.len(), 8);
        assert_eq!(items(&w), 0);
        assert!(!w.vox.as_ref().unwrap().rt.threat.blast);
        // an ordinary creeper is not a sapper: the hook leaves it to vanilla
        assert!(!w.vox_sapper_blast_by(12345, 0.0, 64.0, 0.0));
    }

    #[test]
    fn the_masons_rebuild_bottom_up_and_the_player_always_wins() {
        let mut w = world();
        for y in 64..67 {
            put(&mut w, 3, y, 3, 98, 0);
            assert!(w.vox_threat_break(0, 3, y, 3, damage::Cause::Blast));
        }
        // the player fills the top cell himself: that entry is gone at once
        put(&mut w, 3, 66, 3, 57, 0);
        assert_eq!(rec(&w).threat.ledger.entries.len(), 2);
        let bell = [8, 64, 8];
        let first = rec(&w).threat.ledger.next(bell, &|_| false).unwrap();
        assert_eq!(first.pos, [3, 64, 3], "bottom up");
        assert!(w.vox_threat_repair_do(0, first));
        let second = rec(&w).threat.ledger.next(bell, &|_| false).unwrap();
        assert!(w.vox_threat_repair_do(0, second));
        assert_eq!((w.get_block(3, 64, 3), w.get_block(3, 65, 3), w.get_block(3, 66, 3)), (98, 98, 57), "the diamond block stays");
        assert!(rec(&w).threat.ledger.is_empty());
        // a repaired block the player breaks again is not repaired again
        put(&mut w, 3, 64, 3, 0, 0);
        assert!(rec(&w).threat.ledger.is_empty());
    }

    #[test]
    fn ramp_dirt_is_added_capped_and_dug_away() {
        let mut w = world();
        w.vox.as_mut().unwrap().villages[0].threat.assault.ramp_blocks = 2;
        w.vox.as_mut().unwrap().villages[0].threat.day = 20;
        assert!(w.vox_threat_ramp_place(0, 0, 64, 0));
        assert!(w.vox_threat_ramp_place(0, 1, 64, 0));
        assert!(!w.vox_threat_ramp_place(0, 2, 64, 0), "the ramp's cap");
        assert_eq!(w.get_block(0, 64, 0), 3);
        // VOX-SIEGE: the dirt is in the siege works, not in the ledger (the crumbling: `threat/siege.rs` tests)
        assert!(rec(&w).threat.ledger.is_empty());
        assert_eq!(rec(&w).threat.works.cells.len(), 2, "the dirt is still the horde's after its own write");
        // the player replaced one with cobble: it stays and the cell leaves the works
        put(&mut w, 1, 64, 0, 4, 0);
        assert_eq!(rec(&w).threat.works.cells, vec![[0, 64, 0]]);
        assert_eq!(w.get_block(1, 64, 0), 4);
    }

    #[test]
    fn an_unloaded_strike_is_fought_offscreen_and_applied_once_on_load() {
        let mut w = world();
        wall(&mut w, 3, 2, false);
        let (d, _, _) = w.vox_threat_measure(0, 2).unwrap();
        {
            let t = &mut w.vox.as_mut().unwrap().villages[0].threat;
            let a = th::Assault { zombies: 40, entry: Entry::WeakWall, beaten_blocks: 2, live: 12, ..Default::default() };
            *t = t.next(Kind::Siege, 20, 2, a);
            t.defences = Some(d);
            t.born_day = 1;
            t.last_end_day = 12;
        }
        w.vox_threat_offscreen(0, 20);
        let t = rec(&w).threat.clone();
        assert_eq!(t.act, Act::Aftermath);
        assert!(t.pending_blocks >= 1, "{t:?}");
        // the next look of a loaded village applies it, once
        w.vox_threat_apply_pending(0);
        let n = rec(&w).threat.ledger.entries.len();
        assert!(n >= 1 && n <= 2);
        assert_eq!(rec(&w).threat.pending_blocks, 0);
        w.vox_threat_apply_pending(0);
        assert_eq!(rec(&w).threat.ledger.entries.len(), n, "applied once");
    }

    #[test]
    fn an_unloaded_village_is_credited_its_masons_day() {
        let mut w = world();
        let cfg = w.vox.as_ref().unwrap().cfg.clone();
        for x in 0..20 {
            put(&mut w, x, 64, 20, 98, 0);
            assert!(w.vox_threat_break(0, x, 64, 20, damage::Cause::Blast));
        }
        {
            let t = &mut w.vox.as_mut().unwrap().villages[0].threat;
            (t.masons, t.last_end_day, t.born_day, t.act) = (1, 19, 1, Act::Aftermath);
            // (the village's centre is far away and unloaded)
        }
        w.vox.as_mut().unwrap().villages[0].center = (10_000, 64, 10_000);
        w.vox_threat_dawn(&cfg, 0, 21);
        assert_eq!(rec(&w).threat.ledger.credit, damage::PER_MASON_PER_DAY);
        w.vox.as_mut().unwrap().villages[0].center = (8, 64, 8);
        w.vox_threat_apply_credit(0);
        assert_eq!(rec(&w).threat.ledger.entries.len(), 20 - damage::PER_MASON_PER_DAY as usize);
        assert_eq!(rec(&w).threat.ledger.credit, 0);
    }

    #[test]
    fn the_siege_musters_strikes_and_beats_through_the_gate() {
        let mut w = world();
        wall(&mut w, 98, 3, true);
        {
            let t = &mut w.vox.as_mut().unwrap().villages[0].threat;
            let a = th::Assault { zombies: 4, entry: Entry::Gate, live: 8, beaten_blocks: 6, breach_blocks: 12, sapper_power10: 20, ..Default::default() };
            *t = t.next(Kind::Siege, 20, 0, a);
            (t.born_day, t.last_end_day) = (1, 12);
        }
        w.day_time = 20 * 24_000 + SIEGE_MUSTER_TOD;
        w.vox_threat_tell_tick(0);
        let rt = &w.vox.as_ref().unwrap().rt.threat;
        let live = rt.live.get(&1).expect("live").clone();
        assert_eq!(live.entry, Entry::Gate, "re-judged with the walls it sees");
        assert!(live.anchor[2] < 8 - 16, "the muster is outside, north: {:?}", live.anchor);
        assert!(!rt.mobs.is_empty() && rt.mobs.values().all(|m| !m.released), "they stand at the muster, steered");
        for (id, _) in rt.mobs.iter() {
            let Some(Entity::PathMob(m)) = w.entity_map.get(id) else { panic!() };
            assert!(m.goals.goals.iter().all(|(_, g)| matches!(g, Goal::Swim)) && !m.living.can_despawn);
        }
        // the strike: the gate cell is the work; put a zombie at the gate and let the steps beat it
        w.day_time = 20 * 24_000 + SIEGE_STRIKE_TOD;
        w.vox_threat_strike_start(0);
        assert_eq!(rec(&w).threat.act, Act::Strike);
        let zid = *w.vox.as_ref().unwrap().rt.threat.mobs.iter().filter(|(_, m)| m.role == Role::Zombie).map(|(i, _)| i).min().expect("a zombie");
        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&zid) {
            // outside the gate (the gate cell is z -6, outside is -z)
            m.base.set_position(8.5, 64.0, 8.0 - 14.5);
        }
        for _ in 0..30 {
            w.time += 20;
            w.vox_threat_strike_tick(0);
            if w.get_block(8, 64, 8 - 14) == 0 {
                break;
            }
        }
        assert_eq!(w.get_block(8, 64, 8 - 14), 0, "the gate is beaten down");
        assert!(rec(&w).threat.ledger.has([8, 64, 8 - 14]));
        assert!(w.vox.as_ref().unwrap().rt.threat.live[&1].opened);
    }

    #[test]
    fn the_loss_caps_spare_a_villager_and_count_a_death() {
        let mut w = world();
        {
            let t = &mut w.vox.as_mut().unwrap().villages[0].threat;
            t.kind = Kind::Siege;
            t.act = Act::Strike;
        }
        w.vox.as_mut().unwrap().rt.threat.mobs.insert(77, MobRt { vid: 1, role: Role::Zombie, released: true });
        let mut v = EntityBase::new();
        v.network_id = 5;
        // town of 24 adults, 4 guards: 2 villagers may die
        assert!(!w.vox_threat_spare(&v, 77));
        let a = super::super::super::mobs::Attacker { id: 77, x: 0.0, y: 0.0, z: 0.0, player: false, living: true, looting: 0 };
        w.vox_threat_died(&v, Some(a));
        w.vox_threat_died(&v, Some(a));
        assert_eq!(rec(&w).threat.lost_villagers, 2);
        assert!(w.vox_threat_spare(&v, 77), "the cap is used up: the next lethal blow leaves 1 HP");
        assert!(!w.vox_threat_spare(&v, 78), "an ordinary monster kills as before");
    }

    #[test]
    fn only_the_consul_and_the_player_ring() {
        let mut w = world();
        put(&mut w, 8, 66, 8, 1, 0);
        put(&mut w, 8, 65, 8, 216, 1);
        // a false ring by night: the look-around, then ignored
        w.day_time = 20 * 24_000 + 16_000;
        w.vox_threat_bell_rung(0, [8, 65, 8], true, false, None);
        assert!(w.vox.as_ref().unwrap().rt.alarm.is_empty());
        assert!(w.vox.as_ref().unwrap().rt.threat.look_until.contains_key(&1));
        w.vox_threat_bell_rung(0, [8, 65, 8], true, false, None);
        assert_eq!(w.vox.as_ref().unwrap().rt.threat.false_rings[&1].1, 2);
        // a monster was seen inside: the player's ring is the alarm
        let now = w.time;
        w.vox.as_mut().unwrap().rt.threat.seen.insert(1, now);
        w.vox_threat_bell_rung(0, [8, 65, 8], true, false, None);
        assert!(crate::vox_ext::events::alarm_active(w.vox.as_ref().unwrap().rt.alarm.get(&1).copied(), now));
        assert!(matches!(w.vox.as_ref().unwrap().rt.threat.aware.get(&1), Some(aware::Aware::Rung { .. })));
        // a villager at the rope is no alarm
        let mut w2 = world();
        let now = w2.time;
        w2.vox.as_mut().unwrap().rt.threat.seen.insert(1, now);
        w2.vox_threat_bell_rung(0, [8, 65, 8], false, false, None);
        assert!(w2.vox.as_ref().unwrap().rt.alarm.is_empty());
        // the Consul who knows is the alarm, and he tolls on
        w2.vox_threat_bell_rung(0, [8, 65, 8], false, true, Some([1, 64, 1]));
        assert!(!w2.vox.as_ref().unwrap().rt.alarm.is_empty());
    }

    #[test]
    fn a_monster_inside_rings_nothing_by_itself() {
        let mut w = world();
        let cfg = w.vox.as_ref().unwrap().cfg.clone();
        put(&mut w, 8, 66, 8, 1, 0);
        put(&mut w, 8, 65, 8, 216, 1);
        w.day_time = 20 * 24_000 + 16_000;
        let z = w.new_animal(MobKind::Zombie, 6.5, 64.0, 6.5);
        w.add_entity_id(Entity::PathMob(z)).unwrap();
        // a player at the bell (the look runs only with one near)
        let mut p = w.new_server_player("p", (0, 64, 0), 0, 0);
        World::set_position_and_angles(&mut p.base, &mut p.living, 9.5, 64.0, 9.5, 0.0, 0.0);
        p.base.on_ground = true;
        let id = w.add_player_entity(Entity::Player(Box::new(p)));
        w.player_ids.push(id);
        w.players.push((9.5, 64.0, 9.5));
        w.vox_alarm_look(&cfg, 0);
        let vox = w.vox.as_ref().unwrap();
        assert!(vox.rt.alarm.is_empty(), "the old automatic ring is gone");
        assert!(vox.rt.threat.seen.contains_key(&1), "the look still tells the threats a monster is inside");
    }

    #[test]
    fn roles_spawn_in_proportion_and_sappers_lead_the_strike() {
        let a = th::Assault { zombies: 6, rampers: 2, skeletons: 2, spiders: 1, creepers: 1, witches: 1, ..Default::default() };
        let mut s = [0; 7];
        assert_eq!(next_role(&a, &s, true), Some(Role::Sapper));
        assert_ne!(next_role(&a, &s, false), Some(Role::Sapper), "no sapper in the muster");
        let mut n = 0;
        while let Some(r) = next_role(&a, &s, true) {
            s[r as usize] += 1;
            n += 1;
        }
        assert_eq!(s, planned(&a));
        assert_eq!(n, a.count());
        assert_eq!(scaled(&a, 0, 10).count(), 0);
        assert_eq!(scaled(&a, 10, 10), a);
    }
}
