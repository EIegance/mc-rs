//! VOX meeting area (alpha 5, A5-4; ALPHA5 1.1, `docs/decisions/pending/vox-a5-4.md`). The area is the open walkable ground within `plaza.radius` of the heart block
//! (`vox_ext::work::in_plaza_range`), flooded once a day (the village's dawn slot, or lazily at the first gather after a load) and never saved. Up to
//! `plaza.max-spots` standing spots (spread over the area by farthest-point sampling, 4 blocks and more from the heart block, `plaza.spot-spacing` apart) are picked from it; they
//! are the stalls' places. VOX-BELL-SPREAD (playtest 0719 V7): the gatherers form groups of about `plaza.group-size`; each villager holds a seat, the free open cell
//! nearest to its group's centre (the bell's floor; a big village has 2-3 centres), at least 2 blocks from every other seat, for the day, so a crowd stands round the
//! bell like people round a square (along a lane on a narrow path) and what does not fit stays at its own place. The food roles (farmer, butcher, fisherman) stand at a
//! stall and hand food to hungry neighbours. The Social flag is "inside the area" (one distance test, no entity query). Everything is a hash: no `Random` draw; the flood
//! is billed to the dawn read budget; with `vox-village-work` off none of it runs.

use super::super::ai::{LookControl, Navigation};
use super::food::{inventory_points, points_of};
use super::schedule::{add_item, dist2, take_item, vox_mut, PHASE_NONE, PHASE_PLAZA};
use super::*;
use crate::vox_ext::beats as b;
use crate::vox_ext::types::{act, flag};
use crate::vox_ext::work::{in_plaza_radius, plaza_keep_out, plaza_scale};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

/// The places of one villager in today's meeting area (runtime).
#[derive(Clone, Copy, Debug, Default)]
pub struct Slot {
    /// The group (`0..groups`) and the member index in it (the angle on the circle).
    pub group: u32,
    pub idx: u8,
    /// The mingle epoch `cell` and `spot` were made for, the spot of the group then and the villager's own cell on the circle around it.
    pub epoch: i64,
    pub spot: [i32; 3],
    pub cell: [i32; 3],
    /// No seat was free (VOX-BELL-SPREAD: the area is full): the villager stays at its own place instead of piling up.
    pub none: bool,
}

/// The meeting area of one village (runtime only; `VoxRuntime.plazas`, keyed by [`plaza_key`] of its heart block).
#[derive(Clone, Debug, Default)]
pub struct Plaza {
    /// The day it was flooded.
    pub day: i64,
    /// The heart block (the bell).
    pub heart: [i32; 3],
    /// The radius the area was flooded with (VOX-LIFE-2: `plaza.radius` at least, more for a crowd, see `plaza_scale`).
    pub radius: i32,
    /// Nobody stands within this many blocks of the heart block (`plaza_keep_out`).
    pub keep: i32,
    /// How many walkable cells the flood found.
    pub cells: u32,
    /// The y villagers stand at round the heart block (the bell's own y, or the floor under a bell hung above head height).
    pub floor_y: i32,
    /// The centres of the gathering (VOX-BELL-SPREAD): the heart block's floor, and for a big village (more than 24 gatherers) one or two more open places in the area a few
    /// blocks out; each group's seats are the free cells nearest to its centre, so a crowd stands round the bell like people round a square and a big village spreads over
    /// 2-3 open spots (user 2026-11-23).
    pub centres: Vec<[i32; 3]>,
    /// The standing spots (at most `plaza.max-spots`), picked by distance to the heart block, then x, then z.
    pub spots: Vec<[i32; 3]>,
    /// The two spots on the edge nearest the food roles' stations (hand-outs).
    pub stalls: Vec<[i32; 3]>,
    /// The villagers that gather (adults near the heart block at the build) and the groups they form.
    pub gatherers: u32,
    /// The spots come in rounds of this many (one spot a group, far from each other): a group at mingle epoch `e` takes spot `(e mod rounds) * round + group`.
    pub round: usize,
    /// Members per group so far, and every villager's slot of today.
    pub members: Vec<u8>,
    pub slots: HashMap<u64, Slot>,
    /// Every open walkable cell of the area in the flood's order, nearest to the bell by the walk first (VOX-BELL-SPREAD: the seats are picked from it).
    pub area: Vec<[i32; 3]>,
    /// The seats held today: the cell, and the villager that stands or walks to it (one villager a seat, seats at least 2 blocks apart).
    pub held: HashMap<[i32; 3], u64>,
}

#[cfg(test)]
thread_local! {
    /// Test counter: how often an area was flooded.
    pub static BUILDS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// The key of a heart block in `VoxRuntime.plazas`.
pub fn plaza_key(heart: [i32; 3]) -> i32 {
    heart[0].wrapping_mul(73_856_093) ^ heart[1].wrapping_mul(19_349_663) ^ heart[2].wrapping_mul(83_492_791)
}

fn tup(p: [i32; 3]) -> (i32, i32, i32) {
    (p[0], p[1], p[2])
}

fn d2xz(a: [i32; 3], b: [i32; 3]) -> i64 {
    let (dx, dz) = (i64::from(a[0] - b[0]), i64::from(a[2] - b[2]));
    dx * dx + dz * dz
}

fn is_food_role(p: Prof) -> bool {
    matches!(p, Prof::Farmer | Prof::Butcher | Prof::Fisherman)
}

/// The mingle epoch of a group: the plain clock cut into `plaza.mingle-ticks` pieces, each group shifted by its own hash (so the groups do not all move at once).
fn epoch_of(cfg: &VoxConfig, group: u32, tod: i64) -> i64 {
    let len = i64::from(cfg.plaza_mingle_ticks.max(1));
    (tod + (b::mix(u64::from(group), 0x9A7A_7101) % ((len / 3).max(1) as u64)) as i64) / len
}

/// The standing spots out of the candidate cells `order` (sorted): rounds of `round` spots, each spot the cell farthest from the spots of its round, the round before and
/// the heart block, at least `gap` blocks from every spot picked so far; at most `cap` spots. The first spot is the cell nearest to 6 blocks from the heart block.
fn spread_spots(order: &[[i32; 3]], heart: [i32; 3], cap: usize, gap: i64, round: usize) -> Vec<[i32; 3]> {
    let mut spots: Vec<[i32; 3]> = Vec::new();
    let mut prev: Vec<[i32; 3]> = Vec::new();
    while spots.len() < cap {
        let mut this: Vec<[i32; 3]> = Vec::new();
        while this.len() < round.max(1) && spots.len() + this.len() < cap {
            let pick = if spots.is_empty() && this.is_empty() {
                order.iter().copied().min_by_key(|c| ((d2xz(*c, heart) - 36).abs(), c[0], c[2], c[1]))
            } else {
                let mut best: Option<(i64, [i32; 3])> = None;
                for c in order.iter().copied() {
                    let used = spots.iter().chain(this.iter()).map(|s| d2xz(*s, c)).min().unwrap_or(i64::MAX);
                    if used < gap * gap {
                        continue;
                    }
                    let spread = this.iter().chain(prev.iter()).map(|s| d2xz(*s, c)).min().unwrap_or(i64::MAX);
                    let score = spread.min(d2xz(c, heart));
                    if best.is_none_or(|b| score > b.0) {
                        best = Some((score, c));
                    }
                }
                best.map(|b| b.1)
            };
            match pick {
                Some(c) => this.push(c),
                None => break,
            }
        }
        if this.is_empty() {
            break;
        }
        spots.extend(this.iter().copied());
        prev = this;
    }
    spots
}

/// Two seats are at least this far apart (squared, blocks): 2 blocks, so nobody stands on another's shoulder.
const SEAT_GAP2: i64 = 4;

/// Whether a seat held in `taken` (by x, z) is closer than [`SEAT_GAP2`] to the cell.
fn seat_crowded(taken: &HashSet<(i32, i32)>, c: [i32; 3]) -> bool {
    (-1..=1).any(|dx| (-1..=1).any(|dz| taken.contains(&(c[0] + dx, c[2] + dz))))
}

/// How many seats (cells at least `keep` blocks from the heart block, 2 blocks apart) the area holds: counted greedily from the heart block outwards.
fn seat_capacity(cells: &[[i32; 3]], heart: [i32; 3], keep: i32) -> usize {
    let mut taken: HashSet<(i32, i32)> = HashSet::new();
    for c in cells.iter().copied().filter(|c| d2xz(*c, heart) >= i64::from(keep * keep)) {
        if !seat_crowded(&taken, c) {
            taken.insert((c[0], c[2]));
        }
    }
    taken.len()
}

/// The seats keep this many blocks from the heart block: 3 in a village of the settings' size, 4 for a crowd's wider area.
fn seat_keep(keep: i32) -> i32 {
    keep.clamp(3, 4)
}

impl World {
    /// A cell of the meeting area: solid ground that is not farmland, a cactus or a fence, free feet and head room (an unloaded cell is not).
    fn plaza_cell_ok(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.plaza_cell_ok_roof(x, y, z, true)
    }

    fn plaza_cell_ok_roof(&mut self, x: i32, y: i32, z: i32, roof: bool) -> bool {
        let below = self.vox_block(x, y - 1, z);
        if below <= 0 || matches!(below, 60 | 81 | 85 | 107 | 113 | 139) || !crate::block::by_id(below).is_some_and(|b| b.is_solid) {
            return false;
        }
        let free = |id: i32| id == 0 || (super::scan::passable(id) && !matches!(id, 30 | 51 | 90));
        let feet = self.vox_block(x, y, z);
        free(feet) && free(self.vox_block(x, y + 1, z)) && !(roof && self.plaza_roofed(x, y, z))
    }

    /// A roof over the cell within 8 blocks above the head (VOX-BELL-SPREAD: the inside of a house, an arcade, a porch is no meeting ground; leaves are not a roof).
    fn plaza_roofed(&mut self, x: i32, y: i32, z: i32) -> bool {
        for dy in 2..=9 {
            let id = self.vox_block(x, y + dy, z);
            if id > 0 && id != 18 && !super::scan::passable(id) && !matches!(id, 8..=11) {
                return true;
            }
        }
        false
    }

    /// The flood: the walkable cells connected to the standable cell beside the heart block within the range, at most `plaza.max-cells` (about 2,000 reads at most;
    /// every column is tried once). Returns them in discovery order.
    fn plaza_flood(&mut self, cfg: &VoxConfig, heart: [i32; 3], radius: i32, max_cells: i32) -> Vec<[i32; 3]> {
        // (VOX-BELL-SPREAD, audit F1: a bell hung above head height has its floor under it: the flood starts there and its vertical range is round the floor)
        let hc0 = tup(heart);
        let floor = self.vox_bell_floor(hc0);
        let (hc, start) = if floor != hc0 { ((hc0.0, floor.1, hc0.2), floor) } else { (hc0, self.vox_approach(hc0)) };
        let mut cells: Vec<[i32; 3]> = Vec::new();
        // (the cell under a hanging bell is covered by its frame: the start is not roof-checked)
        if !self.plaza_cell_ok_roof(start.0, start.1, start.2, false) {
            return cells;
        }
        let mut seen: HashSet<(i32, i32)> = HashSet::new();
        let mut q = VecDeque::new();
        seen.insert((start.0, start.2));
        q.push_back(start);
        cells.push([start.0, start.1, start.2]);
        let max = max_cells.max(1) as usize;
        while let Some((x, y, z)) = q.pop_front() {
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                if cells.len() >= max {
                    return cells;
                }
                let (nx, nz) = (x + dx, z + dz);
                if !seen.insert((nx, nz)) || !in_plaza_radius(cfg, radius, hc, (nx, hc.1, nz)) {
                    continue;
                }
                for ny in [y, y + 1, y - 1] {
                    if in_plaza_radius(cfg, radius, hc, (nx, ny, nz)) && self.plaza_cell_ok(nx, ny, nz) {
                        cells.push([nx, ny, nz]);
                        q.push_back((nx, ny, nz));
                        break;
                    }
                }
            }
        }
        cells
    }

    /// Makes today's area of a heart block: the flood, the spots, the stalls and the head count of the gatherers.
    fn plaza_build(&mut self, cfg: &VoxConfig, heart: [i32; 3], day: i64) -> Plaza {
        #[cfg(test)]
        BUILDS.with(|c| c.set(c.get() + 1));
        // the gatherers: the adults within the village's reach, counted once a day (counted first: the area grows with the crowd, and the spots come in rounds of one
        // spot a group)
        let mut gatherers = 0u32;
        for id in self.vox_villagers_near(f64::from(heart[0]), f64::from(heart[1]), f64::from(heart[2]), f64::from(cfg.beats_points_radius), 16.0) {
            gatherers += matches!(self.entity_map.get(&id), Some(Entity::PathMob(m)) if m.age >= 0) as u32;
        }
        let (mut radius, max_cells, cap, gap) = plaza_scale(cfg, gatherers as usize);
        let mut cells = self.plaza_flood(cfg, heart, radius, max_cells);
        // VOX-BELL-SPREAD: a crowd needs a seat each (2 blocks apart); where the houses take the room the area grows (up to 32 blocks) along the paths and plazas until it has them
        let want = (gatherers + gatherers / 4) as usize;
        while gatherers > 0 && radius < 32 && !cells.is_empty() && seat_capacity(&cells, heart, seat_keep(plaza_keep_out(cfg, radius))) < want {
            radius = (radius + 6).min(32);
            let disc = (f64::from(radius) * f64::from(radius) * std::f64::consts::PI) as i32;
            cells = self.plaza_flood(cfg, heart, radius, max_cells.max(disc).min(4096));
        }
        if cells.is_empty() {
            gatherers = 0;
        }
        let groups = (gatherers as usize / cfg.plaza_group_size.max(1) as usize).max(1);
        // the spots (VOX-LIFE, playtest 0716 item 15: the bell only gives the area its centre): spread over the area by farthest-point sampling, in rounds of one spot a
        // group: a round's spots are far from each other and from the round before, so the groups stand all over the area at any time and move to the far side of it, not
        // to the next spot beside them. 4 blocks and more from the heart block (3 when the ground is tight), inside the range's last block, `plaza.spot-spacing` apart.
        let (cap, gap) = (cap.max(1) as usize, i64::from(gap.max(1)));
        let reach = i64::from((radius - 1).max(1));
        let keep = plaza_keep_out(cfg, radius);
        let from = i64::from(keep + 2).max(4);
        let mut order: Vec<[i32; 3]> = cells.iter().copied().filter(|c| d2xz(*c, heart) >= from * from && d2xz(*c, heart) <= reach * reach).collect();
        if order.len() < 6 {
            order = cells.iter().copied().filter(|c| d2xz(*c, heart) >= 9).collect();
        }
        order.sort_by_key(|c| (c[0], c[2], c[1]));
        let round = groups.min(cap);
        let mut spots = spread_spots(&order, heart, cap, gap, round);
        // a tiny room (the heart block indoors): any cell but the ones beside it, 2 apart
        if spots.is_empty() {
            let mut near: Vec<[i32; 3]> = cells.iter().copied().filter(|c| d2xz(*c, heart) >= 4).collect();
            near.sort_by_key(|c| (d2xz(*c, heart), c[0], c[2], c[1]));
            for c in near {
                if spots.len() < cap && spots.iter().all(|s| d2xz(*s, c) >= 4) {
                    spots.push(c);
                }
            }
        }
        // the stalls: the two spots nearest the food roles' stations
        let near = self.vox_poi_near(heart[0], heart[1], heart[2], cfg.beats_points_radius.max(cfg.plaza_radius), 24, |id| Prof::for_workstation(id).is_some_and(is_food_role));
        let mut stalls = Vec::new();
        if !spots.is_empty() {
            let (sx, sz) = if near.is_empty() {
                (heart[0], heart[2])
            } else {
                (near.iter().map(|p| p.x).sum::<i32>() / near.len() as i32, near.iter().map(|p| p.z).sum::<i32>() / near.len() as i32)
            };
            let mut by: Vec<[i32; 3]> = spots.clone();
            by.sort_by_key(|s| (d2xz(*s, [sx, 0, sz]), s[0], s[2]));
            stalls = by.into_iter().take(2).collect();
        }
        if spots.is_empty() {
            gatherers = 0;
        }
        let groups = (gatherers as usize / cfg.plaza_group_size.max(1) as usize).max(1);
        // (the area stays in the flood's order: the nearest cell by the way a villager walks first)
        let area = cells;
        let cells = area.len() as u32;
        let floor = self.vox_bell_floor(tup(heart));
        let floor_y = if floor == tup(heart) { heart[1] } else { floor.1 };
        let mut centres = vec![[heart[0], floor_y, heart[2]]];
        if gatherers > 24 {
            let k = ((gatherers + 19) / 20).clamp(2, 3) as usize;
            let out = f64::from((radius / 2).clamp(7, 14));
            for i in 1..k {
                let a = (i as f64) * std::f64::consts::TAU / (k as f64) + (day.rem_euclid(7) as f64) * 0.4;
                let (px, pz) = (f64::from(heart[0]) + out * a.cos(), f64::from(heart[2]) + out * a.sin());
                let best = area
                    .iter()
                    .copied()
                    .filter(|c| d2xz(*c, heart) >= i64::from(keep * keep) && centres.iter().all(|o| d2xz(*o, *c) >= 36))
                    .min_by_key(|c| (((f64::from(c[0]) - px).powi(2) + (f64::from(c[2]) - pz).powi(2)) as i64, c[0], c[2], c[1]));
                if let Some(c) = best {
                    centres.push(c);
                }
            }
        }
        Plaza { day, heart, radius, keep, floor_y, centres, cells, spots, stalls, gatherers, round, members: vec![0; groups], slots: HashMap::new(), area, held: HashMap::new() }
    }

    /// Today's area of a heart block is there (built now when it is not: the first gather after a load, a village the dawn did not reach).
    pub(super) fn plaza_ensure(&mut self, cfg: &VoxConfig, heart: [i32; 3], day: i64) {
        let key = plaza_key(heart);
        if self.vox.as_ref().and_then(|v| v.rt.plazas.get(&key)).is_some_and(|p| p.day == day && p.heart == heart) {
            return;
        }
        let from = self.vox_reads();
        let p = self.plaza_build(cfg, heart, day);
        self.vox_dawn_charge(from);
        if let Some(v) = self.vox.as_mut() {
            v.rt.plazas.insert(key, p);
        }
    }

    /// The village dawn slot of the meeting area (`vox_village_dawn_slots`; runs only with `vox-village-work`): floods today's area and drops the stale ones.
    pub(in crate::world) fn vox_plaza_dawn(&mut self, cfg: &std::sync::Arc<VoxConfig>, village: usize, day: i64) {
        let Some((c, r)) = self.vox.as_ref().and_then(|v| v.villages.get(village)).map(|v| (v.center, v.radius)) else { return };
        if let Some(v) = self.vox.as_mut() {
            v.rt.plazas.retain(|_, p| p.day >= day - 2);
        }
        if let Some(bell) = self.vox_nearest_bell(c.0, c.1, c.2, r.max(16) + 16) {
            self.plaza_ensure(cfg, bell, day);
        }
    }

    /// The gather pick of a villager (`vox_pick`; `Some` replaces the plain walk to the heart block): the food roles to their stall, everyone else to its place on the
    /// circle of its group's spot. `None`: no area (switch off, no heart block, no open ground): the alpha-4 gather.
    pub(in crate::world) fn vox_plaza_gather(&mut self, cfg: &VoxConfig, e: &EntityBase, v: &VoxVillager) -> Option<(u8, (i32, i32, i32))> {
        if !cfg.parts.work {
            return None;
        }
        // (VOX-LIFE: an elder, or a librarian on its reading day, sits at its group's spot like the others; it no longer has a seat at the bell)
        let bell = v.bell?;
        let day = self.day_time / 24000;
        self.plaza_ensure(cfg, bell, day);
        let key = plaza_key(bell);
        let uh = b::uuid_hash(e.uuid);
        let tod = self.day_time % 24000;
        let mut food_anchor: Option<[i32; 3]> = None;
        let mut food_stall: Option<[i32; 3]> = None;
        let (cur, groups) = {
            let p = self.vox.as_ref()?.rt.plazas.get(&key).filter(|p| p.heart == bell && !p.spots.is_empty())?;
            // (an elder farmer sits with a group, it does not keep a stall)
            if is_food_role(v.prof) && !self.vox_gather_seat(cfg, e, v) {
                // (AI-5: the stall the uuid says, the other one when another food role stands at it)
                let n = p.stalls.len();
                let stalls: Vec<[i32; 3]> = (0..n).map(|i| p.stalls[((uh % n as u64) as usize + i) % n]).collect();
                match stalls.iter().copied().find(|c| self.vox_stand_free(e.id, tup(*c))) {
                    Some(pick) => food_stall = Some(pick),
                    // (VOX-BELL-SPREAD, audit F3: both stalls are taken: a seat of its own near the stall, never a stall's cell on top of another's)
                    None => food_anchor = Some(stalls[0]),
                }
            }
            (p.slots.get(&e.id).copied(), p.members.len())
        };
        if let Some(pick) = food_stall {
            // (a seat it had as a gatherer is let go)
            if let Some(p) = self.vox.as_mut()?.rt.plazas.get_mut(&key) {
                p.slots.remove(&e.id);
            }
            return Some((PHASE_PLAZA, tup(pick)));
        }
        if let Some(anchor) = food_anchor {
            let epoch = tod / i64::from(cfg.plaza_mingle_ticks.max(1));
            if let Some(s) = cur.filter(|s| s.epoch == epoch) {
                return Some(if s.none { (PHASE_NONE, (0, 0, 0)) } else { (PHASE_PLAZA, tup(s.cell)) });
            }
            let seat = self.plaza_seat(e.id, key, anchor, bell);
            if let Some(p) = self.vox.as_mut()?.rt.plazas.get_mut(&key) {
                p.slots.insert(e.id, Slot { group: 0, idx: 0, epoch, spot: anchor, cell: seat.unwrap_or(anchor), none: seat.is_none() });
            }
            return Some(seat.map_or((PHASE_NONE, (0, 0, 0)), |c| (PHASE_PLAZA, tup(c))));
        }
        // (the slot of today: the group is made once, at the first pick of the day)
        let (group, idx, fresh) = match cur {
            Some(s) => (s.group, s.idx, false),
            None => {
                let pair = self.vox_beat_pair_ph(cfg, e, v, day);
                let p = self.vox.as_mut()?.rt.plazas.get_mut(&key)?;
                let gatherers = p.gatherers.max(1) as usize;
                let g = match pair {
                    // (friends share the group of their pair)
                    Some(ph) => crate::vox_ext::work::gather_group(cfg, ph, day, gatherers) as u32,
                    None => {
                        // two hash choices, the emptier group: groups of 2-4 instead of a lottery
                        let g1 = crate::vox_ext::work::gather_group(cfg, uh, day, gatherers) as u32;
                        let g2 = crate::vox_ext::work::gather_group(cfg, b::mix(uh, 0x5EC0_4D01), day, gatherers) as u32;
                        if p.members[g2 as usize % groups] < p.members[g1 as usize % groups] {
                            g2
                        } else {
                            g1
                        }
                    }
                };
                let g = g % groups as u32;
                let idx = p.members[g as usize];
                p.members[g as usize] = idx.saturating_add(1);
                (g, idx, true)
            }
        };
        // (VOX-BELL-SPREAD: a seat is for the day; a villager that found the area full asks again each mingle period)
        let epoch = epoch_of(cfg, group, tod);
        if !fresh && cur.is_some_and(|s| !s.none || s.epoch == epoch) {
            return cur.map(|s| if s.none { (PHASE_NONE, (0, 0, 0)) } else { (PHASE_PLAZA, tup(s.cell)) });
        }
        // the group's centre, and the villager's seat nearest to it
        let spot = {
            let p = self.vox.as_ref()?.rt.plazas.get(&key)?;
            p.centres[group as usize % p.centres.len().max(1)]
        };
        let seat = self.plaza_seat(e.id, key, spot, bell);
        if let Some(p) = self.vox.as_mut()?.rt.plazas.get_mut(&key) {
            p.slots.insert(e.id, Slot { group, idx, epoch, spot, cell: seat.unwrap_or(spot), none: seat.is_none() });
        }
        // (VOX-BELL-SPREAD: no free seat in the area: the villager stays where its own schedule puts it, `vox_meet_pick`)
        Some(seat.map_or((PHASE_NONE, (0, 0, 0)), |c| (PHASE_PLAZA, tup(c))))
    }

    /// The seat of villager `id` for the next stretch (VOX-BELL-SPREAD, playtest 0719 V7): the open cell of the area nearest to the group's `spot` that is `keep` blocks and
    /// more from the heart block, at least 2 blocks from every other held seat and that nobody else stands on or walks to; the seat is held for the villager (its last one is
    /// let go). The area is the flood of open ground (no roofed cells) that grows with the crowd, so a crowd on a narrow path lines up along it. `None`: the area is full.
    fn plaza_seat(&mut self, id: u64, key: i32, spot: [i32; 3], bell: [i32; 3]) -> Option<[i32; 3]> {
        let mut held = std::mem::take(&mut self.vox.as_mut()?.rt.plazas.get_mut(&key)?.held);
        // (a seat whose holder is gone, or has taken another, is free)
        {
            let p = self.vox.as_ref()?.rt.plazas.get(&key)?;
            held.retain(|c, o| *o != id && self.entity_map.contains_key(o) && p.slots.get(o).is_some_and(|s| !s.none && s.cell == *c));
        }
        let p = self.vox.as_ref()?.rt.plazas.get(&key)?;
        let keep = i64::from(seat_keep(p.keep));
        let taken: HashSet<(i32, i32)> = held.keys().map(|c| (c[0], c[2])).collect();
        // (the bell's own centre: the first free cell of the flood's order, the nearest by the walk; another centre: the nearest in a straight line)
        let by_walk = (spot[0], spot[2]) == (bell[0], bell[2]);
        let mut best: Option<(i64, [i32; 3])> = None;
        for c in p.area.iter().copied() {
            let d = if by_walk { 0 } else { d2xz(c, spot) };
            if best.is_some_and(|b| (d, c) >= b) || d2xz(c, bell) < keep * keep || seat_crowded(&taken, c) || !self.vox_stand_free(id, tup(c)) {
                continue;
            }
            best = Some((d, c));
            if by_walk {
                break;
            }
        }
        let seat = best.map(|b| b.1);
        if let Some(c) = seat {
            held.insert(c, id);
        }
        if let Some(p) = self.vox.as_mut()?.rt.plazas.get_mut(&key) {
            p.held = held;
        }
        seat
    }

    /// The cell of the villager nearest to `e` within 8 blocks (a stall's customer: the face of a food role in the gathering), `None` when it stands alone.
    fn plaza_nearest_villager(&self, e: &EntityBase) -> Option<(i32, i32, i32)> {
        let mut best: Option<(f64, (i32, i32, i32))> = None;
        for id in self.vox_villagers_near(e.x, e.y, e.z, 8.0, 3.0) {
            if id == e.id {
                continue;
            }
            let Some(o) = self.entity_map.get(&id).map(|o| o.base()) else { continue };
            let d = (o.x - e.x).powi(2) + (o.z - e.z).powi(2);
            if best.is_none_or(|b| d < b.0) {
                best = Some((d, Self::vox_cell_of(o)));
            }
        }
        best.map(|b| b.1)
    }

    /// The Social flag by area (`vox_goal_tick`, gather and meal): `Some(true)` when the villager stands inside the meeting area of its heart block, `Some(false)`
    /// when it does not yet; `None` when there is no area (the alpha-4 count of the neighbours then decides).
    pub(in crate::world) fn vox_plaza_met(&mut self, cfg: &VoxConfig, e: &EntityBase, ax: &AnimalCtx) -> Option<bool> {
        if !cfg.parts.work {
            return None;
        }
        let bell = ax.vil.vox.as_deref()?.bell?;
        self.plaza_ensure(cfg, bell, self.day_time / 24000);
        self.vox.as_ref()?.rt.plazas.get(&plaza_key(bell)).filter(|p| p.heart == bell && !p.spots.is_empty())?;
        let p = self.vox.as_ref()?.rt.plazas.get(&plaza_key(bell))?;
        Some(in_plaza_radius(cfg, p.radius, (bell[0], p.floor_y, bell[2]), Self::vox_cell_of(e)))
    }

    /// The best food a food role can give now: the best item of the store at its workstation (A5-3's producers fill it), else of its own inventory; the second is
    /// `true` for the store. `None` when it has none.
    fn plaza_food_source(&self, cfg: &VoxConfig, v: &VoxVillager) -> Option<(ItemStack, bool)> {
        let best = |items: &[ItemStack]| items.iter().filter(|s| s.size > 0 && points_of(cfg, s.id) > 0).max_by_key(|s| (points_of(cfg, s.id), s.id)).map(|s| ItemStack::new(s.id, 1, s.metadata));
        if let Some(job) = v.job {
            if let Some(s) = self.vox.as_ref().and_then(|w| w.store_view(job)).and_then(|s| best(&s.items)) {
                return Some((s, true));
            }
        }
        best(&v.inventory).map(|s| (s, false))
    }

    /// One hand-out of a food role at its stall: the nearest adult within `handout.range` that is short of food and was not fed today gets one item (from the store, else
    /// the inventory) and the `FED` flag. With a player near, a thrown item flies the way (a real item entity that cannot be picked up and is gone in 12 ticks: the food
    /// is already in the receiver's inventory); without an audience nothing is drawn.
    fn plaza_handout(&mut self, cfg: &VoxConfig, e: &EntityBase, ax: &mut AnimalCtx) -> bool {
        let Some(v) = ax.vil.vox.as_deref() else { return false };
        let Some((item, from_store)) = self.plaza_food_source(cfg, v) else { return false };
        let job = v.job;
        let mut best: Option<(f64, u64)> = None;
        for id in self.vox_villagers_near(e.x, e.y, e.z, f64::from(cfg.handout_range), 3.0) {
            if id == e.id {
                continue;
            }
            let Some(Entity::PathMob(m)) = self.entity_map.get(&id) else { continue };
            let Some(rv) = m.vil.vox.as_deref() else { continue };
            if m.age < 0 || rv.flags & flag::FED != 0 || inventory_points(cfg, &rv.inventory) >= cfg.food_share_take {
                continue;
            }
            let d = (m.base.x - e.x).powi(2) + (m.base.z - e.z).powi(2);
            if best.is_none_or(|(bd, bid)| (d, id) < (bd, bid)) {
                best = Some((d, id));
            }
        }
        let Some((_, rid)) = best else { return false };
        // (into the receiver first: a full inventory takes nothing and nothing is lost)
        let (rx, rz) = match self.entity_map.get_mut(&rid) {
            Some(Entity::PathMob(m)) => {
                let (rx, rz) = (m.base.x, m.base.z);
                let Some(arc) = m.vil.vox.as_mut() else { return false };
                let rv = Arc::make_mut(arc);
                if add_item(cfg, &mut rv.inventory, item.clone()) != 0 {
                    return false;
                }
                rv.flags |= flag::FED;
                (rx, rz)
            }
            _ => return false,
        };
        let taken = from_store && job.is_some_and(|j| self.vox.as_mut().is_some_and(|w| w.store_take(j, item.id, item.metadata, 1) == 1));
        if !taken {
            take_item(&mut vox_mut(ax).inventory, item.id, 1);
        }
        if self.nearest_audience(e.x, e.y, e.z, f64::from(cfg.beats_player_range)).is_some() {
            let mut it = crate::entity::ItemEntity::new(e.x, e.y + 1.0, e.z, item);
            let (dx, dz) = (rx - e.x, rz - e.z);
            let len = (dx * dx + dz * dz).sqrt().max(0.5);
            (it.base.velocity_x, it.base.velocity_y, it.base.velocity_z) = (dx / len * 0.12, 0.18, dz / len * 0.12);
            it.velocity_set = true;
            it.pickup_delay = crate::entity::SHOW_PICKUP_DELAY;
            it.age = 5988;
            self.add_entity(Entity::Item(it));
        }
        true
    }

    /// The goal tick of `PHASE_PLAZA` (`spot` holds the point the villager looks at, `timer` the walk's repath countdown): walks to its cell, then stands there facing its
    /// group (the food roles face the heart block); the meal, the deposit, the sharing and the breeding of the gather run on the clock like the alpha-4 gather's, the food
    /// roles hand out, and the lead of a group speaks now and then. `PHASE_PLAZA` is picked only with `vox-village-work`.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::world) fn vox_plaza_tick(
        &mut self,
        cfg: &VoxConfig,
        e: &EntityBase,
        l: &mut LivingBase,
        nav: &mut Navigation,
        look: &mut LookControl,
        ax: &mut AnimalCtx,
        target: (i32, i32, i32),
        spot: &mut Option<(i32, i32, i32)>,
        timer: &mut i32,
    ) {
        let Some(v) = ax.vil.vox.as_deref() else { return };
        let (Some(bell), prof) = (v.bell, v.prof) else { return };
        let (tod, day) = (self.day_time % 24000, self.day_time / 24000);
        let t = self.time + e.id as i64;
        // the Social flag: inside the area
        if t % 20 == 0 && v.flags & flag::MET == 0 && self.vox_plaza_met(cfg, e, ax) == Some(true) {
            vox_mut(ax).flags |= flag::MET;
        }
        let (tx, ty, tz) = target;
        if dist2(e, f64::from(tx) + 0.5, f64::from(ty), f64::from(tz) + 0.5) > 1.0 {
            super::show::set_activity(ax, act::IDLE);
            *timer -= 1;
            if *timer <= 0 || nav.is_done() {
                *timer = 40;
                if !self.vox_walk_to(e, l, nav, (f64::from(tx) + 0.5, f64::from(ty), f64::from(tz) + 0.5), self.vox_pace(e, ax), ax.safe_fall) && self.vox_walk_gave_up(e.id) {
                    vox_mut(ax).flags |= flag::UNREACH_BELL;
                    self.vox_unreach_set(e.id, super::walk::unreach::SPOT);
                }
            }
            return;
        }
        nav.path = None;
        // facing: the group's spot (the stall's role: the nearest villager within 8 blocks, VOX-LIFE: nobody stares at the bell); looked up again every 40 ticks (the
        // goal restarts when the spot changes)
        let key = plaza_key(bell);
        let elder = ax.vil.vox.as_deref().is_some_and(|v| self.vox_gather_seat(cfg, e, v));
        if spot.is_none() || t % 40 == 0 {
            // (VOX-BELL-SPREAD: everyone faces its nearest neighbour, the centre of its group when it stands alone)
            *spot = self.plaza_nearest_villager(e).or_else(|| self.vox.as_ref().and_then(|w| w.rt.plazas.get(&key)).and_then(|p| p.slots.get(&e.id)).map(|s| tup(s.spot)));
        }
        if let Some((fx, fy, fz)) = *spot {
            look.look_at(f64::from(fx) + 0.5, f64::from(fy) + 1.0, f64::from(fz) + 0.5, 10.0, 30.0);
        }
        let food = is_food_role(prof) && !elder;
        // (an elder, or a librarian on its reading day, sits in the circle of its group; at the meal it eats)
        let seated = elder && tod < i64::from(cfg.schedule_meal_start);
        super::show::set_activity(ax, if seated { act::SIT } else if tod >= i64::from(cfg.schedule_meal_start) { act::MEAL } else { act::GATHER });
        if food && t % 10 == 0 {
            // (the food in the hand while there is something to give: `show::tick_held`)
            let has = ax.vil.vox.as_deref().is_some_and(|v| self.plaza_food_source(cfg, v).is_some());
            if has != ax.vil.vox.as_deref().is_some_and(|v| v.flags & flag::CARRY != 0) {
                vox_mut(ax).flags ^= flag::CARRY;
            }
        }
        if t % 40 == 0 {
            if tod >= i64::from(cfg.schedule_meal_start) {
                self.vox_meal(cfg, e, ax, tup(bell), day);
            } else {
                self.vox_deposit(cfg, ax, tup(bell));
            }
        }
        let handed = food && t % i64::from(cfg.handout_period.max(1)) == 0 && self.plaza_handout(cfg, e, ax);
        if t % 100 == 50 {
            // (the alpha-4 sharing stays: for the others, and for a food role with nothing in its store)
            if !food || !handed {
                self.vox_share(cfg, e, ax);
            }
            self.vox_try_breed(cfg, e, l, ax, day);
        }
        // the lead of a group (member 0) speaks once in 200 ticks while a player is near
        if cfg.life_chatter && t % 200 == 0 && !food {
            let lead = self.vox.as_ref().and_then(|w| w.rt.plazas.get(&key)).is_some_and(|p| p.slots.get(&e.id).is_some_and(|s| s.idx == 0 && p.members.get(s.group as usize).copied().unwrap_or(0) >= 2));
            if lead && self.nearest_audience(e.x, e.y, e.z, f64::from(cfg.beats_player_range)).is_some() {
                let pitch = 0.9 + ((b::uuid_hash(e.uuid) >> 9) % 21) as f32 * 0.01;
                self.living_sound(e, "mob.villager.haggle", 0.6, pitch);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::walk_tests::{flat, put, run, spawn, vox_of, with_bed};
    use super::*;
    use crate::entity::Goal;
    use crate::vox_ext::VoxWorld;
    use mc_backports::ids;

    fn cfg0() -> VoxConfig {
        VoxConfig { schedule_offset: 0, beats_friend_chance: 0, ..Default::default() }
    }

    fn bell(w: &mut World) {
        put(w, 0, 61, 0, ids::BELL as i32, 1);
        put(w, 0, 62, 0, 1, 0);
    }

    /// (the test world gives every villager the same uuid: each one gets its own, as the game does)
    fn villager(w: &mut World, x: f64, z: f64, prof: Prof) -> u64 {
        let mut v = with_bed(24, 10);
        v.bell = Some([0, 61, 0]);
        v.prof = prof;
        let id = spawn(w, x, z, v);
        let n = (x * 31.0 + z * 17.0) as i64;
        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
            m.base.uuid = (n.wrapping_mul(0x9E37_79B9) ^ 0x5151, n.wrapping_mul(0x85EB_CA6B) ^ (0x7777 + id as i64));
        }
        id
    }

    fn player(w: &mut World) {
        let mut p = w.new_server_player("plaza", (0, 60, 0), 0, 0);
        World::set_position_and_angles(&mut p.base, &mut p.living, 0.5, 61.0, 14.5, 0.0, 0.0);
        p.base.on_ground = true;
        p.spawn_protection_ticks = 0;
        p.living.max_health = 1000.0;
        p.living.health = 1000.0;
        let id = w.add_player_entity(Entity::Player(Box::new(p)));
        w.player_ids.push(id);
        w.players.push((0.5, 61.0, 14.5));
    }

    fn phase(w: &World, id: u64) -> u8 {
        match &w.entity_map[&id] {
            Entity::PathMob(m) => m.goals.goals.iter().find_map(|(_, g)| if let Goal::VoxSchedule { phase, .. } = g { Some(*phase) } else { None }).unwrap_or(0),
            _ => 0,
        }
    }

    fn plaza_of(w: &World) -> &Plaza {
        w.vox.as_ref().unwrap().rt.plazas.values().next().expect("an area")
    }

    #[test]
    fn vox_a5_the_area_is_open_ground_in_a_ring_with_spaced_spots_and_two_stalls() {
        let mut w = flat(cfg0());
        bell(&mut w);
        // a hut on the ground (its cells are not part of the area) and a pond edge
        for x in 6..=9 {
            for z in 6..=9 {
                for y in 61..=63 {
                    put(&mut w, x, y, z, 4, 0);
                }
            }
        }
        let cfg = w.vox.as_ref().unwrap().cfg.clone();
        w.plaza_ensure(&cfg, [0, 61, 0], 0);
        let p = plaza_of(&w);
        assert!(p.cells > 100 && p.cells <= 400, "{}", p.cells);
        assert!(p.spots.len() >= 10 && p.spots.len() <= 24, "{}", p.spots.len());
        for (i, s) in p.spots.iter().enumerate() {
            let d2 = d2xz(*s, [0, 61, 0]);
            assert!((9..=100).contains(&d2), "{s:?}: no spot beside the heart block, none outside the radius");
            assert!(!(6..=9).contains(&s[0]) || !(6..=9).contains(&s[2]), "{s:?} is inside the hut");
            for o in &p.spots[..i] {
                assert!(d2xz(*s, *o) >= 9, "{s:?} {o:?}: spots are 3 apart");
            }
        }
        assert_eq!(p.stalls.len(), 2);
        assert!(p.stalls.iter().all(|s| p.spots.contains(s)));
        // (flooded once: a second ask builds nothing)
        let n = BUILDS.with(|c| c.get());
        w.plaza_ensure(&cfg, [0, 61, 0], 0);
        assert_eq!(BUILDS.with(|c| c.get()), n);
    }

    #[test]
    fn vox_a5_a_walled_in_heart_block_has_no_area_and_the_gather_stays_alpha_4() {
        let mut w = flat(cfg0());
        // the bell in a 3x3 stone box with a roof: no ground 3 blocks away inside, no cell beyond the walls is connected
        for x in -2i32..=2 {
            for z in -2i32..=2 {
                for y in 61..=63 {
                    if x.abs() == 2 || z.abs() == 2 || y == 63 {
                        put(&mut w, x, y, z, 1, 0);
                    }
                }
            }
        }
        bell(&mut w);
        let cfg = w.vox.as_ref().unwrap().cfg.clone();
        w.plaza_ensure(&cfg, [0, 61, 0], 0);
        assert!(plaza_of(&w).spots.is_empty());
        let v = with_bed(24, 10);
        let mut v = v;
        v.bell = Some([0, 61, 0]);
        let e = EntityBase::new();
        assert!(w.vox_plaza_gather(&cfg, &e, &v).is_none());
        // no chunks at all: nothing to read, no panic, no area
        let mut w2 = World::new(true);
        w2.vox = Some(Box::new(VoxWorld::new(Arc::new(cfg0()))));
        let cfg2 = w2.vox.as_ref().unwrap().cfg.clone();
        w2.plaza_ensure(&cfg2, [500, 61, 500], 0);
        assert!(plaza_of(&w2).spots.is_empty());
    }

    #[test]
    fn vox_a5_the_gathering_spreads_over_the_ground_in_small_groups_and_nobody_walks_into_the_bell() {
        // (day 0 is a full moon: its early evening would move the gathering; the nitwits keep the village's clock, hours.late-start 2000)
        let mut w = flat(VoxConfig { hours_late_start: 2000, moon_full_watch: false, ..cfg0() });
        bell(&mut w);
        let ids: Vec<u64> = (0..12).map(|i| villager(&mut w, -6.5 + i as f64, 14.5, if i % 5 == 4 { Prof::Nitwit } else { Prof::Unemployed })).collect();
        player(&mut w);
        let (mut near, mut samples) = (0, 0);
        for t in 9300..10300 {
            run(&mut w, t, 1);
            if t > 9700 && t % 50 == 0 {
                for id in &ids {
                    let a = super::super::walk_tests::at(&w, *id);
                    samples += 1;
                    near += (((a.0 - 0.5).powi(2) + (a.2 - 0.5).powi(2)).sqrt() < 1.8) as i32;
                }
            }
        }
        // (one crossing the square may pass the bell; nobody stays there)
        assert!(near * 10 <= samples, "nobody clusters at the bell: {near} of {samples} samples within 1.8 blocks");
        assert!(ids.iter().all(|id| phase(&w, *id) == PHASE_PLAZA), "the gather runs as the meeting area");
        let p = plaza_of(&w);
        assert_eq!(p.slots.len(), 12);
        let mut sizes = vec![0; p.members.len()];
        for s in p.slots.values() {
            sizes[s.group as usize] += 1;
        }
        assert_eq!(p.members.len(), 4, "12 gatherers, groups of about 3");
        assert!(sizes.iter().all(|n| *n <= 6) && sizes.iter().filter(|n| **n >= 2).count() >= 3, "{sizes:?}");
        // the villagers stand on seats of their own, round the bell (VOX-BELL-SPREAD), inside the radius
        let mut seats: Vec<[i32; 3]> = p.slots.values().map(|s| s.cell).collect();
        seats.sort();
        seats.dedup();
        assert_eq!(seats.len(), 12, "{seats:?}");
        for id in &ids {
            let a = super::super::walk_tests::at(&w, *id);
            assert!(a.0.abs() <= 12.0 && a.2.abs() <= 12.0);
        }
    }

    #[test]
    fn vox_a5_friends_share_a_group_of_the_meeting_area() {
        let mut w = flat(VoxConfig { beats_friend_chance: 100, ..cfg0() });
        bell(&mut w);
        let ids: Vec<u64> = (0..6).map(|i| villager(&mut w, -6.5 + 2.0 * i as f64, 14.5, Prof::Unemployed)).collect();
        player(&mut w);
        run(&mut w, 9300, 300);
        let rt = &w.vox.as_ref().unwrap().rt.beats;
        let p = plaza_of(&w);
        let mut shared = 0;
        for a in &ids {
            let Some(pa) = rt.pairs.get(a) else { continue };
            for b in &ids {
                if a < b && rt.pairs.get(b).is_some_and(|pb| pb.ph == pa.ph) {
                    assert_eq!(p.slots[a].group, p.slots[b].group, "a pair stands in one group");
                    shared += 1;
                }
            }
        }
        assert!(shared >= 1, "at least one mutual pair among six");
    }

    #[test]
    fn vox_a5_the_social_flag_is_inside_the_area_not_two_neighbours() {
        for (work, want) in [(true, true), (false, false)] {
            let mut w = flat(cfg0());
            bell(&mut w);
            w.vox = Some(Box::new(VoxWorld::new(Arc::new(VoxConfig { parts: crate::vox_ext::VoxParts { work, ..Default::default() }, ..cfg0() }))));
            let id = villager(&mut w, 6.5, 6.5, Prof::Unemployed);
            run(&mut w, 9300, 500);
            assert_eq!(vox_of(&w, id).flags & flag::MET != 0, want, "work {work}: alone at the gathering");
            if !work {
                assert!(w.vox.as_ref().unwrap().rt.plazas.is_empty() && phase(&w, id) != PHASE_PLAZA, "off: the alpha-4 gather, no area");
            }
        }
    }

    #[test]
    fn vox_a5_a_farmer_at_its_stall_hands_bread_to_a_hungry_neighbour_once_a_day() {
        let mut w = flat(cfg0());
        bell(&mut w);
        put(&mut w, 8, 61, 8, ids::COMPOSTER as i32, 0);
        let mut f = with_bed(24, 10);
        f.bell = Some([0, 61, 0]);
        f.prof = Prof::Farmer;
        f.job = Some([8, 61, 8]);
        let farmer = spawn(&mut w, 7.5, 8.5, f);
        w.vox.as_mut().unwrap().store_put([8, 61, 8], Prof::Farmer.id(), &ItemStack::new(297, 6, 0));
        let hungry = villager(&mut w, 6.5, 9.5, Prof::Unemployed);
        player(&mut w);
        let mut items = 0;
        for t in 9300..9900 {
            run(&mut w, t, 1);
            items += w.entity_map.values().filter(|e| matches!(e, Entity::Item(_))).count();
        }
        let v = vox_of(&w, hungry);
        assert!(v.flags & flag::FED != 0, "fed");
        assert_eq!(super::super::schedule::count_item(&v.inventory, 297), 1, "one bread, once a day");
        assert_eq!(w.vox.as_ref().unwrap().store_count([8, 61, 8], 297, 0), 5, "from the store");
        assert!(items > 0, "a player was near: the item was tossed");
        assert!(vox_of(&w, farmer).inventory.iter().all(|s| s.id != 297), "nothing taken from the inventory");
    }

    #[test]
    fn vox_a5_without_an_audience_the_hand_out_draws_nothing_and_an_empty_store_hands_nothing() {
        let mut w = flat(cfg0());
        bell(&mut w);
        put(&mut w, 8, 61, 8, ids::COMPOSTER as i32, 0);
        let mut f = with_bed(24, 10);
        f.bell = Some([0, 61, 0]);
        f.prof = Prof::Farmer;
        f.job = Some([8, 61, 8]);
        f.inventory.push(ItemStack::new(297, 2, 0));
        spawn(&mut w, 7.5, 8.5, f);
        let hungry = villager(&mut w, 6.5, 9.5, Prof::Unemployed);
        let mut items = 0;
        for t in 9300..9900 {
            run(&mut w, t, 1);
            items += w.entity_map.values().filter(|e| matches!(e, Entity::Item(_))).count();
        }
        assert_eq!(items, 0);
        assert!(vox_of(&w, hungry).flags & flag::FED != 0, "fed from the inventory");
        // an empty store and no food: nobody is fed
        let mut w = flat(cfg0());
        bell(&mut w);
        let mut f = with_bed(24, 10);
        f.bell = Some([0, 61, 0]);
        f.prof = Prof::Butcher;
        spawn(&mut w, 7.5, 8.5, f);
        let hungry = villager(&mut w, 6.5, 9.5, Prof::Unemployed);
        run(&mut w, 9300, 600);
        assert_eq!(vox_of(&w, hungry).flags & flag::FED, 0);
    }

    #[test]
    fn vox_a5_thunder_still_cancels_the_gather_and_the_area_is_built_once() {
        let mut w = flat(cfg0());
        bell(&mut w);
        w.weather.raining = true;
        w.weather.thundering = true;
        (w.weather.rain, w.weather.prev_rain, w.weather.thunder, w.weather.prev_thunder) = (1.0, 1.0, 1.0, 1.0);
        let id = villager(&mut w, 9.5, 0.5, Prof::Unemployed);
        player(&mut w);
        for t in 9300..9500 {
            run(&mut w, t, 1);
            assert_ne!(phase(&w, id), PHASE_PLAZA, "tick {t}");
        }
        let mut w = flat(cfg0());
        bell(&mut w);
        for i in 0..6 {
            villager(&mut w, 5.5 + i as f64, 5.5, Prof::Unemployed);
        }
        let n = BUILDS.with(|c| c.get());
        run(&mut w, 9300, 400);
        assert_eq!(BUILDS.with(|c| c.get()) - n, 1, "one flood for the day, not per villager or per tick");
    }

    // ---- VOX-LIFE (playtest 0716 item 15): the bell is only the centre of the area ----

    type Cell3 = (i32, i32, i32);

    fn goal_cells(w: &World, id: u64) -> Option<(Cell3, Cell3)> {
        match &w.entity_map[&id] {
            Entity::PathMob(m) => m.goals.goals.iter().find_map(|(_, g)| if let Goal::VoxSchedule { target, goto, phase, .. } = g { (*phase != 0).then_some((*target, *goto)) } else { None }),
            _ => None,
        }
    }

    #[test]
    fn voxlife_the_spots_spread_over_the_whole_area_and_the_first_ones_are_not_the_ring_round_the_bell() {
        let mut w = flat(cfg0());
        bell(&mut w);
        let cfg = w.vox.as_ref().unwrap().cfg.clone();
        w.plaza_ensure(&cfg, [0, 61, 0], 0);
        let p = plaza_of(&w);
        assert!(p.spots.len() >= 12, "{}", p.spots.len());
        let first: Vec<f64> = p.spots.iter().take(6).map(|s| (d2xz(*s, [0, 61, 0]) as f64).sqrt()).collect();
        let mean = first.iter().sum::<f64>() / first.len() as f64;
        assert!(first.iter().all(|d| *d >= 4.0), "no spot within 4 blocks of the bell: {first:?}");
        assert!(mean >= 5.5, "the first six spots are spread over the area, mean {mean:.1} blocks from the bell: {first:?}");
        // the first eight spots go all the way round the bell: no gap of more than 120 degrees between two of them
        let mut angles: Vec<f64> = p.spots.iter().take(8).map(|s| f64::from(s[2]).atan2(f64::from(s[0])).to_degrees().rem_euclid(360.0)).collect();
        angles.sort_by(f64::total_cmp);
        let gap = angles.windows(2).map(|w| w[1] - w[0]).fold(360.0 - angles[angles.len() - 1] + angles[0], f64::max);
        assert!(gap <= 120.0, "{gap} degrees: {:?}", p.spots.iter().take(8).collect::<Vec<_>>());
    }

    #[test]
    fn voxlife_gatherers_and_the_meal_stand_spread_over_the_area_and_no_goal_targets_the_bell() {
        let mut w = flat(VoxConfig { hours_late_start: 2000, moon_full_watch: false, ..cfg0() });
        bell(&mut w);
        let ids: Vec<u64> = (0..12).map(|i| villager(&mut w, -6.5 + i as f64, 14.5, if i % 5 == 4 { Prof::Nitwit } else { Prof::Unemployed })).collect();
        player(&mut w);
        let bell_cell = (0, 61, 0);
        let near_bell = |c: (i32, i32, i32)| (c.0 - bell_cell.0).pow(2) + (c.2 - bell_cell.2).pow(2) < 9;
        let (mut checked, mut spread_ok) = (0, 0);
        // the gathering at dusk, then the meal: 10100 is in the gather window, 11300 in the meal window
        for t in 9300..11800 {
            run(&mut w, t, 1);
            if t % 25 != 0 {
                continue;
            }
            for id in &ids {
                if let Some((target, goto)) = goal_cells(&w, *id) {
                    assert!(!near_bell(target) && !near_bell(goto), "tick {t}: a goal that targets the bell: {target:?} {goto:?}");
                }
            }
            if t == 10100 || t == 11300 {
                let ds: Vec<f64> = ids.iter().map(|id| { let a = super::super::walk_tests::at(&w, *id); (a.0 - 0.5).hypot(a.2 - 0.5) }).collect();
                let mean = ds.iter().sum::<f64>() / ds.len() as f64;
                checked += 1;
                spread_ok += (mean >= 3.5 && ds.iter().filter(|d| **d < 2.5).count() <= 1) as i32;
                assert!(ids.iter().all(|id| phase(&w, *id) == PHASE_PLAZA), "tick {t}: the gather and the meal run as the meeting area");
            }
        }
        assert_eq!((checked, spread_ok), (2, 2), "the villagers stand spread over the area, not at the bell");
    }

    #[test]
    fn voxlife_an_area_cell_for_a_beat_is_never_beside_the_bell_and_the_gather_does_not_fall_back_to_it() {
        let mut w = flat(cfg0());
        bell(&mut w);
        let cfg = w.vox.as_ref().unwrap().cfg.clone();
        // (the area is built on the ask; a cell of it is a spot's ring: at least 4 blocks off the bell less the ring's diagonal)
        for h in 0..40u64 {
            let c = w.beat_area_spot([0, 61, 0], h.wrapping_mul(0x9E37_79B9_7F4A_7C15), 2, 4).expect("open ground");
            assert!(d2xz(c, [0, 61, 0]) >= 8, "{c:?}");
        }
        assert_eq!(plaza_of(&w).heart, [0, 61, 0]);
        // (without the village-work switch there is no area: the alpha-4 ring beside the bell)
        let mut w3 = flat(VoxConfig { parts: crate::vox_ext::VoxParts { work: false, ..Default::default() }, ..cfg0() });
        bell(&mut w3);
        for h in 0..40u64 {
            let c = w3.beat_area_spot([0, 61, 0], h.wrapping_mul(0x9E37_79B9_7F4A_7C15), 2, 4).expect("open ground");
            assert!(d2xz(c, [0, 61, 0]) >= 4 && d2xz(c, [0, 61, 0]) <= 32, "{c:?}");
        }
        // a spot the villager gave up (`unreach::SPOT`) is not a reason to walk to the bell: the pick is the schedule's none
        let mut v = with_bed(24, 10);
        v.bell = Some([0, 61, 0]);
        let e = EntityBase::new();
        let none = (super::super::schedule::PHASE_NONE, (0, 0, 0));
        let blocked = super::super::walk::unreach::bit(super::super::walk::unreach::SPOT);
        // (the meal still happens, at home: the bed; the gather is the one skipped)
        assert_eq!(w.vox_meet_pick(&cfg, &e, &v, super::super::schedule::PHASE_MEAL, (0, 61, 0), blocked, none), (super::super::schedule::PHASE_MEAL, (24, 61, 10)));
        let mut nobed = v.clone();
        nobed.bed = None;
        assert_eq!(w.vox_meet_pick(&cfg, &e, &nobed, super::super::schedule::PHASE_MEAL, (0, 61, 0), blocked, none), (super::super::schedule::PHASE_MEAL, (0, 61, 0)));
        assert_eq!(w.vox_meet_pick(&cfg, &e, &v, super::super::schedule::PHASE_GATHER, (0, 61, 0), blocked, none), none);
        // (a village without an area keeps the alpha-4 walk to the heart block)
        let mut w2 = flat(cfg0());
        put(&mut w2, 0, 61, 0, ids::BELL as i32, 1);
        for x in -3..=3 {
            for z in -3..=3 {
                if (x, z) != (0, 0) {
                    put(&mut w2, x, 61, z, 4, 0);
                    put(&mut w2, x, 62, z, 4, 0);
                }
            }
        }
        let cfg2 = w2.vox.as_ref().unwrap().cfg.clone();
        assert_eq!(w2.vox_meet_pick(&cfg2, &e, &v, super::super::schedule::PHASE_MEAL, (0, 61, 0), 0, none), (super::super::schedule::PHASE_MEAL, (0, 61, 0)));
    }

    #[test]
    fn voxlife_the_spots_come_in_rounds_one_spot_a_group_and_each_round_is_spread_over_the_area() {
        let mut w = flat(cfg0());
        bell(&mut w);
        for i in 0..12 {
            villager(&mut w, -6.5 + i as f64, 14.5, Prof::Unemployed);
        }
        let cfg = w.vox.as_ref().unwrap().cfg.clone();
        w.plaza_ensure(&cfg, [0, 61, 0], 0);
        let p = plaza_of(&w);
        assert_eq!((p.round, p.members.len()), (4, 4), "12 gatherers: 4 groups, rounds of 4");
        assert!(p.spots.len() >= 16, "{}", p.spots.len());
        let rounds: Vec<&[[i32; 3]]> = p.spots.chunks(p.round).filter(|r| r.len() == p.round).collect();
        for (k, r) in rounds.iter().enumerate().take(2) {
            for (i, a) in r.iter().enumerate() {
                for b in &r[..i] {
                    assert!(d2xz(*a, *b) >= 49, "round {k}: {a:?} and {b:?} are 7 blocks apart at least");
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "plaza_big_tests.rs"]
mod big_tests;

#[cfg(test)]
#[path = "plaza_spread_tests.rs"]
mod spread_tests;

#[cfg(test)]
#[path = "plaza_probe_tests.rs"]
mod probe_tests;
