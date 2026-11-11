//! The world-side runtime of Dynamic Mob Difficulty (design 1.1): the shared config, the reload epoch, the exempt set and the
//! extension's own Random. `World.dmd` is `None` (the default) with the extension off.

use super::config::DmdConfig;
use mc_jvm::JavaRandom;
use std::collections::HashSet;
use std::sync::Arc;

/// Mixed into the world seed for [`DmdWorld::random`] (the extension never draws a vanilla Random).
pub const RANDOM_SEED_MIX: i64 = 0x444D_445F_5241_4E44;

/// How many ticks vanilla's `TrackTargetGoal` keeps a target it cannot see (`time_without_visibility > 60` drops it).
pub const VANILLA_MEMORY: i32 = 60;

/// The weight of the newest per-tick displacement in the aim's velocity estimate.
pub const AIM_SMOOTHING: f64 = 0.35;

/// Mixed into the world seed for [`DmdWorld::ai_random`] (the pursuit refresh's own stream, so the draws of the other abilities never shift).
pub const AI_SEED_MIX: i64 = 0x444D_445F_4149_5F52;

/// The key of the modifiers now on a mob: the target's entity id, its (capped) level and the reload epoch (design 2.1).
pub type AppliedKey = (u64, i32, u32);

/// The most waypoints of the walk to the take-off cell.
pub const MAX_ROUTE: usize = 10;

/// The parkour leap of a mob (design 4.3): none, walking to the take-off edge, or in the air.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum LeapState {
    #[default]
    None,
    /// Walking to the take-off cell by the first `len` of `route` (block x, block z, the standing height there; `at` is the next one to
    /// reach), then to `edge` (x, z) along `dir` on the ground of height `cell_top`; `block` is the landing block column, `aim` the point of
    /// it to land on, `land_top` its top.
    Approach {
        route: [(i32, i32, f32); MAX_ROUTE],
        len: u8,
        at: u8,
        cell_top: f64,
        edge: (f64, f64),
        dir: (f64, f64),
        block: (i32, i32),
        aim: (f64, f64),
        land_top: f64,
        ticks: i32,
        /// The ticks the whole approach may take before the plan is given up.
        limit: i32,
    },
    /// Flying along `dir` with a full forward input; `airborne` once the feet have left the ground.
    Air { dir: (f64, f64), ticks: i32, airborne: bool },
}

/// Per mob state (design 2.3; `Copy`, never saved, never part of an estate dump). Later slices add the ability state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DmdMobState {
    /// The index of the mob's kind in [`super::MOBS`].
    pub mob: u8,
    /// The key the modifiers on the mob were computed for (`None`: none are on it).
    pub applied: Option<AppliedKey>,
    /// The damage bonus its arrows get (0 = vanilla arrows): `damage.arrows` and a skeleton.
    pub arrow_bonus: f64,
    /// The factor its arrows' launch speed is multiplied by (1.0 = vanilla): `arrow-speed.*` and a skeleton.
    pub arrow_speed: f64,
    /// The extra detection range (blocks) of the applied target's level, for every kind (the old AI has no follow-range attribute).
    pub detection: f64,
    /// Through-wall tracking is unlocked for the applied target (design 4.2).
    pub tracking: bool,
    /// Consecutive ticks the target was not in sight (counted while `tracking`).
    pub unseen: i32,
    /// Ticks until the next ping (a ping is taken when it reaches 0).
    pub ping_timer: i32,
    /// The last ping: the target's feet position at that time plus the inaccuracy offset.
    pub ping_pos: Option<(f64, f64, f64)>,
    /// A ping was taken this tick (the goals re-path to it).
    pub ping_due: bool,
    /// The creeper lunge is unlocked for the applied target (a creeper only, design 4.4).
    pub lunge: bool,
    /// Ticks until this creeper may lunge again.
    pub lunge_cooldown: i32,
    /// The skeleton burst is unlocked for the applied target (a skeleton only, design 4.5).
    pub burst: bool,
    /// Follow-up arrows of the running burst still to fire.
    pub burst_left: i32,
    /// Ticks until the next follow-up arrow.
    pub burst_timer: i32,
    /// The explosion power this creeper adds to vanilla's (0 = vanilla), from the applied target's level.
    pub blast_bonus: f64,
    /// The improved aim is unlocked for the applied target (a skeleton only).
    pub aim: bool,
    /// The factor the arrow spread is multiplied by with the improved aim.
    pub aim_scale: f64,
    /// The target's horizontal position at the previous AI tick (the aim's velocity estimate).
    pub aim_prev: Option<(f64, f64, i64)>,
    /// The estimated horizontal velocity of the target, blocks per tick.
    pub aim_vel: (f64, f64),
    /// The parkour leap is unlocked for the applied target (a new-AI kind only, design 4.3).
    pub parkour: bool,
    /// The running leap.
    pub leap: LeapState,
    /// Ticks until the next jump search (0: search now).
    pub parkour_check: i32,
    /// The smarter pursuit (approach point, hold, cadence, memory) is unlocked for the applied target (every kind but the blaze).
    pub ai: bool,
    /// Ticks until the next re-path decision.
    pub repath_cd: i32,
    /// The cell of the target the last search aimed at, and the mob's own cell then.
    pub tgt_cell: (i32, i32, i32),
    pub own_cell: (i32, i32, i32),
    /// Decisions taken while waiting with nothing moved (every fourth one searches anyway: the world may have changed).
    pub idle_checks: u8,
    /// Where the applied target was last in sight (a cell), for the memory.
    pub last_seen: Option<(i32, i32, i32)>,
}

impl DmdMobState {
    /// The state of a fresh mob of the kind at `mob` in [`super::MOBS`]: nothing applied.
    pub fn new(mob: u8) -> DmdMobState {
        DmdMobState { mob, applied: None, arrow_bonus: 0.0, arrow_speed: 1.0, detection: 0.0, tracking: false, unseen: 0, ping_timer: 0, ping_pos: None, ping_due: false, lunge: false, lunge_cooldown: 0, burst: false, burst_left: 0, burst_timer: 0, blast_bonus: 0.0, aim: false, aim_scale: 1.0, aim_prev: None, aim_vel: (0.0, 0.0), parkour: false, leap: LeapState::None, parkour_check: 0, ai: false, repath_cd: 0, tgt_cell: (i32::MIN, 0, 0), own_cell: (i32::MIN, 0, 0), idle_checks: 0, last_seen: None }
    }

    /// One AI tick (world tick `now`) of the improved aim: the target stands at (`x`, `z`). The velocity is an exponential average of the
    /// per-tick displacement; a gap in the observations or a jump of more than 4 blocks (a teleport) restarts it.
    pub fn aim_observe(&mut self, x: f64, z: f64, now: i64) {
        if let Some((px, pz, then)) = self.aim_prev {
            let (dx, dz) = (x - px, z - pz);
            if now - then != 1 || dx * dx + dz * dz > 16.0 {
                self.aim_vel = (0.0, 0.0);
            } else {
                self.aim_vel = (self.aim_vel.0 + (dx - self.aim_vel.0) * AIM_SMOOTHING, self.aim_vel.1 + (dz - self.aim_vel.1) * AIM_SMOOTHING);
            }
        }
        self.aim_prev = Some((x, z, now));
    }

    /// Forgets the aim's velocity estimate (the target changed, or the ability was lost).
    pub fn reset_aim(&mut self) {
        self.aim_prev = None;
        self.aim_vel = (0.0, 0.0);
    }

    /// Forgets the sight counter and the pings (the target changed, or it is in sight again).
    pub fn reset_tracking(&mut self) {
        self.unseen = 0;
        self.ping_timer = 0;
        self.ping_pos = None;
        self.ping_due = false;
    }

    /// Drops a running leap and the search countdown (the target changed, or the ability was lost).
    pub fn reset_leap(&mut self) {
        self.leap = LeapState::None;
        self.parkour_check = 0;
    }

    /// Forgets the pursuit's cadence and memory (the target changed, or the ability was lost).
    pub fn reset_pursuit(&mut self) {
        self.repath_cd = 0;
        self.tgt_cell = (i32::MIN, 0, 0);
        self.own_cell = (i32::MIN, 0, 0);
        self.idle_checks = 0;
        self.last_seen = None;
    }

    /// Drops a running burst (the goal stopped, or the target changed).
    pub fn reset_burst(&mut self) {
        self.burst_left = 0;
        self.burst_timer = 0;
    }

    /// One tick of the through-wall tracking (design 4.2) for a target that `sees` says is in sight or not. Returns true when a ping
    /// must be taken now: the target has been out of sight for more than vanilla's own 60 ticks, and then every `refresh` ticks
    /// (the first one at tick 61). Seeing the target again resets everything.
    pub fn sight_step(&mut self, sees: bool, refresh: i32) -> bool {
        self.ping_due = false;
        if sees {
            self.reset_tracking();
            return false;
        }
        self.unseen = self.unseen.saturating_add(1);
        if self.unseen <= VANILLA_MEMORY {
            return false;
        }
        self.ping_timer -= 1;
        if self.ping_timer <= 0 {
            self.ping_timer = refresh;
            self.ping_due = true;
        }
        self.ping_due
    }

    /// Is the mob past vanilla's window with a ping to walk to (the goals then aim at the ping instead of the target)?
    pub fn pinging(&self) -> Option<(f64, f64, f64)> {
        if self.tracking && self.unseen > VANILLA_MEMORY {
            self.ping_pos
        } else {
            None
        }
    }
}

#[derive(Debug)]
pub struct DmdWorld {
    pub config: Arc<DmdConfig>,
    /// Bumped by every config or exemption change: each mob re-applies its modifiers when it differs from the one it applied.
    pub epoch: u32,
    /// The exempt usernames, lower-cased.
    pub exempt: HashSet<String>,
    /// The extension's own Random (tracking pings, leap noise, lunge chance); seeded `world seed ^ RANDOM_SEED_MIX`.
    pub random: JavaRandom,
    /// The pursuit refresh's own Random (re-path countdowns); seeded `world seed ^ AI_SEED_MIX`.
    pub ai_random: JavaRandom,
    /// The largest detection bonus (blocks) among the online non-exempt players this tick; 0 = the vanilla query.
    pub max_detect_bonus: f64,
    /// Parkour statistics: jump searches run, leaps started (tests and the tick-cost bench read them).
    pub parkour_searches: u64,
    pub parkour_leaps: u64,
    /// Path searches made in the pursuit's approach mode (tests and the tick-cost bench read it).
    pub ai_searches: u64,
}

impl DmdWorld {
    /// The runtime of a world with `seed`, starting from `config` (its `exempt.players` become the exempt set).
    pub fn new(config: Arc<DmdConfig>, seed: i64) -> DmdWorld {
        let exempt = config.exempt_players.iter().map(|n| n.to_lowercase()).collect();
        DmdWorld { config, epoch: 0, exempt, random: JavaRandom::new(seed ^ RANDOM_SEED_MIX), ai_random: JavaRandom::new(seed ^ AI_SEED_MIX), max_detect_bonus: 0.0, parkour_searches: 0, parkour_leaps: 0, ai_searches: 0 }
    }

    /// Replaces the config (a `/mobdifficulty reload`): the exempt set follows it and every mob re-applies.
    pub fn set_config(&mut self, config: Arc<DmdConfig>) {
        self.exempt = config.exempt_players.iter().map(|n| n.to_lowercase()).collect();
        self.config = config;
        self.epoch = self.epoch.wrapping_add(1);
    }

    /// Does the system scale the kind of this mob (`mobs=`)?
    pub fn mob_on(&self, st: &DmdMobState) -> bool {
        self.config.mob_enabled(super::MOBS[st.mob as usize])
    }

    /// Is this username exempt (case-insensitive)?
    pub fn is_exempt(&self, name: &str) -> bool {
        self.exempt.contains(&name.to_lowercase())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_runtime_takes_the_exempt_list_and_a_seeded_random() {
        let cfg = DmdConfig { exempt_players: vec!["alice".into()], ..DmdConfig::default() };
        let d = DmdWorld::new(Arc::new(cfg), 12345);
        assert!(d.is_exempt("Alice") && !d.is_exempt("bob"));
        assert_eq!((d.epoch, d.max_detect_bonus), (0, 0.0));
        let same = JavaRandom::new(12345 ^ RANDOM_SEED_MIX);
        assert_eq!(d.random.internal_seed(), same.internal_seed());
        assert_ne!(DmdWorld::new(Arc::new(DmdConfig::default()), 1).random.internal_seed(), DmdWorld::new(Arc::new(DmdConfig::default()), 2).random.internal_seed());
    }

    #[test]
    fn set_config_bumps_the_epoch_and_replaces_the_exempt_set() {
        let mut d = DmdWorld::new(Arc::new(DmdConfig { exempt_players: vec!["alice".into()], ..DmdConfig::default() }), 0);
        d.set_config(Arc::new(DmdConfig { exempt_players: vec!["bob".into()], ..DmdConfig::default() }));
        assert_eq!(d.epoch, 1);
        assert!(!d.is_exempt("alice") && d.is_exempt("BOB"));
    }

    #[test]
    fn a_target_in_sight_keeps_the_counters_at_zero() {
        let mut st = DmdMobState::new(0);
        for _ in 0..100 {
            assert!(!st.sight_step(true, 40));
        }
        assert_eq!((st.unseen, st.ping_timer, st.ping_pos, st.ping_due), (0, 0, None, false));
    }

    #[test]
    fn pings_start_after_vanillas_60_unseen_ticks_and_repeat_every_refresh_ticks() {
        let mut st = DmdMobState::new(0);
        st.tracking = true;
        let mut pings = Vec::new();
        for tick in 1..=200 {
            if st.sight_step(false, 40) {
                pings.push(tick);
            }
        }
        assert_eq!(pings, vec![61, 101, 141, 181], "the first at 61, then every 40");
        assert_eq!(st.unseen, 200);
        // a window of 1 ping per tick for refresh 1
        let mut st = DmdMobState::new(0);
        let n = (1..=70).filter(|_| st.sight_step(false, 1)).count();
        assert_eq!(n, 10);
    }

    #[test]
    fn seeing_the_target_again_resets_the_window_and_the_ping() {
        let mut st = DmdMobState::new(0);
        st.tracking = true;
        for _ in 0..70 {
            st.sight_step(false, 40);
        }
        st.ping_pos = Some((1.0, 2.0, 3.0));
        assert_eq!(st.pinging(), Some((1.0, 2.0, 3.0)));
        assert!(!st.sight_step(true, 40));
        assert_eq!((st.unseen, st.pinging()), (0, None));
        // the window starts again: no ping for 60 ticks
        assert_eq!((1..=60).filter(|_| st.sight_step(false, 40)).count(), 0);
        assert!(st.sight_step(false, 40));
    }

    #[test]
    fn pinging_needs_tracking_and_the_end_of_vanillas_window() {
        let mut st = DmdMobState::new(0);
        st.ping_pos = Some((1.0, 2.0, 3.0));
        st.unseen = 61;
        assert_eq!(st.pinging(), None, "not unlocked");
        st.tracking = true;
        assert_eq!(st.pinging(), Some((1.0, 2.0, 3.0)));
        st.unseen = 60;
        assert_eq!(st.pinging(), None, "vanilla's own window");
    }
}
