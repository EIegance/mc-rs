//! DMD-AI, the smarter pursuit (`docs/extensions/dmd-ai-refresh/PLAN.md` 2.1 to 2.5), for the mobs of a player the extension scales (level
//! `ai.unlock-level` and up, every kind but the blaze): a mob whose search does not reach the target walks to the approach point (the best
//! spot of the search that sees the target, `ai.rs dmd_approach`) and holds there, facing the target, instead of wandering; it searches again
//! on a cadence (when the target or it moved, never every tick), keeps a target it lost sight of for `ai.memory-ticks` and walks to where it last
//! saw it. All draws come from `DmdWorld.ai_random`; with `World.dmd` `None` (or `ai.enabled=false`) nothing here is reached and every search,
//! countdown and draw is vanilla's.

use super::ai::{DmdSearch, Navigation, Path};
use super::*;
use crate::dmd_ext::DmdMobState;
use crate::entity::{EntityBase, LivingBase};
use crate::math_helper::floor_d;

type Cell = (i32, i32, i32);

/// The `ai.*` numbers a pursuing mob needs.
#[derive(Clone, Copy, Debug)]
pub(super) struct AiCfg {
    sight: u8,
    budget_factor: i32,
    hold_ticks: i32,
}

fn cell_of(x: f64, y: f64, z: f64) -> Cell {
    (floor_d(x), floor_d(y), floor_d(z))
}

fn own_cell(e: &EntityBase) -> Cell {
    cell_of(e.x, e.shape.min_y, e.z)
}

impl World {
    /// The pursuit settings of a mob with this state: `Some` when the extension is on, the kind is scaled and the pursuit is unlocked for the
    /// applied target.
    pub(super) fn dmd_ai_cfg(&self, st: Option<&DmdMobState>) -> Option<AiCfg> {
        let (d, st) = (self.dmd.as_deref()?, st?);
        if !st.ai || !d.mob_on(st) {
            return None;
        }
        let c = &*d.config;
        Some(AiCfg { sight: c.ai_approach_sight_checks.clamp(0, 64) as u8, budget_factor: c.ai_node_budget_factor, hold_ticks: c.ai_hold_repath_ticks })
    }

    /// The searches until `dmd_search_off` end at an approach point and stop after `range x ai.node-budget-factor` expanded nodes.
    pub(super) fn dmd_search_on(&mut self, cfg: AiCfg, range: f32) {
        self.path_dmd = Some(DmdSearch { sight: cfg.sight, goal: (0.0, 0.0, 0.0) });
        if let Some(d) = self.dmd.as_deref_mut() {
            d.ai_searches += 1;
        }
        if cfg.budget_factor > 0 && self.path_budget == 0 {
            self.path_budget = ((range * cfg.budget_factor as f32) as u32).max(1);
        }
    }

    pub(super) fn dmd_search_off(&mut self) {
        self.path_dmd = None;
        self.path_budget = 0;
    }

    fn dmd_ai_roll(&self, n: i32) -> i32 {
        self.dmd.as_deref().map_or(0, |d| d.ai_random.next_int_bounded(n))
    }

    /// The re-path decision of one tick (plan 2.3): the countdown runs; at its end a mob with a finished path (waiting) searches when it or the
    /// target changed cell (or, with nothing moved, on every fourth decision: the world may have changed), a mob on its way when the target
    /// changed cell.
    pub(super) fn dmd_repath_due(&self, cfg: &AiCfg, st: &mut DmdMobState, own: Cell, target: Cell, done: bool) -> bool {
        if st.repath_cd > 0 {
            st.repath_cd -= 1;
            return false;
        }
        let moved = target != st.tgt_cell;
        if done {
            if !(moved || own != st.own_cell) && st.idle_checks < 3 {
                st.idle_checks += 1;
                st.repath_cd = cfg.hold_ticks;
                return false;
            }
        } else if !moved {
            st.repath_cd = 4 + self.dmd_ai_roll(7);
            return false;
        }
        st.idle_checks = 0;
        true
    }

    /// After a search: remember what it aimed at and set the next countdown, `4 + r(7)`, 5 more beyond 16 blocks, 10 more beyond 32, and at
    /// least the hold interval when nothing was found (the mob stands at the approach point).
    fn dmd_repathed(&self, cfg: &AiCfg, st: &mut DmdMobState, own: Cell, target: Cell, found: bool, dist: f64) {
        st.tgt_cell = target;
        st.own_cell = own;
        let mut cd = 4 + self.dmd_ai_roll(7);
        if dist > 16.0 {
            cd += 5;
        }
        if dist > 32.0 {
            cd += 10;
        }
        if !found {
            cd = cd.max(cfg.hold_ticks);
        }
        st.repath_cd = cd;
    }

    /// Where the mob walks to (plan 2.5): the target when it is in sight (remembering the spot), else a tracking ping, else where it last saw it.
    pub(super) fn dmd_aim_point(st: &mut DmdMobState, sees: bool, live: (f64, f64, f64)) -> (f64, f64, f64) {
        if sees {
            st.last_seen = Some(cell_of(live.0, live.1, live.2));
            return live;
        }
        Self::dmd_aim_unseen(st, live)
    }

    /// [`Self::dmd_aim_point`] for a target out of sight, without touching the state.
    pub(super) fn dmd_aim_unseen(st: &DmdMobState, live: (f64, f64, f64)) -> (f64, f64, f64) {
        if let Some(p) = st.pinging() {
            return p;
        }
        match st.last_seen {
            Some(c) => (c.0 as f64 + 0.5, c.1 as f64, c.2 as f64 + 0.5),
            None => live,
        }
    }

    // ---- the old AI (enderman, spider, pigman, silverfish) ----

    /// A search of the old AI in the approach mode, with the bookkeeping of the cadence.
    pub(super) fn dmd_old_search(&mut self, e: &EntityBase, l: &LivingBase, st: &mut DmdMobState, cfg: AiCfg, t: u64, range: f32) -> Option<Path> {
        let Some((tx, ty, tz, _, min_y, _)) = self.target_body(t) else { return None };
        self.dmd_search_on(cfg, range);
        let p = self.old_path_to_entity_range(e, l, t, range);
        self.dmd_search_off();
        let dist = ((e.x - tx) * (e.x - tx) + (e.y - ty) * (e.y - ty) + (e.z - tz) * (e.z - tz)).sqrt();
        self.dmd_repathed(&cfg, st, own_cell(e), cell_of(tx, min_y, tz), p.is_some(), dist);
        p
    }

    /// One tick of the old AI's pursuit: the path is replaced when the cadence says so (a mob that arrived keeps `None` and waits).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn dmd_old_pursue(&mut self, e: &EntityBase, l: &LivingBase, st: &mut DmdMobState, cfg: AiCfg, t: u64, range: f32, path: &mut Option<Path>) {
        let Some((tx, _, tz, _, min_y, _)) = self.target_body(t) else { return };
        let done = path.as_ref().is_none_or(|p| p.is_done());
        if !self.dmd_repath_due(&cfg, st, own_cell(e), cell_of(tx, min_y, tz), done) {
            return;
        }
        *path = self.dmd_old_search(e, l, st, cfg, t, range);
    }

    /// The old AI waiting at the approach point: `MobEntity.aiTick` without its random turns and looks, facing the target.
    pub(super) fn dmd_old_hold(&mut self, e: &mut EntityBase, l: &mut LivingBase, t: u64) {
        l.far_from_player_ticks += 1;
        l.sideways_speed = 0.0;
        l.forward_speed = 0.0;
        self.check_despawn(e, l);
        self.mob_look_at(e, l, t, 30.0, 30.0);
        if l.in_water || self.is_in_lava(e) {
            l.jumping = true;
        }
    }

    // ---- the new AI (zombie, creeper, skeleton, witch) ----

    /// `navigation.moveTo(target, speed)` of a goal, on the cadence and in the approach mode: a partial path leads to the approach point, no path
    /// at all stops the navigation (the mob waits where it is).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn dmd_pursue_nav(&mut self, e: &EntityBase, l: &LivingBase, nav: &mut Navigation, st: &mut DmdMobState, cfg: AiCfg, aim: (f64, f64, f64), speed: f64, safe_fall: i32) {
        if !self.nav_can_update(e, l, nav) {
            return;
        }
        let target = cell_of(aim.0, aim.1, aim.2);
        let own = own_cell(e);
        if !self.dmd_repath_due(&cfg, st, own, target, nav.is_done()) {
            return;
        }
        let range = l.follow_range() as f32;
        self.dmd_search_on(cfg, range);
        let p = self.nav_find_path_entity(e, l, nav, aim, safe_fall);
        self.dmd_search_off();
        let dist = ((e.x - aim.0) * (e.x - aim.0) + (e.y - aim.1) * (e.y - aim.1) + (e.z - aim.2) * (e.z - aim.2)).sqrt();
        self.dmd_repathed(&cfg, st, own, target, p.is_some(), dist);
        match p {
            Some(p) => {
                self.nav_move_along(e, l, nav, p, speed);
            }
            None => nav.path = None,
        }
    }
}
