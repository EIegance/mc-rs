//! VOX pens (alpha 2, package E3, `vox_village_life`): villagers keep their animals stocked, a butcher slaughters the over-target ones.
//! E0 moved the alpha-1 pen code here unchanged and added the hooks; E3 replaces it (`docs/extensions/villagers/ALPHA2.md` E3). With `vox_village_life` off the
//! alpha-1 code must keep running (each switch off = alpha-1 behaviour).

use super::super::ai::Navigation;
use super::DawnV;
use super::*;

impl World {
    /// The per-villager dawn slot of the pens (E3): alpha-1 body until then.
    pub(in crate::world) fn vox_pens_dawn(&mut self, d: &DawnV, l: &mut LivingBase, _v: &VoxVillager) {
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

    /// The schedule override for walking to two adults of a kept animal (once per work day); `Some((PHASE_PEN, animal position))`.
    pub(in crate::world) fn vox_pens_pick(&mut self, _cfg: &VoxConfig, _v: &VoxVillager, _ax: &AnimalCtx, _tod: i32) -> Option<(u8, (i32, i32, i32))> {
        None
    }

    /// The goal tick of `PHASE_PEN` (`spot` and `timer` are the goal's scratch fields).
    #[allow(clippy::too_many_arguments)]
    pub(in crate::world) fn vox_pen_goal_tick(
        &mut self,
        _cfg: &VoxConfig,
        _e: &EntityBase,
        _l: &mut LivingBase,
        _nav: &mut Navigation,
        _ax: &mut AnimalCtx,
        _target: (i32, i32, i32),
        _spot: &mut Option<(i32, i32, i32)>,
        _timer: &mut i32,
    ) {
    }

    /// Pens (round 17, alpha 1): once a pair is in the work area the villager keeps it stocked; a butcher thins an over-full pen and keeps the meat.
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
