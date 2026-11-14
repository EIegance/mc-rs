//! VOX pens (alpha 2, package E3, `vox_village_life`): villagers keep their animals stocked, a butcher slaughters the over-target ones.
//! With `vox_village_life` off the alpha-1 dawn code runs (a baby appears, the butcher thins the pen). With it on (the user's round 17): once per work day a
//! keeper walks to two adults of a kind below target + 2 and sets them in love (`PHASE_PEN`; the babies of such a pair are `VoxBred`), and the butcher
//! kills one adult `VoxBred` animal of a kind above its target, never below the minimum, and keeps the cooked meat for the bell chest.

use super::super::ai::Navigation;
use super::DawnV;
use super::*;
use crate::vox_ext::home_score::stagger;
use crate::vox_ext::types::flag;

/// What a keeper of a profession breeds.
pub fn kept_kinds(p: Prof) -> &'static [MobKind] {
    match p {
        Prof::Butcher => &[MobKind::Cow, MobKind::Pig, MobKind::Chicken, MobKind::Sheep],
        Prof::Shepherd => &[MobKind::Sheep],
        Prof::Fletcher => &[MobKind::Chicken],
        Prof::Leatherworker => &[MobKind::Cow],
        _ => &[],
    }
}

/// The kind target of a profession (the advanced count per kind).
pub fn target_of(cfg: &VoxConfig, p: Prof) -> i32 {
    match p {
        Prof::Butcher => cfg.pens_target_butcher,
        Prof::Shepherd => cfg.pens_target_shepherd,
        Prof::Fletcher => cfg.pens_target_fletcher,
        Prof::Leatherworker => cfg.pens_target_leatherworker,
        _ => 0,
    }
}

/// Breeding is wanted: a pair of adults and fewer than target + `over` animals of the kind (babies count).
pub fn breed_wanted(adults: i32, total: i32, target: i32, over: i32) -> bool {
    adults >= 2 && total < target + over
}

/// Slaughter is wanted: more adults than the target, and one fewer still leaves the minimum.
pub fn slaughter_wanted(adults: i32, target: i32, min_kept: i32) -> bool {
    adults > target && adults > min_kept
}

/// The meat of a slaughtered animal (1.6.4 has no mutton: a sheep gives the steak too).
fn meat_of(kind: MobKind) -> i32 {
    match kind {
        MobKind::Pig => 320,
        MobKind::Chicken => 366,
        _ => 364,
    }
}

/// A breeding plan: the kind, the two adults, where the first one is.
type PenPlan = (MobKind, [u64; 2], (f64, f64, f64));

/// One kind of the pen: its adults (ids), its babies.
struct PenKind {
    kind: MobKind,
    adults: Vec<u64>,
    babies: i32,
}

impl World {
    /// The per-villager dawn slot of the pens (E3): with `vox_village_life` on the day's work is the `PHASE_PEN` walk; off, the alpha-1 body.
    pub(in crate::world) fn vox_pens_dawn(&mut self, d: &DawnV, l: &mut LivingBase, _v: &VoxVillager) {
        if d.cfg.parts.village_life {
            return;
        }
        if let Some((p, j)) = d.role {
            self.vox_pen_tick(d.cfg, l, p, j, d.report);
        }
    }

    /// A baby animal was born (hook of `animal_breed`; only with the overhaul on): the child is `vox_bred` when either parent's love was set by a villager
    /// (`vil.vox_love`), and both parents' `vox_love` is cleared.
    pub(in crate::world) fn vox_pens_on_baby(&mut self, parent: &mut crate::village::VillagerState, mate: u64, child: &mut crate::entity::PathMob) {
        let mate_love = match self.entity_or_ghost(mate) {
            Some(Entity::PathMob(o)) => o.vil.vox_love,
            _ => false,
        };
        if parent.vox_love || mate_love {
            child.vil.vox_bred = true;
        }
        parent.vox_love = false;
        if mate_love {
            if let Some(Entity::PathMob(o)) = self.entity_or_ghost_mut(mate) {
                o.vil.vox_love = false;
            }
        }
    }

    /// The schedule override for the pen work (once per work day, staggered): the target is the keeper's workstation, so it stays stable while the goal runs.
    pub(in crate::world) fn vox_pens_pick(&mut self, cfg: &VoxConfig, v: &VoxVillager, _ax: &AnimalCtx, tod: i32) -> Option<(u8, (i32, i32, i32))> {
        if kept_kinds(v.prof).is_empty() {
            return None;
        }
        let job = v.job?;
        let day = self.day_time / 24000;
        if v.work_day == day || tod >= cfg.schedule_gather_start || tod < cfg.schedule_work_start + stagger(job, (cfg.schedule_gather_start - cfg.schedule_work_start) / 2) {
            return None;
        }
        // only a pen whose work area was good at the last dawn
        if !v.report.iter().any(|r| r.need == Need::RoleBasic && r.state == NeedState::Met) {
            return None;
        }
        Some((super::schedule::PHASE_PEN, (job[0], job[1], job[2])))
    }

    /// The goal tick of `PHASE_PEN` (`spot` is the animal it walks to, `timer` counts the goal's ticks): the butcher thins an over-full kind at once, then the
    /// keeper walks to a pair of a kind below target + 2 and sets both in love; the day's pen work is then done (`work_day`).
    #[allow(clippy::too_many_arguments)]
    pub(in crate::world) fn vox_pen_goal_tick(
        &mut self,
        cfg: &VoxConfig,
        e: &EntityBase,
        l: &mut LivingBase,
        nav: &mut Navigation,
        ax: &mut AnimalCtx,
        target: (i32, i32, i32),
        spot: &mut Option<(i32, i32, i32)>,
        timer: &mut i32,
    ) {
        *timer += 1;
        let day = self.day_time / 24000;
        let Some(prof) = ax.vil.vox.as_deref().map(|v| v.prof) else { return };
        let job = [target.0, target.1, target.2];
        if *timer == 1 && prof == Prof::Butcher && ax.vil.vox.as_deref().is_some_and(|v| v.flags & flag::SLAUGHTERED == 0) {
            super::schedule::vox_mut(ax).flags |= flag::SLAUGHTERED;
            self.vox_slaughter(cfg, l, ax, job);
        }
        if *timer % 20 == 1 {
            match self.vox_pen_plan(cfg, prof, job, (e.x, e.y, e.z)) {
                Some((_, ids, pos)) => {
                    *spot = Some((floor_d(pos.0), floor_d(pos.1), floor_d(pos.2)));
                    let d2 = (pos.0 - e.x).powi(2) + (pos.1 - e.y).powi(2) + (pos.2 - e.z).powi(2);
                    if d2 <= 3.0 * 3.0 {
                        for id in ids {
                            if let Some(Entity::PathMob(m)) = self.entity_map.get_mut(&id) {
                                m.in_love = cfg.pens_love_ticks;
                                m.vil.vox_love = true;
                            }
                        }
                        nav.path = None;
                        super::schedule::vox_mut(ax).work_day = day;
                        return;
                    }
                }
                None => {
                    // nothing to breed today
                    super::schedule::vox_mut(ax).work_day = day;
                    return;
                }
            }
        }
        if *timer > 1200 {
            super::schedule::vox_mut(ax).work_day = day;
            return;
        }
        if let Some((x, y, z)) = *spot {
            if nav.is_done() || *timer % 20 == 1 {
                self.vox_walk_to(e, l, nav, (x as f64, y as f64, z as f64), 0.6, ax.safe_fall);
            }
        }
    }

    /// The animals of the kinds in the pen around a workstation.
    fn vox_pen_kinds(&mut self, cfg: &VoxConfig, kinds: &[MobKind], job: [i32; 3]) -> Vec<PenKind> {
        let (rh, rv) = (cfg.role_animal_radius as f64, cfg.role_animal_vertical as f64);
        let b = Aabb::new(job[0] as f64 - rh, job[1] as f64 - rv, job[2] as f64 - rh, job[0] as f64 + rh, job[1] as f64 + rv, job[2] as f64 + rh);
        let mut out = Vec::new();
        for k in kinds {
            let all = self.entities_in_box_of_by(None, &b, section_class::MOB, |e| matches!(e, Entity::PathMob(m) if m.kind == *k && !m.base.removed));
            let (mut adults, mut babies) = (Vec::new(), 0);
            for id in all {
                if let Some(Entity::PathMob(m)) = self.entity_map.get(&id) {
                    if m.living.baby || m.age < 0 {
                        babies += 1;
                    } else if m.age == 0 {
                        adults.push(id);
                    }
                }
            }
            out.push(PenKind { kind: *k, adults, babies });
        }
        out
    }

    /// The target of a kind around a workstation: the highest of the keepers in range that keep it (`own` is not in the map while it ticks).
    fn vox_kind_target(&mut self, cfg: &VoxConfig, own: Prof, kind: MobKind, job: [i32; 3]) -> i32 {
        let mut t = if kept_kinds(own).contains(&kind) { target_of(cfg, own) } else { 0 };
        for id in self.vox_villagers_near(job[0] as f64, job[1] as f64, job[2] as f64, cfg.role_animal_radius as f64, cfg.role_animal_vertical as f64) {
            if let Some(Entity::PathMob(m)) = self.entity_map.get(&id) {
                if let Some(v) = m.vil.vox.as_deref() {
                    if kept_kinds(v.prof).contains(&kind) {
                        t = t.max(target_of(cfg, v.prof));
                    }
                }
            }
        }
        t
    }

    /// The breeding plan: the kind furthest below its target (with a pair), its two adults nearest to `from` (within the path limit), and where the first one is.
    pub(in crate::world) fn vox_pen_plan(&mut self, cfg: &VoxConfig, prof: Prof, job: [i32; 3], from: (f64, f64, f64)) -> Option<PenPlan> {
        let pens = self.vox_pen_kinds(cfg, kept_kinds(prof), job);
        let mut best: Option<(i32, MobKind, Vec<u64>)> = None;
        for p in pens {
            let target = self.vox_kind_target(cfg, prof, p.kind, job);
            let total = p.adults.len() as i32 + p.babies;
            if !breed_wanted(p.adults.len() as i32, total, target, cfg.pens_over_target) {
                continue;
            }
            let gap = total - target;
            if best.as_ref().is_none_or(|b| gap < b.0) {
                best = Some((gap, p.kind, p.adults));
            }
        }
        let (_, kind, mut ids) = best?;
        let dist = |w: &World, id: u64| match w.entity_map.get(&id) {
            Some(Entity::PathMob(m)) => (m.base.x - from.0).powi(2) + (m.base.y - from.1).powi(2) + (m.base.z - from.2).powi(2),
            _ => f64::MAX,
        };
        ids.sort_by(|a, b| dist(self, *a).total_cmp(&dist(self, *b)));
        let pair = [ids[0], ids[1]];
        let limit = (cfg.pens_path_max as f64).powi(2);
        if dist(self, pair[0]) > limit || dist(self, pair[1]) > limit * 4.0 {
            return None;
        }
        let Some(Entity::PathMob(m)) = self.entity_map.get(&pair[0]) else { return None };
        Some((kind, pair, (m.base.x, m.base.y, m.base.z)))
    }

    /// The butcher's slaughter: of the kinds above their target the most numerous one gives one adult `VoxBred`, unnamed animal (no drops); the cooked meat
    /// goes to its inventory (leather, feathers and wool are discarded).
    pub(in crate::world) fn vox_slaughter(&mut self, cfg: &VoxConfig, l: &mut LivingBase, ax: &mut AnimalCtx, job: [i32; 3]) {
        let pens = self.vox_pen_kinds(cfg, kept_kinds(Prof::Butcher), job);
        let mut pick: Option<(usize, MobKind, Vec<u64>)> = None;
        for p in pens {
            let target = self.vox_kind_target(cfg, Prof::Butcher, p.kind, job);
            if !slaughter_wanted(p.adults.len() as i32, target, cfg.pens_min_kept) {
                continue;
            }
            let victims: Vec<u64> = p
                .adults
                .iter()
                .copied()
                .filter(|id| matches!(self.entity_map.get(id), Some(Entity::PathMob(m)) if m.vil.vox_bred && m.living.custom_name.is_empty()))
                .collect();
            if !victims.is_empty() && pick.as_ref().is_none_or(|b| p.adults.len() > b.0) {
                pick = Some((p.adults.len(), p.kind, victims));
            }
        }
        let Some((_, kind, victims)) = pick else { return };
        let victim = victims[l.random.next_int_bounded(victims.len() as i32) as usize];
        if let Some(Entity::PathMob(m)) = self.entity_map.get_mut(&victim) {
            m.base.removed = true;
        }
        let n = 1 + l.random.next_int_bounded(3);
        super::schedule::add_item(cfg, &mut super::schedule::vox_mut(ax).inventory, ItemStack::new(meat_of(kind), n, 0));
    }

    /// Alpha 1: pens (round 17): once a pair is in the work area the villager keeps it stocked; a butcher thins an over-full pen and keeps the meat.
    fn vox_pen_tick(&mut self, cfg: &std::sync::Arc<VoxConfig>, l: &mut LivingBase, p: Prof, job: [i32; 3], report: &[NeedReport]) {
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
                super::schedule::add_item(&cfg, &mut std::sync::Arc::make_mut(arc).inventory, stack);
                return;
            }
        }
    }

    /// A baby animal of a kind (the pen's new stock; alpha 1).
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn breeding_stops_at_target_plus_over_and_culling_at_the_target_and_minimum() {
        assert!(breed_wanted(2, 5, 4, 2));
        assert!(!breed_wanted(2, 6, 4, 2));
        assert!(!breed_wanted(1, 1, 4, 2));
        assert!(slaughter_wanted(5, 4, 4));
        assert!(!slaughter_wanted(4, 4, 4));
        // a low target cannot cull below the minimum of 4
        assert!(!slaughter_wanted(4, 2, 4));
        assert!(slaughter_wanted(9, 8, 4));
    }

    #[test]
    fn the_kept_kinds_follow_the_roles() {
        assert_eq!(kept_kinds(Prof::Butcher).len(), 4);
        assert_eq!(kept_kinds(Prof::Shepherd), &[MobKind::Sheep]);
        assert!(kept_kinds(Prof::Farmer).is_empty());
        assert_eq!(meat_of(MobKind::Pig), 320);
    }
}
