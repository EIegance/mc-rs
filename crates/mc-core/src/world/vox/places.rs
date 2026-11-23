//! VOX places (`docs/extensions/villagers/PLACES.md`, slice P1; audit `U:/mcwt/reports/vox-life-audit-1123.md` F1-F4, F13): one spot reservation service per village.
//!
//! An *anchor* (the bell's heart, the bell's rope, a food stall) has a fixed list of *seats* built once a day. A villager claims one seat at a time (`place_claim`), the
//! running goal keeps it alive (`place_refresh`, every 20 ticks), the goal's end lets it go (`place_release`), and the standing villager asks where to look (`place_face`).
//! A full place never means "stand on the anchor" (rule S0): the claim answers `Full` (or a queue cell near a single-use place) and the caller keeps its own schedule.
//!
//! - **Heart.** The meeting area's open cells (`plaza.rs` flood, VOX-BELL-SPREAD), thinned once to a lattice (greedy in flood order, at least 2 apart, at least `seat_keep` blocks
//!   from the bell column). Seat order: centre 0 = the flood's order (nearest by the walk), the other centres of a big village = by distance.
//! - **Rope.** One or two cells beside the bell's floor cell, for the ringer (cap 1, a higher priority takes it).
//! - **Stall(i).** Seat 0 is the keeper's (the stall spot; the owner of a stall evicts a gatherer standing on it), the others are the four lattice seats nearest the stall (a
//!   third food role stands near the stall, audit F3), then two queue cells three blocks out.
//!
//! Occupancy is one village-wide grid (`taken`: seat cell -> holder), so the spacing test (no other group within Chebyshev 1) is 9 lookups, never an entity query or a scan of the
//! area (F13). Every pick walks `Vec`s in their built order and breaks ties by cell: no `HashMap` iteration decides anything, no `Random` draw. Holds live `TTL` ticks without a
//! refresh, and a seat whose holder is gone from the world is free at once. Runtime only, never saved: after a load the anchors rebuild lazily and the first to ask keeps the seat.

use super::plaza::{seat_keep, Plaza};
use super::*;
use std::collections::{HashMap, HashSet};

/// A block cell.
pub type PCell = [i32; 3];

/// The seats a claim looks at at most.
pub const TRIES: usize = 64;
/// Ticks a hold lives without a refresh.
pub const TTL: i64 = 100;
/// A villager that waits this long in a queue gives up (its own schedule, the unreach of its target).
pub const QUEUE_WAIT: i64 = 600;
/// Anchors besides the heart built per tick and world; past it the claim answers `Later`.
const SMALL_BUILDS: u8 = 8;
/// The holds are pruned at most this often, and only when there are more than `PRUNE_AT`.
const PRUNE_EVERY: i64 = 200;
const PRUNE_AT: usize = 64;
/// The group number of a stall's keeper and customers (`STALL_GROUP + stall`): they may stand side by side.
pub const STALL_GROUP: u16 = 0x8000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Heart,
    Rope,
    Stall(u8),
}

/// The key of an anchor: its kind and the cell it is built at (the bell, the stall's spot).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AnchorKey {
    pub kind: Kind,
    pub at: PCell,
}

/// Where a standing holder looks (`place_face`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    /// The anchor.
    Anchor,
    Point(PCell),
    /// The nearest villager within 8 blocks, the centre of its group when it stands alone.
    Neighbour,
    /// Away from the anchor.
    Outward,
}

/// Who may take a seat from whom: a claim of a higher priority takes a seat of a lower one only at a rope and at a stall keeper's seat.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Prio {
    Social,
    Need,
    Role,
    Owner,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seat {
    pub cell: PCell,
    pub face: Face,
}

/// The place a hold is at: a seat (its index in the anchor's list) or a queue position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pos {
    Seat(u16),
    Queue(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hold {
    pub anchor: u16,
    pub pos: Pos,
    pub prio: Prio,
    pub group: u16,
    pub centre: u8,
    pub last: i64,
    pub since: i64,
}

/// The answer of a claim.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Claim {
    Seat { cell: PCell, face: Face },
    Queue { cell: PCell, n: u8 },
    /// Nothing free: the caller keeps its own day (it never stands on the anchor).
    Full,
    /// The anchor is not built yet and this tick's build budget is spent (ask again at the next pick).
    Later,
}

#[derive(Clone, Debug)]
pub struct Anchor {
    pub key: AnchorKey,
    /// The cell villagers stand on under the anchor (the bell's floor); no seat is ever this cell or the anchor block.
    pub floor: PCell,
    pub seats: Vec<Seat>,
    /// The order the seats are tried in, by centre (indices into `seats`).
    pub by_centre: Vec<Vec<u16>>,
    /// The centres a group looks at when it stands alone.
    pub centres: Vec<PCell>,
    pub queue: Vec<PCell>,
    /// The villagers waiting for a seat, the head first.
    pub waiting: Vec<u64>,
    /// At most this many holders at once (0 = one per seat).
    pub cap: u8,
    /// A seat next to a seat of another group is crowded.
    pub spaced: bool,
    /// A seat that failed its block check today (a player built on it).
    pub dead: Vec<bool>,
}

/// The places of one village (keyed by the heart block's `plaza_key`).
#[derive(Clone, Debug, Default)]
pub struct VillagePlaces {
    pub day: i64,
    pub anchors: Vec<Anchor>,
    pub index: HashMap<AnchorKey, u16>,
    pub holds: HashMap<u64, Hold>,
    /// Seat cell (x, z) -> (holder, group): the village-wide occupancy grid.
    pub taken: HashMap<(i32, i32), (u64, u16)>,
    /// The villager that found everything full asks again at this world time.
    pub full_until: HashMap<u64, i64>,
    pruned: i64,
}

#[derive(Clone, Debug, Default)]
pub struct PlacesRt {
    pub villages: HashMap<i32, VillagePlaces>,
    /// villager -> the village its hold is in.
    pub of: HashMap<u64, i32>,
    /// (tick, anchors built besides the heart at it).
    pub builds: (i64, u8),
    of_pruned: i64,
}

fn d2xz(a: PCell, b: PCell) -> i64 {
    let (dx, dz) = (i64::from(a[0] - b[0]), i64::from(a[2] - b[2]));
    dx * dx + dz * dz
}

fn xz(c: PCell) -> (i32, i32) {
    (c[0], c[2])
}

fn tup(p: PCell) -> (i32, i32, i32) {
    (p[0], p[1], p[2])
}

/// The seats of a heart: the cells at least `keep` blocks from the heart block, picked greedily in `cells`' order, none within Chebyshev 1 of one picked before
/// (so two seats are at least 2 blocks apart).
pub fn lattice(cells: &[PCell], heart: PCell, keep: i32) -> Vec<PCell> {
    let k2 = i64::from(keep) * i64::from(keep);
    let mut taken: HashSet<(i32, i32)> = HashSet::new();
    let mut out = Vec::new();
    for c in cells.iter().copied() {
        if d2xz(c, heart) < k2 || (-1..=1).any(|dx| (-1..=1).any(|dz| taken.contains(&(c[0] + dx, c[2] + dz)))) {
            continue;
        }
        taken.insert((c[0], c[2]));
        out.push(c);
    }
    out
}

/// The heart anchor of a meeting area.
pub fn heart_anchor(p: &Plaza) -> Anchor {
    let cells = lattice(&p.area, p.heart, seat_keep(p.keep));
    let seats: Vec<Seat> = cells.iter().map(|c| Seat { cell: *c, face: Face::Neighbour }).collect();
    let mut by_centre = Vec::new();
    for (i, c) in p.centres.iter().enumerate() {
        let mut order: Vec<u16> = (0..seats.len() as u16).collect();
        if i > 0 {
            order.sort_by_key(|s| {
                let cell = seats[*s as usize].cell;
                (d2xz(cell, *c), cell[0], cell[2], cell[1])
            });
        }
        by_centre.push(order);
    }
    if by_centre.is_empty() {
        by_centre.push((0..seats.len() as u16).collect());
    }
    let floor = p.centres.first().copied().unwrap_or([p.heart[0], p.floor_y, p.heart[2]]);
    let n = seats.len();
    Anchor { key: AnchorKey { kind: Kind::Heart, at: p.heart }, floor, seats, by_centre, centres: p.centres.clone(), queue: Vec::new(), waiting: Vec::new(), cap: 0, spaced: true, dead: vec![false; n] }
}

/// Whether holder `id` still holds a seat: its hold is fresh and it is in the world.
fn live(w: &World, holds: &HashMap<u64, Hold>, id: u64, now: i64) -> bool {
    holds.get(&id).is_some_and(|h| now - h.last <= TTL) && w.entity_map.contains_key(&id)
}

/// Lets the villager's hold go (its seat cell is free, its place in a queue is gone).
fn release_hold(vp: &mut VillagePlaces, id: u64) {
    let Some(h) = vp.holds.remove(&id) else { return };
    let Some(a) = vp.anchors.get_mut(h.anchor as usize) else { return };
    match h.pos {
        Pos::Seat(s) => {
            if let Some(seat) = a.seats.get(s as usize) {
                if vp.taken.get(&xz(seat.cell)).is_some_and(|t| t.0 == id) {
                    vp.taken.remove(&xz(seat.cell));
                }
            }
        }
        Pos::Queue(_) => {
            a.waiting.retain(|w| *w != id);
            // (the waiting cells of the queue are not in `taken`)
        }
    }
}

fn claim_of(a: &Anchor, h: &Hold) -> Claim {
    match h.pos {
        Pos::Seat(s) => {
            let seat = a.seats[s as usize];
            Claim::Seat { cell: seat.cell, face: seat.face }
        }
        Pos::Queue(n) => Claim::Queue { cell: a.queue[(n as usize).min(a.queue.len().saturating_sub(1))], n },
    }
}

impl World {
    /// Puts today's heart anchor of village `vk` (the plaza's key) into the table, from the area the plaza flooded. A new day starts the village's places afresh.
    pub(in crate::world) fn places_install_heart(&mut self, vk: i32, day: i64) {
        let Some(anchor) = self.vox.as_ref().and_then(|v| v.rt.plazas.get(&vk)).map(heart_anchor) else { return };
        let Some(v) = self.vox.as_mut() else { return };
        let rt = &mut v.rt.places;
        let vp = rt.villages.entry(vk).or_default();
        if vp.day != day {
            for id in vp.holds.keys() {
                rt.of.remove(id);
            }
            *vp = VillagePlaces { day, ..Default::default() };
        }
        let key = anchor.key;
        match vp.index.get(&key).copied() {
            Some(i) => vp.anchors[i as usize] = anchor,
            None => {
                vp.index.insert(key, vp.anchors.len() as u16);
                vp.anchors.push(anchor);
            }
        }
    }

    /// Whether today's heart anchor of the village is in the table.
    pub(in crate::world) fn places_has_heart(&self, vk: i32, heart: PCell, day: i64) -> bool {
        self.vox.as_ref().and_then(|v| v.rt.places.villages.get(&vk)).is_some_and(|vp| vp.day == day && vp.index.contains_key(&AnchorKey { kind: Kind::Heart, at: heart }))
    }

    /// The cells beside the bell's floor for the ringer: up to two, never the floor cell or the bell's column (needs block reads).
    fn places_rope(&mut self, key: AnchorKey) -> Anchor {
        let floor = self.vox_bell_floor(tup(key.at));
        let mut seats = Vec::new();
        'o: for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (-1, 1), (1, -1), (-1, -1)] {
            for dy in [0, -1, 1] {
                let c = (floor.0 + dx, floor.1 + dy, floor.2 + dz);
                if self.vox_step_cell_ok(c.0, c.1, c.2) {
                    seats.push(Seat { cell: [c.0, c.1, c.2], face: Face::Anchor });
                    if seats.len() == 2 {
                        break 'o;
                    }
                    break;
                }
            }
        }
        let n = seats.len();
        Anchor { key, floor: [floor.0, floor.1, floor.2], seats, by_centre: vec![(0..n as u16).collect()], centres: Vec::new(), queue: Vec::new(), waiting: Vec::new(), cap: 1, spaced: false, dead: vec![false; n] }
    }

    /// A stall: the keeper's seat on the stall's spot, the four heart seats nearest to it, two queue cells three blocks out (no block reads: the area is the plaza's flood).
    fn places_stall(&self, vk: i32, vp: &VillagePlaces, key: AnchorKey) -> Option<Anchor> {
        let p = self.vox.as_ref()?.rt.plazas.get(&vk)?;
        let heart = &vp.anchors[*vp.index.get(&AnchorKey { kind: Kind::Heart, at: p.heart })? as usize];
        let spot = key.at;
        let mut near: Vec<PCell> = heart.seats.iter().map(|s| s.cell).filter(|c| *c != spot).collect();
        near.sort_by_key(|c| (d2xz(*c, spot), c[0], c[2], c[1]));
        near.truncate(4);
        let mut seats = vec![Seat { cell: spot, face: Face::Neighbour }];
        seats.extend(near.iter().map(|c| Seat { cell: *c, face: Face::Neighbour }));
        let n = seats.len();
        let by_centre = vec![vec![0u16], (1..n as u16).collect()];
        // the queue: cells 3 blocks out, nearest the heart, 2 apart, none a seat of this stall
        let centre = heart.floor;
        let mut cand: Vec<PCell> = p.area.iter().copied().filter(|c| (9..=16).contains(&d2xz(*c, spot)) && !seats.iter().any(|s| s.cell == *c)).collect();
        cand.sort_by_key(|c| (d2xz(*c, centre), c[0], c[2], c[1]));
        let mut queue: Vec<PCell> = Vec::new();
        for c in cand {
            if queue.len() < 2 && queue.iter().all(|q| (q[0] - c[0]).abs().max((q[2] - c[2]).abs()) >= 2) {
                queue.push(c);
            }
        }
        Some(Anchor { key, floor: spot, seats, by_centre, centres: Vec::new(), queue, waiting: Vec::new(), cap: 0, spaced: true, dead: vec![false; n] })
    }

    /// Whether the world may build one more anchor this tick.
    fn places_budget(&mut self, now: i64) -> bool {
        let Some(v) = self.vox.as_mut() else { return false };
        let b = &mut v.rt.places.builds;
        if b.0 != now {
            *b = (now, 0);
        }
        if b.1 >= SMALL_BUILDS {
            return false;
        }
        b.1 += 1;
        true
    }

    /// The villager `id` claims a place at anchor `a` of village `vk` (the key of its heart block). `group` is the group it stands with (seats of the same group may be
    /// side by side), `centre` the centre of a big village's gathering it prefers (stall: 0 the keeper's seat, 1 the seats near it).
    pub(in crate::world) fn place_claim(&mut self, vk: i32, id: u64, a: AnchorKey, prio: Prio, group: u16, centre: u8) -> Claim {
        let now = self.time;
        let day = self.day_time / 24000;
        let Some(v) = self.vox.as_mut() else { return Claim::Full };
        let mingle = i64::from(v.cfg.plaza_mingle_ticks.max(100));
        let Some(mut vp) = v.rt.places.villages.remove(&vk) else { return Claim::Later };
        let r = if vp.day != day { Claim::Later } else { self.places_claim_in(&mut vp, vk, id, a, prio, group, centre, now, mingle) };
        let mut gave_up = false;
        if let Some(v) = self.vox.as_mut() {
            if r != Claim::Full || vp.holds.contains_key(&id) {
                v.rt.places.of.insert(id, vk);
            }
            gave_up = r == Claim::Full && vp.full_until.get(&id).is_some_and(|t| *t == now - 1);
            v.rt.places.villages.insert(vk, vp);
            // (the villager table of the world is pruned now and then: the ones that left the world)
            if v.rt.places.of.len() > 512 && now - v.rt.places.of_pruned >= PRUNE_EVERY {
                v.rt.places.of_pruned = now;
                let map = &self.entity_map;
                v.rt.places.of.retain(|id, _| map.contains_key(id));
            }
        }
        if gave_up {
            self.vox_unreach_set(id, super::walk::unreach::SPOT);
        }
        r
    }

    #[allow(clippy::too_many_arguments)]
    fn places_claim_in(&mut self, vp: &mut VillagePlaces, vk: i32, id: u64, a: AnchorKey, prio: Prio, group: u16, centre: u8, now: i64, mingle: i64) -> Claim {
        // the anchor: built at its first claim of the day
        let idx = match vp.index.get(&a).copied() {
            Some(i) => i as usize,
            None => {
                let built = match a.kind {
                    Kind::Heart => None,
                    Kind::Rope => {
                        if !self.places_budget(now) {
                            return Claim::Later;
                        }
                        Some(self.places_rope(a))
                    }
                    Kind::Stall(_) => {
                        if !self.places_budget(now) {
                            return Claim::Later;
                        }
                        self.places_stall(vk, vp, a)
                    }
                };
                let Some(anchor) = built else { return Claim::Later };
                vp.index.insert(a, vp.anchors.len() as u16);
                vp.anchors.push(anchor);
                vp.anchors.len() - 1
            }
        };
        // the hold it has here
        let mut queued = false;
        if let Some(h) = vp.holds.get(&id).copied().filter(|h| h.anchor as usize == idx) {
            match h.pos {
                Pos::Seat(s) => {
                    let ok = !vp.anchors[idx].dead[s as usize] && vp.taken.get(&xz(vp.anchors[idx].seats[s as usize].cell)).is_some_and(|t| t.0 == id);
                    if ok {
                        if let Some(m) = vp.holds.get_mut(&id) {
                            m.last = now;
                            m.prio = m.prio.max(prio);
                        }
                        return claim_of(&vp.anchors[idx], &h);
                    }
                    // (an evicted or dead seat: a new one below)
                    release_hold(vp, id);
                }
                Pos::Queue(_) => {
                    if now - h.since > QUEUE_WAIT {
                        // (it waited long enough: its own day, and this kind of target is left alone for a while)
                        release_hold(vp, id);
                        vp.full_until.insert(id, now - 1);
                        return Claim::Full;
                    }
                    queued = true;
                }
            }
        }
        if !queued && vp.full_until.get(&id).is_some_and(|t| *t > now) {
            return Claim::Full;
        }
        // (the waiting list loses the villagers that left)
        {
            let holds = &vp.holds;
            let w: &World = self;
            vp.anchors[idx].waiting.retain(|o| live(w, holds, *o, now) && holds.get(o).is_some_and(|h| matches!(h.pos, Pos::Queue(_))));
        }
        let pos_in_queue = vp.anchors[idx].waiting.iter().position(|o| *o == id);
        // a villager in the queue goes after the head: only the head takes a freed seat
        let may_scan = pos_in_queue.is_none_or(|p| p == 0);
        let rope_or_stall = matches!(vp.anchors[idx].key.kind, Kind::Rope | Kind::Stall(_));
        // a cap (the rope): the anchor is full while that many hold it, unless a higher priority takes the place of a lower one
        let cap = vp.anchors[idx].cap as usize;
        if cap > 0 && may_scan {
            let holders: Vec<u64> = vp.holds.iter().filter(|(o, h)| h.anchor as usize == idx && **o != id && matches!(h.pos, Pos::Seat(_)) && live(self, &vp.holds, **o, now)).map(|(o, _)| *o).collect();
            if holders.len() >= cap {
                // (the lowest priority, then the lowest entity id: no HashMap order decides)
                let low = holders.iter().copied().min_by_key(|o| (vp.holds[o].prio, *o));
                match low {
                    Some(o) if vp.holds[&o].prio < prio => release_hold(vp, o),
                    _ => return self.places_overflow(vp, idx, id, prio, group, centre, now, mingle, queued),
                }
            }
        }
        // the seats, in the order of the centre
        let mut chosen: Option<(usize, Option<u64>)> = None;
        if may_scan {
            let ci = centre as usize % vp.anchors[idx].by_centre.len().max(1);
            let n = vp.anchors[idx].by_centre.get(ci).map_or(0, Vec::len);
            let spaced = vp.anchors[idx].spaced;
            for k in 0..n.min(TRIES) {
                let s = vp.anchors[idx].by_centre[ci][k] as usize;
                if vp.anchors[idx].dead[s] {
                    continue;
                }
                let cell = vp.anchors[idx].seats[s].cell;
                let mut evict_of = None;
                if let Some(&(o, _)) = vp.taken.get(&xz(cell)) {
                    if o != id && live(self, &vp.holds, o, now) {
                        // (the keeper's seat of a stall, and the rope: the owner takes it from a lower priority)
                        let evict = rope_or_stall && (matches!(vp.anchors[idx].key.kind, Kind::Rope) || s == 0) && vp.holds.get(&o).is_some_and(|h| h.prio < prio);
                        if !evict {
                            continue;
                        }
                        evict_of = Some(o);
                    }
                }
                if spaced && crowded(self, vp, cell, group, id, now) {
                    continue;
                }
                if !self.vox_stand_free(id, tup(cell)) {
                    continue;
                }
                if !self.vox_step_cell_ok(cell[0], cell[1], cell[2]) {
                    vp.anchors[idx].dead[s] = true;
                    continue;
                }
                chosen = Some((s, evict_of));
                break;
            }
        }
        match chosen {
            Some((s, evict_of)) => {
                if let Some(o) = evict_of {
                    release_hold(vp, o);
                }
                release_hold(vp, id);
                let cell = vp.anchors[idx].seats[s].cell;
                let face = vp.anchors[idx].seats[s].face;
                vp.taken.insert(xz(cell), (id, group));
                vp.holds.insert(id, Hold { anchor: idx as u16, pos: Pos::Seat(s as u16), prio, group, centre, last: now, since: now });
                vp.full_until.remove(&id);
                Claim::Seat { cell, face }
            }
            None => self.places_overflow(vp, idx, id, prio, group, centre, now, mingle, queued),
        }
    }

    /// No seat: a queue cell near a single-use place, else `Full` (asked again after a mingle period).
    #[allow(clippy::too_many_arguments)]
    fn places_overflow(&mut self, vp: &mut VillagePlaces, idx: usize, id: u64, prio: Prio, group: u16, centre: u8, now: i64, mingle: i64, queued: bool) -> Claim {
        let qlen = vp.anchors[idx].queue.len();
        if qlen > 0 {
            let pos = vp.anchors[idx].waiting.iter().position(|o| *o == id);
            let n = match pos {
                Some(p) => Some(p),
                None if vp.anchors[idx].waiting.len() < qlen => {
                    release_hold(vp, id);
                    vp.anchors[idx].waiting.push(id);
                    Some(vp.anchors[idx].waiting.len() - 1)
                }
                None => None,
            };
            if let Some(n) = n {
                let since = if queued { vp.holds.get(&id).map_or(now, |h| h.since) } else { now };
                vp.holds.insert(id, Hold { anchor: idx as u16, pos: Pos::Queue(n as u8), prio, group, centre, last: now, since });
                return Claim::Queue { cell: vp.anchors[idx].queue[n], n: n as u8 };
            }
        }
        if queued {
            release_hold(vp, id);
        }
        vp.full_until.insert(id, now + mingle);
        Claim::Full
    }

    /// The running goal's keep-alive (every 20 ticks): `Some` while the villager holds a place (a queued one may be promoted to a seat), `None` when it lost it (taken by a
    /// higher priority, expired) or never had one.
    pub(in crate::world) fn place_refresh(&mut self, id: u64) -> Option<Claim> {
        let now = self.time;
        let rt = &self.vox.as_ref()?.rt.places;
        let vk = *rt.of.get(&id)?;
        let vp = rt.villages.get(&vk)?;
        let h = *vp.holds.get(&id)?;
        let a = vp.anchors.get(h.anchor as usize)?;
        if now - h.last > TTL {
            self.place_release(id);
            return None;
        }
        match h.pos {
            Pos::Seat(s) => {
                let seat = a.seats[s as usize];
                if a.dead[s as usize] || vp.taken.get(&xz(seat.cell)).is_none_or(|t| t.0 != id) {
                    self.place_release(id);
                    return None;
                }
                let r = Claim::Seat { cell: seat.cell, face: seat.face };
                if let Some(m) = self.vox.as_mut().and_then(|v| v.rt.places.villages.get_mut(&vk)).and_then(|vp| vp.holds.get_mut(&id)) {
                    m.last = now;
                }
                Some(r)
            }
            Pos::Queue(_) => {
                let key = a.key;
                Some(self.place_claim(vk, id, key, h.prio, h.group, h.centre))
            }
        }
    }

    /// The villager's goal ended, it died or left: its place is free.
    pub(in crate::world) fn place_release(&mut self, id: u64) {
        let Some(v) = self.vox.as_mut() else { return };
        let Some(vk) = v.rt.places.of.remove(&id) else { return };
        if let Some(vp) = v.rt.places.villages.get_mut(&vk) {
            release_hold(vp, id);
        }
    }

    /// The place villager `id` holds now.
    pub(in crate::world) fn place_of(&self, id: u64) -> Option<(AnchorKey, Claim)> {
        let rt = &self.vox.as_ref()?.rt.places;
        let vp = rt.villages.get(rt.of.get(&id)?)?;
        let h = vp.holds.get(&id)?;
        let a = vp.anchors.get(h.anchor as usize)?;
        Some((a.key, claim_of(a, h)))
    }

    /// The cell a standing holder looks at (audit F4: nobody stares at the bell): its nearest neighbour within 8 blocks, else the centre of its group; `None` without a hold.
    pub(in crate::world) fn place_face(&self, e: &EntityBase, id: u64) -> Option<PCell> {
        let rt = &self.vox.as_ref()?.rt.places;
        let vp = rt.villages.get(rt.of.get(&id)?)?;
        let h = vp.holds.get(&id)?;
        let a = vp.anchors.get(h.anchor as usize)?;
        let own = match h.pos {
            Pos::Seat(s) => a.seats[s as usize],
            Pos::Queue(_) => return Some(a.key.at),
        };
        match own.face {
            Face::Anchor => Some(a.key.at),
            Face::Point(c) => Some(c),
            Face::Outward => Some([own.cell[0] + (own.cell[0] - a.floor[0]), own.cell[1], own.cell[2] + (own.cell[2] - a.floor[2])]),
            Face::Neighbour => self.plaza_nearest_villager(e).map(|c| [c.0, c.1, c.2]).or_else(|| Some(a.centres.get(h.centre as usize % a.centres.len().max(1)).copied().unwrap_or(a.floor))),
        }
    }

    /// Drops the holds that ran out and their cells (a village with many holds, at most once per `PRUNE_EVERY` ticks).
    pub(in crate::world) fn places_prune(&mut self, vk: i32) {
        let now = self.time;
        let Some(v) = self.vox.as_mut() else { return };
        let Some(vp) = v.rt.places.villages.get_mut(&vk) else { return };
        if vp.holds.len() <= PRUNE_AT || now - vp.pruned < PRUNE_EVERY {
            return;
        }
        vp.pruned = now;
        let old: Vec<u64> = vp.holds.iter().filter(|(_, h)| now - h.last > TTL).map(|(id, _)| *id).collect();
        for id in old {
            release_hold(vp, id);
        }
        vp.full_until.retain(|_, t| *t > now);
    }
}

/// Whether a seat held by another group is within Chebyshev 1 of `cell` (9 lookups).
fn crowded(w: &World, vp: &VillagePlaces, cell: PCell, group: u16, id: u64, now: i64) -> bool {
    for dx in -1..=1 {
        for dz in -1..=1 {
            if let Some(&(o, g)) = vp.taken.get(&(cell[0] + dx, cell[2] + dz)) {
                if o != id && g != group && live(w, &vp.holds, o, now) {
                    return true;
                }
            }
        }
    }
    false
}
