//! VOX village records (plan 2.2, 1.6, 1.11, 6): matching a vanilla village to its `VoxVillage`, the daily happiness pass, mourning, the zombie villager
//! that keeps its `Vox` and gets it back (a level lower) when cured, the Ledger, and the save of `mcrs_villages.dat`.

use super::nbt as vnbt;
use super::rules;
use crate::vox_ext::happiness::{self as happy, HappyInput};
use super::*;
use crate::chunk::BlockPos;
use crate::entity::PathMob;
use std::sync::Arc;

/// (VOXA-1 F1) The record with the smallest `Some(d2)` (ties go to the lower index): two villages never share a record while each has its own.
pub(in crate::world) fn nearest_record(villages: &[VoxVillage], dist2: impl Fn(&VoxVillage) -> Option<i64>) -> Option<usize> {
    villages.iter().enumerate().filter_map(|(i, v)| dist2(v).map(|d| (d, i))).min().map(|(_, i)| i)
}

impl World {
    /// The VOX record with the smallest `Some(d2)` of `dist2` (ties to the lower index): the one lookup of all the village matches.
    pub(in crate::world) fn vox_record_nearest(&self, dist2: impl Fn(&VoxVillage) -> Option<i64>) -> Option<usize> {
        nearest_record(&self.vox.as_ref()?.villages, dist2)
    }

    /// The VOX record of the village at a point: the nearest vanilla village within 32 blocks, matched to a stored centre within radius + 16 (else a new
    /// record). None when there is no village or VOX is off.
    pub(in crate::world) fn vox_village_at(&mut self, x: i32, y: i32, z: i32) -> Option<usize> {
        self.vox.as_ref()?;
        let a = self.villages.nearest_village(x, y, z, 32)?;
        let (c, r) = (self.villages.arena[a].center, self.villages.arena[a].radius);
        let vox = self.vox.as_mut()?;
        let lim = (r + 16) as i64 * (r + 16) as i64;
        let d2 = |p: (i32, i32, i32)| -> i64 { (p.0 - c.0) as i64 * (p.0 - c.0) as i64 + (p.1 - c.1) as i64 * (p.1 - c.1) as i64 + (p.2 - c.2) as i64 * (p.2 - c.2) as i64 };
        let idx = match nearest_record(&vox.villages, |v| Some(d2(v.center)).filter(|d| *d <= lim)) {
            Some(i) => i,
            None => {
                let id = vox.villages.iter().map(|v| v.id).max().map_or(1, |m| m + 1);
                vox.villages.push(VoxVillage { id, happiness: 50, last_day: -1, last_cycle: -1, center: c, radius: r, ..Default::default() });
                vox.villages.len() - 1
            }
        };
        let rec = &mut vox.villages[idx];
        rec.center = c;
        rec.radius = r;
        Some(idx)
    }

    /// A Consul finalized its job at a Ledger: the village records it (plan section 6).
    pub(in crate::world) fn vox_set_ledger(&mut self, at: (i32, i32, i32), pos: BlockPos) {
        if let Some(i) = self.vox_village_at(at.0, at.1, at.2) {
            if let Some(v) = self.vox.as_mut() {
                v.villages[i].ledger = Some(pos);
            }
        }
    }

    /// The per-tick VOX work of the world: the time-jump watch, the dusk hooks (muster, march-out) of the patrol groups, and every 100 ticks the village pass.
    pub(in crate::world) fn vox_tick(&mut self) {
        self.vox_gates_close();
        // VOX-CLERIC-SUMMON: the minions' targets and their end (every 10th tick)
        self.vox_minions_tick();
        // VOX-GUARD-DEFEND-2 hook 1: the creepers and the infested houses of the villages (every 10th tick)
        self.vox_menace_tick();
        // VOX-DOOR-WARDEN hook: the doors of the houses with children while an alarm rings; VOX-RALLY hook: the joins, the victory poses (every 10th tick each)
        self.vox_warden_tick();
        self.vox_rally_tick();
        // (VOX-GUARD-FIGHT-3: the creeper alert of vox-guard-tactics is gone: it sent every guard to a creeper only the bow guards may fight, review R4)
        self.vox_vantage_linger_alert();
        // VOX-THREATS hook 2: the threats' 20-tick step (live strikes, awareness, off-screen results, credited repairs)
        if self.time % 20 == 0 {
            self.vox_threat_tick();
            // VOX-MOMENTS hook 1: the rain mark and the start of a due moment
            self.vox_moments_tick();
        }
        let dt = self.day_time;
        let now = self.time;
        let Some(vox) = self.vox.as_mut() else { return };
        let prev = vox.last_day_time;
        vox.last_day_time = dt;
        // sleeping through the night (or /time set): the clock jumps from the evening to the morning
        if dt - prev > 1000 && dt % 24000 < 3000 && prev % 24000 >= 12000 || (dt / 24000 > prev / 24000 && dt - prev > 1000 && dt % 24000 < 3000) {
            vox.skipped_night_day = dt / 24000;
            // (audit 1115 #11: the night is over, also where no dawn slot runs and where the clock did not pass `guard.patrol-end`)
            vox.rt.clear_covered();
        }
        // (A3-3) the villages' dawn walks are only read by the dawn queue: they go when the dawn window is over
        if dt % 24000 >= 3000 && !(vox.rt.dawn.walks.is_empty() && vox.rt.dawn.builds.is_empty()) {
            vox.rt.dawn.walks.clear();
            vox.rt.dawn.builds.clear();
        }
        let (cfg, villages, next_pass) = (vox.cfg.clone(), vox.villages.len(), vox.next_pass);
        // alpha 2 (E1): the muster and the march-out, once per village each time the clock passes the time of day (a time jump passes none)
        if cfg.parts.patrols_on() && villages > 0 && dt > prev && dt - prev <= 1000 {
            let (a, b) = (prev % 24000, dt % 24000);
            let crossed = |t: i32| b >= a && a < t as i64 && b >= t as i64;
            if crossed(cfg.patrol_muster_start) {
                self.vox_patrols_muster_all(&cfg);
            }
            if crossed(cfg.guard_patrol_end) {
                if let Some(vox) = self.vox.as_mut() {
                    vox.rt.clear_covered();
                }
            }
            if crossed(cfg.guard_patrol_start) {
                self.vox_patrols_dusk_all(&cfg);
            }
        }
        if now < next_pass {
            return;
        }
        if let Some(vox) = self.vox.as_mut() {
            vox.next_pass = now + 100;
        }
        self.vox_village_pass();
    }

    /// The per-village dawn slots of the packages (alpha 2), after the happiness of the village was computed: barracks (guards), the bell chest and the tier
    /// (village life), the patrol groups, the events, the hostile village. Each runs only with its switch.
    fn vox_village_dawn_slots(&mut self, cfg: &Arc<VoxConfig>, vi: usize, day: i64) {
        let p = cfg.parts;
        if p.guards {
            self.vox_barracks_dawn(cfg, vi, day);
        }
        if p.village_life {
            self.vox_larder_dawn(cfg, vi, day);
            self.vox_tiers_dawn(cfg, vi, day);
        }
        if p.patrols_on() {
            self.vox_patrols_dawn(cfg, vi, day);
        }
        if p.village_life {
            self.vox_events_dawn(cfg, vi, day);
            // VOX-MOMENTS hook 2: what became due overnight (reads the aftermath before the threat dawn ends it)
            self.vox_moments_dawn(cfg, vi, day);
            // VOX-THREATS hook: the threat director and the damage ledger's day
            self.vox_threat_dawn(cfg, vi, day);
        }
        if p.hostile {
            self.vox_hostile_dawn(cfg, vi, day);
        }
        // (alpha 5: the meeting area and the field lists)
        if p.work {
            self.vox_plaza_dawn(cfg, vi, day);
            self.vox_fields_dawn(cfg, vi, day);
        }
    }

    /// Once a day, at dawn: happiness of every village from its villagers' last reports (plan 1.6), the village slots (barracks, billets, forge caps...) and
    /// the daily clean-up of the runtime caches. A3-3 (L4): it runs before the villagers' own dawn (they wait for it, `vox_dawn_turn`), so the billets, the
    /// forge caps and the happiness a guard's gear and a villager's level read are today's, not yesterday's.
    fn vox_village_pass(&mut self) {
        let day = self.day_time / 24000;
        let tod = self.day_time % 24000;
        let Some(cfg) = self.vox.as_ref().map(|v| v.cfg.clone()) else { return };
        // (alpha 5 audit: outside the dawn window, or when the day's pass ran before a save, a world that has just loaded still rebuilds the runtime fields once:
        // the guard watch, the porters and the production loss are not saved)
        let due = (40..3000).contains(&tod) && self.vox.as_ref().is_some_and(|v| v.last_pass_day != day);
        if !due && self.vox.as_ref().is_none_or(|v| v.rt_synced) {
            return;
        }
        let rt_only = !due;
        self.vox_ledgers_check();
        struct Row {
            pos: (i32, i32, i32),
            child: bool,
            prof: Prof,
            level: i32,
            bits: u32,
            bell: bool,
            nid: i32,
            uuid: (i64, i64),
            morale: i32,
            /// It has had a dawn evaluation (a villager that has not, has no needs to count yet).
            judged: bool,
        }
        let mut rows = Vec::new();
        for e in self.entity_map.values() {
            if let Entity::PathMob(m) = e {
                if m.kind == MobKind::Villager {
                    if let Some(v) = m.vil.vox.as_deref() {
                        rows.push(Row {
                            pos: (floor_d(m.base.x), floor_d(m.base.y), floor_d(m.base.z)),
                            child: m.age < 0,
                            prof: v.prof,
                            level: v.level,
                            bits: v.need_bits as u32,
                            bell: v.bell.is_some(),
                            nid: m.base.network_id,
                            uuid: m.base.uuid,
                            morale: v.guard.as_ref().map_or(0, |g| g.morale),
                            judged: !v.report.is_empty() || v.need_bits != 0,
                        });
                    }
                }
            }
        }
        #[derive(Default, Clone)]
        struct Acc {
            adults: i32,
            guards: i32,
            ratio_sum: f64,
            ratio_n: i32,
            decor: i32,
            families: i32,
            bell: bool,
            nitwits: i32,
            armour: i32,
            weapon: i32,
            morale_sum: i32,
            leather: i32,
            profs: u32,
            watch: Vec<u64>,
            /// A5-3: the unemployed adults (porter candidates), and the judged adults with the Food need unmet.
            idle: Vec<u64>,
            judged: i32,
            unfed: i32,
        }
        let mut accs: Vec<(usize, Acc)> = Vec::new();
        for r in &rows {
            let Some(i) = self.vox_village_at(r.pos.0, r.pos.1, r.pos.2) else { continue };
            let k = match accs.iter().position(|(j, _)| *j == i) {
                Some(k) => k,
                None => {
                    accs.push((i, Acc::default()));
                    accs.len() - 1
                }
            };
            let a = &mut accs[k].1;
            if r.child {
                continue;
            }
            a.adults += 1;
            a.bell |= r.bell;
            if r.prof == Prof::Armorer {
                a.armour = a.armour.max(r.level);
            }
            if r.prof == Prof::Weaponsmith {
                a.weapon = a.weapon.max(r.level);
            }
            if r.prof == Prof::Leatherworker {
                a.leather = a.leather.max(r.level);
            }
            if !matches!(r.prof, Prof::Unemployed | Prof::Nitwit | Prof::Bandit) {
                a.profs |= 1 << r.prof.id();
            }
            if crate::vox_ext::work::is_porter(r.prof) {
                a.idle.push(crate::vox_ext::beats::uuid_hash(r.uuid));
            }
            match r.prof {
                Prof::Guard => {
                    a.guards += 1;
                    a.morale_sum += r.morale;
                    a.watch.push(crate::vox_ext::beats::uuid_hash(r.uuid));
                }

                Prof::Nitwit => a.nitwits += 1,
                _ if r.judged => {
                    a.judged += 1;
                    if r.bits & rules::bit(Need::Food) == 0 {
                        a.unfed += 1;
                    }
                    let mask = rules::required_mask((r.level + 1).min(5));
                    a.ratio_sum += (r.bits & mask).count_ones() as f64 / mask.count_ones().max(1) as f64;
                    a.ratio_n += 1;
                }
                _ => {}
            }
            if r.bits & rules::bit(Need::HomeDecor) != 0 {
                a.decor += 1;
            }
            if r.bits & rules::bit(Need::Family) != 0 {
                a.families += 1;
            }
        }
        // (VOXA-1 F2) a loaded village that no villager row maps to is empty: its census is zero, so the threat director rolls no siege or wolf pack for it. An unloaded
        // record stays frozen; happiness, tier and chronicle stay.
        if !rt_only {
            let n = self.vox.as_ref().map_or(0, |v| v.villages.len());
            for i in (0..n).filter(|i| !accs.iter().any(|(j, _)| j == i)) {
                if !self.vox_threat_loaded(i) {
                    continue;
                }
                if let Some(rec) = self.vox.as_mut().and_then(|v| v.villages.get_mut(i)) {
                    rec.adults = 0;
                    rec.guards = 0;
                    rec.guard_morale = 0;
                    rec.guard_watch.clear();
                    rec.porters.clear();
                }
            }
        }
        let now = self.time;
        let mut touched = Vec::new();
        for (i, mut a) in accs {
            // (alpha 5 audit: the runtime fields no history reads are rebuilt on every pass, also after a mid-day load whose same-day skip follows: the guard watch list,
            // the porters and the production loss are not saved)
            {
                let rec = &mut self.vox.as_mut().expect("VOX").villages[i];
                rec.guard_watch = a.watch.clone();
                rec.guard_watch.sort_unstable();
                if cfg.parts.work {
                    a.idle.sort_unstable();
                    a.idle.truncate(cfg.porter_max_per_village.max(0) as usize);
                    rec.porters = a.idle.clone();
                    rec.unfed_pct = if a.judged > 0 { (a.unfed * 100 / a.judged) as u8 } else { 0 };
                    rec.prod_loss = super::stores::village_loss(&cfg, a.profs, a.guards, a.judged, a.unfed) as u8;
                }
                rec.smith_armour = a.armour;
                rec.smith_weapon = a.weapon;
            }
            // (audit 1115 #3: the pass of this day already ran for this village before a save and reload: `last_pass_day` is runtime only)
            if rt_only || self.vox.as_ref().is_some_and(|v| v.villages[i].last_day == day) {
                continue;
            }
            let (golems, attacks) = {
                let rec = &self.vox.as_ref().expect("VOX").villages[i];
                let arena = self.villages.nearest_village(rec.center.0, rec.center.1, rec.center.2, 0);
                (arena.map_or(0, |v| self.villages.arena[v].golems), arena.map_or(0, |v| self.villages.arena[v].attackers.len() as i32))
            };
            let rec = &mut self.vox.as_mut().expect("VOX").villages[i];
            // the one happiness formula (`vox_ext::happiness`, alpha 2 unified WP-A's and WP-C's)
            let input = HappyInput {
                needs_avg: if a.ratio_n > 0 { a.ratio_sum / a.ratio_n as f64 } else { 0.5 },
                adults: a.adults,
                guards: a.guards,
                guard_morale_avg: if a.guards > 0 { a.morale_sum / a.guards } else { 50 },
                has_golem: golems > 0,
                attacks,
                mournings: happy::mourning_count(&rec.mourning, now),
                bell_reachable: a.bell,
                well_decorated_share: if a.adults > 0 { a.decor as f64 / a.adults as f64 } else { 0.0 },
                jukebox_played: false,
                garden_flowers: 0,
                families: a.families,
                nitwits_at_bell: a.nitwits,
                patrol_coverage: f64::from(rec.coverage) / 100.0,
                clothing_level: a.leather,
                feast: rec.feast_until > now,
            };
            rec.happiness = happy::happiness(&input, &cfg).total_u8();
            rec.happy_input = Some(input);
            rec.professions = a.profs.count_ones() as i32;
            rec.clothing_level = a.leather;
            touched.push(i);
            rec.adults = a.adults;
            rec.guards = a.guards;
            rec.guard_morale = if a.guards > 0 { a.morale_sum / a.guards } else { 0 };
            rec.last_day = day;
            if rec.mourning.len() > 8 {
                let drop = rec.mourning.len() - 8;
                rec.mourning.drain(..drop);
            }
        }
        if let Some(vox) = self.vox.as_mut() {
            // (no villager seen yet, the chunks around are still loading: tried again at the next pass)
            vox.rt_synced = !rows.is_empty();
        }
        if rt_only {
            return;
        }
        for vi in touched {
            self.vox_village_dawn_slots(&cfg, vi, day);
        }
        // VOX-THREATS hook 1b: a village with no villager loaded still gets its dawn of threats (fought off-screen; its masons' day credited)
        if cfg.parts.village_life {
            let n = self.vox.as_ref().map_or(0, |v| v.villages.len());
            for vi in 0..n {
                self.vox_threat_dawn(&cfg, vi, day);
            }
        }
        let gone: std::collections::HashSet<u64> = self
            .vox
            .as_ref()
            .map(|v| v.rt.assign.iter().filter(|(m, t)| !self.entity_map.contains_key(*m) || !self.entity_map.contains_key(*t)).map(|(m, _)| *m).collect())
            .unwrap_or_default();
        if let Some(vox) = self.vox.as_mut() {
            let alive: std::collections::HashSet<i32> = rows.iter().map(|r| r.nid).collect();
            vox.snap.retain(|nid, _| alive.contains(nid));
            vox.chests.retain(|_, (d, _)| *d == day);
            // (audit 1115 #9: the kills of a killer that is gone, a golem or a wolf that never reads them, are dropped)
            vox.kills.retain(|id, _| self.entity_map.contains_key(id));
            // the runtime caches of the packages: what has run out is dropped (a missing entry means the same as an expired one)
            let now = self.time;
            vox.rt.cleric_cd.retain(|_, t| *t > now);
            vox.rt.deliver_cd.retain(|_, t| *t > now);
            vox.rt.alarm.retain(|_, (ends, again)| (*ends).max(*again) > now);
            // (A3-3, L7) a show that is over, a patrol assignment whose member or target is gone
            vox.rt.show.retain(|_, (_, ends)| *ends > now);
            vox.rt.assign.retain(|m, _| !gone.contains(m));
            vox.rt.assign_owner.retain(|m, _| vox.rt.assign.contains_key(m));
            vox.rt.leash_ok.clear();
            if vox.rt.titles.len() > 16 {
                let drop = vox.rt.titles.len() - 16;
                vox.rt.titles.drain(..drop);
            }
            vox.last_pass_day = day;
        }
    }

    /// A villager died (the hook of `villager_die_hook`): its `Vox` waits for the zombie villager that may replace it, and the village mourns it (plan 1.11).
    pub(in crate::world) fn vox_villager_died(&mut self, e: &EntityBase, l: &LivingBase) -> bool {
        let (cfg, snap) = match self.vox.as_mut() {
            Some(v) => (v.cfg.clone(), v.snap.remove(&e.network_id)),
            None => return false,
        };
        let guard_dead = snap.as_ref().is_some_and(|a| a.prof == crate::vox_ext::Prof::Guard);
        if guard_dead && cfg.parts.work {
            // alpha 5 (A5-1): the gear set of a guard is lost when the guard dies (the post's store; the body's gear never drops)
            if let (Some(j), Some(v)) = (snap.as_ref().and_then(|a| a.job), self.vox.as_mut()) {
                v.store_drop_at(j);
            }
        }
        let bandit = snap.as_ref().filter(|a| a.bandit).map(|a| a.guard.is_some());
        if let Some(v) = self.vox.as_mut() {
            v.dead = snap.map(|a| (e.network_id, a));
        }
        // alpha 2 (E5): a bandit is not mourned; a bandit guard's death counts down to the conquest
        if let Some(guard) = bandit {
            self.vox_bandit_died(e, guard);
            return true;
        }
        let at = l.village.map_or((floor_d(e.x), floor_d(e.y), floor_d(e.z)), |a| self.villages.arena[a].center);
        if !cfg.parts.happiness {
            return false;
        }
        // a guard's death is the half entry of WP-A (3 days); the cap of open entries keeps a mourning from becoming permanent
        let guard = guard_dead;
        if let Some(i) = self.vox_village_at(at.0, at.1, at.2) {
            if let Some(v) = self.vox.as_mut() {
                crate::vox_ext::happiness::add_mourning(&mut v.villages[i].mourning, self.time, e.uuid, guard, &cfg);
            }
        }
        false
    }

    /// The zombie villager a killed villager became keeps its `Vox` (plan 1.12).
    pub(in crate::world) fn vox_zombie_keeps(&mut self, z: &mut PathMob, victim: &EntityBase) {
        let Some(vox) = self.vox.as_mut() else { return };
        let Some((nid, arc)) = vox.dead.take() else { return };
        if nid != victim.network_id {
            return;
        }
        let mut rec = (*arc).clone();
        rec.origin_uuid = victim.uuid;
        z.vil.vox = Some(Arc::new(rec));
    }

    /// A cured zombie villager gets its record back a level lower (minimum 1), re-rolls its offers next cycle, and its mourning entry is removed.
    pub(in crate::world) fn vox_zombie_cured(&mut self, z: &PathMob, v: &mut PathMob) {
        if self.vox.is_none() {
            return;
        }
        // VOX-JOBLESS: a zombie villager that had no record (spawned by itself) is cured into a jobless villager (or a nitwit)
        let Some(arc) = z.vil.vox.clone() else {
            self.vox_jobless_spawn(v);
            return;
        };
        let Some(vox) = self.vox.as_mut() else { return };
        let mut rec = (*arc).clone();
        rec.level = (rec.level - 1).max(1);
        rec.progress = 0.0;
        rec.bad_days = 0;
        rec.offers.clear();
        rec.cycle = -1;
        let ou = rec.origin_uuid;
        if ou != (0, 0) {
            v.base.uuid = ou;
            for r in vox.villages.iter_mut() {
                r.mourning.retain(|m| !(m.uuid_most == ou.0 && m.uuid_least == ou.1));
            }
            rec.origin_uuid = (0, 0);
        }
        // (it kept its profession, so it keeps that look)
        v.vil.profession = rec.prof.family();
        v.vil.vox = Some(Arc::new(rec));
    }

    /// A newly spawned villager (village generation, spawn egg, a cured zombie without a record): VOX-JOBLESS. It starts unemployed in the
    /// generic look (the vanilla profession int 5, which an old client shows too), has no family limit and is a nitwit with a chance of
    /// 1 in `jobs.nitwit-one-in` (one draw of the mob's own Random; none when 0). Does nothing with VOX off.
    pub(in crate::world) fn vox_jobless_spawn(&self, m: &mut PathMob) {
        let Some(cfg) = self.vox.as_ref().map(|v| v.cfg.clone()) else { return };
        let mut v = VoxVillager::fresh(-1);
        if cfg.jobs_nitwit_one_in > 0 && m.living.random.next_int_bounded(cfg.jobs_nitwit_one_in) == 0 {
            v.prof = Prof::Nitwit;
        }
        m.vil.profession = v.prof.family();
        m.vil.vox = Some(share(v));
    }

    /// `mcrs_villages.dat` of this world; None with VOX off.
    pub fn vox_villages_nbt(&self) -> Option<crate::nbt::NbtCompound> {
        self.vox.as_ref().map(|v| vnbt::villages_to_nbt(&v.villages, &v.kingdoms, &v.stores))
    }

    /// Loads `mcrs_villages.dat`; false when its version is newer than this build's (VOX then keeps no records of its own for the world).
    pub fn vox_villages_load(&mut self, n: &crate::nbt::NbtCompound) -> bool {
        let Some(vox) = self.vox.as_mut() else { return true };
        match vnbt::villages_from_nbt(n) {
            Some((v, k)) => {
                vox.villages = v;
                vox.kingdoms = k;
                vox.stores = vnbt::stores_from_nbt(n);
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_pass_with_vox_off_is_a_no_op() {
        let mut w = crate::world::World::new(true);
        assert!(w.vox.is_none());
        w.vox_tick();
        assert!(w.vox_villages_nbt().is_none());
    }

    use crate::world::vox::*;
    use crate::world::World;
    use crate::vox_ext::threat::Act;
    use crate::vox_ext::VoxWorld;
    use std::sync::Arc;

    fn vanilla(w: &mut World, centres: &[(i32, i32, i32)], radius: i32) {
        for &c in centres {
            let v = w.villages.new_village();
            w.villages.arena[v].center = c;
            w.villages.arena[v].radius = radius;
            w.villages.list.push(v);
        }
    }

    fn world_with_records(recs: Vec<VoxVillage>) -> World {
        let mut w = World::new(true);
        for cx in -4..=4 {
            for cz in -4..=4 {
                w.insert_chunk(crate::chunk::Chunk::empty(cx, cz));
            }
        }
        let mut cfg = VoxConfig::default();
        cfg.parts.village_life = true;
        let mut vox = VoxWorld::new(Arc::new(cfg));
        vox.villages = recs;
        w.vox = Some(Box::new(vox));
        w.time = 1_000;
        w
    }

    #[test]
    fn voxa1_two_close_villages_keep_their_own_records() {
        let (ca, cb) = ((0, 64, 0), (40, 64, 0));
        let mut w = world_with_records(vec![
            VoxVillage { id: 1, center: ca, radius: 32, ..Default::default() },
            VoxVillage { id: 2, center: cb, radius: 32, ..Default::default() },
        ]);
        vanilla(&mut w, &[ca, cb], 32);
        for _ in 0..3 {
            assert_eq!(w.vox_village_at(ca.0, ca.1, ca.2), Some(0));
            assert_eq!(w.vox_village_at(cb.0, cb.1, cb.2), Some(1));
        }
        let v = &w.vox.as_ref().unwrap().villages;
        assert_eq!((v.len(), v[0].center, v[1].center), (2, ca, cb), "no record is made or moved");
    }

    #[test]
    fn voxa1_the_nearest_record_wins_and_a_tie_goes_to_the_lower_index() {
        let w = world_with_records(vec![
            VoxVillage { id: 1, center: (30, 64, 0), radius: 32, ..Default::default() },
            VoxVillage { id: 2, center: (10, 64, 0), radius: 32, ..Default::default() },
            VoxVillage { id: 3, center: (10, 64, 0), radius: 32, ..Default::default() },
        ]);
        let at = |x: i32| w.vox_record_nearest(|r| Some(i64::from(r.center.0 - x) * i64::from(r.center.0 - x)).filter(|d| *d < 2_500));
        assert_eq!(at(0), Some(1));
        assert_eq!(at(100), None);
        assert_eq!(World::new(true).vox_record_nearest(|_| Some(0)), None, "VOX off");
    }

    fn empty_village_world(center: (i32, i32, i32)) -> World {
        let mut w = world_with_records(vec![VoxVillage { id: 1, center, radius: 16, adults: 10, guards: 2, guard_morale: 50, ..Default::default() }]);
        let t = &mut w.vox.as_mut().unwrap().villages[0].threat;
        (t.last_end_day, t.born_day) = (1, 1);
        w
    }

    fn run_days(w: &mut World, days: std::ops::Range<i64>) {
        for day in days {
            w.day_time = day * 24_000 + 100;
            w.time += 24_000;
            w.vox_village_pass();
        }
    }

    #[test]
    fn voxa1_an_empty_loaded_village_rolls_no_threat() {
        let mut w = empty_village_world((8, 64, 8));
        run_days(&mut w, 30..70);
        let r = &w.vox.as_ref().unwrap().villages[0];
        assert_eq!((r.adults, r.guards, r.guard_morale), (0, 0, 0));
        assert_eq!(r.threat.act, Act::Idle, "no siege or wolf pack at an abandoned site");
    }

    #[test]
    fn voxa1_an_unloaded_empty_village_keeps_its_census() {
        let mut w = empty_village_world((10_000, 64, 10_000));
        run_days(&mut w, 30..40);
        let r = &w.vox.as_ref().unwrap().villages[0];
        assert_eq!((r.adults, r.guards, r.guard_morale), (10, 2, 50), "frozen while nobody is there");
    }
}
