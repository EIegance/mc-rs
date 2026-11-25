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
/// Users at a chest at once, waiting cells beside it, children at the foot of a bed (`places.chest-users`, `places.queue-len` of the spec).
pub const CHEST_USERS: u8 = 2;
pub const QUEUE_LEN: usize = 3;
pub const BEDFOOT_USERS: u8 = 2;
/// The group number of a stall's keeper and customers (`STALL_GROUP + stall`): they may stand side by side.
pub const STALL_GROUP: u16 = 0x8000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Heart,
    Rope,
    Stall(u8),
    /// The alpha-4 ring of cells round a bell with no meeting area (the gathering of a village without `vox-village-work`, or with no open ground round its bell).
    Ring,
    /// A chest: two users beside it, three waiting cells nearby (P2, audit F6).
    Chest,
    /// A block a villager works or visits (a workstation, a post, the bed it looks at): every standable cell beside it, nearest to the walker first.
    Station,
    /// One cell of a door (the cell inside the own door, the doorstep of a friend): one user and one waiting cell.
    Door,
    /// The foot of a bed: two children at most (audit F11).
    BedFoot,
    /// One exact cell (a beat's place): the cell is the seat.
    Spot,
    /// The wedding pair's two seats, the two heart seats nearest to the bell's floor, each facing the other (P3).
    Front,
    /// P5, counted places (`places_slots.rs`, never an anchor with seats): a farmland cell a farmer works,
    Field,
    /// a fishing spot on the shore,
    Shore,
    /// and a place where children play in a hop.
    Play,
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
    /// Added to the walking distance when seats are tried nearest first (`Ask::near`): the tier of the seat (a ring further out, a diagonal beside a block).
    pub bias: i32,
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
    /// The seat was asked for on the outer side of the area (the garrison): its face is `Outward`.
    pub out: bool,
}

/// What a claim may ask besides the anchor, the priority and the group.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ask {
    /// Try the seats nearest to this point (x, z: the walker, a beat's spot) first, a seat's `bias` added to the distance.
    pub near: Option<(f64, f64)>,
    /// Not this cell (a step to another seat of the anchor).
    pub not: Option<PCell>,
    /// Door: the cell on the other side of the door (a build hint).
    pub hint: Option<PCell>,
    /// The village's heart block, for a village the table does not know yet (the side of a chest's waiting cells).
    pub heart: Option<PCell>,
    /// The outer seats first, and the holder looks away from the anchor (the garrison at the alarm, P3).
    pub outer: bool,
    /// Only this cell (a step along the heart's seats, P4).
    pub only: Option<PCell>,
    /// No queue cell: a full place answers `Full` and the hold the villager has is left as it is (a stall keeper's claim, review R2).
    pub no_queue: bool,
    /// Set by `place_ask` while `PlacesRt::probe` is (the callers leave it false): look, take nothing.
    pub probe: bool,
}

/// A pick's answer that is not held yet (review R4, "claim on commit"): the pick only looks (`PlacesRt::probe`), the goal that starts on it claims it (`place_commit`).
#[derive(Clone, Copy, Debug)]
pub struct Pending {
    pub vk: i32,
    pub key: AnchorKey,
    pub prio: Prio,
    pub group: u16,
    pub centre: u8,
    pub ask: Ask,
    pub answer: Claim,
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
    /// The day the anchor was built on (a new day builds it again at its next claim).
    pub day: i64,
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
    /// The villager that found an anchor full asks again at this world time: (villager, anchor index) -> time.
    pub full_until: HashMap<(u64, u16), i64>,
    /// The heart block of the village (the bell), when known: the side of a chest's waiting cells.
    pub heart: Option<PCell>,
    /// Audit S7: the block id an anchor with a block (chest, station, bed) was built on (-1: the block is gone, the anchor is empty until it comes back).
    pub blocks: HashMap<AnchorKey, i32>,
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
    /// While set (the schedule's pick, review R4) a claim only looks: no hold is taken, moved or let go; the answer is kept in `pending`.
    pub probe: bool,
    /// villager -> the last answer a pick looked at (claimed by `place_commit` when its goal starts).
    pub pending: HashMap<u64, Pending>,
    /// P5: the counted places (field cells, fishing spots, play places), `places_slots.rs`.
    pub slots: super::places_slots::Slots,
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
    let seats: Vec<Seat> = cells.iter().map(|c| Seat { cell: *c, face: Face::Neighbour, bias: 0 }).collect();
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
    Anchor { key: AnchorKey { kind: Kind::Heart, at: p.heart }, floor, seats, by_centre, centres: p.centres.clone(), queue: Vec::new(), waiting: Vec::new(), cap: 0, spaced: true, dead: vec![false; n], day: 0 }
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
        Pos::Queue(n) => {
            a.waiting.retain(|w| *w != id);
            // (audit S1: a waiting cell is held in the grid like a seat)
            if let Some(c) = a.queue.get(n as usize) {
                if vp.taken.get(&xz(*c)).is_some_and(|t| t.0 == id) {
                    vp.taken.remove(&xz(*c));
                }
            }
            queue_sync(vp, h.anchor as usize);
        }
    }
}

/// Audit S1: the waiting list's holds take the cell of their place in the list (the head's cell first) and hold it in the occupancy grid: after a villager left, the ones
/// behind move up a cell.
fn queue_sync(vp: &mut VillagePlaces, idx: usize) {
    let Some(a) = vp.anchors.get(idx) else { return };
    if a.waiting.is_empty() {
        return;
    }
    let (waiting, queue) = (a.waiting.clone(), a.queue.clone());
    for o in &waiting {
        if let Some(Pos::Queue(n)) = vp.holds.get(o).map(|h| h.pos) {
            if let Some(c) = queue.get(n as usize) {
                if vp.taken.get(&xz(*c)).is_some_and(|t| t.0 == *o) {
                    vp.taken.remove(&xz(*c));
                }
            }
        }
    }
    for (i, o) in waiting.iter().enumerate() {
        let (Some(c), Some(h)) = (queue.get(i), vp.holds.get_mut(o)) else { continue };
        h.pos = Pos::Queue(i as u8);
        vp.taken.insert(xz(*c), (*o, h.group));
    }
}

fn claim_of(a: &Anchor, h: &Hold) -> Claim {
    match h.pos {
        Pos::Seat(s) => {
            let seat = a.seats[s as usize];
            Claim::Seat { cell: seat.cell, face: seat.face }
        }
        Pos::Queue(n) => Claim::Queue { cell: a.queue.get((n as usize).min(a.queue.len().saturating_sub(1))).copied().unwrap_or(a.key.at), n },
    }
}

impl World {
    /// Puts today's heart anchor of village `vk` (the plaza's key) into the table, from the area the plaza flooded. A new day starts the village's places afresh.
    pub(in crate::world) fn places_install_heart(&mut self, vk: i32, day: i64) {
        let Some(mut anchor) = self.vox.as_ref().and_then(|v| v.rt.plazas.get(&vk)).map(heart_anchor) else { return };
        anchor.day = day;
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
        vp.heart = Some(key.at);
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
                    seats.push(Seat { cell: [c.0, c.1, c.2], face: Face::Anchor, bias: 0 });
                    if seats.len() == 2 {
                        break 'o;
                    }
                    break;
                }
            }
        }
        let n = seats.len();
        Anchor { key, floor: [floor.0, floor.1, floor.2], seats, by_centre: vec![(0..n as u16).collect()], centres: Vec::new(), queue: Vec::new(), waiting: Vec::new(), cap: 1, spaced: false, dead: vec![false; n], day: 0 }
    }

    /// A stall: the keeper's seat on the stall's spot, the four heart seats nearest to it, two queue cells three blocks out (no block reads: the area is the plaza's flood).
    fn places_stall(&self, vk: i32, vp: &VillagePlaces, key: AnchorKey) -> Option<Anchor> {
        let p = self.vox.as_ref()?.rt.plazas.get(&vk)?;
        let heart = &vp.anchors[*vp.index.get(&AnchorKey { kind: Kind::Heart, at: p.heart })? as usize];
        let spot = key.at;
        let mut near: Vec<PCell> = heart.seats.iter().map(|s| s.cell).filter(|c| *c != spot).collect();
        near.sort_by_key(|c| (d2xz(*c, spot), c[0], c[2], c[1]));
        near.truncate(4);
        let mut seats = vec![Seat { cell: spot, face: Face::Neighbour, bias: 0 }];
        seats.extend(near.iter().map(|c| Seat { cell: *c, face: Face::Neighbour, bias: 0 }));
        let n = seats.len();
        let by_centre = vec![vec![0u16], (1..n as u16).collect()];
        // the queue: cells 3 blocks out, 2 apart, none a seat of this stall; never the bell's floor or a cell within the seats' keep of the bell (rule S0, review R3), the
        // nearest to the stall first, then the farthest from the bell
        let floor = heart.floor;
        let k = i64::from(seat_keep(p.keep));
        let mut cand: Vec<PCell> = p
            .area
            .iter()
            .copied()
            .filter(|c| (9..=16).contains(&d2xz(*c, spot)) && !seats.iter().any(|s| s.cell == *c) && *c != floor && d2xz(*c, p.heart) >= k * k && d2xz(*c, floor) >= k * k)
            .collect();
        cand.sort_by_key(|c| (d2xz(*c, spot), -d2xz(*c, p.heart), c[0], c[2], c[1]));
        let mut queue: Vec<PCell> = Vec::new();
        for c in cand {
            if queue.len() < 2 && queue.iter().all(|q| (q[0] - c[0]).abs().max((q[2] - c[2]).abs()) >= 2) {
                queue.push(c);
            }
        }
        Some(Anchor { key, floor: spot, seats, by_centre, centres: Vec::new(), queue, waiting: Vec::new(), cap: 0, spaced: true, dead: vec![false; n], day: 0 })
    }

    /// The wedding pair's seats (P3): the heart seat nearest to the bell's floor and the heart seat nearest to that one, each facing the other (no block reads).
    fn places_front(vp: &VillagePlaces, key: AnchorKey) -> Option<Anchor> {
        let heart = &vp.anchors[*vp.index.get(&AnchorKey { kind: Kind::Heart, at: key.at })? as usize];
        let c = heart.floor;
        let mut by: Vec<PCell> = heart.seats.iter().map(|s| s.cell).collect();
        by.sort_by_key(|x| (d2xz(*x, c), x[0], x[2], x[1]));
        let a = *by.first()?;
        let b = by.iter().copied().skip(1).min_by_key(|x| (d2xz(*x, a), d2xz(*x, c), x[0], x[2], x[1]))?;
        let seats = vec![Seat { cell: a, face: Face::Point(b), bias: 0 }, Seat { cell: b, face: Face::Point(a), bias: 0 }];
        Some(Anchor { key, floor: c, seats, by_centre: vec![vec![0, 1]], centres: Vec::new(), queue: Vec::new(), waiting: Vec::new(), cap: 2, spaced: false, dead: vec![false; 2], day: 0 })
    }

    /// The standable cell at the column of `(x, z)` near `y` (the feet level, a step down, a step up).
    fn places_cell_at(&mut self, x: i32, y: i32, z: i32) -> Option<PCell> {
        [0, -1, 1].into_iter().map(|dy| [x, y + dy, z]).find(|c| self.vox_step_cell_ok(c[0], c[1], c[2]))
    }

    /// The alpha-4 ring round a bell with no meeting area: the cells 2..=4 blocks out (`stand::ring_order`), the ones with an even x + z only (nobody stands shoulder to
    /// shoulder), standable; tried nearest to the walker first, a ring further out costing 3 blocks more per step.
    fn places_ring(&mut self, key: AnchorKey) -> Anchor {
        let floor = self.vox_bell_floor(tup(key.at));
        let mut seats = Vec::new();
        for (_, dx, dz) in super::stand::ring_order((floor.0, floor.1, floor.2), 0.0, 0.0) {
            if (dx + dz) & 1 != 0 {
                continue;
            }
            if let Some(c) = self.places_cell_at(floor.0 + dx, floor.1, floor.2 + dz) {
                let r = dx.abs().max(dz.abs());
                seats.push(Seat { cell: c, face: Face::Anchor, bias: 3 * (r - super::stand::RING_MIN) });
            }
        }
        let n = seats.len();
        Anchor { key, floor: [floor.0, floor.1, floor.2], seats, by_centre: vec![(0..n as u16).collect()], centres: Vec::new(), queue: Vec::new(), waiting: Vec::new(), cap: 0, spaced: false, dead: vec![false; n], day: 0 }
    }

    /// A chest: up to four cells beside it, two users at a time (`cap`), the other hungry villagers wait on up to three cells 2..=3 blocks out on the side of the heart,
    /// two apart (never the chest or a seat).
    fn places_chest(&mut self, key: AnchorKey, heart: Option<PCell>) -> Anchor {
        let p = key.at;
        // (review R3: a chest beside the bell: no seat on the bell's floor or its column, no waiting cell beside them)
        let bell = heart.filter(|h| d2xz(*h, p) <= 64).map(|h| {
            let f = self.vox_bell_floor(tup(h));
            (h, [f.0, f.1, f.2])
        });
        let off_bell = |c: PCell| bell.is_none_or(|(h, f)| c != f && xz(c) != xz(h) && xz(c) != xz(f));
        let wait_ok = |c: PCell| bell.is_none_or(|(h, f)| off_bell(c) && d2xz(c, h) >= 4 && d2xz(c, f) >= 4);
        let mut seats = Vec::new();
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            if let Some(c) = self.places_cell_at(p[0] + dx, p[1], p[2] + dz).filter(|c| off_bell(*c)) {
                seats.push(Seat { cell: c, face: Face::Anchor, bias: 0 });
            }
        }
        let toward = heart.unwrap_or(p);
        let mut cols: Vec<(i32, i32)> = Vec::new();
        for dx in -3..=3i32 {
            for dz in -3..=3i32 {
                if dx.abs().max(dz.abs()) >= 2 {
                    cols.push((p[0] + dx, p[2] + dz));
                }
            }
        }
        cols.sort_by_key(|c| (i64::from(c.0 - toward[0]).pow(2) + i64::from(c.1 - toward[2]).pow(2), c.0, c.1));
        let mut queue: Vec<PCell> = Vec::new();
        for (x, z) in cols {
            if queue.len() >= QUEUE_LEN {
                break;
            }
            if queue.iter().any(|q| (q[0] - x).abs().max((q[2] - z).abs()) < 2) {
                continue;
            }
            if let Some(c) = self.places_cell_at(x, p[1], z) {
                if !seats.iter().any(|s| s.cell == c) && wait_ok(c) {
                    queue.push(c);
                }
            }
        }
        let n = seats.len();
        Anchor { key, floor: seats.first().map_or(p, |s| s.cell), seats, by_centre: vec![(0..n as u16).collect()], centres: Vec::new(), queue, waiting: Vec::new(), cap: CHEST_USERS, spaced: false, dead: vec![false; n], day: 0 }
    }

    /// A block that is worked or visited: every standable cell within two blocks (`stand::beside_order`'s tiers: the four sides, the four diagonals, the ring two out), a
    /// tier costing a thousand blocks, so the nearest side comes first and a further cell only when the nearer ones are taken.
    fn places_station(&mut self, key: AnchorKey) -> Anchor {
        let p = key.at;
        let mut seats = Vec::new();
        for (dx, dz) in super::stand::beside_order((p[0], p[1], p[2]), p[0] as f64 + 0.5, p[2] as f64 + 0.5) {
            let tier = if dx.abs().max(dz.abs()) == 2 { 2 } else if dx != 0 && dz != 0 { 1 } else { 0 };
            for dy in [0, -1, 1] {
                let c = [p[0] + dx, p[1] + dy, p[2] + dz];
                if self.vox_step_cell_ok(c[0], c[1], c[2]) {
                    seats.push(Seat { cell: c, face: Face::Anchor, bias: 1000 * tier });
                    break;
                }
            }
        }
        let n = seats.len();
        Anchor { key, floor: p, seats, by_centre: vec![(0..n as u16).collect()], centres: Vec::new(), queue: Vec::new(), waiting: Vec::new(), cap: 0, spaced: false, dead: vec![false; n], day: 0 }
    }

    /// One cell of a door (`key.at`: the cell inside the own door, or the friend's doorstep outside) and one waiting cell beside it (never between it and the door, so the
    /// doorway stays free); `look` is the other side of the door.
    fn places_door(&mut self, key: AnchorKey, look: Option<PCell>) -> Anchor {
        let at = key.at;
        let face = look.map_or(Face::Anchor, Face::Point);
        let (ux, uz) = look.map_or((0, 0), |l| ((at[0] - l[0]).signum(), (at[2] - l[2]).signum()));
        let mut queue = Vec::new();
        // (further from the door on the same line, then the two sides, then two further)
        let cand = [(ux, uz), (uz.abs(), ux.abs()), (-uz.abs(), -ux.abs()), (2 * ux, 2 * uz)];
        for (dx, dz) in cand {
            if (dx, dz) == (0, 0) {
                continue;
            }
            if let Some(c) = self.places_cell_at(at[0] + dx, at[1], at[2] + dz) {
                if c != at {
                    queue.push(c);
                    break;
                }
            }
        }
        Anchor { key, floor: at, seats: vec![Seat { cell: at, face, bias: 0 }], by_centre: vec![vec![0]], centres: Vec::new(), queue, waiting: Vec::new(), cap: 0, spaced: false, dead: vec![false], day: 0 }
    }

    /// The foot of a bed (`key.at`, either half): the cell past the foot end and the two beside the foot half, two children at most.
    fn places_bedfoot(&mut self, key: AnchorKey) -> Anchor {
        let b = key.at;
        let meta = self.get_block_metadata(b[0], b[1], b[2]);
        let f = (meta & 3) as usize;
        let (ox, oz) = (super::super::beds::BED_OFFSETS[f][0], super::super::beds::BED_OFFSETS[f][1]);
        let head = if meta & 8 != 0 { b } else { [b[0] + ox, b[1], b[2] + oz] };
        let foot = [head[0] - ox, head[1], head[2] - oz];
        let mut seats = Vec::new();
        for (dx, dz) in [(-ox, -oz), (oz, ox), (-oz, -ox)] {
            if let Some(c) = self.places_cell_at(foot[0] + dx, foot[1], foot[2] + dz) {
                seats.push(Seat { cell: c, face: Face::Anchor, bias: 0 });
            }
        }
        let n = seats.len();
        Anchor { key, floor: foot, seats, by_centre: vec![(0..n as u16).collect()], centres: Vec::new(), queue: Vec::new(), waiting: Vec::new(), cap: BEDFOOT_USERS, spaced: false, dead: vec![false; n], day: 0 }
    }

    /// An exact cell of a beat (`key.at`): the cell is the seat.
    fn places_spot(key: AnchorKey) -> Anchor {
        Anchor { key, floor: key.at, seats: vec![Seat { cell: key.at, face: Face::Anchor, bias: 0 }], by_centre: vec![vec![0]], centres: Vec::new(), queue: Vec::new(), waiting: Vec::new(), cap: 0, spaced: false, dead: vec![false], day: 0 }
    }

    /// The anchor `a` of village `vk` built from the world (`None`: the heart, which the plaza installs, or a stall of a village without one).
    fn places_build(&mut self, vk: i32, vp: &VillagePlaces, a: AnchorKey, ask: &Ask) -> Option<Anchor> {
        match a.kind {
            Kind::Heart => None,
            Kind::Rope => Some(self.places_rope(a)),
            Kind::Stall(_) => self.places_stall(vk, vp, a),
            Kind::Front => Self::places_front(vp, a),
            Kind::Ring => Some(self.places_ring(a)),
            Kind::Chest => Some(self.places_chest(a, vp.heart.or(ask.heart))),
            Kind::Station => Some(self.places_station(a)),
            Kind::Door => Some(self.places_door(a, ask.hint)),
            Kind::BedFoot => Some(self.places_bedfoot(a)),
            Kind::Spot => Some(Self::places_spot(a)),
            // (the counted places have no seats: `places_slots.rs`)
            Kind::Field | Kind::Shore | Kind::Play => None,
        }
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
        self.place_ask(vk, id, a, prio, group, centre, Ask::default())
    }

    /// `place_claim` with the extras of `Ask`.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::world) fn place_ask(&mut self, vk: i32, id: u64, a: AnchorKey, prio: Prio, group: u16, centre: u8, ask: Ask) -> Claim {
        let now = self.time;
        let day = self.day_time / 24000;
        let Some(v) = self.vox.as_mut() else { return Claim::Full };
        let mingle = i64::from(v.cfg.plaza_mingle_ticks.max(100));
        let needs_heart = matches!(a.kind, Kind::Heart | Kind::Stall(_) | Kind::Front);
        let probe = v.rt.places.probe;
        let ask = Ask { probe, ..ask };
        // (a villager is at one place at a time, also across two villages' tables; a pick that only looks keeps the hold of the running goal, review R4)
        if let Some(old) = v.rt.places.of.get(&id).copied().filter(|o| *o != vk && !probe) {
            if let Some(vp) = v.rt.places.villages.get_mut(&old) {
                release_hold(vp, id);
            }
            v.rt.places.of.remove(&id);
        }
        let mut vp = match v.rt.places.villages.remove(&vk) {
            Some(vp) => vp,
            None if needs_heart => return Claim::Later,
            None => VillagePlaces { day, ..Default::default() },
        };
        // (review R8: a table with no heart of today (a village without an area, the table of no village) starts afresh on a new day, like the heart's tables do in
        // `places_install_heart`: its anchors, holds and waits never pile up)
        if vp.day != day && !needs_heart && !vp.index.keys().any(|k| k.kind == Kind::Heart) {
            for o in vp.holds.keys() {
                v.rt.places.of.remove(o);
            }
            vp = VillagePlaces { day, ..Default::default() };
        }
        if vp.heart.is_none() {
            vp.heart = ask.heart;
        }
        let (r, gave_up) = if needs_heart && vp.day != day { (Claim::Later, false) } else { self.places_claim_in(&mut vp, vk, id, a, prio, group, centre, &ask, now, mingle, day) };
        if let Some(v) = self.vox.as_mut() {
            if probe {
                if matches!(r, Claim::Seat { .. } | Claim::Queue { .. }) {
                    v.rt.places.pending.insert(id, Pending { vk, key: a, prio, group, centre, ask: Ask { probe: false, ..ask }, answer: r });
                }
            } else if r != Claim::Full || vp.holds.contains_key(&id) {
                v.rt.places.of.insert(id, vk);
            }
            v.rt.places.villages.insert(vk, vp);
            // (the villager table of the world is pruned now and then: the ones that left the world)
            if (v.rt.places.of.len() > 512 || v.rt.places.pending.len() > 512) && now - v.rt.places.of_pruned >= PRUNE_EVERY {
                v.rt.places.of_pruned = now;
                let map = &self.entity_map;
                v.rt.places.of.retain(|id, _| map.contains_key(id));
                v.rt.places.pending.retain(|id, _| map.contains_key(id));
            }
        }
        if gave_up {
            let kind = if matches!(a.kind, Kind::Chest) { super::walk::unreach::OTHER } else { super::walk::unreach::SPOT };
            self.vox_unreach_set(id, kind);
        }
        r
    }

    /// Whether another villager's live hold of any other village's table has `cell` (the table of the claim's own village is checked by the caller).
    fn places_held_elsewhere(&self, id: u64, cell: PCell, now: i64) -> bool {
        let Some(v) = self.vox.as_ref() else { return false };
        v.rt.places.villages.values().any(|vp| vp.taken.get(&xz(cell)).is_some_and(|t| t.0 != id && live(self, &vp.holds, t.0, now)))
    }

    /// Whether `cell` is free for villager `id` against every place of every village (the step aside of the giving way looks for one).
    pub(in crate::world) fn place_cell_free(&self, id: u64, cell: PCell) -> bool {
        !self.places_held_elsewhere(id, cell, self.time)
    }

    #[allow(clippy::too_many_arguments)]
    fn places_claim_in(&mut self, vp: &mut VillagePlaces, vk: i32, id: u64, a: AnchorKey, prio: Prio, group: u16, centre: u8, ask: &Ask, now: i64, mingle: i64, day: i64) -> (Claim, bool) {
        let heart_kind = matches!(a.kind, Kind::Heart | Kind::Stall(_) | Kind::Front);
        // the anchor: built at its first claim of the day (a small one again on a new day)
        // (audit S7: an anchor with a block of its own (chest, station, bed) reads the block once per claim: a block broken or replaced since the build rebuilds the anchor)
        let anchored = matches!(a.kind, Kind::Chest | Kind::Station | Kind::BedFoot);
        let cur = if anchored { self.vox_block(a.at[0], a.at[1], a.at[2]) } else { -1 };
        let mut fresh = false;
        let idx = match vp.index.get(&a).copied() {
            Some(i) => i as usize,
            None => {
                if !heart_kind && !self.places_budget(now) {
                    return (Claim::Later, false);
                }
                let Some(mut anchor) = self.places_build(vk, vp, a, ask) else { return (Claim::Later, false) };
                anchor.day = day;
                vp.index.insert(a, vp.anchors.len() as u16);
                vp.anchors.push(anchor);
                fresh = true;
                if anchored && cur >= 0 {
                    vp.blocks.insert(a, cur);
                }
                vp.anchors.len() - 1
            }
        };
        if anchored && !fresh && cur >= 0 {
            let rec = vp.blocks.get(&a).copied();
            if cur == 0 && rec.is_some_and(|b| b != 0) {
                // (the block is gone: nobody holds a place beside it, the anchor stays empty until a block stands there again)
                if rec != Some(-1) {
                    let held: Vec<u64> = vp.holds.iter().filter(|(_, h)| h.anchor as usize == idx).map(|(o, _)| *o).collect();
                    for o in held {
                        release_hold(vp, o);
                    }
                    let an = &mut vp.anchors[idx];
                    an.seats.clear();
                    an.queue.clear();
                    an.waiting.clear();
                    an.dead.clear();
                    an.by_centre = vec![Vec::new()];
                    an.day = day;
                    vp.blocks.insert(a, -1);
                }
                return (Claim::Full, false);
            }
            if rec.is_some_and(|b| b != cur) {
                vp.anchors[idx].day = -1;
            }
        }
        if !heart_kind && vp.anchors[idx].day != day {
            if !self.places_budget(now) {
                return (Claim::Later, false);
            }
            let stale: Vec<u64> = vp.holds.iter().filter(|(_, h)| h.anchor as usize == idx).map(|(o, _)| *o).collect();
            for o in stale {
                release_hold(vp, o);
            }
            if let Some(mut anchor) = self.places_build(vk, vp, a, ask) {
                anchor.day = day;
                vp.anchors[idx] = anchor;
                if anchored && cur >= 0 {
                    vp.blocks.insert(a, cur);
                }
            }
        }
        // the hold it has here
        let mut queued = false;
        if let Some(h) = vp.holds.get(&id).copied().filter(|h| h.anchor as usize == idx) {
            match h.pos {
                Pos::Seat(s) => {
                    let ok = !vp.anchors[idx].dead[s as usize]
                        && ask.not != Some(vp.anchors[idx].seats[s as usize].cell)
                        && vp.taken.get(&xz(vp.anchors[idx].seats[s as usize].cell)).is_some_and(|t| t.0 == id);
                    if ok {
                        if let Some(m) = vp.holds.get_mut(&id).filter(|_| !ask.probe) {
                            m.last = now;
                            m.prio = m.prio.max(prio);
                        }
                        return (claim_of(&vp.anchors[idx], &h), false);
                    }
                    // (an evicted or dead seat: a new one below; a step to another seat keeps the old one until the new one is found)
                    if !ask.probe && ask.not.is_none_or(|n| n != vp.anchors[idx].seats[s as usize].cell) {
                        release_hold(vp, id);
                    }
                }
                Pos::Queue(_) => {
                    // (a pick that only looks leaves the end of the wait to the running goal's refresh, which gives the target up)
                    if now - h.since > QUEUE_WAIT && !ask.probe {
                        // (it waited long enough: its own day, and this kind of target is left alone for a while)
                        release_hold(vp, id);
                        vp.full_until.insert((id, idx as u16), now + mingle);
                        return (Claim::Full, true);
                    }
                    queued = true;
                }
            }
        }
        if !queued && vp.full_until.get(&(id, idx as u16)).is_some_and(|t| *t > now) {
            return (Claim::Full, false);
        }
        // (the waiting list loses the villagers that left)
        {
            let holds = &vp.holds;
            let w: &World = self;
            vp.anchors[idx].waiting.retain(|o| live(w, holds, *o, now) && holds.get(o).is_some_and(|h| matches!(h.pos, Pos::Queue(_))));
        }
        queue_sync(vp, idx);
        let pos_in_queue = vp.anchors[idx].waiting.iter().position(|o| *o == id);
        // a villager in the queue goes after the head: only the head takes a freed seat
        let may_scan = pos_in_queue.is_none_or(|p| p == 0);
        // a cap (the rope, a chest, a bed's foot): the anchor is full while that many hold it, unless a higher priority takes the place of a lower one at the rope
        let cap = vp.anchors[idx].cap as usize;
        if cap > 0 && may_scan {
            let holders: Vec<u64> = vp.holds.iter().filter(|(o, h)| h.anchor as usize == idx && **o != id && matches!(h.pos, Pos::Seat(_)) && live(self, &vp.holds, **o, now)).map(|(o, _)| *o).collect();
            if holders.len() >= cap {
                // (the lowest priority, then the lowest entity id: no HashMap order decides)
                let low = holders.iter().copied().min_by_key(|o| (vp.holds[o].prio, *o));
                match low {
                    // (a pick that only looks leaves the holder be: the scan below answers its seat, the commit takes it)
                    Some(o) if matches!(vp.anchors[idx].key.kind, Kind::Rope) && vp.holds[&o].prio < prio => {
                        if !ask.probe {
                            release_hold(vp, o);
                        }
                    }
                    _ => return self.places_overflow(vp, idx, id, prio, group, centre, now, mingle, queued, ask),
                }
            }
        }
        // the seats, in the order of the centre (nearest to the asker first when it says where it is)
        let mut chosen = if may_scan { self.places_scan(vp, idx, id, prio, group, centre, ask, now, false) } else { None };
        // (audit S3: the garrison and the muster, a role's outer claim at a full heart, take an outer seat from a gatherer: the guards must stand, the gatherer's goal asks again)
        if chosen.is_none() && may_scan && ask.outer && prio >= Prio::Role && matches!(vp.anchors[idx].key.kind, Kind::Heart) {
            chosen = self.places_scan(vp, idx, id, prio, group, centre, ask, now, true);
        }
        // (the owner of a station takes the place of a visitor when every cell beside it is taken)
        if chosen.is_none() && may_scan && !ask.probe && prio == Prio::Owner && matches!(vp.anchors[idx].key.kind, Kind::Station) {
            let visitor = vp.holds.iter().filter(|(o, h)| h.anchor as usize == idx && **o != id && h.prio < Prio::Owner && matches!(h.pos, Pos::Seat(_))).map(|(o, h)| (h.prio, *o)).min();
            if let Some((_, o)) = visitor {
                release_hold(vp, o);
                chosen = self.places_scan(vp, idx, id, prio, group, centre, ask, now, false);
            }
        }
        match chosen {
            Some((s, _)) if ask.probe => {
                let seat = vp.anchors[idx].seats[s];
                (Claim::Seat { cell: seat.cell, face: seat.face }, false)
            }
            Some((s, evict_of)) => {
                if let Some(o) = evict_of {
                    release_hold(vp, o);
                }
                release_hold(vp, id);
                let cell = vp.anchors[idx].seats[s].cell;
                let face = vp.anchors[idx].seats[s].face;
                vp.taken.insert(xz(cell), (id, group));
                vp.holds.insert(id, Hold { anchor: idx as u16, pos: Pos::Seat(s as u16), prio, group, centre, last: now, since: now, out: ask.outer });
                vp.full_until.remove(&(id, idx as u16));
                (Claim::Seat { cell, face }, false)
            }
            None => self.places_overflow(vp, idx, id, prio, group, centre, now, mingle, queued, ask),
        }
    }

    /// The first usable seat of an anchor for `id`: `(seat, the holder it takes the seat from)`.
    #[allow(clippy::too_many_arguments)]
    fn places_scan(&mut self, vp: &mut VillagePlaces, idx: usize, id: u64, prio: Prio, group: u16, centre: u8, ask: &Ask, now: i64, evict_low: bool) -> Option<(usize, Option<u64>)> {
        let kind = vp.anchors[idx].key.kind;
        let rope_or_stall = matches!(kind, Kind::Rope | Kind::Stall(_) | Kind::Front);
        let ci = centre as usize % vp.anchors[idx].by_centre.len().max(1);
        let n = vp.anchors[idx].by_centre.get(ci).map_or(0, Vec::len);
        let spaced = vp.anchors[idx].spaced;
        let outer: Option<Vec<u16>> = ask.outer.then(|| vp.anchors[idx].by_centre.get(ci).map(|o| o.iter().rev().copied().collect()).unwrap_or_default());
        let order: Option<Vec<u16>> = outer.or_else(|| ask.near.map(|(x, z)| {
            let a = &vp.anchors[idx];
            let cost = |s: u16| {
                let seat = &a.seats[s as usize];
                f64::from(seat.bias) + ((f64::from(seat.cell[0]) + 0.5 - x).powi(2) + (f64::from(seat.cell[2]) + 0.5 - z).powi(2)).sqrt()
            };
            let mut o = a.by_centre.get(ci).cloned().unwrap_or_default();
            o.sort_by(|p, q| cost(*p).total_cmp(&cost(*q)).then(p.cmp(q)));
            o
        }));
        // (a step to one named seat looks at the whole list)
        let lim = if ask.only.is_some() { n } else { n.min(TRIES) };
        for k in 0..lim {
            let s = match &order {
                Some(o) => o[k],
                None => vp.anchors[idx].by_centre[ci][k],
            } as usize;
            if vp.anchors[idx].dead[s] {
                continue;
            }
            let cell = vp.anchors[idx].seats[s].cell;
            if ask.not == Some(cell) || ask.only.is_some_and(|o| o != cell) {
                continue;
            }
            let mut evict_of = None;
            if let Some(&(o, _)) = vp.taken.get(&xz(cell)) {
                if o != id && live(self, &vp.holds, o, now) {
                    // (the keeper's seat of a stall, and the rope: the owner takes it from a lower priority)
                    let evict = (rope_or_stall && (matches!(kind, Kind::Rope | Kind::Front) || s == 0) || evict_low) && vp.holds.get(&o).is_some_and(|h| h.prio < prio);
                    if !evict {
                        continue;
                    }
                    evict_of = Some(o);
                }
            }
            // (review R10: the keeper's own seat of a stall is spaced from nobody: a gatherer beside the stall's spot never keeps the keeper off it)
            if spaced && !(matches!(kind, Kind::Stall(_)) && s == 0) && crowded(self, vp, cell, group, id, evict_of, now) {
                continue;
            }
            if self.places_held_elsewhere(id, cell, now) {
                continue;
            }
            if !self.vox_step_cell_ok(cell[0], cell[1], cell[2]) {
                vp.anchors[idx].dead[s] = true;
                continue;
            }
            return Some((s, evict_of));
        }
        None
    }

    /// The cell of place `n` in the queue of anchor `idx` for villager `id` (audit S1, S8): `None` when there is no such place, or another villager holds the cell (a seat of the
    /// heart, the waiting cell of another chest). A cell a player built on is dropped from the queue (only called with `n` past the last waiter: nobody's place moves).
    fn places_queue_cell(&mut self, vp: &mut VillagePlaces, idx: usize, n: usize, id: u64, now: i64) -> Option<PCell> {
        loop {
            let c = vp.anchors[idx].queue.get(n).copied()?;
            if !self.vox_step_cell_ok(c[0], c[1], c[2]) {
                vp.anchors[idx].queue.remove(n);
                continue;
            }
            let held = vp.taken.get(&xz(c)).is_some_and(|t| t.0 != id && live(self, &vp.holds, t.0, now)) || self.places_held_elsewhere(id, c, now);
            return (!held).then_some(c);
        }
    }

    /// No seat: a queue cell near a single-use place, else `Full` (asked again after a mingle period).
    #[allow(clippy::too_many_arguments)]
    fn places_overflow(&mut self, vp: &mut VillagePlaces, idx: usize, id: u64, prio: Prio, group: u16, centre: u8, now: i64, mingle: i64, queued: bool, ask: &Ask) -> (Claim, bool) {
        // (audit S1/S8: the cell of a new place in the queue: standable, and held by nobody; a cell a player built on is dropped from the queue, which has no waiter behind it)
        let free_n = vp.anchors[idx].waiting.len();
        let new_cell = if vp.anchors[idx].waiting.contains(&id) { None } else { self.places_queue_cell(vp, idx, free_n, id, now) };
        let qlen = if new_cell.is_some() || vp.anchors[idx].waiting.contains(&id) { vp.anchors[idx].queue.len() } else { 0 };
        // (review R2: a keeper's claim never queues: its hold elsewhere, a seat or its place in another queue, is left as it is)
        if qlen > 0 && !(ask.no_queue && !queued) {
            let pos = vp.anchors[idx].waiting.iter().position(|o| *o == id);
            if ask.probe {
                let n = pos.or_else(|| (free_n < qlen).then_some(free_n));
                if let Some(n) = n {
                    return (Claim::Queue { cell: vp.anchors[idx].queue[n], n: n as u8 }, false);
                }
                // (a full place is remembered by a pick that only looks too: the asker's own note, no hold of anyone's moves)
                vp.full_until.insert((id, idx as u16), now + mingle);
                return (Claim::Full, false);
            }
            // (review R2: a villager whose wait moves from one queue of the village to another keeps the time it started waiting: the wait runs out all the same)
            let was = vp.holds.get(&id).filter(|h| matches!(h.pos, Pos::Queue(_))).map(|h| h.since);
            let n = match pos {
                Some(p) => Some(p),
                None if new_cell.is_some() && free_n < qlen => {
                    release_hold(vp, id);
                    // (the release may have moved the others up a cell: its place is the end of the list now)
                    let n = vp.anchors[idx].waiting.len();
                    vp.anchors[idx].waiting.push(id);
                    // (the hold below is the queue hold; the cell is held at once)
                    if let Some(c) = vp.anchors[idx].queue.get(n).copied() {
                        vp.taken.insert(xz(c), (id, group));
                    }
                    Some(n)
                }
                None => None,
            };
            if let Some(n) = n {
                let since = if queued { vp.holds.get(&id).map_or(now, |h| h.since) } else { was.unwrap_or(now) };
                vp.holds.insert(id, Hold { anchor: idx as u16, pos: Pos::Queue(n as u8), prio, group, centre, last: now, since, out: false });
                return (Claim::Queue { cell: vp.anchors[idx].queue[n], n: n as u8 }, false);
            }
        }
        // (a keeper's full stall is no reason to skip the stall's other seats, which the same villager asks for next; a pick that only looks lets no hold go)
        if ask.no_queue && !queued {
            return (Claim::Full, false);
        }
        if ask.probe {
            vp.full_until.insert((id, idx as u16), now + mingle);
            return (Claim::Full, false);
        }
        if queued {
            release_hold(vp, id);
        }
        vp.full_until.insert((id, idx as u16), now + mingle);
        (Claim::Full, false)
    }

    /// Villager `id` moves to another seat of the anchor it holds (not the one it stands on): the nearest free one for where it stands. `None`: nothing else is free.
    pub(in crate::world) fn place_shuffle(&mut self, e: &EntityBase) -> Option<PCell> {
        let rt = &self.vox.as_ref()?.rt.places;
        let vk = *rt.of.get(&e.id)?;
        let vp = rt.villages.get(&vk)?;
        let h = *vp.holds.get(&e.id)?;
        let a = vp.anchors.get(h.anchor as usize)?;
        let Pos::Seat(s) = h.pos else { return None };
        let (key, own) = (a.key, a.seats[s as usize].cell);
        let ask = Ask { near: Some((e.x, e.z)), not: Some(own), outer: h.out, ..Ask::default() };
        match self.place_ask(vk, e.id, key, h.prio, h.group, h.centre, ask) {
            Claim::Seat { cell, .. } if cell != own => Some(cell),
            _ => None,
        }
    }

    /// A triggered move (P4, audit F7): the villager standing on a heart seat steps ONE seat along, the next free seat counter-clockwise round its centre within about
    /// 70 degrees and 3 blocks of the same radius (so the way never crosses the heart: the chord of two seats that far from the bell and that close in angle keeps well over
    /// 2 blocks from it). `None` when no such seat is free; the old seat is kept then. The new seat is the villager's hold at once.
    pub(in crate::world) fn place_step(&mut self, e: &EntityBase) -> Option<PCell> {
        let rt = &self.vox.as_ref()?.rt.places;
        let vk = *rt.of.get(&e.id)?;
        let vp = rt.villages.get(&vk)?;
        let h = *vp.holds.get(&e.id)?;
        let a = vp.anchors.get(h.anchor as usize)?;
        let Pos::Seat(s) = h.pos else { return None };
        if a.key.kind != Kind::Heart || h.out {
            return None;
        }
        let own = a.seats[s as usize].cell;
        let c = a.centres.get(h.centre as usize % a.centres.len().max(1)).copied().unwrap_or(a.floor);
        let polar = |p: PCell| {
            let (dx, dz) = (f64::from(p[0] - c[0]), f64::from(p[2] - c[2]));
            (dz.atan2(dx), (dx * dx + dz * dz).sqrt())
        };
        let (a0, r0) = polar(own);
        let mut cand: Vec<(f64, PCell)> = Vec::new();
        for (i, seat) in a.seats.iter().enumerate() {
            if i == s as usize || a.dead[i] || vp.taken.get(&xz(seat.cell)).is_some_and(|t| live(self, &vp.holds, t.0, self.time)) {
                continue;
            }
            let (an, r) = polar(seat.cell);
            let delta = (an - a0).rem_euclid(std::f64::consts::TAU);
            if delta > 0.15 && delta <= 1.2 && (r - r0).abs() <= 3.0 {
                cand.push((delta, seat.cell));
            }
        }
        cand.sort_by(|p, q| p.0.total_cmp(&q.0).then((p.1[0], p.1[2], p.1[1]).cmp(&(q.1[0], q.1[2], q.1[1]))));
        let key = a.key;
        for (_, cell) in cand.into_iter().take(3) {
            let ask = Ask { not: Some(own), only: Some(cell), ..Ask::default() };
            let r = self.place_ask(vk, e.id, key, h.prio, h.group, h.centre, ask);
            if let Some(vp) = self.vox.as_mut().and_then(|v| v.rt.places.villages.get_mut(&vk)) {
                // (a seat that was not free is no reason to call the whole area full)
                vp.full_until.retain(|(o, _), _| *o != e.id);
            }
            if let Claim::Seat { cell: got, .. } = r {
                if got == cell {
                    return Some(cell);
                }
            }
        }
        None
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
                // (review R9: a seat a player built on since the claim is dead for the day: the villager lets it go and the next pick finds another)
                let ai = h.anchor as usize;
                if !self.vox_step_cell_ok(seat.cell[0], seat.cell[1], seat.cell[2]) {
                    if let Some(a) = self.vox.as_mut().and_then(|v| v.rt.places.villages.get_mut(&vk)).and_then(|vp| vp.anchors.get_mut(ai)) {
                        a.dead[s as usize] = true;
                    }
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

    /// Review R4 (claim on commit): the goal that starts on a pick's answer `cell` takes it now. `Some(cell)`: the villager holds it (it held it already, or the pick's answer
    /// was still free); `None`: it is gone (the goal does not start, the next pick looks again).
    pub(in crate::world) fn place_commit(&mut self, id: u64, cell: PCell) -> Option<PCell> {
        let p = self.vox.as_mut()?.rt.places.pending.remove(&id);
        if let Some((_, Claim::Seat { cell: c, .. } | Claim::Queue { cell: c, .. })) = self.place_of(id) {
            if c == cell {
                return Some(cell);
            }
        }
        let p = p?;
        let ask = match p.answer {
            Claim::Seat { cell: c, .. } if c == cell => Ask { only: Some(cell), ..p.ask },
            Claim::Queue { cell: c, .. } if c == cell => p.ask,
            _ => return None,
        };
        match self.place_ask(p.vk, id, p.key, p.prio, p.group, p.centre, ask) {
            Claim::Seat { cell: c, .. } | Claim::Queue { cell: c, .. } if c == cell => Some(cell),
            // (another answer than the one the pick saw: let it go, the next pick looks again)
            Claim::Seat { .. } | Claim::Queue { .. } => {
                self.place_release(id);
                None
            }
            _ => None,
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

    /// Whether anchor `key` of village `vk` is built and has no seat at all today (audit S6: a rope with no standable cell beside the bell's floor).
    pub(in crate::world) fn places_anchor_empty(&self, vk: i32, key: AnchorKey) -> bool {
        let Some(vp) = self.vox.as_ref().and_then(|v| v.rt.places.villages.get(&vk)) else { return false };
        vp.index.get(&key).and_then(|i| vp.anchors.get(*i as usize)).is_some_and(|a| a.seats.is_empty())
    }

    /// The place villager `id` holds now.
    pub(in crate::world) fn place_of(&self, id: u64) -> Option<(AnchorKey, Claim)> {
        let rt = &self.vox.as_ref()?.rt.places;
        let vp = rt.villages.get(rt.of.get(&id)?)?;
        let h = vp.holds.get(&id)?;
        let a = vp.anchors.get(h.anchor as usize)?;
        // (a seat another villager took after this hold went stale is no longer its)
        if let Pos::Seat(s) = h.pos {
            if vp.taken.get(&xz(a.seats[s as usize].cell)).is_none_or(|t| t.0 != id) {
                return None;
            }
        }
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
        match if h.out { Face::Outward } else { own.face } {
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
fn crowded(w: &World, vp: &VillagePlaces, cell: PCell, group: u16, id: u64, evicted: Option<u64>, now: i64) -> bool {
    for dx in -1..=1 {
        for dz in -1..=1 {
            if let Some(&(o, g)) = vp.taken.get(&(cell[0] + dx, cell[2] + dz)) {
                if o != id && Some(o) != evicted && g != group && live(w, &vp.holds, o, now) {
                    return true;
                }
            }
        }
    }
    false
}
