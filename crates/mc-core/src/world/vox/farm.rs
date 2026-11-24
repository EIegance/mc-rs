//! VOX farming like 1.14 (alpha 5, A5-5; ALPHA5 1.4), behind `vox-village-work` (off: `schedule.rs`'s `vox_farm_tick`, the alpha-2 sampler, untouched).
//!
//! A farmer lists the farmland around its composter (up to `farm.max-cells`, runtime only, rebuilt once a day and after a load) and, in the work window, runs
//! `PHASE_FARM`. VOX-LIFE (playtest 0716 item 16, the 1.14 `HarvestFarmland` pacing): it looks over the whole list once (2 block reads a cell) and queues the cells
//! that need work; then it takes, one after the other, the queued cell NEAREST TO ITSELF (so it sweeps a row and steps to the next, it does not zig-zag over the
//! field), walks there and works it from about a block away: a ripe crop is harvested (break particles, the yield into the pocket) and replanted from the pocket,
//! empty farmland with air above is planted with the crop it holds most of, and from level 3 an unripe crop gets bone meal out of the composter's store. After each
//! cell it waits `farm.check-ticks / 2` ticks (1.14: a short cooldown), faces the crop while it works, and drops a cell it makes no headway towards after
//! [`STUCK_TICKS`]. When the queue is empty and a new look finds nothing the farmer goes to the composter, puts the seeds above `farm.keep-seeds` into its fill (and a
//! bone meal into the store at 8) and rests for [`REST_TICKS`]; the plain work phase (`PHASE_WORK`, where the A5-3 producers store the harvest) takes over until the
//! next round. No tilling (the player makes the fields). `farm.cells-per-check` is the most cells it re-reads in one tick while it picks.
//!
//! H1 (review 2026-11-16, F5): a harvested crop is always replanted (the plant is its own seed; roots give 2-4 less the one that went back), the pocket holds at most
//! `farm.keep-seeds` seeds (the surplus goes into the composter's store and from there into its fill; user 2026-11-16: no free seeds), and a cell on the way to is claimed (`rt.field_claims`) so two farmers never
//! share one. What the pocket cannot hold is dropped at the farmer's feet.

use super::super::ai::{LookControl, Navigation};
use super::schedule::{add_item, take_item, vox_mut};
use super::*;
use crate::vox_ext::types::{act, flag};
use crate::vox_ext::work::Store;

/// The planting items of the crops of 1.6.4 and the block each one plants: (item, block).
const CROPS: [(i32, i32); 3] = [(295, 59), (391, 141), (392, 142)];
/// Bone meal (`dye` damage 15).
const BONE_MEAL: (i32, i32) = (351, 15);
/// The wheat seeds the composter takes (carrots and potatoes are food: they go to the larder, never into the fill).
const SEEDS: i32 = 295;
/// Ticks a farmer rests at the composter after a pass that found nothing to do.
pub const REST_TICKS: i64 = 600;
/// Ticks a farmer may spend on one cell before it gives the cell up (a cell it cannot reach).
const CELL_TICKS: i64 = 400;
/// Ticks a walk to a cell may go without getting closer before the cell is given up (a cell behind a fence or a wall).
const STUCK_TICKS: i64 = 80;
/// Squared distance (feet to the crop cell) from which a farmer works a cell (1.14: within about a block).
const REACH2: f64 = 1.5 * 1.5;
/// Squared distance to the composter from which the compost step is done.
const COMPOST_REACH2: f64 = 3.0 * 3.0;
/// The runtime list of an entity id is dropped when the table grows past this (dead farmers leave entries).
const PRUNE_AT: usize = 256;

/// The farmland a farmer remembers (runtime only; `VoxRuntime.fields`, by villager entity id).
#[derive(Clone, Debug, Default)]
pub struct Fields {
    /// Up to `farm.max-cells` farmland positions, nearest to the composter first.
    pub cells: Vec<[i32; 3]>,
    /// The cells the last look found work on, not yet taken (the farmer takes the one nearest to itself).
    pub queue: Vec<[i32; 3]>,
    /// The day the list was made.
    pub day: i64,
    /// The pass found nothing: the farmer walks to the composter for the compost step.
    pub composting: bool,
    /// No new cell before this world time (the cooldown after a cell).
    pub next_pick: i64,
    /// No new pass before this world time.
    pub rest_until: i64,
    /// The world time the farmer started on its current cell (the give-up clock).
    pub since: i64,
}

/// What a farmland cell needs done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Work {
    /// Not farmland (any more): off the list.
    Gone,
    Nothing,
    Harvest,
    Plant,
    BoneMeal,
}

/// The crop block of a planting item (None: not a planting item).
pub fn crop_block(item: i32) -> Option<i32> {
    CROPS.iter().find(|c| c.0 == item).map(|c| c.1)
}

/// The item a ripe crop block gives and the item that replants it: (produce, seed).
fn produce_of(block: i32) -> Option<(i32, i32)> {
    match block {
        59 => Some((296, 295)),
        141 => Some((391, 391)),
        142 => Some((392, 392)),
        _ => None,
    }
}

/// The planting item a pocket holds most of (ties: the earlier of wheat seeds, carrots, potatoes).
pub fn best_planting(inv: &[ItemStack]) -> Option<i32> {
    let mut best: Option<(i32, i32)> = None;
    for (item, _) in CROPS {
        let n: i32 = inv.iter().filter(|s| s.id == item).map(|s| s.size).sum();
        if n > 0 && best.is_none_or(|b| n > b.1) {
            best = Some((item, n));
        }
    }
    best.map(|b| b.0)
}

/// The planting item a farmer takes for an empty cell (VOX-LIFE-2, playtest 0717 item 23): what its pocket holds most of, else what its station's store holds most of (the
/// seeds, carrots and potatoes a player put into the station, or the harvest's spare seeds). The second is `true` for the store.
fn planting_for(w: &World, job: [i32; 3], inv: &[ItemStack]) -> Option<(i32, bool)> {
    if let Some(item) = best_planting(inv) {
        return Some((item, false));
    }
    let mut best: Option<(i32, i32)> = None;
    for (item, _) in CROPS {
        let n = w.vox.as_ref().map_or(0, |v| v.store_count(job, item, 0));
        if n > 0 && best.is_none_or(|b| n > b.1) {
            best = Some((item, n));
        }
    }
    best.map(|b| (b.0, true))
}

/// How many seeds a farmer puts into the composter (everything above `keep`).
pub fn compost_excess(seeds: i32, keep: i32) -> i32 {
    (seeds - keep.max(0)).max(0)
}

impl World {
    /// The village dawn slot of the field lists: nothing to do, the lists are made once a day in the farmer's first field tick (off the dawn read budget).
    pub(in crate::world) fn vox_fields_dawn(&mut self, _cfg: &std::sync::Arc<VoxConfig>, _village: usize, _day: i64) {}

    /// A block id of a loaded cell, 0 outside the world, -1 in an unloaded chunk. Not the dawn scan's counted read (`vox_block`): a farmer's work is no dawn load.
    fn farm_block(&mut self, x: i32, y: i32, z: i32) -> i32 {
        if !self.y_in_world(y) {
            return 0;
        }
        if self.chunks.get(&(x >> 4, z >> 4)).is_none() {
            return -1;
        }
        self.get_block(x, y, z)
    }

    /// The pick of the schedule (work window): a farmer with a job takes the field phase while its list is new, due, or not made today. A farmer whose list is
    /// empty or that rests picks the plain work phase.
    pub(in crate::world) fn vox_farm_wanted(&self, id: u64) -> bool {
        let day = self.day_time / 24000;
        match self.vox.as_ref().and_then(|v| v.rt.fields.get(&id)) {
            None => true,
            Some(f) if f.day != day => true,
            Some(f) => !f.cells.is_empty() && self.time >= f.rest_until,
        }
    }

    /// Whether the farmer's list of TODAY still has fields to tend and its rest is over (VOX places P4: urgent work, so the farmer stays away from a gathering). Unlike
    /// `vox_farm_wanted` a farmer with no list yet today is not busy.
    pub(in crate::world) fn vox_farm_busy(&self, id: u64) -> bool {
        let day = self.day_time / 24000;
        self.vox.as_ref().and_then(|v| v.rt.fields.get(&id)).is_some_and(|f| f.day == day && !f.cells.is_empty() && self.time >= f.rest_until)
    }

    /// The farmland around a composter, nearest first, at most `farm.max-cells` (one pass over the large work box; loaded cells only).
    fn vox_field_scan(&mut self, cfg: &VoxConfig, job: [i32; 3]) -> Vec<[i32; 3]> {
        let r = cfg.role_large_radius;
        let mut cells = Vec::new();
        for dy in -2..=1 {
            for dz in -r..=r {
                for dx in -r..=r {
                    let (x, y, z) = (job[0] + dx, job[1] + dy, job[2] + dz);
                    if self.farm_block(x, y, z) == 60 {
                        cells.push([x, y, z]);
                    }
                }
            }
        }
        let d2 = |c: &[i32; 3]| (c[0] - job[0]).pow(2) + (c[1] - job[1]).pow(2) + (c[2] - job[2]).pow(2);
        cells.sort_by_key(|c| (d2(c), c[0], c[2], c[1]));
        cells.truncate(cfg.farm_max_cells.max(0) as usize);
        cells
    }

    /// What the cell `c` (farmland) needs now, for a farmer with the planting item `plant` and, when `bone` is set, bone meal to use.
    fn farm_need(&mut self, c: [i32; 3], plant: bool, bone: bool) -> Work {
        match self.farm_block(c[0], c[1], c[2]) {
            60 => {}
            // (an unloaded chunk: not now, not gone)
            -1 => return Work::Nothing,
            _ => return Work::Gone,
        }
        match self.farm_block(c[0], c[1] + 1, c[2]) {
            59 | 141 | 142 => {
                if self.get_block_metadata(c[0], c[1] + 1, c[2]) >= 7 {
                    Work::Harvest
                } else if bone {
                    Work::BoneMeal
                } else {
                    Work::Nothing
                }
            }
            0 if plant => Work::Plant,
            _ => Work::Nothing,
        }
    }

    /// The arm swing of a villager (the animation reaches the players that see it).
    pub(in crate::world) fn vox_swing(&mut self, e: &EntityBase, l: &mut LivingBase) {
        if !l.arm_swinging || l.arm_swinging_ticks >= l.arm_swing_duration() / 2 || l.arm_swinging_ticks < 0 {
            l.arm_swinging_ticks = -1;
            l.arm_swinging = true;
            self.entity_notify(EntityEvent::Animation { entity: e.network_id, action: 1 });
        }
    }

    /// The goal tick of `PHASE_FARM` (`target` is the composter, `spot` the crop cell the farmer works on, `timer` the goal's tick counter).
    #[allow(clippy::too_many_arguments)]
    pub(in crate::world) fn vox_farm_goal_tick(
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
        *timer += 1;
        let day = self.day_time / 24000;
        if ax.vil.vox.as_deref().is_some_and(|v| v.flags & flag::WORKED == 0) {
            vox_mut(ax).flags |= flag::WORKED;
        }
        let job = [target.0, target.1, target.2];
        let mut f = match self.vox.as_mut().and_then(|v| v.rt.fields.remove(&e.id)) {
            Some(f) if f.day == day => f,
            _ => {
                let cells = self.vox_field_scan(cfg, job);
                if let Some(v) = self.vox.as_mut() {
                    if v.rt.fields.len() > PRUNE_AT {
                        let live: std::collections::HashSet<u64> = self.entity_map.keys().copied().collect();
                        v.rt.fields.retain(|k, _| live.contains(k));
                    }
                }
                *spot = None;
                Fields { cells, day, ..Default::default() }
            }
        };
        self.vox_farm_step(cfg, e, l, nav, look, ax, job, spot, *timer, &mut f);
        if let Some(v) = self.vox.as_mut() {
            v.rt.fields.insert(e.id, f);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn vox_farm_step(&mut self, cfg: &VoxConfig, e: &EntityBase, l: &mut LivingBase, nav: &mut Navigation, look: &mut LookControl, ax: &mut AnimalCtx, job: [i32; 3], spot: &mut Option<(i32, i32, i32)>, timer: i32, f: &mut Fields) {
        let (day, now) = (self.day_time / 24000, self.time);
        if f.cells.is_empty() {
            // no farmland: nothing to tend today (the plain work phase)
            f.rest_until = (day + 1) * 24000;
            return;
        }
        if f.composting {
            let (cx, cy, cz) = self.vox_approach((job[0], job[1], job[2]));
            let d2 = (e.x - (job[0] as f64 + 0.5)).powi(2) + (e.y - job[1] as f64).powi(2) + (e.z - (job[2] as f64 + 0.5)).powi(2);
            if d2 <= COMPOST_REACH2 {
                nav.path = None;
                self.vox_farm_compost(cfg, l, ax, job);
                f.composting = false;
                f.rest_until = now + REST_TICKS;
                super::show::set_activity(ax, act::WORK);
            } else if (nav.is_done() || timer % 40 == 1) && !self.vox_walk_to(e, l, nav, (cx as f64 + 0.5, cy as f64, cz as f64 + 0.5), self.vox_pace(e, ax), ax.safe_fall) && self.vox_walk_gave_up(e.id) {
                // (cannot reach the composter: the next round after the rest)
                f.composting = false;
                f.rest_until = now + REST_TICKS;
            }
            return;
        }
        if let Some((cx, cy, cz)) = *spot {
            let near = (e.x - (cx as f64 + 0.5)).powi(2) + (e.y - cy as f64).powi(2) + (e.z - (cz as f64 + 0.5)).powi(2) <= REACH2;
            if near {
                nav.path = None;
                super::show::set_activity(ax, act::WORK);
                look.look_at(cx as f64 + 0.5, cy as f64 + 0.3, cz as f64 + 0.5, 10.0, 30.0);
                self.vox_farm_act(cfg, e, l, ax, job, [cx, cy - 1, cz], f);
                self.farm_release([cx, cy - 1, cz], e.id);
                *spot = None;
                // (1.14: a short cooldown, then the next cell)
                f.next_pick = now + i64::from((cfg.farm_check_ticks / 2).max(1));
            } else {
                // (a cell it cannot reach, makes no headway towards, or has been after for too long, comes off today's list)
                let stuck = now - f.since > CELL_TICKS
                    || ((nav.is_done() || timer % 40 == 1) && !self.vox_walk_to(e, l, nav, (cx as f64 + 0.5, cy as f64, cz as f64 + 0.5), self.vox_pace(e, ax), ax.safe_fall) && self.vox_walk_gave_up(e.id));
                // (review: no straight-line progress is a detour round a fence or a channel while a path is running: it is only a reason when no path runs, and then
                // the cell only leaves this pass's queue (it was taken off it already), not today's list)
                let idle = !stuck && now - f.since > STUCK_TICKS && nav.is_done() && self.vox_walk_idle(e.id) > STUCK_TICKS;
                if stuck || idle {
                    if stuck {
                        self.farm_drop_cell(f, [cx, cy - 1, cz]);
                    }
                    self.farm_release([cx, cy - 1, cz], e.id);
                    *spot = None;
                } else {
                    super::show::set_activity(ax, act::IDLE);
                }
            }
            return;
        }
        // the cooldown after the last cell
        if now < f.next_pick {
            return;
        }
        let (plant, level, stock) = {
            let v = ax.vil.vox.as_deref();
            (v.and_then(|v| planting_for(self, job, &v.inventory)).is_some(), v.map_or(1, |v| v.level), self.vox.as_ref().map_or(0, |w| w.store_count(job, BONE_MEAL.0, BONE_MEAL.1)))
        };
        let bone = level >= 3 && stock > 0;
        // a new look at the whole list when the queue is empty (the pass is over when it finds nothing)
        if f.queue.is_empty() {
            let cells = f.cells.clone();
            let mut gone = Vec::new();
            for c in cells {
                match self.farm_need(c, plant, bone) {
                    Work::Gone => gone.push(c),
                    Work::Nothing => {}
                    _ => f.queue.push(c),
                }
            }
            f.cells.retain(|c| !gone.contains(c));
            if f.queue.is_empty() {
                f.composting = true;
                return;
            }
        }
        // the nearest queued cell to the farmer: re-read (the field may have changed), claimed (a cell another farmer is on its way to is not this farmer's work)
        for _ in 0..cfg.farm_cells_per_check.max(1) {
            let Some(i) = (0..f.queue.len()).min_by(|a, b| {
                let d = |c: &[i32; 3]| (f64::from(c[0]) + 0.5 - e.x).powi(2) + (f64::from(c[2]) + 0.5 - e.z).powi(2);
                let (ca, cb) = (&f.queue[*a], &f.queue[*b]);
                d(ca).total_cmp(&d(cb)).then((ca[2], ca[0], ca[1]).cmp(&(cb[2], cb[0], cb[1])))
            }) else {
                return;
            };
            let c = f.queue.swap_remove(i);
            match self.farm_need(c, plant, bone) {
                Work::Gone => f.cells.retain(|x| *x != c),
                Work::Nothing => {}
                _ => {
                    if self.farm_claim(c, e.id, now) {
                        f.since = now;
                        *spot = Some((c[0], c[1] + 1, c[2]));
                        return;
                    }
                }
            }
        }
    }

    /// Claims the farmland cell `c` for the farmer `id` until `now + CELL_TICKS`; false when another farmer holds a live claim (runtime, `rt.field_claims`).
    fn farm_claim(&mut self, c: [i32; 3], id: u64, now: i64) -> bool {
        let Some(w) = self.vox.as_mut() else { return true };
        let claims = &mut w.rt.field_claims;
        if claims.len() > PRUNE_AT {
            claims.retain(|_, (_, until)| *until > now);
        }
        match claims.get(&c) {
            Some((other, until)) if *other != id && *until > now => false,
            _ => {
                claims.insert(c, (id, now + CELL_TICKS));
                true
            }
        }
    }

    /// Ends the claim of `id` on the cell `c` (worked, or given up).
    fn farm_release(&mut self, c: [i32; 3], id: u64) {
        if let Some(w) = self.vox.as_mut() {
            if w.rt.field_claims.get(&c).is_some_and(|(o, _)| *o == id) {
                w.rt.field_claims.remove(&c);
            }
        }
    }

    /// What a villager could not pocket or store lies on the ground at its feet (an item entity), never away (H1 / H2, finding #14).
    pub(in crate::world) fn vox_drop_at(&mut self, e: &EntityBase, st: ItemStack) {
        if st.size > 0 {
            self.add_entity(Entity::Item(crate::entity::ItemEntity::new(e.x, e.y + 0.5, e.z, st)));
        }
    }

    fn farm_drop_cell(&self, f: &mut Fields, c: [i32; 3]) {
        if let Some(i) = f.cells.iter().position(|x| *x == c) {
            f.cells.remove(i);
        }
    }

    /// The work on one cell, decided again at the cell (the world may have changed on the way).
    #[allow(clippy::too_many_arguments)]
    fn vox_farm_act(&mut self, cfg: &VoxConfig, e: &EntityBase, l: &mut LivingBase, ax: &mut AnimalCtx, job: [i32; 3], c: [i32; 3], _f: &mut Fields) {
        let (plant, level) = {
            let v = ax.vil.vox.as_deref();
            (v.and_then(|v| planting_for(self, job, &v.inventory)), v.map_or(1, |v| v.level))
        };
        let bone = level >= 3 && self.vox.as_ref().is_some_and(|w| w.store_count(job, BONE_MEAL.0, BONE_MEAL.1) > 0);
        let (x, y, z) = (c[0], c[1] + 1, c[2]);
        match self.farm_need(c, plant.is_some(), bone) {
            Work::Harvest => {
                let id = self.get_block(x, y, z);
                let meta = self.get_block_metadata(x, y, z);
                let Some((item, _seed)) = produce_of(id) else { return };
                let wheat = id == 59;
                self.vox_swing(e, l);
                self.set_block_with_metadata(x, y, z, 0, 0, 3);
                self.do_event(None, 2001, x, y, z, id | (meta << 12) | crate::villager_sound::BREAK_BY_VILLAGER);
                // H1 (F5): wheat 1-2 and 0-2 spare seeds; a root 2-4 (1.6.4 drops 1-4). Two draws for every crop, as before.
                let n = if wheat { 1 + l.random.next_int_bounded(2) } else { 2 + l.random.next_int_bounded(3) };
                let extra = l.random.next_int_bounded(3);
                // (A5-3: an unfed village harvests less; hashed by the cell and the day, no extra Random draw)
                let n = super::stores::thin(n, self.vox_prod_loss(job), super::stores::pos_hash(c), self.day_time / 24000);
                // replant first, always: the plant itself is the seed (a root: one of the yield went back in, even when the thinning left none)
                self.set_block_with_metadata(x, y, z, id, 0, 3);
                let gain = if wheat { n } else { (n - 1).max(0) };
                if gain > 0 {
                    let rest = add_item(cfg, &mut vox_mut(ax).inventory, ItemStack::new(item, gain, 0));
                    // (#14: what the pocket cannot hold lies on the ground, it does not vanish)
                    self.vox_drop_at(e, ItemStack::new(item, rest, 0));
                }
                // (user 2026-11-16: no free seeds, and seeds never fill the pocket: it holds at most `farm.keep-seeds`, the surplus goes into the composter's
                // store, where the compost step takes it; what the store has no room for is left)
                if wheat && extra > 0 {
                    let have: i32 = vox_mut(ax).inventory.iter().filter(|s| s.id == SEEDS).map(|s| s.size).sum();
                    let pocket = extra.min((cfg.farm_keep_seeds - have).max(0));
                    let left = if pocket > 0 { add_item(cfg, &mut vox_mut(ax).inventory, ItemStack::new(SEEDS, pocket, 0)) } else { 0 };
                    let spare = extra - pocket + left;
                    if spare > 0 {
                        if let Some(w) = self.vox.as_mut() {
                            w.store_put(job, Prof::Farmer.id(), &ItemStack::new(SEEDS, spare, 0));
                        }
                    }
                }
            }
            Work::Plant => {
                let Some((item, from_store)) = plant else { return };
                let Some(block) = crop_block(item) else { return };
                let took = if from_store { self.vox.as_mut().is_some_and(|w| w.store_take(job, item, 0, 1) == 1) } else { take_item(&mut vox_mut(ax).inventory, item, 1) };
                if took {
                    self.vox_swing(e, l);
                    self.set_block_with_metadata(x, y, z, block, 0, 3);
                }
            }
            Work::BoneMeal => {
                let took = self.vox.as_mut().map_or(0, |w| w.store_take(job, BONE_MEAL.0, BONE_MEAL.1, 1));
                if took > 0 {
                    self.vox_swing(e, l);
                    let mut stack = ItemStack::new(BONE_MEAL.0, 1, BONE_MEAL.1);
                    self.bone_meal_use_on(&mut stack, x, y, z);
                }
            }
            Work::Gone | Work::Nothing => {}
        }
    }

    /// The end of a pass: the seeds above `farm.keep-seeds` go into the composter's fill (`farm.compost-chance` percent each); at 8 the fill gives one bone meal into the
    /// store (when the store is full the bone meal is lost, the fill restarts).
    fn vox_farm_compost(&mut self, cfg: &VoxConfig, l: &mut LivingBase, ax: &mut AnimalCtx, job: [i32; 3]) {
        let seeds: i32 = ax.vil.vox.as_deref().map_or(0, |v| v.inventory.iter().filter(|s| s.id == SEEDS).map(|s| s.size).sum());
        let pocket = compost_excess(seeds, cfg.farm_keep_seeds);
        // H1: the surplus seeds the harvest put into the store go into the fill too
        let stored = self.vox.as_mut().map_or(0, |w| {
            let k = w.store_count(job, SEEDS, 0);
            if k > 0 { w.store_take(job, SEEDS, 0, k) } else { 0 }
        });
        let n = pocket + stored;
        if n == 0 {
            return;
        }
        if pocket > 0 {
            take_item(&mut vox_mut(ax).inventory, SEEDS, pocket);
        }
        let mut gained = 0;
        for _ in 0..n {
            if l.random.next_int_bounded(100) < cfg.farm_compost_chance {
                gained += 1;
            }
        }
        let Some(w) = self.vox.as_mut() else { return };
        let (prof, slots) = (Prof::Farmer.id(), cfg.stores_slots.max(1) as usize);
        let st = w.stores.entry(job).or_insert_with(|| Store::new(prof));
        let mut fill = i32::from(st.fill) + gained;
        while fill >= 8 {
            fill -= 8;
            st.put(slots, &ItemStack::new(BONE_MEAL.0, 1, BONE_MEAL.1));
        }
        st.fill = fill as u8;
    }
}

#[cfg(test)]
#[path = "farm_tests.rs"]
mod tests;
