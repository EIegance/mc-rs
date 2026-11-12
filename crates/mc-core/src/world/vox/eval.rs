//! VOX villager tick (plan 1.1, 1.3-1.5, 1.7): the claims of beds and workstations every 100 ticks, the dawn evaluation (one per villager, spread over the
//! first 100 ticks after dawn by its id, only for villagers that are loaded at dawn: an unloaded village does not age), moving house, and the pens.

use super::rules::{self, hint, Context, LevelState, Outcome};
use super::scan::RoomState;
use super::schedule::vox_mut;
use super::*;
use crate::vox_ext::types::flag;
use std::sync::Arc;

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
            // (a villager that never traded has no family limit: summoned and spawn-egg villagers take any job)
            ax.vil.vox = Some(crate::world::vox::share(VoxVillager::fresh(if ax.vil.offers.is_some() { ax.vil.profession } else { -1 })));
        }
        if ax.vil.vox.as_ref().is_some_and(|v| v.prof == Prof::Guard) {
            if let Some(n) = self.vox.as_mut().and_then(|w| w.kills.remove(&e.id)) {
                let v = vox_mut(ax);
                if let Some(g) = v.guard.as_mut() {
                    g.morale = (g.morale + n * cfg.morale_kill).min(100);
                }
            }
        }
        let time = self.time;
        if ax.age >= 0 && (time + e.id as i64) % cfg.jobs_claim_interval.max(1) as i64 == 0 {
            self.vox_claim_pass(&cfg, e, ax);
        }
        let day = self.day_time / 24000;
        let tod = self.day_time % 24000;
        let eval_day = ax.vil.vox.as_ref().map_or(0, |v| v.eval_day);
        // (`!=`, not `<`: `/time set` moves `day_time` back, and the villager must not wait for the clock to catch up)
        if eval_day != day {
            if tod < 3000 {
                if tod >= 40 + (e.id % 100) as i64 {
                    self.vox_dawn_eval(&cfg, e, l, ax, day);
                }
            } else {
                vox_mut(ax).eval_day = day;
            }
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

    /// Beds, the bell, the job (plan 1.1).
    fn vox_claim_pass(&mut self, cfg: &Arc<VoxConfig>, e: &EntityBase, ax: &mut AnimalCtx) {
        let mut v: VoxVillager = (**ax.vil.vox.as_ref().expect("VOX")).clone();
        let (ex, ey, ez) = Self::vox_cell_of(e);
        let me = e.id;
        let now = self.time;
        v.bell = self.vox_nearest_bell(ex, ey, ez, 48).or(v.bell.filter(|b| self.vox_block(b[0], b[1], b[2]) < 0));
        // the bed
        if let Some(b) = v.bed {
            let id = self.vox_block(b[0], b[1], b[2]);
            if id >= 0 && !(id == 26 && self.get_block_metadata(b[0], b[1], b[2]) & 8 != 0 && !self.vox_claimed_by_other(false, b, me)) {
                v.bed = None;
            }
        }
        if v.bed.is_none() {
            for p in self.vox_poi_near(ex, ey, ez, cfg.beds_search_radius, 16, |id| id == 26).into_iter().take(16) {
                let b = [p.x, p.y, p.z];
                if !self.vox_claimed_by_other(false, b, me) && self.vox_block(p.x, p.y + 1, p.z) == 0 {
                    v.bed = Some(b);
                    break;
                }
            }
        }
        self.vox_claim_job(cfg, &mut v, (ex, ey, ez), me, now);
        ax.vil.vox = Some(Arc::new(v));
    }

    fn vox_claim_job(&mut self, cfg: &Arc<VoxConfig>, v: &mut VoxVillager, at: (i32, i32, i32), me: u64, now: i64) {
        let (ex, ey, ez) = at;
        if v.prof == Prof::Nitwit {
            return;
        }
        let search = |w: &mut World, v: &VoxVillager, only: Option<Prof>| -> Option<[i32; 3]> {
            let only_id = only.and_then(|p| p.workstation());
            for p in w.vox_poi_near(ex, ey, ez, cfg.jobs_search_radius, cfg.jobs_search_vertical, |id| {
                match only_id {
                    Some(o) => id == o,
                    None => Prof::for_workstation(id).is_some_and(|pr| (pr != Prof::Guard || cfg.parts.guards) && v.allows(pr)),
                }
            }) {
                let pos = [p.x, p.y, p.z];
                if w.vox_claimed_by_other(true, pos, me) {
                    continue;
                }
                if p.id == mc_backports::ids::LEDGER && !w.vox_ledger_valid(cfg, pos) {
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
                if gone || now - v.claim_time > cfg.jobs_release_seconds as i64 * 20 || self.vox_claimed_by_other(true, j, me) {
                    v.job = None;
                }
            }
            (Prof::Unemployed, None) => {
                if let Some(pos) = search(self, v, None) {
                    v.job = Some(pos);
                    v.claim_time = now;
                }
            }
            (p, Some(j)) => {
                let id = self.vox_block(j[0], j[1], j[2]);
                if id >= 0 && Some(id as u16) != p.workstation() {
                    if v.locked {
                        v.job = search(self, v, Some(p));
                    } else {
                        v.prof = Prof::Unemployed;
                        v.job = None;
                    }
                }
            }
            (p, None) => {
                if v.locked {
                    v.job = search(self, v, Some(p));
                } else {
                    v.prof = Prof::Unemployed;
                }
            }
        }
    }

    /// The dawn evaluation of one villager (plan 1.3-1.5, 1.7).
    fn vox_dawn_eval(&mut self, cfg: &Arc<VoxConfig>, e: &EntityBase, l: &mut LivingBase, ax: &mut AnimalCtx, day: i64) {
        let mut v: VoxVillager = (**ax.vil.vox.as_ref().expect("VOX")).clone();
        v.eval_day = day;
        if ax.age < 0 {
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
        rep(&mut report, &mut met, Need::HomeBed, slept && v.bed.is_some(), hint::NO_BED, 0, 0);
        match room {
            None => {
                rep(&mut report, &mut met, Need::HomeSpace, false, hint::NO_BED, 0, 0);
                rep(&mut report, &mut met, Need::HomeDecor, false, hint::NO_BED, 0, 0);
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
            None => (false, hint::NO_BED),
            Some(b) => {
                let mut targets = Vec::new();
                if let Some(j) = v.job {
                    targets.push(j);
                }
                if let Some(bl) = v.bell {
                    targets.push(bl);
                }
                let w = self.vox_walk(b, &targets, (vill_center, vill_radius + cfg.graph_margin), 3072);
                let all = targets.iter().enumerate().all(|(i, _)| w.reached[i]);
                (w.unknown || w.capped || (all && w.cells as i32 >= cfg.needs_freedom_min_cells), hint::NO_WAY_OUT)
            }
        };
        rep(&mut report, &mut met, Need::Freedom, freedom.0, freedom.1, 0, 0);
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
                    let walk = self.vox_walk(j, &[], (vill_center, vill_radius + cfg.graph_margin), 3072);
                    let exit = walk.unknown || walk.capped || walk.far > vill_radius + 2;
                    let chest = self.vox_tally(cfg, j).s.chest >= 1;
                    let worked = v.flags & flag::WORKED != 0;
                    rep(&mut report, &mut met, Need::GuardMorale, morale >= cfg.role_guard_morale, hint::GUARD_MORALE_LOW, morale, cfg.role_guard_morale);
                    rep(&mut report, &mut met, Need::GuardOutside, exit, hint::NO_WAY_OUT, 0, 0);
                    let basic = morale >= cfg.role_guard_morale && exit;
                    rep(&mut report, &mut met, Need::RoleBasic, basic && worked, if basic { hint::COULD_NOT_REACH_WORKSTATION } else { hint::GUARD_MORALE_LOW }, morale, cfg.role_guard_morale);
                    rep(&mut report, &mut met, Need::RoleAdvanced, basic && morale >= cfg.role_guard_morale_adv && chest, hint::GUARD_MORALE_LOW, morale, cfg.role_guard_morale_adv);
                }
                (p, Some(j)) => {
                    role_pos = Some((p, j));
                    let claimants = if p == Prof::Librarian { 1 + self.vox_claimants_near(p, j, me) } else { 1 };
                    let mut r = self.vox_role(cfg, p, j, claimants);
                    if p == Prof::Consul {
                        r.basic = self.vox_ledger_valid(cfg, j);
                        r.adv = r.basic;
                    }
                    let worked = v.flags & flag::WORKED != 0;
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
            let out = rules::level_step(cfg, &mut st, met, &cx);
            (v.level, v.progress, v.bad_days) = (st.level, st.progress, st.bad_days);
            if matches!(out, Outcome::LevelUp | Outcome::LevelDown) {
                v.offers.clear();
                v.cycle = -1;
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
            if v.cycle != c && (v.flags & flag::WORKED != 0 || v.cycle < 0) {
                v.offers.clear();
                v.cycle = c;
                v.flags &= !flag::WORKED;
                // WP-A's roll call: new offers for the cycle, seeded by world seed, UUID and cycle; stock by happiness and mourning
                if crate::vox_ext::prof::trades(v.prof) {
                    self.vox_reroll_offers(me, e.uuid, ax.vil.village, &mut v);
                }
            }
        }
        // moving house (round 17)
        if !nitwit {
            let home_bad = report.iter().any(|r| matches!(r.need, Need::HomeSpace | Need::HomeDecor) && r.state != NeedState::Met);
            if home_bad {
                self.vox_better_bed(cfg, &mut v, (ex, ey, ez), me);
            }
            if let Some((p, j)) = role_pos {
                if report.iter().any(|r| r.need == Need::RoleBasic && r.state != NeedState::Met && r.hint == hint::WORK_AREA_TOO_SMALL) {
                    self.vox_better_job(cfg, &mut v, p, j, (ex, ey, ez), me);
                }
                self.vox_pen_tick(cfg, l, p, j, &report);
            }
        }
        // guards (WP-C2): morale falls at each dawn unless the night was slept through or nothing spawns; stats and gear follow level and village
        if v.prof == Prof::Guard {
            let free = skipped || self.difficulty == 0;
            let mut g = v.guard.clone().unwrap_or_else(|| super::guards::new_guard(cfg));
            g.morale = super::guards::dawn_morale(cfg, g.morale, free);
            v.guard = Some(g);
            let barracks = v.job.is_some_and(|j| self.vox_barracks(j));
            let (at, wt) = self.vox_guard_stats(cfg, l, &v, vidx, barracks);
            if let Some(g) = v.guard.as_mut() {
                (g.armour_tier, g.weapon_tier) = (at, wt);
            }
            if v.flags_prev & flag::ATE != 0 || flags & flag::ATE != 0 {
                l.health = l.max_health;
            }
        }
        v.need_bits = met as i32;
        v.report = report;
        v.flags_prev = v.flags & (flag::SLEPT | flag::MET | flag::ATE);
        v.flags &= !(flag::SLEPT | flag::MET | flag::ATE);
        ax.vil.vox = Some(Arc::new(v));
    }

    /// Other villagers of the profession whose workstation is within the librarian's box (they share the shelves).
    fn vox_claimants_near(&self, p: Prof, job: [i32; 3], me: u64) -> i32 {
        self.vox_villagers_near(job[0] as f64, job[1] as f64, job[2] as f64, 24.0, 8.0)
            .into_iter()
            .filter(|id| {
                matches!(self.entity_map.get(id), Some(Entity::PathMob(m)) if *id != me && m.vil.vox.as_ref().is_some_and(|o| {
                    o.prof == p && o.job.is_some_and(|j| (j[0] - job[0]).abs() <= 10 && (j[2] - job[2]).abs() <= 10 && (j[1] - job[1]).abs() <= 4)
                }))
            })
            .count() as i32
    }

    /// Moves a villager whose home is too small or bare into a free bed whose room is good (round 17).
    fn vox_better_bed(&mut self, cfg: &Arc<VoxConfig>, v: &mut VoxVillager, at: (i32, i32, i32), me: u64) {
        let beds = self.vox_poi_near(at.0, at.1, at.2, cfg.beds_search_radius, 16, |id| id == 26);
        let mut tried = 0;
        for p in beds {
            let b = [p.x, p.y, p.z];
            if v.bed == Some(b) || self.vox_claimed_by_other(false, b, me) || self.vox_block(p.x, p.y + 1, p.z) != 0 {
                continue;
            }
            tried += 1;
            if tried > 2 {
                break;
            }
            let r = self.vox_room(cfg, b);
            if r.state == RoomState::Ok && r.space() >= cfg.needs_home_min_space && r.cats.count_ones() as i32 >= cfg.needs_home_decor_min {
                v.bed = Some(b);
                return;
            }
        }
    }

    /// Moves a villager whose work area is too small to a free workstation of its kind whose area is good.
    fn vox_better_job(&mut self, cfg: &Arc<VoxConfig>, v: &mut VoxVillager, p: Prof, job: [i32; 3], at: (i32, i32, i32), me: u64) {
        let Some(ws) = p.workstation() else { return };
        let cands = self.vox_poi_near(at.0, at.1, at.2, cfg.jobs_search_radius, cfg.jobs_search_vertical, |id| id == ws);
        let mut tried = 0;
        for c in cands {
            let pos = [c.x, c.y, c.z];
            if pos == job || self.vox_claimed_by_other(true, pos, me) {
                continue;
            }
            tried += 1;
            if tried > 2 {
                break;
            }
            let r = self.vox_role(cfg, p, pos, 1);
            if r.basic {
                v.job = Some(pos);
                v.flags &= !flag::WORKED;
                return;
            }
        }
    }

    /// Pens (round 17): once a pair is in the work area the villager keeps it stocked; a butcher thins an over-full pen and keeps the meat.
    fn vox_pen_tick(&mut self, cfg: &Arc<VoxConfig>, l: &mut LivingBase, p: Prof, job: [i32; 3], report: &[NeedReport]) {
        if !report.iter().any(|r| r.need == Need::RoleBasic && r.state == NeedState::Met) {
            return;
        }
        let (kinds, cap): (&[MobKind], i32) = match p {
            Prof::Shepherd => (&[MobKind::Sheep], cfg.role_shepherd_sheep_adv + 2),
            Prof::Fletcher => (&[MobKind::Chicken], cfg.role_fletcher_chickens_adv + 2),
            Prof::Butcher => (&[MobKind::Cow, MobKind::Pig, MobKind::Chicken, MobKind::Sheep], cfg.role_butcher_animals_adv + 2),
            Prof::Leatherworker => (&[MobKind::Cow], cfg.role_leatherworker_animals_adv + 2),
            _ => return,
        };
        let (rh, rv) = (cfg.role_animal_radius as f64, cfg.role_animal_vertical as f64);
        let b = Aabb::new(job[0] as f64 - rh, job[1] as f64 - rv, job[2] as f64 - rh, job[0] as f64 + rh, job[1] as f64 + rv, job[2] as f64 + rh);
        let mut by_kind: Vec<(MobKind, Vec<u64>)> = Vec::new();
        for k in kinds {
            let ids = self.entities_in_box_of_by(None, &b, section_class::MOB, |e| matches!(e, Entity::PathMob(m) if m.kind == *k && !m.living.baby && m.age == 0));
            by_kind.push((*k, ids));
        }
        let total: i32 = by_kind.iter().map(|(_, v)| v.len() as i32).sum();
        // a pair of a kind in the pen and room for more: one baby of the kind with the fewest
        if total < cap {
            if let Some((k, ids)) = by_kind.iter().filter(|(_, v)| v.len() >= 2).min_by_key(|(_, v)| v.len()) {
                let Some(Entity::PathMob(parent)) = self.entity_map.get(&ids[0]) else { return };
                let (x, y, z) = (parent.base.x, parent.base.y, parent.base.z);
                self.vox_spawn_animal_baby(*k, x, y, z);
                return;
            }
        }
        if p == Prof::Butcher && total >= cap {
            // the biggest group of a meat animal gives one; the pair stays
            if let Some((k, ids)) = by_kind.iter().filter(|(k, v)| v.len() >= 3 && *k != MobKind::Sheep).max_by_key(|(_, v)| v.len()) {
                let victim = ids[(l.random.next_int_bounded(ids.len() as i32)) as usize];
                if let Some(Entity::PathMob(m)) = self.entity_map.get_mut(&victim) {
                    m.base.removed = true;
                }
                let (item, n) = match k {
                    MobKind::Cow => (364, 2),
                    MobKind::Pig => (320, 2),
                    _ => (366, 1),
                };
                self.vox_butcher_meat(job, ItemStack::new(item, n, 0));
            }
        }
    }

    /// Hands the meat to the butcher that works at `job` (its inventory; it carries it to the bell chest).
    fn vox_butcher_meat(&mut self, job: [i32; 3], stack: ItemStack) {
        let cfg = match self.vox.as_ref() {
            Some(v) => v.cfg.clone(),
            None => return,
        };
        for id in self.vox_villagers_near(job[0] as f64, job[1] as f64, job[2] as f64, 16.0, 8.0) {
            let Some(Entity::PathMob(m)) = self.entity_map.get_mut(&id) else { continue };
            let Some(arc) = m.vil.vox.as_mut() else { continue };
            if arc.job == Some(job) && arc.prof == Prof::Butcher {
                schedule::add_item(&cfg, &mut Arc::make_mut(arc).inventory, stack);
                return;
            }
        }
    }

    /// A baby animal of a kind (the pen's new stock).
    fn vox_spawn_animal_baby(&mut self, kind: MobKind, x: f64, y: f64, z: f64) {
        let mut a = self.new_animal(kind, x, y, z);
        Self::mob_initialize(&mut a);
        {
            let crate::entity::PathMob { base, living, age, kind, .. } = &mut a;
            let k = *kind;
            self.set_breeding_age(base, living, k, age, -24000);
        }
        Self::set_position_and_angles(&mut a.base, &mut a.living, x, y, z, 0.0, 0.0);
        self.add_entity_id(Entity::PathMob(a));
    }
}
