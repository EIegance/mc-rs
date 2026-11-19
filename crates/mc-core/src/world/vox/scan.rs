//! VOX scans (plan 1.3, 1.4): the room flood of a bed, the decor categories, the walk check of freedom, the work-area tally of a workstation. They read
//! only loaded chunks; a cell that is not loaded makes the answer "unknown", which the dawn job does not punish.

use super::*;
use crate::entity::{HangingKind, Loot};
use crate::pos_hash::{PosMap, PosSet};
use std::collections::{HashMap, HashSet, VecDeque};

pub fn is_door_like(id: i32) -> bool {
    matches!(id, 64 | 71 | 96 | 107)
}

/// A cell a villager cannot stand in (a full cube, a door, a gate, a trapdoor; a block this table lacks counts as a wall).
fn wall(id: i32) -> bool {
    id < 0 || is_door_like(id) || (id != 0 && crate::block::by_id(id).is_none_or(|b| b.solid_render))
}

/// A cell the body passes through (air, plants, torches, carpets, rails; no liquids).
pub(super) fn passable(id: i32) -> bool {
    id == 0 || (!is_door_like(id) && !matches!(id, 8..=11) && crate::block::by_id(id).is_some_and(|b| !b.is_solid))
}

fn light_of(id: i32) -> bool {
    id > 0 && crate::block::by_id(id).is_some_and(|b| b.light > 0)
}

fn is_window(id: i32) -> bool {
    matches!(id, 20 | 95 | 102 | 160 | 201 | 202)
}

fn is_furniture(id: i32) -> bool {
    matches!(id, 44 | 126 | 85 | 113 | 107 | 96 | 54 | 146 | 58) || crate::block::is_stairs(id)
}

/// The decor category bits of [`Room::cats`] (plan 1.3 with the balance review's merge of lighting and windows).
pub mod decor {
    pub const CARPET: u32 = 1;
    pub const POT: u32 = 2;
    pub const ART: u32 = 4;
    pub const LIGHT_OR_WINDOW: u32 = 8;
    pub const FURNITURE: u32 = 16;
    pub const MUSIC: u32 = 32;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoomState {
    Ok,
    /// Open, too big or uncovered: "the bed is not in a room".
    NotInRoom,
    /// A cell was not loaded.
    Unknown,
}

#[derive(Clone, Copy, Debug)]
pub struct Room {
    pub state: RoomState,
    /// 3-high cells + 0.5 x 2-high cells.
    pub eff: f64,
    pub beds: i32,
    pub cats: u32,
}

impl Room {
    /// Floor cells per bed.
    pub fn space(&self) -> f64 {
        self.eff / self.beds.max(1) as f64
    }
}

/// What a walk found.
#[derive(Clone, Copy, Debug, Default)]
pub struct Walk {
    /// Which of the targets were reached.
    pub reached: [bool; 3],
    pub cells: usize,
    pub capped: bool,
    pub unknown: bool,
    /// The farthest horizontal distance from the centre the walk reached (the guards' way out).
    pub far: i32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Counts {
    pub farmland: i32,
    pub planted: i32,
    pub kinds: u32,
    pub water: i32,
    pub shelves: i32,
    pub ench: i32,
    pub anvil: i32,
    pub furnace: i32,
    pub chest: i32,
    pub cauldron: i32,
    pub wart: i32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Tally {
    pub s: Counts,
    pub l: Counts,
    pub frames: i32,
    pub unknown: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Animals {
    pub sheep: i32,
    pub colours: u32,
    pub chicken: i32,
    pub cow: i32,
    pub pig: i32,
    pub horse: i32,
}

impl Animals {
    pub fn meat(&self) -> i32 {
        self.cow + self.pig + self.chicken + self.sheep
    }
    pub fn meat_kinds(&self) -> i32 {
        [self.cow, self.pig, self.chicken, self.sheep].iter().filter(|&&n| n > 0).count() as i32
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct RoleEval {
    pub basic: bool,
    pub adv: bool,
    /// The first failing metric against its target, for the hint.
    pub have: i32,
    pub want: i32,
    pub unknown: bool,
}

/// A block cell (x, y, z).
pub type Cell = (i32, i32, i32);

/// The walk's `near` test: a cell within 1 of the target horizontally and 2 vertically counts as the target reached.
fn near(c: Cell, t: &[i32; 3]) -> bool {
    (c.0 - t[0]).abs() <= 1 && (c.2 - t[2]).abs() <= 1 && (c.1 - t[1]).abs() <= 2
}

/// The cap of one walkable area of the village's dawn walk (four times a villager's own 3072: the village walk is done once, and villagers outside the
/// cells it reached fall back to their own).
pub const VILLAGE_WALK_CAP: usize = 3072 * 4;

/// One walkable area of the village walk.
#[derive(Clone, Copy, Debug, Default)]
pub struct CompInfo {
    pub cells: usize,
    pub capped: bool,
    pub unknown: bool,
    /// The farthest horizontal distance from the village centre.
    pub far: i32,
}

/// The reached set of a village's dawn (alpha 3, A3-3): every standable cell connected to the bell (the village centre when it has none), with the walkable
/// area (`comps`) each cell belongs to. A villager checks its bed and job cells against it instead of flooding from its own bed.
#[derive(Clone, Debug, Default)]
pub struct VillageWalk {
    pub bounds: (Cell, i32),
    pub comp: PosMap<Cell, u16>,
    pub comps: Vec<CompInfo>,
}

/// A village walk under construction: the flood runs a few thousand reads per tick (`dawn.read-budget`) and resumes.
#[derive(Clone, Debug, Default)]
pub struct WalkBuild {
    walk: VillageWalk,
    root: Cell,
    seeded: bool,
    seeds: Vec<Cell>,
    next_seed: usize,
    queue: VecDeque<Cell>,
    cur: u16,
}

impl WalkBuild {
    pub fn new(bounds: (Cell, i32), root: Cell) -> Self {
        WalkBuild { walk: VillageWalk { bounds, ..Default::default() }, root, ..Default::default() }
    }

    /// The walk, once [`World::vox_walk_build_step`] returned true.
    pub fn finish(self) -> VillageWalk {
        self.walk
    }
}

/// The dawn queue's state (`VoxRuntime.dawn`, runtime only).
#[derive(Clone, Debug, Default)]
pub struct DawnState {
    /// Every block read of the VOX scans so far (monotonic; the dawn bills the difference around its work).
    pub reads: u64,
    /// The world tick `spent` belongs to, and the reads the dawn work used in it.
    pub stamp: i64,
    pub spent: u64,
    /// By VOX village id: the day and the finished walk, or the walk being built.
    pub walks: HashMap<i32, (i64, VillageWalk)>,
    pub builds: HashMap<i32, (i64, WalkBuild)>,
}

impl World {
    /// The block id of a loaded cell, or -1.
    pub(in crate::world) fn vox_block(&mut self, x: i32, y: i32, z: i32) -> i32 {
        // (the dawn queue's read budget: every read of a VOX scan counts, `vox_dawn_charge` bills the dawn's share)
        if let Some(v) = self.vox.as_mut() {
            v.rt.dawn.reads += 1;
        }
        // (audit 1115 #4: the bands of an extended world are part of the world)
        if !self.y_in_world(y) {
            return 0;
        }
        if self.chunks.get(&(x >> 4, z >> 4)).is_none() {
            return -1;
        }
        self.get_block(x, y, z)
    }

    /// The flood of plan 1.3 from the head of a bed.
    pub(in crate::world) fn vox_room(&mut self, cfg: &VoxConfig, bed: [i32; 3]) -> Room {
        let [bx, by, bz] = bed;
        let cap = cfg.needs_home_flood_cap.max(1) as usize;
        let mut seen: HashSet<(i32, i32)> = HashSet::new();
        let mut queue = VecDeque::new();
        seen.insert((bx, bz));
        queue.push_back((bx, bz));
        let (mut eff, mut beds, mut cats) = (0.0f64, 0, 0u32);
        let (mut min_x, mut max_x, mut min_z, mut max_z) = (bx, bx, bz, bz);
        let fail = |state| Room { state, eff: 0.0, beds: 0, cats: 0 };
        while let Some((x, z)) = queue.pop_front() {
            let (a, b, c) = (self.vox_block(x, by, z), self.vox_block(x, by + 1, z), self.vox_block(x, by + 2, z));
            if a < 0 || b < 0 || c < 0 {
                return fail(RoomState::Unknown);
            }
            // covered by a block within `cover` above
            let mut covered = c != 0 && !passable(c);
            if !covered {
                for dy in 3..=cfg.needs_home_cover_height {
                    let t = self.vox_block(x, by + dy, z);
                    if t > 0 {
                        covered = true;
                        break;
                    }
                }
            }
            if !covered {
                return fail(RoomState::NotInRoom);
            }
            eff += if passable(c) { 1.0 } else { cfg.needs_home_two_high_weight };
            if a == 26 {
                if self.get_block_metadata(x, by, z) & 8 != 0 {
                    beds += 1;
                }
            } else if a == 171 {
                cats |= decor::CARPET;
            } else if a == 140 {
                if self.get_block_metadata(x, by, z) != 0 {
                    cats |= decor::POT;
                }
            } else if a == 84 || a == 25 {
                cats |= decor::MUSIC;
            }
            if is_furniture(a) || is_furniture(b) {
                cats |= decor::FURNITURE;
            }
            if light_of(a) || light_of(b) || light_of(c) {
                cats |= decor::LIGHT_OR_WINDOW;
            }
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (nx, nz) = (x + dx, z + dz);
                if seen.contains(&(nx, nz)) {
                    continue;
                }
                let (na, nb) = (self.vox_block(nx, by, nz), self.vox_block(nx, by + 1, nz));
                if na < 0 || nb < 0 {
                    return fail(RoomState::Unknown);
                }
                if wall(na) || !passable(nb) || is_door_like(nb) {
                    if is_window(na) || is_window(nb) {
                        cats |= decor::LIGHT_OR_WINDOW;
                    }
                    if light_of(na) || light_of(nb) {
                        cats |= decor::LIGHT_OR_WINDOW;
                    }
                    continue;
                }
                if seen.len() >= cap {
                    return fail(RoomState::NotInRoom);
                }
                seen.insert((nx, nz));
                queue.push_back((nx, nz));
                min_x = min_x.min(nx);
                max_x = max_x.max(nx);
                min_z = min_z.min(nz);
                max_z = max_z.max(nz);
            }
        }
        // paintings and item frames in the room's box (one more cell for the wall they hang on)
        let b = Aabb::new(min_x as f64 - 1.0, by as f64, min_z as f64 - 1.0, max_x as f64 + 2.0, by as f64 + 3.0, max_z as f64 + 2.0);
        let art = self.entities_in_box_of_by(None, &b, section_class::OTHER, |e| matches!(e, Entity::Hanging(h) if !matches!(h.kind, HangingKind::LeashKnot)));
        if !art.is_empty() {
            cats |= decor::ART;
        }
        Room { state: RoomState::Ok, eff, beds, cats }
    }

    fn vox_standable(&mut self, x: i32, y: i32, z: i32) -> Option<bool> {
        let (below, feet, head) = (self.vox_block(x, y - 1, z), self.vox_block(x, y, z), self.vox_block(x, y + 1, z));
        if below < 0 || feet < 0 || head < 0 {
            return None;
        }
        let ok_cell = |id: i32| id == 64 || id == 26 || passable(id);
        let floor = below == 26 || (below != 0 && !matches!(below, 8..=11) && crate::block::by_id(below).is_none_or(|b| b.is_solid));
        Some(floor && ok_cell(feet) && (id_ok_head(head)))
    }

    /// A breadth-first walk over standable cells from `start`, to see whether the (up to three) targets are in one walkable area of at least
    /// `min_cells`. `cap` cells end it (the answer is then "open"). Doors are passable, trapdoors and iron doors are not.
    pub(in crate::world) fn vox_walk(&mut self, start: [i32; 3], targets: &[[i32; 3]], bounds: ((i32, i32, i32), i32), cap: usize) -> Walk {
        let mut walk = Walk::default();
        let (cx, cz) = ((bounds.0).0, (bounds.0).2);
        let mut seen: PosSet<Cell> = PosSet::default();
        let mut queue = VecDeque::new();
        let mut out = Vec::new();
        seen.insert((start[0], start[1], start[2]));
        queue.push_back((start[0], start[1], start[2]));
        while let Some(c) = queue.pop_front() {
            walk.far = walk.far.max((c.0 - cx).abs().max((c.2 - cz).abs()));
            for (i, t) in targets.iter().enumerate().take(3) {
                if near(c, t) {
                    walk.reached[i] = true;
                }
            }
            if seen.len() >= cap {
                walk.capped = true;
                break;
            }
            out.clear();
            if self.vox_walk_expand(c, bounds, |n| seen.contains(n), &mut out) {
                walk.unknown = true;
            }
            for n in out.drain(..) {
                seen.insert(n);
                queue.push_back(n);
            }
        }
        walk.cells = seen.len();
        walk
    }

    /// The standable cells a walk steps to from `c` that `seen` does not know yet (one per side: level, up one, down one), inside the bounds. True when a cell
    /// was not loaded.
    fn vox_walk_expand(&mut self, c: Cell, bounds: (Cell, i32), seen: impl Fn(&Cell) -> bool, out: &mut Vec<Cell>) -> bool {
        let ((cx, cy, cz), r) = bounds;
        let mut unknown = false;
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            for dy in [0, 1, -1] {
                let n = (c.0 + dx, c.1 + dy, c.2 + dz);
                if seen(&n) || (n.0 - cx).abs() > r || (n.2 - cz).abs() > r || (n.1 - cy).abs() > 12 {
                    continue;
                }
                if dy == 1 {
                    let above = self.vox_block(c.0, c.1 + 2, c.2);
                    if above < 0 || !passable(above) {
                        continue;
                    }
                }
                match self.vox_standable(n.0, n.1, n.2) {
                    None => unknown = true,
                    Some(true) => {
                        out.push(n);
                        break;
                    }
                    Some(false) => {}
                }
            }
        }
        unknown
    }

    /// One pass over the work area of a workstation: the counts in the S box (11 x 5 x 11) and the L box (17 x 5 x 17).
    pub(in crate::world) fn vox_tally(&mut self, cfg: &VoxConfig, job: [i32; 3]) -> Tally {
        let mut t = Tally::default();
        let (rs, rl) = (cfg.role_small_radius, cfg.role_large_radius);
        for dy in -1..=3 {
            for dz in -rl..=rl {
                for dx in -rl..=rl {
                    let (x, y, z) = (job[0] + dx, job[1] + dy, job[2] + dz);
                    let id = self.vox_block(x, y, z);
                    if id < 0 {
                        t.unknown = true;
                        continue;
                    }
                    if id == 0 {
                        continue;
                    }
                    let in_s = dx.abs() <= rs && dz.abs() <= rs;
                    let water = matches!(id, 8 | 9) && self.get_block_metadata(x, y, z) == 0;
                    let below_sand = id == 115 && self.vox_block(x, y - 1, z) == 88;
                    let apply = |c: &mut Counts| match id {
                        60 => c.farmland += 1,
                        59 => {
                            c.planted += 1;
                            c.kinds |= 1;
                        }
                        141 => {
                            c.planted += 1;
                            c.kinds |= 2;
                        }
                        142 => {
                            c.planted += 1;
                            c.kinds |= 4;
                        }
                        104 | 105 => {
                            c.planted += 1;
                            c.kinds |= if id == 104 { 8 } else { 16 };
                        }
                        8 | 9 if water => c.water += 1,
                        47 => c.shelves += 1,
                        116 => c.ench += 1,
                        145 => c.anvil += 1,
                        61 | 62 | 208 => c.furnace += 1,
                        54 | 146 | 207 => c.chest += 1,
                        118 => c.cauldron += 1,
                        115 if below_sand => c.wart += 1,
                        _ => {}
                    };
                    apply(&mut t.l);
                    if in_s {
                        apply(&mut t.s);
                    }
                }
            }
        }
        let b = Aabb::new((job[0] - rs) as f64, (job[1] - 1) as f64, (job[2] - rs) as f64, (job[0] + rs + 1) as f64, (job[1] + 4) as f64, (job[2] + rs + 1) as f64);
        t.frames = self.entities_in_box_of_by(None, &b, section_class::OTHER, |e| matches!(e, Entity::Hanging(h) if matches!(h.kind, HangingKind::ItemFrame { .. }))).len() as i32;
        t
    }

    /// The adult animals within 16 blocks (plan 1.4) of a workstation.
    pub(in crate::world) fn vox_animals(&self, cfg: &VoxConfig, job: [i32; 3]) -> Animals {
        let (rh, rv) = (cfg.role_animal_radius as f64, cfg.role_animal_vertical as f64);
        let b = Aabb::new(job[0] as f64 - rh, job[1] as f64 - rv, job[2] as f64 - rh, job[0] as f64 + rh, job[1] as f64 + rv, job[2] as f64 + rh);
        let ids = self.entities_in_box_of_by(None, &b, section_class::MOB, |e| {
            matches!(e, Entity::PathMob(m) if matches!(m.kind, MobKind::Sheep | MobKind::Chicken | MobKind::Cow | MobKind::Pig | MobKind::Horse) && !m.living.baby)
        });
        let mut a = Animals::default();
        for id in ids {
            let Some(Entity::PathMob(m)) = self.entity_map.get(&id) else { continue };
            match m.kind {
                MobKind::Sheep => {
                    a.sheep += 1;
                    if let Loot::Sheep { color, .. } = m.living.loot {
                        a.colours |= 1 << (color & 15);
                    }
                }
                MobKind::Chicken => a.chicken += 1,
                MobKind::Cow => a.cow += 1,
                MobKind::Pig => a.pig += 1,
                _ => a.horse += 1,
            }
        }
        a
    }

    /// The role requirements of a profession at its workstation (plan 1.4 and the balance review: librarian shelves per librarian).
    pub(in crate::world) fn vox_role(&mut self, cfg: &VoxConfig, prof: Prof, job: [i32; 3], claimants: i32) -> RoleEval {
        let mut r = RoleEval::default();
        let t = self.vox_tally(cfg, job);
        r.unknown = t.unknown;
        let a = if matches!(prof, Prof::Shepherd | Prof::Fletcher | Prof::Butcher | Prof::Leatherworker) { self.vox_animals(cfg, job) } else { Animals::default() };
        let (s, l) = (t.s, t.l);
        // (basic, advanced, have, want) with the first failing metric for the hint
        let (basic, adv, have, want) = match prof {
            Prof::Farmer => (
                l.farmland >= cfg.role_farmer_farmland && l.planted >= cfg.role_farmer_planted,
                l.farmland >= cfg.role_farmer_farmland_adv && l.kinds.count_ones() as i32 >= cfg.role_farmer_crop_kinds_adv && s.chest >= 1,
                l.farmland,
                cfg.role_farmer_farmland,
            ),
            Prof::Fisherman => (l.water >= cfg.role_fisherman_water, l.water >= cfg.role_fisherman_water_adv && s.chest >= 1, l.water, cfg.role_fisherman_water),
            Prof::Shepherd => (
                a.sheep >= cfg.role_shepherd_sheep,
                a.sheep >= cfg.role_shepherd_sheep_adv && a.colours.count_ones() as i32 >= cfg.role_shepherd_colours_adv,
                a.sheep,
                cfg.role_shepherd_sheep,
            ),
            Prof::Fletcher => (a.chicken >= cfg.role_fletcher_chickens, a.chicken >= cfg.role_fletcher_chickens_adv && s.chest >= 1, a.chicken, cfg.role_fletcher_chickens),
            Prof::Librarian => {
                let k = claimants.max(1);
                (s.shelves >= cfg.role_librarian_shelves * k, s.shelves >= cfg.role_librarian_shelves_adv * k && s.chest >= 1, s.shelves, cfg.role_librarian_shelves * k)
            }
            Prof::Cartographer => (t.frames >= cfg.role_cartographer_frames, t.frames >= cfg.role_cartographer_frames_adv, t.frames, cfg.role_cartographer_frames),
            Prof::Cleric => (s.cauldron >= 1, l.wart >= cfg.role_cleric_wart_adv, s.cauldron, 1),
            Prof::Armorer | Prof::Weaponsmith | Prof::Toolsmith => (
                s.anvil >= 1 && s.furnace >= 1,
                l.furnace >= cfg.role_smith_furnaces_adv && l.water >= 1,
                s.anvil.min(1) + s.furnace.min(1),
                2,
            ),
            Prof::Butcher => (a.meat() >= cfg.role_butcher_animals, a.meat() >= cfg.role_butcher_animals_adv && a.meat_kinds() >= cfg.role_butcher_kinds_adv, a.meat(), cfg.role_butcher_animals),
            Prof::Leatherworker => (
                a.cow + a.horse >= cfg.role_leatherworker_animals,
                a.cow + a.horse >= cfg.role_leatherworker_animals_adv && s.chest >= 1,
                a.cow + a.horse,
                cfg.role_leatherworker_animals,
            ),
            Prof::Mason => (s.furnace >= 1, l.furnace >= cfg.role_mason_furnaces_adv && l.water >= 1, s.furnace, 1),
            // the Consul's room check is the Ledger's (`vox_ledger_valid`); the guard's role is WP-C2's
            Prof::Consul => (true, true, 0, 0),
            Prof::Guard | Prof::Unemployed | Prof::Nitwit | Prof::Bandit => (false, false, 0, 0),
        };
        r.basic = basic;
        r.adv = basic && adv;
        r.have = have;
        r.want = want;
        debug_assert!(role_reqs(cfg, prof, &t, &a, claimants).is_none_or(|(b, ad)| (b.iter().all(|q| q.1 >= q.2), ad.iter().all(|q| q.1 >= q.2)) == (basic, adv)));
        r
    }

    /// VOX-UI: the station screen's view of the workstation at `pos` (the server answers a right-click with it): its profession, the villager working there, the
    /// store, and each level's requirements with the counts [`Self::vox_role`] judges (the basic tier unlocks level 2, the advanced one level 4), the trade XP
    /// thresholds (XP levelling only) and the Master's village happiness. None when the block is no station that opens the screen, or the overhaul is off.
    pub fn vox_station_view(&mut self, pos: [i32; 3]) -> Option<crate::vox_ext::station::StationView> {
        use crate::vox_ext::station::{req, Req, StationView};
        let prof = crate::vox_ext::station::station_prof(self.get_block(pos[0], pos[1], pos[2]))?;
        let cfg = self.vox.as_ref()?.cfg.clone();
        let store = self.vox.as_ref().and_then(|v| v.store_view(pos)).map(|s| s.items.iter().map(|i| (i.id, i.metadata, i.size)).collect()).unwrap_or_default();
        // the villager whose job site this is (near the station: a job site is within a villager's reach of its home)
        let worker = self
            .vox_villagers_near(f64::from(pos[0]) + 0.5, f64::from(pos[1]), f64::from(pos[2]) + 0.5, 96.0, 32.0)
            .into_iter()
            .filter_map(|id| match self.entity_map.get(&id) {
                Some(Entity::PathMob(m)) => m.vil.vox.as_ref().filter(|v| v.job == Some(pos)).map(|v| (id, v.level, v.xp, v.guard.as_ref().map(|g| (g.morale, g.billet.is_some())))),
                _ => None,
            })
            .min_by_key(|w| w.0);
        let mut v = StationView { prof: prof.id(), worker: worker.map(|w| (w.1.clamp(1, 5) as u8, w.2.max(0))), store, reqs: Vec::new(), unknown: false };
        let push = |v: &mut StationView, level: u8, rows: &[(u8, i32, i32)]| v.reqs.extend(rows.iter().map(|&(kind, have, want)| Req { level, kind, have, want }));
        let (basic, adv) = if prof == Prof::Guard {
            let (morale, billeted) = worker.and_then(|w| w.3).unwrap_or((0, false));
            (vec![(req::MORALE, morale, cfg.role_guard_morale)], vec![(req::MORALE, morale, cfg.role_guard_morale_adv), (req::BARRACKS, i32::from(billeted), 1)])
        } else {
            let t = self.vox_tally(&cfg, pos);
            v.unknown = t.unknown;
            let a = if matches!(prof, Prof::Shepherd | Prof::Fletcher | Prof::Butcher | Prof::Leatherworker) { self.vox_animals(&cfg, pos) } else { Animals::default() };
            let claimants = if prof == Prof::Librarian { 1 + worker.map_or(0, |w| self.vox_claimants_near(prof, pos, w.0)) } else { 1 };
            role_reqs(&cfg, prof, &t, &a, claimants).unwrap_or_default()
        };
        let xp = super::rules::xp_mode(&cfg, prof);
        let have_xp = worker.map_or(0, |w| w.2.max(0));
        for level in 2..=5u8 {
            match level {
                2 => push(&mut v, level, &basic),
                4 => push(&mut v, level, &adv),
                _ => {}
            }
            if xp {
                push(&mut v, level, &[(req::XP, have_xp, crate::vox_ext::work::level_xp(&cfg, i32::from(level)))]);
            }
            if level == 5 {
                let happiness = self.vox_village_at(pos[0], pos[1], pos[2]).and_then(|i| self.vox.as_ref().map(|w| w.villages[i].happiness)).unwrap_or(0);
                push(&mut v, level, &[(req::HAPPINESS, happiness, cfg.levels_happiness_l5)]);
            }
        }
        Some(v)
    }
}

/// A requirement row: (code, have, want).
pub(crate) type ReqRow = (u8, i32, i32);

/// The role requirements of `prof` at a workstation as rows (code, have, want), the basic tier then the advanced one: exactly what [`World::vox_role`] checks
/// (`basic` = every basic row met, `adv` = basic and every advanced row met). None for a profession whose role is judged elsewhere (the guard) or that has none.
pub(crate) fn role_reqs(cfg: &VoxConfig, prof: Prof, t: &Tally, a: &Animals, claimants: i32) -> Option<(Vec<ReqRow>, Vec<ReqRow>)> {
    use crate::vox_ext::station::req;
    let (s, l) = (t.s, t.l);
    Some(match prof {
        Prof::Farmer => (
            vec![(req::FARMLAND, l.farmland, cfg.role_farmer_farmland), (req::PLANTED, l.planted, cfg.role_farmer_planted)],
            vec![(req::FARMLAND, l.farmland, cfg.role_farmer_farmland_adv), (req::CROP_KINDS, l.kinds.count_ones() as i32, cfg.role_farmer_crop_kinds_adv), (req::CHEST, s.chest, 1)],
        ),
        Prof::Fisherman => (vec![(req::WATER, l.water, cfg.role_fisherman_water)], vec![(req::WATER, l.water, cfg.role_fisherman_water_adv), (req::CHEST, s.chest, 1)]),
        Prof::Shepherd => (vec![(req::SHEEP, a.sheep, cfg.role_shepherd_sheep)], vec![(req::SHEEP, a.sheep, cfg.role_shepherd_sheep_adv), (req::SHEEP_COLOURS, a.colours.count_ones() as i32, cfg.role_shepherd_colours_adv)]),
        Prof::Fletcher => (vec![(req::CHICKENS, a.chicken, cfg.role_fletcher_chickens)], vec![(req::CHICKENS, a.chicken, cfg.role_fletcher_chickens_adv), (req::CHEST, s.chest, 1)]),
        Prof::Librarian => {
            let k = claimants.max(1);
            (vec![(req::BOOKSHELVES, s.shelves, cfg.role_librarian_shelves * k)], vec![(req::BOOKSHELVES, s.shelves, cfg.role_librarian_shelves_adv * k), (req::CHEST, s.chest, 1)])
        }
        Prof::Cartographer => (vec![(req::ITEM_FRAMES, t.frames, cfg.role_cartographer_frames)], vec![(req::MAP_FRAMES, t.frames, cfg.role_cartographer_frames_adv)]),
        Prof::Cleric => (vec![(req::CAULDRON, s.cauldron, 1)], vec![(req::NETHER_WART, l.wart, cfg.role_cleric_wart_adv)]),
        Prof::Armorer | Prof::Weaponsmith | Prof::Toolsmith => (vec![(req::ANVIL, s.anvil, 1), (req::FURNACES, s.furnace, 1)], vec![(req::FURNACES, l.furnace, cfg.role_smith_furnaces_adv), (req::WATER, l.water, 1)]),
        Prof::Butcher => (vec![(req::ANIMALS, a.meat(), cfg.role_butcher_animals)], vec![(req::ANIMALS, a.meat(), cfg.role_butcher_animals_adv), (req::ANIMAL_KINDS, a.meat_kinds(), cfg.role_butcher_kinds_adv)]),
        Prof::Leatherworker => (vec![(req::COWS_HORSES, a.cow + a.horse, cfg.role_leatherworker_animals)], vec![(req::COWS_HORSES, a.cow + a.horse, cfg.role_leatherworker_animals_adv), (req::CHEST, s.chest, 1)]),
        Prof::Mason => (vec![(req::FURNACES, s.furnace, 1)], vec![(req::FURNACES, l.furnace, cfg.role_mason_furnaces_adv), (req::WATER, l.water, 1)]),
        Prof::Consul => (Vec::new(), Vec::new()),
        Prof::Guard | Prof::Unemployed | Prof::Nitwit | Prof::Bandit => return None,
    })
}

impl World {
    /// The room a Ledger at `pos` stands in (plan section 6: >= [`LEDGER_ROOM_MIN`] floor cells; user 2026-11-15: no bell or banner rule). None: no free cell beside the block.
    pub(in crate::world) fn vox_ledger_room(&mut self, cfg: &VoxConfig, pos: [i32; 3]) -> Option<Room> {
        // the room around the block: flood from the cell beside it that has room above
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let (x, z) = (pos[0] + dx, pos[2] + dz);
            let (a, b) = (self.vox_block(x, pos[1], z), self.vox_block(x, pos[1] + 1, z));
            if a >= 0 && b >= 0 && !wall(a) && passable(b) {
                return Some(self.vox_room(cfg, [x, pos[1], z]));
            }
        }
        None
    }

    /// Whether a Ledger at `pos` stands in a qualifying room.
    pub(in crate::world) fn vox_ledger_valid(&mut self, cfg: &VoxConfig, pos: [i32; 3]) -> bool {
        self.vox_ledger_room(cfg, pos).is_some_and(|room| room.state == RoomState::Ok && room.eff >= f64::from(crate::vox_ext::ledger::LEDGER_ROOM_MIN))
    }
}

fn id_ok_head(id: i32) -> bool {
    id == 64 || passable(id)
}

impl World {
    /// The dawn queue's reads left this tick (`dawn.read-budget` minus what the dawn work already used in this tick).
    pub(in crate::world) fn vox_dawn_left(&mut self, cfg: &VoxConfig) -> u64 {
        let now = self.time;
        let Some(v) = self.vox.as_mut() else { return 0 };
        let d = &mut v.rt.dawn;
        if d.stamp != now {
            d.stamp = now;
            d.spent = 0;
        }
        (cfg.dawn_read_budget.max(1) as u64).saturating_sub(d.spent)
    }

    /// The count of block reads so far (see [`DawnState::reads`]).
    pub(in crate::world) fn vox_reads(&self) -> u64 {
        self.vox.as_ref().map_or(0, |v| v.rt.dawn.reads)
    }

    /// Bills the reads since `from` to this tick's dawn budget.
    pub(in crate::world) fn vox_dawn_charge(&mut self, from: u64) {
        let used = self.vox_reads().saturating_sub(from);
        if let Some(v) = self.vox.as_mut() {
            v.rt.dawn.spent += used;
        }
    }

    /// Advances a village walk by about `allowance` reads. True when the flood is complete.
    pub(in crate::world) fn vox_walk_build_step(&mut self, b: &mut WalkBuild, allowance: u64) -> bool {
        let r0 = self.vox_reads();
        if !b.seeded {
            // the cells around the root a villager can stand on (a bell stands on the ground or in a well)
            let (rx, ry, rz) = b.root;
            for dy in -3..=3 {
                for dz in -3..=3 {
                    for dx in -3..=3 {
                        if self.vox_standable(rx + dx, ry + dy, rz + dz) == Some(true) {
                            b.seeds.push((rx + dx, ry + dy, rz + dz));
                        }
                    }
                }
            }
            b.seeded = true;
        }
        let mut out = Vec::new();
        loop {
            if self.vox_reads().saturating_sub(r0) >= allowance {
                return false;
            }
            let Some(c) = b.queue.pop_front() else {
                // the next walkable area: the first seed no earlier flood reached
                let mut started = false;
                while b.next_seed < b.seeds.len() {
                    let s = b.seeds[b.next_seed];
                    b.next_seed += 1;
                    if b.walk.comp.contains_key(&s) {
                        continue;
                    }
                    b.cur = b.walk.comps.len() as u16;
                    b.walk.comps.push(CompInfo { cells: 1, ..Default::default() });
                    b.walk.comp.insert(s, b.cur);
                    b.queue.push_back(s);
                    started = true;
                    break;
                }
                if !started {
                    return true;
                }
                continue;
            };
            let cur = b.cur as usize;
            let (cx, cz) = ((b.walk.bounds.0).0, (b.walk.bounds.0).2);
            let info = &mut b.walk.comps[cur];
            info.far = info.far.max((c.0 - cx).abs().max((c.2 - cz).abs()));
            if info.cells >= VILLAGE_WALK_CAP {
                info.capped = true;
                b.queue.clear();
                continue;
            }
            out.clear();
            let unknown = self.vox_walk_expand(c, b.walk.bounds, |n| b.walk.comp.contains_key(n), &mut out);
            let info = &mut b.walk.comps[cur];
            info.unknown |= unknown;
            info.cells += out.len();
            for n in out.drain(..) {
                b.walk.comp.insert(n, b.cur);
                b.queue.push_back(n);
            }
        }
    }

    /// Whether the dawn of this villager may run now: its village's walk is done (or it does not need one). Builds the walk with at most `allowance` reads;
    /// the villager waits, tick after tick, until it is complete.
    pub(in crate::world) fn vox_dawn_walk_ready(&mut self, cfg: &VoxConfig, e: &EntityBase, ax: &AnimalCtx, day: i64, allowance: u64) -> bool {
        if ax.age < 0 {
            return true;
        }
        let Some(v) = ax.vil.vox.as_deref() else { return true };
        if v.bed.is_none() && !(v.prof == Prof::Guard && v.job.is_some()) {
            return true;
        }
        let (ex, ey, ez) = Self::vox_cell_of(e);
        let Some(vi) = self.vox_village_at(ex, ey, ez) else { return true };
        let Some((id, center, radius)) = self.vox.as_ref().and_then(|w| w.villages.get(vi)).map(|r| (r.id, r.center, r.radius.max(16))) else { return true };
        let bounds = (center, radius + cfg.graph_margin);
        let Some(vox) = self.vox.as_mut() else { return true };
        if vox.rt.dawn.walks.get(&id).is_some_and(|(d, w)| *d == day && w.bounds == bounds) {
            return true;
        }
        let resumed = vox.rt.dawn.builds.remove(&id).filter(|(d, b)| *d == day && b.walk.bounds == bounds).map(|(_, b)| b);
        let mut b = match resumed {
            Some(b) => b,
            None => {
                let root = self.vox_nearest_bell(center.0, center.1, center.2, radius + 16).map_or(center, |p| (p[0], p[1], p[2]));
                WalkBuild::new(bounds, root)
            }
        };
        let done = self.vox_walk_build_step(&mut b, allowance);
        if let Some(vox) = self.vox.as_mut() {
            if done {
                vox.rt.dawn.walks.insert(id, (day, b.walk));
            } else {
                vox.rt.dawn.builds.insert(id, (day, b));
            }
        }
        done
    }

    /// The walk of the dawn evaluation ([`World::vox_walk`]'s answer from the village's one walk): `from_job` starts at a job site that may itself be a block
    /// (the guards' way out, no targets), else at a bed. A start the village walk did not reach (a sealed room, an area behind the cap) gets its own flood.
    pub(in crate::world) fn vox_walk_dawn(&mut self, vi: Option<usize>, start: [i32; 3], targets: &[[i32; 3]], bounds: (Cell, i32), cap: usize, from_job: bool) -> Walk {
        if let Some(w) = self.vox_dawn_lookup(vi, start, targets, bounds, cap, from_job) {
            return w;
        }
        self.vox_walk(start, targets, bounds, cap)
    }

    fn vox_dawn_lookup(&self, vi: Option<usize>, start: [i32; 3], targets: &[[i32; 3]], bounds: (Cell, i32), cap: usize, from_job: bool) -> Option<Walk> {
        let vox = self.vox.as_ref()?;
        let id = vox.villages.get(vi?)?.id;
        let (day, vw) = vox.rt.dawn.walks.get(&id)?;
        if vw.bounds != bounds || *day != self.day_time / 24000 {
            return None;
        }
        let near_comp = |t: &[i32; 3], c: u16| (-2..=2).any(|dy| (-1..=1).any(|dz| (-1..=1).any(|dx| vw.comp.get(&(t[0] + dx, t[1] + dy, t[2] + dz)) == Some(&c))));
        let mut walk = Walk::default();
        if !from_job {
            let c = *vw.comp.get(&(start[0], start[1], start[2]))?;
            let info = vw.comps[c as usize];
            for (i, t) in targets.iter().enumerate().take(3) {
                walk.reached[i] = near_comp(t, c);
            }
            (walk.cells, walk.unknown, walk.far, walk.capped) = (info.cells, info.unknown, info.far, info.capped || info.cells >= cap);
        } else {
            // the cell itself and the cells a step from it
            let mut seen: Vec<u16> = Vec::new();
            let mut cells = vec![(start[0], start[1], start[2])];
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                for dy in [0, 1, -1] {
                    cells.push((start[0] + dx, start[1] + dy, start[2] + dz));
                }
            }
            for cell in cells {
                if let Some(&c) = vw.comp.get(&cell) {
                    if seen.contains(&c) {
                        continue;
                    }
                    seen.push(c);
                    let info = vw.comps[c as usize];
                    walk.cells += info.cells;
                    walk.unknown |= info.unknown;
                    walk.far = walk.far.max(info.far);
                    walk.capped |= info.capped || info.cells >= cap;
                }
            }
            if seen.is_empty() {
                return None;
            }
        }
        Some(walk)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walls_and_passable_cells() {
        assert!(wall(1) && wall(64) && wall(107) && wall(-1));
        assert!(!wall(0) && !wall(50) && !wall(171));
        assert!(passable(0) && passable(50) && passable(171) && !passable(1) && !passable(64) && !passable(9));
    }

    #[test]
    fn decor_bits_are_distinct() {
        let all = [decor::CARPET, decor::POT, decor::ART, decor::LIGHT_OR_WINDOW, decor::FURNITURE, decor::MUSIC];
        assert_eq!(all.iter().fold(0, |a, b| a | b).count_ones(), 6);
    }
}

#[cfg(test)]
#[path = "station_tests.rs"]
mod station_tests;
