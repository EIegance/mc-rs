//! VOX villager tick (plan 1.1, 1.3-1.5, 1.7): the claims of beds and workstations every 100 ticks, the dawn evaluation (one per villager, spread over the
//! first 100 ticks after dawn by its id, only for villagers that are loaded at dawn: an unloaded village does not age), moving house, and the pens.

use super::rules::{self, hint, Context, LevelState, Outcome};
use super::scan::RoomState;
use super::schedule::vox_mut;
use super::*;
use crate::vox_ext::types::flag;
use std::sync::Arc;

#[cfg(test)]
#[path = "dawn_tests.rs"]
mod dawn_tests;
#[cfg(test)]
#[path = "dawn_bench.rs"]
pub(in crate::world::vox) mod dawn_bench;
#[cfg(test)]
#[path = "town_bench.rs"]
mod town_bench;

/// Dawn evaluations a tick starts at most (A4-5): each is billed this share of the dawn read budget for its villager scans.
const DAWN_EVALS_PER_TICK: u64 = 8;

/// The villagers a claim pass asks about (A4-5, `vox_claimed`): the centre and reach of the pass and, once the first question was asked, one row per villager
/// of that reach.
struct ClaimView {
    at: (i32, i32, i32),
    rh: i32,
    rv: i32,
    rows: Option<Vec<ClaimRow>>,
    /// The questions asked of the rows so far; the `INDEX_AFTER`th builds `index` (SRV-PERF-4: a pass of a town asks about every station in reach, each a scan of the rows).
    asked: u32,
    index: Option<ClaimIndex>,
}

impl ClaimView {
    fn new(at: (i32, i32, i32), rh: i32, rv: i32) -> Self {
        Self { at, rh, rv, rows: None, asked: 0, index: None }
    }
}

/// The rows by the job station and by the bed they hold: a map from the position to the first row holding it, and a chain through the others (`END` ends it).
struct ClaimIndex {
    job: crate::pos_hash::PosMap<(i32, i32, i32), u32>,
    bed: crate::pos_hash::PosMap<(i32, i32, i32), u32>,
    next_job: Vec<u32>,
    next_bed: Vec<u32>,
}

/// The question that builds the index of a view (earlier ones scan: building costs about as much as eight scans).
const INDEX_AFTER: u32 = 8;
const END: u32 = u32::MAX;

impl ClaimIndex {
    fn build(rows: &[ClaimRow]) -> Self {
        let mut ix = Self { job: Default::default(), bed: Default::default(), next_job: vec![END; rows.len()], next_bed: vec![END; rows.len()] };
        // (the chains run through the rows in list order, the first row at the head: any order would do, the answer is an `any`)
        for (i, r) in rows.iter().enumerate() {
            if let Some(p) = r.job {
                ix.next_job[i] = ix.job.insert((p[0], p[1], p[2]), i as u32).unwrap_or(END);
            }
            if let Some(p) = r.bed {
                ix.next_bed[i] = ix.bed.insert((p[0], p[1], p[2]), i as u32).unwrap_or(END);
            }
        }
        ix
    }

    /// The rows that hold `pos` as their job (`job`) or bed.
    fn holders<'a>(&'a self, job: bool, pos: [i32; 3]) -> impl Iterator<Item = usize> + 'a {
        let (map, next) = if job { (&self.job, &self.next_job) } else { (&self.bed, &self.next_bed) };
        let mut at = map.get(&(pos[0], pos[1], pos[2])).copied().unwrap_or(END);
        std::iter::from_fn(move || {
            if at == END {
                return None;
            }
            let i = at as usize;
            at = next[i];
            Some(i)
        })
    }
}

struct ClaimRow {
    id: u64,
    shape: Aabb,
    job: Option<[i32; 3]>,
    bed: Option<[i32; 3]>,
}

/// A need that does not apply for now (a villager without a bed has no home space, decor or freedom to judge): shown as not applicable, never met.
fn na(report: &mut Vec<NeedReport>, need: Need) {
    report.push(NeedReport { need, state: NeedState::NotApplicable, hint: hint::NONE, have: 0, want: 0 });
}

fn rep(report: &mut Vec<NeedReport>, met: &mut u32, need: Need, ok: bool, hint: u8, have: i32, want: i32) {
    if ok {
        *met |= rules::bit(need);
    }
    report.push(NeedReport { need, state: if ok { NeedState::Met } else { NeedState::Unmet }, hint: if ok { hint::NONE } else { hint }, have: have as i16, want: want as i16 });
}

impl World {
    /// The VOX part of `villager_ai_tick`: the `Vox` of a villager seen for the first time (plan 1.13), the claims, the dawn evaluation.
    pub(in crate::world) fn vox_villager_tick(&mut self, e: &EntityBase, l: &mut LivingBase, ax: &mut AnimalCtx) {
        let Some(cfg) = self.vox.as_ref().map(|v| v.cfg.clone()) else { return };
        if ax.vil.vox.is_none() {
            if ax.vil.vox_raw.is_some() {
                return; // a record of a newer format (F2): kept as it is, VOX does nothing for this villager
            }
            // (review 10: a villager that never traded - spawn egg, /summon, never opened - has no family limit; only one with 1.6.4 offers keeps its family)
            let family = if ax.vil.offers.is_some() { ax.vil.profession } else { -1 };
            ax.vil.vox = Some(crate::world::vox::share(VoxVillager::fresh(family)));
        }
        if ax.vil.vox.as_ref().is_some_and(|v| v.prof == Prof::Guard) {
            if let Some(n) = self.vox.as_mut().and_then(|w| w.kills.remove(&e.id)) {
                if cfg.parts.patrols_on() {
                    // alpha 2 (E1): merit, form, the night's morale cap, the group kill
                    self.vox_guard_kills_credit(&cfg, e, ax, n);
                } else {
                    let v = vox_mut(ax);
                    if let Some(g) = v.guard.as_mut() {
                        g.morale = (g.morale + n * cfg.morale_kill).min(100);
                        g.killed |= n > 0;
                    }
                }
                // alpha 5 (A5-6): a guard's kills are its XP (the others earn theirs by trading)
                if rules::xp_mode(&cfg, Prof::Guard) {
                    let v = vox_mut(ax);
                    v.xp = rules::add_xp(&cfg, v.level, v.xp, n.saturating_mul(cfg.levels_xp_per_kill));
                }
            }
        }
        if cfg.parts.cleric_magic && ax.vil.vox.as_ref().is_some_and(|v| v.prof == Prof::Cleric) {
            self.vox_cleric_tick(&cfg, e, l, ax);
        }
        // VOX-CLERIC-SUMMON: a master cleric conjures minions in a village fight (`minions.rs`)
        if cfg.parts.summon && ax.vil.vox.as_ref().is_some_and(|v| v.prof == Prof::Cleric) {
            self.vox_cleric_summon_tick(&cfg, e, ax);
        } else if ax.vil.vox.as_ref().is_some_and(|v| v.flags & flag::CASTING_NOW != 0) {
            // (the switch went off or the profession changed in the middle of a cast: the arms come down)
            self.vox_cast_end(e, ax);
        }
        if cfg.parts.village_life && self.time % 10 == 0 {
            if ax.age < 0 && cfg.parts.work {
                // K2/K3 (children, `kids.rs`): a child's hand holds what its beat gave it (a token of a trade it watches, a snowball)
                self.vox_kid_held(e, l);
            } else {
                // E4: the held item of the work show
                super::show::tick_held(l, ax);
            }
        }
        // VOX places P4: the hurt stay away from gatherings
        if cfg.parts.village_life && (self.time + e.id as i64) % 20 == 0 {
            Self::vox_hurt_tick(l, ax);
        }
        // VOX-HOUSE-SAFETY: cornered by a monster of an infested house, an adult strikes it (after the show of the work: the item stays in the hand)
        self.vox_menace_cornered_tick(e, l, ax);
        // alpha 5 (A5-6): 40 ticks after a trade screen closes (the 1.14 delay; `villager_trade` set the countdown, the vanilla tick below runs it down) the trades' XP
        // may lift the villager a level
        if ax.vil.level_up_countdown == 1 && ax.vil.customer.is_none() {
            self.vox_xp_close(&cfg, e, l, ax);
        }
        // K1/K2 (children, `kids.rs`): a child's growth, meal and grow-up hold; a villager that grew up in this session picks its trade at once
        if cfg.parts.work {
            if ax.age < 0 {
                self.vox_kid_tick(&cfg, e, ax);
            } else if ax.vil.vox.as_deref().is_some_and(|v| v.kid_grow != crate::vox_ext::kids::GROW_UNKNOWN) {
                {
                    let v = vox_mut(ax);
                    v.kid_grow = crate::vox_ext::kids::GROW_UNKNOWN;
                    v.flags_prev = crate::vox_ext::kids::with_missed(v.flags_prev, 0);
                }
                self.vox_claim_pass(&cfg, e, ax, true);
            }
        }
        let time = self.time;
        if ax.age >= 0 && (time + e.id as i64) % cfg.jobs_claim_interval.max(1) as i64 == 0 {
            self.vox_claim_pass(&cfg, e, ax, false);
        }
        let day = self.day_time / 24000;
        let tod = self.day_time % 24000;
        let eval_day = ax.vil.vox.as_ref().map_or(0, |v| v.eval_day);
        // (`!=`, not `<`: `/time set` moves `day_time` back, and the villager must not wait for the clock to catch up)
        if eval_day != day {
            if tod < 3000 {
                // (A3-3: the dawn queue, not `id % 100`: the villager goes when the tick's read budget has room)
                if tod >= 40 && self.vox_dawn_turn(&cfg, e, ax, day, tod) {
                    let r0 = self.vox_reads();
                    self.vox_dawn_eval(&cfg, e, l, ax, day);
                    self.vox_dawn_charge(r0);
                    // (A4-5: an evaluation also scans the villagers around it three times, which no block read counts: in a dense town 100 of them in one tick
                    // were 5 ms; each is billed an eighth of the tick's budget on top, so at most 8 a tick start)
                    if let Some(v) = self.vox.as_mut() {
                        v.rt.dawn.spent += cfg.dawn_read_budget.max(1) as u64 / DAWN_EVALS_PER_TICK;
                    }
                }
            } else {
                vox_mut(ax).eval_day = day;
            }
        }
        // (A4-2) the show of a level reached or lost today
        if cfg.events_moments {
            self.vox_moment_tick(&cfg, e, ax);
        }
        // the record the death hook hands to a zombie villager
        if let (Some(vox), Some(arc)) = (self.vox.as_mut(), ax.vil.vox.as_ref()) {
            match vox.snap.get(&e.network_id) {
                Some(a) if Arc::ptr_eq(a, arc) => {}
                _ => {
                    vox.snap.insert(e.network_id, arc.clone());
                }
            }
        }
    }

    /// The level-up of the trade XP (A5-6) at the close of the trade screen: when the XP is at the next threshold and the next level's needs were met at the last dawn
    /// (`need_bits`, the cached report: no scan) the villager rises one level, the offers of the new level come at once and the level show is queued, as at a dawn.
    fn vox_xp_close(&mut self, cfg: &Arc<VoxConfig>, e: &EntityBase, l: &mut LivingBase, ax: &mut AnimalCtx) {
        let Some(cur) = ax.vil.vox.as_deref() else { return };
        if ax.age < 0 || !rules::xp_mode(cfg, cur.prof) || cur.level >= 5 {
            return;
        }
        let (ex, ey, ez) = Self::vox_cell_of(e);
        let vidx = self.vox_village_at(ex, ey, ez);
        let (happiness, guards_ok) = match vidx.and_then(|i| self.vox.as_ref().map(|w| &w.villages[i])) {
            Some(r) => (r.happiness, r.adults == 0 || r.guards * 12 >= r.adults),
            None => (50, true),
        };
        let mut st = LevelState { level: cur.level, progress: cur.progress, bad_days: cur.bad_days };
        let cx = Context { happiness, guards_ok: guards_ok || !cfg.parts.guards, mourning: 0.0 };
        if !rules::xp_level_up(cfg, &mut st, cur.xp, cur.need_bits as u32, &cx) {
            return;
        }
        let mut v: VoxVillager = cur.clone();
        v.level = st.level;
        v.progress = rules::xp_as_progress(cfg, v.level, v.xp);
        v.locked = true;
        v.offers.clear();
        v.cycle = -1;
        if cfg.events_moments {
            v.flags |= flag::LEVEL_UP_SHOW;
        }
        let (prof, level) = (v.prof.id(), v.level);
        self.vox_chron(vidx, |d| crate::vox_ext::chronicle::level_row(d, true, prof, level));
        // K2 (audit 2026-11-18): the top level by trade XP is the village's moment too (VOX-MOMENTS hook 6, as at a dawn)
        self.vox_moments_mastered(vidx, e.uuid, level);
        // the new level's offers now (the dawn would roll them a night later)
        if cfg.parts.economy && crate::vox_ext::prof::trades(v.prof) {
            v.cycle = crate::vox_ext::trades::cycle_of(self.time / 24000, cfg);
            self.vox_reroll_offers(e.id, e.uuid, ax.vil.village, &mut v);
            self.vox_reroll_show(e, l);
        }
        ax.vil.vox = Some(Arc::new(v));
    }

    /// Whether the dawn of this villager runs now (A3-3): the village slots of the day have run (L4: billets, forge caps and happiness come before the
    /// villagers' own dawn; a pass that is still missing at tod 1000 does not hold it back), the tick has dawn reads left (`dawn.read-budget`), and the walk of
    /// its village is done (built a slice of the budget at a time).
    fn vox_dawn_turn(&mut self, cfg: &Arc<VoxConfig>, e: &EntityBase, ax: &AnimalCtx, day: i64, tod: i64) -> bool {
        if tod < 1000 && self.vox.as_ref().is_some_and(|w| w.last_pass_day != day) {
            return false;
        }
        let left = self.vox_dawn_left(cfg);
        if left == 0 {
            return false;
        }
        let r0 = self.vox_reads();
        let ready = self.vox_dawn_walk_ready(cfg, e, ax, day, left);
        self.vox_dawn_charge(r0);
        ready
    }

    /// Re-roll day (A3-3): a villager with new offers shows it (happy villager particles, `mob.villager.yes`) to a player within 32 blocks.
    fn vox_reroll_show(&mut self, e: &EntityBase, l: &LivingBase) {
        if self.nearest_audience(e.x, e.y, e.z, 32.0).is_none() {
            return;
        }
        self.entity_notify(EntityEvent::Status { entity: e.network_id, status: 14 });
        self.living_sound(e, "mob.villager.yes", l.sound_volume, 1.0);
    }

    /// `vox_claimed_by_other` for the candidates of one claim pass (A4-5): the pass asks once per bed or workstation it looks at (a town's 100 workstations were
    /// 100 box scans of 200 villagers for each unemployed villager every 100 ticks). The villagers of the whole reach of the pass are listed once, at the first
    /// question, and each question tests that list with the same box test; a position beyond the reach asks the world.
    fn vox_claimed(&self, view: &mut ClaimView, job: bool, pos: [i32; 3], me: u64) -> bool {
        // A4-6 (merged with A4-5): a player's spawn bed counts as claimed for good, as in `vox_claimed_by_other`
        if !job && self.vox_is_spawn_bed(pos) {
            return true;
        }
        let at = view.at;
        if (pos[0] - at.0).abs() > view.rh || (pos[2] - at.2).abs() > view.rh || (pos[1] - at.1).abs() > view.rv {
            return self.vox_claimed_by_other(job, pos, me);
        }
        let (rh, rv) = (view.rh, view.rv);
        let rows = view.rows.get_or_insert_with(|| {
            // (a villager's box within 64 x 24 of a position within `rh` x `rv` of `at` meets this box)
            // (`vox_villagers_near` without the list of ids and the second lookup of each: the same villagers in the same order)
            let (x, y, z, rh, rv) = (f64::from(at.0), f64::from(at.1), f64::from(at.2), f64::from(rh + 64), f64::from(rv + 24));
            let mut rows = Vec::new();
            self.for_each_in_box_of(&Aabb::new(x - rh, y - rv, z - rh, x + rh, y + rv, z + rh), section_class::MOB, |id, en| {
                if let Entity::PathMob(m) = en {
                    if m.kind == MobKind::Villager {
                        if let Some(v) = m.vil.vox.as_deref() {
                            rows.push(ClaimRow { id, shape: m.base.shape, job: v.job, bed: v.bed });
                        }
                    }
                }
            });
            rows
        });
        let (x, y, z) = (f64::from(pos[0]), f64::from(pos[1]), f64::from(pos[2]));
        let b = Aabb::new(x - 64.0, y - 24.0, z - 64.0, x + 64.0, y + 24.0, z + 64.0);
        view.asked += 1;
        if view.asked == INDEX_AFTER {
            view.index = Some(ClaimIndex::build(rows));
        }
        if let Some(ix) = &view.index {
            return ix.holders(job, pos).any(|i| rows[i].id != me && rows[i].shape.intersects(&b));
        }
        rows.iter().any(|r| (if job { r.job } else { r.bed }) == Some(pos) && r.id != me && r.shape.intersects(&b))
    }

    /// Beds, the bell, the job (plan 1.1). `grown`: K2, the villager just grew up (its trade is the village's most-needed one with a free station).
    fn vox_claim_pass(&mut self, cfg: &Arc<VoxConfig>, e: &EntityBase, ax: &mut AnimalCtx, grown: bool) {
        let mut v: VoxVillager = (**ax.vil.vox.as_ref().expect("VOX")).clone();
        let (ex, ey, ez) = Self::vox_cell_of(e);
        let me = e.id;
        let now = self.time;
        let mut view = ClaimView::new((ex, ey, ez), cfg.beds_search_radius.max(cfg.jobs_search_radius), cfg.jobs_search_vertical.max(16));
        v.bell = self.vox_nearest_bell(ex, ey, ez, 48).or(v.bell.filter(|b| self.vox_block(b[0], b[1], b[2]) < 0));
        // the bed
        if let Some(b) = v.bed {
            let id = self.vox_block(b[0], b[1], b[2]);
            if id >= 0 && !(id == 26 && self.get_block_metadata(b[0], b[1], b[2]) & 8 != 0 && !self.vox_claimed(&mut view, false, b, me)) {
                v.bed = None;
            }
        }
        if v.bed.is_none() {
            for p in self.vox_poi_near(ex, ey, ez, cfg.beds_search_radius, 16, |id| id == 26).into_iter().take(16) {
                let b = [p.x, p.y, p.z];
                if !self.vox_claimed(&mut view, false, b, me) && self.vox_block(p.x, p.y + 1, p.z) == 0 {
                    v.bed = Some(b);
                    break;
                }
            }
        }
        let before = v.prof;
        self.vox_claim_job(cfg, &mut v, (ex, ey, ez), me, now, &mut view, grown);
        if v.prof != before {
            // (a job lost: back to the generic look)
            ax.vil.profession = v.prof.family();
        }
        ax.vil.vox = Some(Arc::new(v));
    }

    #[allow(clippy::too_many_arguments)]
    fn vox_claim_job(&mut self, cfg: &Arc<VoxConfig>, v: &mut VoxVillager, at: (i32, i32, i32), me: u64, now: i64, view: &mut ClaimView, grown: bool) {
        let (ex, ey, ez) = at;
        if v.prof == Prof::Nitwit {
            return;
        }
        let search = |w: &mut World, view: &mut ClaimView, v: &VoxVillager, only: Option<Prof>| -> Option<[i32; 3]> {
            let only_id = only.and_then(|p| p.workstation());
            for p in w.vox_poi_near(ex, ey, ez, cfg.jobs_search_radius, cfg.jobs_search_vertical, |id| {
                match only_id {
                    Some(o) => id == o,
                    None => Prof::for_workstation(id).is_some_and(|pr| (pr != Prof::Guard || cfg.parts.guards) && v.allows(pr)),
                }
            }) {
                let pos = [p.x, p.y, p.z];
                if w.vox_claimed(view, true, pos, me) {
                    continue;
                }
                if p.id == mc_backports::ids::LEDGER && !(w.vox_ledger_in_village(pos) && w.vox_ledger_valid(cfg, pos)) {
                    continue;
                }
                return Some(pos);
            }
            None
        };
        match (v.prof, v.job) {
            (Prof::Unemployed, Some(j)) => {
                let id = self.vox_block(j[0], j[1], j[2]);
                let gone = id >= 0 && !Prof::for_workstation(id as u16).is_some_and(|p| v.allows(p));
                if gone || now - v.claim_time > cfg.jobs_release_seconds as i64 * 20 || self.vox_claimed(view, true, j, me) {
                    v.job = None;
                }
            }
            (Prof::Unemployed, None) => {
                // K2 (children): at grow-up the most-needed trade with a free station, else any free station
                let found = if grown { self.vox_kid_job(cfg, v, at, me, view) } else { search(self, view, v, None) };
                if let Some(pos) = found {
                    v.job = Some(pos);
                    v.claim_time = now;
                }
            }
            (p, Some(j)) => {
                let id = self.vox_block(j[0], j[1], j[2]);
                if id >= 0 && Some(id as u16) != p.workstation() {
                    if v.locked {
                        v.job = search(self, view, v, Some(p));
                    } else {
                        v.prof = Prof::Unemployed;
                        v.job = None;
                    }
                }
            }
            (p, None) => {
                if v.locked {
                    v.job = search(self, view, v, Some(p));
                } else {
                    v.prof = Prof::Unemployed;
                }
            }
        }
    }

    /// K2 (children): the station a villager that just grew up claims: the free stations it may take (nearest first, at most 32) scored by what the village lacks
    /// (`vox_ext::kids::pick_station`).
    fn vox_kid_job(&mut self, cfg: &Arc<VoxConfig>, v: &VoxVillager, at: (i32, i32, i32), me: u64, view: &mut ClaimView) -> Option<[i32; 3]> {
        let gaps = self.vox_kid_gaps(cfg, at);
        let mut cands: Vec<(Prof, [i32; 3])> = Vec::new();
        let found = self.vox_poi_near(at.0, at.1, at.2, cfg.jobs_search_radius, cfg.jobs_search_vertical, |id| {
            Prof::for_workstation(id).is_some_and(|pr| (pr != Prof::Guard || cfg.parts.guards) && v.allows(pr))
        });
        for p in found {
            if cands.len() >= 32 {
                break;
            }
            let Some(pr) = Prof::for_workstation(p.id) else { continue };
            let pos = [p.x, p.y, p.z];
            if self.vox_claimed(view, true, pos, me) {
                continue;
            }
            if p.id == mc_backports::ids::LEDGER && !(self.vox_ledger_in_village(pos) && self.vox_ledger_valid(cfg, pos)) {
                continue;
            }
            cands.push((pr, pos));
        }
        crate::vox_ext::kids::pick_station(&cands, &gaps)
    }

    /// The dawn evaluation of one villager (plan 1.3-1.5, 1.7).
    fn vox_dawn_eval(&mut self, cfg: &Arc<VoxConfig>, e: &EntityBase, l: &mut LivingBase, ax: &mut AnimalCtx, day: i64) {
        let mut v: VoxVillager = (**ax.vil.vox.as_ref().expect("VOX")).clone();
        let prev_eval = v.eval_day;
        v.eval_day = day;
        v.flags &= !(flag::LEVEL_UP_SHOW | flag::LEVEL_DOWN_SHOW);
        if ax.age < 0 {
            // K1 (children, `kids.rs`): the meals it missed and its rate of growth
            if cfg.parts.work {
                self.vox_kid_dawn(cfg, e, &mut v, prev_eval);
            }
            ax.vil.vox = Some(Arc::new(v));
            return;
        }
        let (ex, ey, ez) = Self::vox_cell_of(e);
        let me = e.id;
        let vidx = self.vox_village_at(ex, ey, ez);
        let (vill_center, vill_radius, happiness, mourning, guards_ok) = match vidx.and_then(|i| self.vox.as_ref().map(|w| &w.villages[i])) {
            Some(r) => (r.center, r.radius.max(16), r.happiness, crate::vox_ext::happiness::mourning_factor(&r.mourning, self.time, cfg).min(0.99), r.adults == 0 || r.guards * 12 >= r.adults),
            None => ((ex, ey, ez), 40, 50, 0.0, true),
        };
        let skipped = self.vox.as_ref().is_some_and(|w| w.skipped_night_day == day);
        let flags = v.flags | v.flags_prev;
        let nitwit = v.prof == Prof::Nitwit;
        let mut report = Vec::new();
        let mut met = 0u32;
        // home
        let slept = flags & flag::SLEPT != 0 || (skipped && v.bed.is_some());
        let room = v.bed.map(|b| self.vox_room(cfg, b));
        rep(&mut report, &mut met, Need::HomeBed, slept && v.bed.is_some(), if flags & flag::UNREACH_BED != 0 { hint::COULD_NOT_REACH_BED } else { hint::NO_BED }, 0, 0);
        match room {
            None => {
                na(&mut report, Need::HomeSpace);
                na(&mut report, Need::HomeDecor);
            }
            Some(r) => {
                let space = r.space();
                let (ok_space, h) = match r.state {
                    RoomState::Unknown => (true, hint::NONE),
                    RoomState::NotInRoom => (false, hint::NOT_IN_ROOM),
                    RoomState::Ok => (space >= cfg.needs_home_min_space, hint::HOME_TOO_SMALL),
                };
                rep(&mut report, &mut met, Need::HomeSpace, ok_space, h, space as i32, cfg.needs_home_min_space as i32);
                let cats = r.cats.count_ones() as i32;
                rep(&mut report, &mut met, Need::HomeDecor, r.state == RoomState::Unknown || cats >= cfg.needs_home_decor_min, hint::NOT_ENOUGH_DECOR, cats, cfg.needs_home_decor_min);
            }
        }
        let ration = rules::ration(cfg, nitwit, false);
        let have_food = food::inventory_points(cfg, &v.inventory);
        rep(&mut report, &mut met, Need::Food, flags & flag::ATE != 0, hint::NO_FOOD, have_food, ration);
        // social: the bell at gather time with company, and neighbours' beds
        let near_beds = self
            .vox_villagers_near(ex as f64, ey as f64, ez as f64, cfg.needs_social_beds_radius as f64, 16.0)
            .into_iter()
            .filter(|id| matches!(self.entity_map.get(id), Some(Entity::PathMob(m)) if *id != me && m.vil.vox.as_ref().is_some_and(|o| o.bed.is_some())))
            .count() as i32;
        let social_ok = flags & flag::MET != 0 && near_beds >= cfg.needs_social_beds;
        rep(&mut report, &mut met, Need::Social, social_ok, if flags & flag::MET == 0 { hint::NOT_AT_BELL } else { hint::FEW_BEDS }, near_beds, cfg.needs_social_beds);
        // freedom: the bed, the job site and the bell in one walkable area
        let freedom = match v.bed {
            None => None,
            Some(b) => {
                let mut targets = Vec::new();
                if let Some(j) = v.job {
                    targets.push(j);
                }
                if let Some(bl) = v.bell {
                    targets.push(bl);
                }
                let w = self.vox_walk_dawn(vidx, b, &targets, (vill_center, vill_radius + cfg.graph_margin), 3072, false);
                let all = targets.iter().enumerate().all(|(i, _)| w.reached[i]);
                Some((w.unknown || w.capped || (all && w.cells as i32 >= cfg.needs_freedom_min_cells), hint::NO_WAY_OUT))
            }
        };
        match freedom {
            Some((ok, h)) => rep(&mut report, &mut met, Need::Freedom, ok, h, 0, 0),
            None => na(&mut report, Need::Freedom),
        }
        // the role
        let mut role_pos = None;
        if !nitwit {
            match (v.prof, v.job) {
                (Prof::Unemployed, _) | (_, None) => {
                    rep(&mut report, &mut met, Need::RoleBasic, false, hint::NO_WORKSTATION, 0, 0);
                    rep(&mut report, &mut met, Need::RoleAdvanced, false, hint::NO_WORKSTATION, 0, 0);
                }
                (Prof::Guard, Some(j)) => {
                    role_pos = Some((Prof::Guard, j));
                    let morale = v.guard.as_ref().map_or(cfg.morale_start, |g| g.morale);
                    let walk = self.vox_walk_dawn(vidx, j, &[], (vill_center, vill_radius + cfg.graph_margin), 3072, true);
                    let exit = walk.unknown || walk.capped || walk.far > vill_radius + 2;
                    let billeted = v.guard.as_ref().is_some_and(|g| g.billet.is_some());
                    // (alpha 5: with the watch rota a guard is on duty only some days: the rota is its work)
                    let worked = flags & flag::WORKED != 0 || cfg.parts.work;
                    rep(&mut report, &mut met, Need::GuardMorale, morale >= cfg.role_guard_morale, hint::GUARD_MORALE_LOW, morale, cfg.role_guard_morale);
                    rep(&mut report, &mut met, Need::GuardOutside, exit, hint::NO_WAY_OUT, 0, 0);
                    let basic = morale >= cfg.role_guard_morale && exit;
                    rep(&mut report, &mut met, Need::RoleBasic, basic && worked, if basic { hint::COULD_NOT_REACH_WORKSTATION } else { hint::GUARD_MORALE_LOW }, morale, cfg.role_guard_morale);
                    rep(&mut report, &mut met, Need::RoleAdvanced, basic && morale >= cfg.role_guard_morale_adv && billeted, hint::GUARD_MORALE_LOW, morale, cfg.role_guard_morale_adv);
                }
                (p, Some(j)) => {
                    role_pos = Some((p, j));
                    let claimants = if p == Prof::Librarian { 1 + self.vox_claimants_near(p, j, me) } else { 1 };
                    let mut r = self.vox_role(cfg, p, j, claimants);
                    if p == Prof::Consul {
                        r.basic = self.vox_ledger_valid(cfg, j);
                        r.adv = r.basic;
                    }
                    let worked = flags & flag::WORKED != 0;
                    rep(
                        &mut report,
                        &mut met,
                        Need::RoleBasic,
                        r.unknown || (r.basic && worked),
                        if r.basic { hint::COULD_NOT_REACH_WORKSTATION } else { hint::WORK_AREA_TOO_SMALL },
                        r.have,
                        r.want,
                    );
                    rep(&mut report, &mut met, Need::RoleAdvanced, r.unknown || r.adv, hint::WORK_AREA_TOO_SMALL, r.have, r.want);
                }
            }
        }
        // family (a bonus, never required): a child close by
        let child_near = self
            .vox_villagers_near(ex as f64, ey as f64, ez as f64, 32.0, 16.0)
            .into_iter()
            .any(|id| matches!(self.entity_map.get(&id), Some(Entity::PathMob(m)) if m.age < 0));
        rep(&mut report, &mut met, Need::Family, child_near, hint::NONE, 0, 0);
        // the level
        if cfg.parts.levels && !nitwit && v.prof != Prof::Unemployed {
            let mut st = LevelState { level: v.level, progress: v.progress, bad_days: v.bad_days };
            let cx = Context { happiness, guards_ok: guards_ok || !cfg.parts.guards, mourning };
            // alpha 5 (A5-6): a villager with trades levels by their XP, the building requirement unlocking each level
            let out = if rules::xp_mode(cfg, v.prof) {
                let mut xp = v.xp;
                let o = rules::level_step_xp(cfg, &mut st, &mut xp, met, &cx);
                v.xp = xp;
                o
            } else {
                rules::level_step(cfg, &mut st, met, &cx)
            };
            (v.level, v.progress, v.bad_days) = (st.level, st.progress, st.bad_days);
            if matches!(out, Outcome::LevelUp | Outcome::LevelDown) {
                v.offers.clear();
                v.cycle = -1;
                // (A4-2) the show waits for a player to be near; the chronicle keeps the high levels
                let up = out == Outcome::LevelUp;
                if cfg.events_moments {
                    v.flags |= if up { flag::LEVEL_UP_SHOW } else { flag::LEVEL_DOWN_SHOW };
                }
                let (prof, level) = (v.prof.id(), if up { v.level } else { v.level + 1 });
                self.vox_chron(vidx, |d| crate::vox_ext::chronicle::level_row(d, up, prof, level));
                // VOX-MOMENTS hook 6: the top level is the village's moment at the next gather
                if up {
                    self.vox_moments_mastered(vidx, e.uuid, st.level);
                }
            }
            if v.level >= 2 {
                v.locked = true;
            }
            // the warning of the plan (UI: "2 days left before losing ...")
            if out == Outcome::Bad {
                if let Some(r) = report.iter_mut().find(|r| r.state == NeedState::Unmet && rules::required_mask(v.level) & rules::bit(r.need) != 0) {
                    r.state = NeedState::Warn;
                    r.hint = if r.hint == hint::NONE { hint::LEVEL_WARNING } else { r.hint };
                }
            }
        }
        // the bi-daily cycle (plan 1.7): a villager that reached its job in the closing cycle gets new offers (WP-A rolls them from `cycle`)
        if cfg.parts.economy {
            let c = crate::vox_ext::trades::cycle_of(self.time / 24000, cfg); // the clock of `vox_reroll_offers` (world time, never moved by sleeping or `/time set`)
            if v.cycle != c && (flags & flag::WORKED != 0 || v.cycle < 0) {
                v.offers.clear();
                v.cycle = c;
                // WP-A's roll call: new offers for the cycle, seeded by world seed, UUID and cycle; stock by happiness and mourning
                if crate::vox_ext::prof::trades(v.prof) {
                    self.vox_reroll_offers(me, e.uuid, ax.vil.village, &mut v);
                    self.vox_reroll_show(e, l);
                }
            }
        }
        // moving house, the pens, clothing (round 17; alpha 2: E3 and E4 fill the slots), then the guard's morale, ranks and gear (E1, E2)
        let dv = super::DawnV { cfg, id: me, at: (ex, ey, ez), village: vidx, day, report: &report, role: role_pos, free_night: skipped || self.difficulty == 0 };
        if !nitwit {
            self.vox_moving_dawn(&dv, &mut v);
            self.vox_pens_dawn(&dv, l, &v);
        }
        if cfg.parts.village_life {
            self.vox_clothing_dawn(&dv, l, &v);
        }
        if v.prof == Prof::Guard {
            self.vox_guard_dawn(&dv, &mut v);
            self.vox_gear_dawn(&dv, l, &mut v);
            if v.flags_prev & flag::ATE != 0 || flags & flag::ATE != 0 {
                l.health = l.max_health;
            }
        }
        self.vox_unreach_clear(e.id);
        v.need_bits = met as i32;
        v.report = report;
        v.flags_prev = v.flags & (flag::SLEPT | flag::MET | flag::ATE | flag::WORKED);
        v.flags &= !(flag::SLEPT | flag::MET | flag::ATE | flag::WORKED | flag::SLAUGHTERED | flag::WOKEN | flag::UNREACH_BED | flag::UNREACH_JOB | flag::UNREACH_BELL | flag::FED | flag::DELIVERED);
        // H2: today's delivery walks start from none
        v.walks = 0;
        ax.vil.vox = Some(Arc::new(v));
    }

    /// Other villagers of the profession whose workstation is within the librarian's box (they share the shelves).
    pub(in crate::world) fn vox_claimants_near(&self, p: Prof, job: [i32; 3], me: u64) -> i32 {
        self.vox_villagers_near(job[0] as f64, job[1] as f64, job[2] as f64, 24.0, 8.0)
            .into_iter()
            .filter(|id| {
                matches!(self.entity_map.get(id), Some(Entity::PathMob(m)) if *id != me && m.vil.vox.as_ref().is_some_and(|o| {
                    o.prof == p && o.job.is_some_and(|j| (j[0] - job[0]).abs() <= 10 && (j[2] - job[2]).abs() <= 10 && (j[1] - job[1]).abs() <= 4)
                }))
            })
            .count() as i32
    }
}
