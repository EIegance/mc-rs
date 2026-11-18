//! VOX children, the world part of K1 (aging, the child's evening meal, the grow-up hold, the bed room of a birth) and K2 (the village's needs for the trade at
//! grow-up). The rules are `vox_ext/kids.rs`; the hooks are marked "K1" / "K2" in `eval.rs` and `food.rs`. Only under `vox-village-work`.
//!
//! Cost: a child's check is one subtraction every 20 ticks (its rate is a byte of its record, rebuilt at its dawn, after its meal and once after a load with one
//! `vox_village_at`); the grow-up hold reads blocks only on the one tick its age is -1; the meal tries every 100 ticks of the meal window until it ate.

use super::food::{eat_points, inventory_points, tidy};
use super::rules;
use super::schedule::vox_mut;
use super::*;
use crate::vox_ext::kids::{self as k, Gaps, VillageFx};
use crate::vox_ext::types::flag;
use std::sync::Arc;

impl World {
    /// K1: the tick of a child (`vox_villager_tick`, age below 0, `vox-village-work` on): the hold at -1 while an adult would not fit, the pull-back of its age to
    /// its rate, and its evening meal.
    pub(in crate::world) fn vox_kid_tick(&mut self, cfg: &VoxConfig, e: &EntityBase, ax: &mut AnimalCtx) {
        if ax.age == -1 && self.vox_kid_cramped(e) {
            // (the box doubles at 0: under a 1-high gap or in a door cell the new adult would be stuck in the blocks; it waits a tick at a time)
            ax.age = -2;
        }
        let now = self.time;
        if (now + e.id as i64).rem_euclid(k::CHECK_TICKS) == 0 {
            let mut g = ax.vil.vox.as_deref().map_or(k::GROW_UNKNOWN, |v| v.kid_grow);
            if g == k::GROW_UNKNOWN {
                g = self.vox_kid_rate(cfg, e, ax);
            }
            ax.age -= k::pull_back(g);
        }
        let tod = self.day_time.rem_euclid(24000);
        if (i64::from(cfg.schedule_meal_start)..i64::from(cfg.schedule_sleep_start)).contains(&tod)
            && (now + e.id as i64).rem_euclid(k::MEAL_TICKS) == k::MEAL_TICKS / 2
            && ax.vil.vox.as_deref().is_some_and(|v| v.flags & flag::ATE == 0)
        {
            let day = self.day_time / 24000;
            self.vox_kid_meal(cfg, e, ax, day);
        }
    }

    /// Whether an adult villager's box at the child's feet would meet a block.
    pub(in crate::world) fn vox_kid_cramped(&mut self, e: &EntityBase) -> bool {
        let (hw, h) = (k::ADULT_WIDTH / 2.0, k::ADULT_HEIGHT);
        let b = Aabb::new(e.x - hw, e.y + 0.01, e.z - hw, e.x + hw, e.y + h, e.z + hw);
        let mut out = Vec::new();
        self.block_collisions_into(&b, &mut out, false);
        out.iter().any(|c| c.intersects(&b))
    }

    /// The village's points for a child at a cell (0 without a village record).
    fn vox_kid_village_points(&mut self, cfg: &VoxConfig, x: i32, y: i32, z: i32) -> u8 {
        let Some(i) = self.vox_village_at(x, y, z) else { return 0 };
        let Some(r) = self.vox.as_ref().map(|w| &w.villages[i]) else { return 0 };
        k::village_points(&VillageFx {
            unfed_pct: r.unfed_pct,
            happiness: r.happiness,
            prod_loss: r.prod_loss,
            guarded: !cfg.parts.guards || (r.guards > 0 && r.guards * 12 >= r.adults),
        })
    }

    /// The rate of a child whose record has none (after a load, a birth): its village now and the meals it missed.
    fn vox_kid_rate(&mut self, cfg: &VoxConfig, e: &EntityBase, ax: &mut AnimalCtx) -> u8 {
        let (x, y, z) = Self::vox_cell_of(e);
        let vill = self.vox_kid_village_points(cfg, x, y, z);
        let v = vox_mut(ax);
        let missed = k::missed_now(v.flags, v.flags_prev);
        v.kid_vill = vill;
        v.kid_grow = k::growth_rate(missed, vill);
        v.kid_grow
    }

    /// K1: a child's dawn (the early branch of `vox_dawn_eval`): the meals it missed in a row, its Food flag cleared for the new day, its rate.
    pub(in crate::world) fn vox_kid_dawn(&mut self, cfg: &VoxConfig, e: &EntityBase, v: &mut VoxVillager, prev_eval: i64) {
        // (K3: a miss counts only when the child sat the evening meal of the day it last evaluated; a clock set back by `/time set` is no missed meal)
        let missed = k::dawn_missed(v.flags & flag::ATE != 0, k::missed_of(v.flags_prev), k::sat_last_meal(v.meal_day, prev_eval));
        v.flags_prev = k::with_missed(v.flags_prev, missed);
        v.flags &= !(flag::ATE | flag::FED);
        let (x, y, z) = Self::vox_cell_of(e);
        v.kid_vill = self.vox_kid_village_points(cfg, x, y, z);
        v.kid_grow = k::growth_rate(missed, v.kid_vill);
    }

    /// K1: a child's evening meal: its own pocket, the chest at the bell, else an adult near it with food to spare (the family feeds it). A full ration sets the Food
    /// flag and puts the child back on its fed pace at once.
    pub(in crate::world) fn vox_kid_meal(&mut self, cfg: &VoxConfig, e: &EntityBase, ax: &mut AnimalCtx, day: i64) {
        let Some(v) = ax.vil.vox.as_deref() else { return };
        let want = rules::ration(cfg, v.prof == Prof::Nitwit, true);
        let mut inv = v.inventory.clone();
        let mut eaten = if v.meal_day == day { v.meal_points } else { 0 };
        tidy(cfg, &mut inv);
        eaten += eat_points(cfg, &mut inv, want - eaten);
        if eaten < want {
            let (x, y, z) = Self::vox_cell_of(e);
            if let Some(bell) = self.vox_nearest_bell(x, y, z, 48) {
                if let Some(c) = self.vox_bell_chest((bell[0], bell[1], bell[2])) {
                    self.vox_chest_take(cfg, c, &mut inv, want - eaten);
                    eaten += eat_points(cfg, &mut inv, want - eaten);
                }
            }
        }
        if eaten < want {
            eaten += self.vox_kid_family_food(cfg, e, want - eaten);
        }
        let v = vox_mut(ax);
        v.inventory = inv;
        v.meal_day = day;
        v.meal_points = eaten;
        if eaten >= want {
            v.flags |= flag::ATE;
            v.flags_prev = k::with_missed(v.flags_prev, 0);
            if v.kid_grow != k::GROW_UNKNOWN {
                v.kid_grow = k::growth_rate(0, v.kid_vill);
            }
        }
    }

    /// Food an adult within 8 blocks gives a child (the first one that keeps its own ration after it): the points eaten.
    fn vox_kid_family_food(&mut self, cfg: &VoxConfig, e: &EntityBase, want: i32) -> i32 {
        for id in self.vox_villagers_near(e.x, e.y, e.z, 8.0, 4.0) {
            let Some(Entity::PathMob(m)) = self.entity_map.get_mut(&id) else { continue };
            if m.age < 0 {
                continue;
            }
            let Some(arc) = m.vil.vox.as_mut() else { continue };
            if matches!(arc.prof, Prof::Bandit) {
                continue;
            }
            let keep = rules::ration(cfg, arc.prof == Prof::Nitwit, false);
            let mut inv = arc.inventory.clone();
            let got = eat_points(cfg, &mut inv, want);
            if got > 0 && inventory_points(cfg, &inv) >= keep {
                Arc::make_mut(arc).inventory = inv;
                return got;
            }
        }
        0
    }

    /// K1 (the birth's bed room): the children within `r` blocks of a cell (each holds a free bed for when it grows up).
    pub(in crate::world) fn vox_kids_near(&self, x: i32, y: i32, z: i32, r: i32) -> i32 {
        self.vox_villagers_near(f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5, f64::from(r), 16.0)
            .into_iter()
            .filter(|id| matches!(self.entity_map.get(id), Some(Entity::PathMob(m)) if m.age < 0 && m.vil.vox.is_some()))
            .count() as i32
    }

    /// K2: what the village of a cell lacks (the professions of its adults, its unfed part): one entity query, at a grow-up only.
    pub(in crate::world) fn vox_kid_gaps(&mut self, cfg: &VoxConfig, at: (i32, i32, i32)) -> Gaps {
        let (centre, r, unfed_pct) = match self.vox_village_at(at.0, at.1, at.2).and_then(|i| self.vox.as_ref().map(|w| &w.villages[i])) {
            Some(rec) => (rec.center, rec.radius.max(16), rec.unfed_pct),
            None => (at, cfg.jobs_search_radius, 0),
        };
        let mut profs = 0u32;
        for id in self.vox_villagers_near(f64::from(centre.0) + 0.5, f64::from(centre.1), f64::from(centre.2) + 0.5, f64::from(r), 24.0) {
            let Some(Entity::PathMob(m)) = self.entity_map.get(&id) else { continue };
            if m.age < 0 {
                continue;
            }
            if let Some(v) = m.vil.vox.as_deref() {
                if !matches!(v.prof, Prof::Unemployed | Prof::Nitwit | Prof::Bandit) {
                    profs |= 1 << v.prof.id();
                }
            }
        }
        Gaps { profs, unfed_pct, guards_on: cfg.parts.guards }
    }

    /// K2: a child that shadows a worker at `station` holds a token of the trade for a moment (refreshed by the beat's tick).
    pub(in crate::world) fn vox_kid_token(&mut self, id: u64, station: (i32, i32, i32)) {
        let block = self.get_block(station.0, station.1, station.2);
        let Some(item) = u16::try_from(block).ok().and_then(Prof::for_workstation).and_then(k::token_of) else { return };
        self.vox_kid_hold(id, item);
    }

    /// Puts `item` in a child's hand for the next [`k::HOLD_TICKS`] ticks.
    pub(in crate::world) fn vox_kid_hold(&mut self, id: u64, item: i32) {
        let now = self.time;
        if let Some(w) = self.vox.as_mut() {
            w.rt.kids.prune();
            w.rt.kids.held.insert(id, (item, now + k::HOLD_TICKS));
        }
    }

    /// The hand of a child (every 10 ticks, in place of `show::tick_held`): the token or snowball a beat gave it, else empty. A stack that is not a show item (drop
    /// chance above 0: something a player gave) is left alone.
    pub(in crate::world) fn vox_kid_held(&mut self, e: &EntityBase, l: &mut LivingBase) {
        let now = self.time;
        let want = self.vox.as_ref().and_then(|w| w.rt.kids.held.get(&e.id)).filter(|(_, until)| *until >= now).map(|(item, _)| *item);
        let cur = l.equipment[0].as_ref().map(|s| s.id);
        if cur == want || (cur.is_some() && l.drop_chances[0] != 0.0) {
            return;
        }
        l.equipment[0] = want.map(|id| ItemStack::new(id, 1, 0));
        l.drop_chances[0] = 0.0;
    }
}
