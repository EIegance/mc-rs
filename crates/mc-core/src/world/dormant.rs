//! DORMANT-MOBS (SPX `dormant-mobs`, `crowd-push-cap`; default on for a dedicated server, off in `World::new`): the AI work of a mob that
//! cannot get anywhere is skipped, and the push work of a crammed crowd is cut down. Both are invisible in play by construction:
//!
//! **Dormant mob.** A zombie or a creeper (the kinds whose only target goal is the path-searching melee attack) goes to sleep when
//! - the path memo answers its attack-target search again (`PathMemo::hit`: the same start cell and target cell as at least two searches before, so it
//!   has stood in its cell through them), and the answer is either "no path" (`PathFinder.findPath` returned null: the mob stands at the reachable
//!   cell nearest its target, `MeleeAttackGoal.canStart` is false, and the goals that run instead are wander and the idle looks), or a path it is
//!   following with the melee goal active and cannot walk, because
//! - it is crammed (at least [`CRAM_MIN`] pushable entities overlapped it at its last push scan), where a wander step goes nowhere;
//! - it stands on the ground, dry, not burning, unhurt, without rider or vehicle, no creeper fuse; the active goals are idle looks (and the melee goal
//!   in the second case) only; and neither a player nor its target is within [`WAKE_RADIUS`] blocks (the reach of the melee, of a spider's leap, of a
//!   creeper's swell and of `LookAtPlayerGoal` are all far inside it).
//!
//! An asleep mob still runs everything else of its tick: `checkDespawn`, the look-around idle goal (the same `Random` draws), the melee goal's look
//! at its target, the navigation and the movement and look controls (it goes on pressing along its path), gravity, movement, the push, damage, fire,
//! drowning, ambient sounds. It skips the target selector and every goal check but `LookAround`: no path search, no wander roll, no melee re-search.
//!
//! It wakes (the next full tick runs the whole AI) when: its health changed or an attacker is set (damage), it is on fire, in water or in the
//! air, rides or is ridden, its cell or its target's cell changed, its target changed or died, a player or its target comes within the radius,
//! it is no longer crammed, the navigation is done or the melee goal stopped (chasing sleep), the memo entry it rests on was replaced or one of the
//! 16-block sections that search read got a new content stamp (a block placed or broken, a door toggled, a chunk reloaded), or [`RECHECK_TICKS`]
//! entity ticks passed (the safety re-check: it then runs the full AI and sleeps again at the first confirming memo answer). The cell, health and
//! state checks run every tick, the player, target and stamp checks every [`SLOW_MASK`] + 1 ticks (a player moves 1.1 blocks in them, the radius
//! leaves 8 blocks of margin over the longest reach).
//!
//! **Crowd push cap.** `push_away_colliding` of a mob that overlapped at least 8 (24) others at its last scan scans only every 2nd (4th) tick,
//! with the push 2 (4) times as strong: the pushes are linear in the velocity, so the displacement over a period is the same, and each
//! mob still gets the pushes of the neighbours' scans. Iron golems (their push draws a `Random`) and players are not capped.
use super::*;
use super::ai::Navigation;
use super::mobs::AnimalCtx;
use crate::entity::{Dormancy, Entity, EntityBase, Goal, GoalSelector, LivingBase, MobBase, MobKind};
use crate::math_helper::floor_d;

/// A player or the target this close (blocks, 3-D) keeps a mob awake.
pub const WAKE_RADIUS: f64 = 10.0;
/// Overlapping entities at the last push scan needed to go to sleep, and below which an asleep mob wakes.
pub const CRAM_MIN: u8 = 3;
pub const CRAM_KEEP: u8 = 2;
/// Entity ticks between the safety re-checks (`World::dormant_recheck`'s default).
pub const RECHECK_TICKS: i32 = 20;
/// The slow checks run when `(ticks + id) & SLOW_MASK == 0`.
pub const SLOW_MASK: i32 = 3;
/// Overlaps at which the push scan runs every 2nd / 4th tick.
pub const PUSH_HALF_AT: u8 = 8;
pub const PUSH_QUARTER_AT: u8 = 24;

/// The two switches (the server rows `dormant-mobs` and `crowd-push-cap`). `OFF` (the `World::new` value) is vanilla.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MobPerf {
    pub dormant: bool,
    pub push_cap: bool,
}

impl MobPerf {
    pub const OFF: MobPerf = MobPerf { dormant: false, push_cap: false };
    pub const ON: MobPerf = MobPerf { dormant: true, push_cap: true };
}

/// Counters of the two extensions (the probe's and the tests' proof that they acted).
#[derive(Clone, Copy, Debug, Default)]
pub struct MobPerfStats {
    /// Push scans made / skipped by the crowd cap by mobs with a push context.
    pub push_scans: u64,
    pub push_skips: u64,
    /// Full AI ticks of the kinds that can sleep, and ticks they slept through.
    pub awake_ticks: u64,
    pub asleep_ticks: u64,
    /// Sleeps ended by a wake condition (including the safety re-check).
    pub wakes: u64,
    /// Sleeps begun: on a "no path" answer, and behind a crowd on a path the mob cannot walk.
    pub sleeps: u64,
    pub sleeps_chasing: u64,
}

/// What `animal_tick` hands the push of the mob it ticks: whether the cap is on, the crowd count of its last scan, and (on the way back) the count
/// of this tick's scan.
#[derive(Clone, Copy, Debug)]
pub(super) struct PushCtx {
    pub cap: bool,
    pub crowd: u8,
    pub scanned: bool,
}

/// The kinds that can sleep: the new-AI monsters whose chase is the path-searching `MeleeAttackGoal` alone (a skeleton shoots without a
/// path, so a blocked one is not idle).
pub(super) fn dormant_kind(k: MobKind) -> bool {
    matches!(k, MobKind::Zombie | MobKind::Creeper)
}

/// The scan period of the push for a mob that overlapped `crowd` others.
pub(super) fn push_period(crowd: u8) -> i32 {
    if crowd >= PUSH_QUARTER_AT {
        4
    } else if crowd >= PUSH_HALF_AT {
        2
    } else {
        1
    }
}

impl World {
    /// The two switches; keeps the path memo recording its "no path" answers while the dormant one is on.
    pub fn set_mob_perf(&mut self, p: MobPerf) {
        self.mob_perf = p;
        self.path_memo.record_hits = p.dormant;
        self.path_memo.hit = None;
    }

    /// The search start cell of `find_path` for `e` (not in water).
    fn dormant_cell(e: &EntityBase) -> (i32, i32, i32) {
        (floor_d(e.shape.min_x), floor_d(e.shape.min_y + 0.5), floor_d(e.shape.min_z))
    }

    /// The target cell `find_path` computes for a search of `e` towards entity `t`.
    fn dormant_target_cell(&self, e: &EntityBase, t: u64) -> Option<(i32, i32, i32)> {
        let (tx, _, tz, _, min_y, _) = self.target_body(t)?;
        let half = (e.width / 2.0f32) as f64;
        Some((floor_d(tx - half), floor_d(min_y), floor_d(tz - half)))
    }

    /// A player, or the target `t`, within the wake radius of `e`.
    fn dormant_company(&self, e: &EntityBase, t: u64) -> bool {
        let r2 = WAKE_RADIUS * WAKE_RADIUS;
        let near = |x: f64, y: f64, z: f64| {
            let (dx, dy, dz) = (x - e.x, y - e.y, z - e.z);
            dx * dx + dy * dy + dz * dz < r2
        };
        if self.target_body(t).is_some_and(|(x, y, z, ..)| near(x, y, z)) {
            return true;
        }
        self.player_ids.iter().any(|id| matches!(self.entity_map.get(id), Some(Entity::Player(p)) if near(p.base.x, p.base.y, p.base.z)))
    }

    /// The state that must hold for a mob to sleep or to stay asleep, apart from its target and crowd.
    fn dormant_calm(e: &EntityBase, l: &LivingBase) -> bool {
        e.on_ground && !l.in_water && e.on_fire_timer <= 0 && e.vehicle.is_none() && e.rider.is_none() && l.attacker.is_none() && !l.creeper_fuse.is_some_and(|f| f > 0)
    }

    /// Start of an AI tick: whether the mob sleeps through it (then the caller skips the target selector and runs only the idle look goals).
    /// Clears the sleep when a wake condition holds.
    pub(super) fn dormant_asleep(&mut self, e: &EntityBase, l: &LivingBase, m: &mut MobBase, nav: &mut Navigation, g: &GoalSelector, ax: &AnimalCtx) -> bool {
        if !m.dorm.asleep {
            return false;
        }
        let d = m.dorm;
        let wake = !dormant_kind(ax.kind)
            || (d.chasing && (nav.is_done() || !Self::melee_active(g)))
            || ax.dmd.is_some()
            || ax.hunter
            || e.ticks.wrapping_sub(d.recheck_at) >= 0
            || l.health != d.health
            || !Self::dormant_calm(e, l)
            || m.attack_target != Some(d.target)
            || m.crowd < CRAM_KEEP
            || Self::dormant_cell(e) != d.cell
            || (e.ticks.wrapping_add(e.id as i32) & SLOW_MASK == 0 && !self.dormant_still_valid(e, &d));
        if wake {
            m.dorm.asleep = false;
            self.mob_perf_stats.wakes += 1;
        } else {
            self.mob_perf_stats.asleep_ticks += 1;
            if d.chasing && e.ticks & 7 == 0 {
                // (the melee goal's re-searches would refresh the navigation's stuck check, which clears a path that made no 1.5 blocks in 100 ticks)
                self.nav_refresh_stuck(e, l, nav);
            }
        }
        !wake
    }

    /// The slow checks of a sleeping mob: the target alive and in its cell, nobody near, the "no path" entry's sections unchanged.
    fn dormant_still_valid(&mut self, e: &EntityBase, d: &Dormancy) -> bool {
        self.entity_alive(d.target)
            && self.dormant_target_cell(e, d.target) == Some(d.target_cell)
            && !self.dormant_company(e, d.target)
            && self.path_memo.entry_valid(&self.chunks, d.key_hash, d.serial, d.cell, d.target_cell)
    }

    fn melee_active(g: &GoalSelector) -> bool {
        g.active.iter().any(|&i| matches!(g.goals[i].1, Goal::MeleeAttack { .. }))
    }

    /// End of a full AI tick: a mob whose target search was just answered by a stored memo entry (the same answer again: it has stood in this cell
    /// through at least two re-searches), that is crammed and calm, with nothing but idle looks and the melee goal active, goes to sleep. The answer is
    /// "no path" (the melee goal cannot start) or a path the mob follows and cannot walk (the goal is active, the crowd blocks it).
    pub(super) fn dormant_after_ai(&mut self, e: &EntityBase, l: &LivingBase, m: &mut MobBase, nav: &Navigation, g: &GoalSelector, ax: &AnimalCtx) {
        let hit = self.path_memo.hit.take();
        // (DEEP-HUNT: a hunter in the Deep never sleeps)
        if ax.dmd.is_some() || ax.hunter || !dormant_kind(ax.kind) {
            return;
        }
        self.mob_perf_stats.awake_ticks += 1;
        let Some(h) = hit else { return };
        let Some(t) = m.attack_target else { return };
        if h.entity != e.id || m.crowd < CRAM_MIN || h.start != Self::dormant_cell(e) || !Self::dormant_calm(e, l) {
            return;
        }
        if !g.active.iter().all(|&i| matches!(g.goals[i].1, Goal::LookAround { .. } | Goal::MeleeAttack { .. })) {
            return;
        }
        // (a path answer needs the melee goal running on a path left to walk; a no-path answer needs it not running)
        if h.has_path != Self::melee_active(g) || (h.has_path && nav.is_done()) {
            return;
        }
        if !self.entity_alive(t) || self.dormant_target_cell(e, t) != Some(h.target) || self.dormant_company(e, t) {
            return;
        }
        self.mob_perf_stats.sleeps += u64::from(!h.has_path);
        self.mob_perf_stats.sleeps_chasing += u64::from(h.has_path);
        m.dorm = Dormancy {
            asleep: true,
            chasing: h.has_path,
            key_hash: h.slot,
            serial: h.serial,
            cell: h.start,
            target_cell: h.target,
            target: t,
            health: l.health,
            recheck_at: e.ticks.wrapping_add(self.dormant_recheck),
        };
    }
}
