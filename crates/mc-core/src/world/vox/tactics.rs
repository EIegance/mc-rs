//! VOX guard tactics (`docs/extensions/villagers/TACTICS.md`): where a guard stands in a fight and when it moves, on top of the bow rules (`fletcher.rs`, slice H3: which
//! weapon is in the hand is theirs, never decided here). A guard picks one stance per engagement, from what is true at that moment (its post, the height, the alarm, its
//! health, what the enemy is and whom it is after) and a mood roll per guard, enemy and day, so the same guard does not answer every fight the same way:
//!
//! - `HoldWall`: on its post, 3+ blocks above the enemy, with a bow: it stays up there and shoots.
//! - `ManWall`: the alarm rings, its high post is near and the enemy still far: it runs to the post first.
//! - `StandGround`: near its post, the enemy coming on: it plants itself and lets the enemy come (not every time: the mood roll), then fights.
//! - `FallBack`: badly hurt with the enemy on it: once per fight it breaks off to its post (or the bell) and turns round there.
//! - `Watch`: the fight is over: it stays where it held for a few seconds before the schedule has it back.
//!
//! Everything else is `Free`: the attack goal's own chase, as before this file. Part of the villager overhaul (`vox-guards`): no setting of its own (user 2026-11-16),
//! the numbers are the constants below. With the overhaul off no function here does anything (`self.vox` is `None`), no Random draw is made or skipped.
//!
//! Cost: a guard without a target and without a record costs one map lookup a tick. A fighting guard runs the O(1) situation build every `BEAT` ticks (entity lookups by
//! id, no entity query, no block scan; one cached line-of-sight check while it holds a wall). The hold cell is found once, at the choice.
//!
//! Hooks in shared files (each marked `VOX-TACTICS hook`): `world/mobs.rs` (the tick after `vox_archer_tick`; the pursuit of the melee and of the ranged goal),
//! `guards.rs` (`vox_guard_pick`: the watch), `duty.rs` (`vox_alarm_here` visibility), `vox_ext/mod.rs` (`VoxRuntime.tactics`), `vox/mod.rs` (`pub mod tactics`).

use super::super::ai::Navigation;
use super::*;
use crate::vox_ext::beats::mix;
use crate::vox_ext::types::{duty, flag};

// ---- the tuning numbers (plain constants: the tactics are part of the overhaul, not settings) ----
/// Ticks between two looks of a fighting guard at its situation.
pub const BEAT: i64 = 10;
/// A free guard with a target thinks again about a stance every this many ticks.
pub const RECONSIDER: i64 = 40;
/// Blocks a guard must stand above the enemy's feet for a wall stance (the bow rule's own height).
pub const HIGH: f64 = 3.0;
/// Horizontal blocks from its post within which a guard counts as standing on it.
pub const AT_POST: f64 = 2.5;
/// `HoldWall`: ticks without sight of the enemy (it is under the wall or behind a house) before the guard comes down.
pub const WALL_BLIND: i64 = 60;
/// `ManWall`: the post is at most this far, the enemy at least this far, and the run is given up after this many ticks or with the enemy this close.
pub const MAN_WALL_RANGE: f64 = 24.0;
pub const MAN_WALL_ENEMY_MIN: f64 = 10.0;
pub const MAN_WALL_ABORT: f64 = 5.0;
pub const MAN_WALL_TICKS: i64 = 200;
/// `StandGround`: the enemy is between these distances and about level, the guard at most `STAND_POST` from its post (anywhere during an alarm).
pub const STAND_MIN: f64 = 6.0;
pub const STAND_MAX: f64 = 16.0;
pub const STAND_LEVEL: f64 = 3.0;
pub const STAND_POST: f64 = 8.0;
/// `StandGround`: percent of the engagements a guard stands (calm / alarm); a guard with a bow always stands against a creeper.
pub const STAND_MOOD: u8 = 40;
pub const STAND_MOOD_ALARM: u8 = 70;
/// `StandGround` ends: the enemy is this close (the fight), walked this much further away (the chase), or after `STAND_TICKS` + up to `STAND_EXTRA` ticks (the advance).
pub const STAND_ENGAGE: f64 = 4.5;
pub const STAND_DRIFT: f64 = 3.0;
pub const STAND_TICKS: i64 = 80;
pub const STAND_EXTRA: u64 = 60;
/// A guard with a bow backs off from a creeper that got this close (its one fall-back of the fight).
pub const CREEPER_BACK: f64 = 6.0;
/// `FallBack`: below this share of its health, the enemy within `FALL_NEAR`, a retreat point at least `FALL_MIN_RUN` away; at most `FALL_TICKS`.
pub const FALL_HEALTH: f32 = 0.30;
pub const FALL_NEAR: f64 = 5.0;
pub const FALL_MIN_RUN: f64 = 4.0;
pub const FALL_TICKS: i64 = 100;
/// Ticks after a stand or a wall hold ended before the guard stands again (so one fight has one stand).
pub const HOLD_COOLDOWN: i64 = 400;
/// `Watch`: after a hold of at least `WATCH_MIN_FIGHT` ticks the guard stays `WATCH_TICKS` + up to `WATCH_EXTRA` ticks.
pub const WATCH_MIN_FIGHT: i64 = 40;
pub const WATCH_TICKS: i64 = 60;
pub const WATCH_EXTRA: u64 = 60;
/// A record without a target is forgotten after this many ticks (a new fight then has its fall-back again); the map is pruned this often.
pub const FORGET: i64 = 200;
pub const PRUNE: i64 = 1200;
/// Speed factors of the walks (the attack goal's is `guards::COMBAT_SPEED`; the playtest of 0.7.16 found 1.0 and 1.2 far too fast).
pub const SPEED_RUN: f64 = super::guards::COMBAT_SPEED;
pub const SPEED_HOLD: f64 = super::guards::COMBAT_SPEED;
/// A guard this close (horizontal) to its hold cell stands still.
pub const ARRIVE: f64 = 1.2;
/// VOX-FIGHT-RB1: a guard with no target that stepped out of a creeper's range stays out while the creeper is within this many blocks past the range (it does not walk
/// back to its round into the range and out again: A5's path per kill).
pub const EVADE_HOLD: f64 = 3.0;
/// VOX-FIGHT-POLISH: a guard lets a melee monster that comes at it walk the last blocks into its blow (whoever closes the gap is struck first): it holds while the
/// monster is within this many blocks (flat) and out of reach, at most [`RECEIVE_MAX`] ticks in a row.
pub const RECEIVE: f64 = 3.5;
pub const RECEIVE_MAX: i64 = 30;
/// Blocks a tick the monster must come on at the guard for the hold.
pub const RECEIVE_CLOSING: f64 = 0.03;
/// No hold with another monster of the board within this many blocks of the guard.
pub const RECEIVE_CROWD: f64 = 5.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stance {
    /// The attack goal moves the guard (the code before this file).
    #[default]
    Free,
    HoldWall,
    ManWall,
    StandGround,
    FallBack,
    /// No target: the guard stays at `at` until `until`.
    Watch,
}

impl Stance {
    /// The stances that pin the guard to its cell while it has its target (the pursuit hooks).
    pub fn pins(self) -> bool {
        matches!(self, Stance::HoldWall | Stance::ManWall | Stance::StandGround | Stance::FallBack)
    }
}

/// What moved a fighting guard last (VOX-FIGHT-RB1, review slice 1): the record's intent, in priority order. Only the debug dump and the tests read it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Intent {
    /// No fight move this tick (the record waits for its forget).
    #[default]
    Idle,
    /// Out of a creeper's blast range (a lit fuse; with no target also 6.5 from an unlit one): [`Fight::back`].
    Evade,
    /// An archer's walk to a line of sight on its target: [`Fight::go`].
    Vantage,
    /// A pinning stance (`HoldWall`, `ManWall`, `StandGround`, `FallBack`).
    Stance,
    /// The attack goal's own chase.
    Chase,
    /// VOX-FIGHT-POLISH: a melee monster comes at the guard: it stands and lets it walk into its blow ([`RECEIVE`]).
    Receive,
    /// No target: the watch after a fight.
    Watch,
}

/// One guard's fight record (VOX-FIGHT-RB1, review slice 1: the `Tactic` of `vox-tactics`, generalised). The record owns a fighting guard's movement: every mover of a
/// fight (the creeper step-out, the archer's walk to a line of sight, the stances, the watch) keeps its state here, and the one executor [`World::vox_tactics_move`]
/// (the pursuit hook of the attack goals) or, with no target, [`World::vox_fight_idle_tick`] (the top of the schedule goal's tick) runs them in priority order; the
/// schedule goal never runs for a guard with a target (`schedule.rs` `vox_goal_can_start`). Runtime only, never saved: a reload starts every guard `Free`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fight {
    pub stance: Stance,
    /// What moved the guard last.
    pub intent: Intent,
    /// `Evade`: the cell out of the blast and the time it is kept to (one cell for the whole fuse, straight back; was `menace.back`).
    pub back: Option<([i32; 3], i64)>,
    /// `Vantage`: an archer's walk to a line of sight, `(target, cell, until)`; `cell == None`: no cell found, no new search before `until` (was `vantage.go`).
    pub go: Option<super::vantage::Go>,
    /// `Vantage`: the searches made from a cell without a line this fight (`vantage::RESEARCH`).
    pub vantage_tries: u8,
    /// The enemy (entity id) the stance was chosen for.
    pub target: u64,
    /// The cell the stance holds or runs to.
    pub at: [i32; 3],
    /// World time the stance began, ends at the latest, and the record was last looked at.
    pub since: i64,
    pub until: i64,
    pub seen: i64,
    /// `HoldWall`: ticks without sight of the enemy. `StandGround`: the distance to the enemy at the start.
    pub blind: i64,
    pub start_dist: f64,
    /// The one fall-back of this fight is used.
    pub fell_back: bool,
    /// No stand before this world time.
    pub no_hold_until: i64,
    /// VOX-FIGHT-POLISH: `Receive`: the tick the guard began to let its target come (0: not holding).
    pub recv: i64,
    /// VOX-FIGHT-POLISH: the point a walk faces this tick (`(x, z)`, the tick): the walk strafes (`World::vox_strafe`).
    pub face: Option<([f64; 2], i64)>,
    /// VOX-FIGHT-POLISH: `Evade` from a creeper that hunted this guard (no bow kit can stop it): it went out of the creeper's follow range and holds out of it.
    pub shake: bool,
}

/// `VoxRuntime.tactics`.
#[derive(Clone, Debug, Default)]
pub struct TacticsRt {
    /// Guard (entity id) -> its fight record. Only guards that fight, just fought or step out of a blast have one.
    pub fights: std::collections::HashMap<u64, Fight>,
    pub pruned: i64,
}

/// What a guard knows at one look (all O(1) to fill).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sit {
    /// The bow rules say this guard can shoot now (`archers::can_shoot_now`: a kit in its post store and the enemy within the bow's reach).
    pub has_bow: bool,
    pub alarm: bool,
    /// Out with its patrol at night: the patrol's leader rules its place, only the fall-back applies.
    pub on_patrol: bool,
    /// Its post (the cell to stand on) and the bell's cell.
    pub post: Option<[i32; 3]>,
    pub bell: Option<[i32; 3]>,
    /// The guard's and the enemy's feet.
    pub pos: (f64, f64, f64),
    pub target: (f64, f64, f64),
    pub health_frac: f32,
    /// 0..99, fixed for this guard, enemy and day.
    pub mood: u8,
    pub target_player: bool,
    /// A skeleton or a witch: standing still in front of it is no plan.
    pub target_ranged: bool,
    pub target_creeper: bool,
    /// The enemy is after somebody else (a villager, another guard): no waiting.
    pub target_on_other: bool,
}

fn horiz(a: (f64, f64, f64), b: (f64, f64, f64)) -> f64 {
    ((a.0 - b.0).powi(2) + (a.2 - b.2).powi(2)).sqrt()
}

pub fn centre(c: [i32; 3]) -> (f64, f64, f64) {
    (c[0] as f64 + 0.5, c[1] as f64, c[2] as f64 + 0.5)
}

fn cell(p: (f64, f64, f64)) -> [i32; 3] {
    [floor_d(p.0), floor_d(p.1), floor_d(p.2)]
}

/// The mood of a guard towards one enemy on one day.
pub fn mood(guard: u64, target: u64, day: i64) -> u8 {
    (mix(guard, target ^ ((day as u64) << 32)) % 100) as u8
}

/// The retreat of a hurt guard: its post, else the bell; far enough to be a retreat and not through the enemy.
fn retreat(s: &Sit) -> Option<[i32; 3]> {
    [s.post, s.bell].into_iter().flatten().find(|c| {
        let c = centre(*c);
        let run = horiz(s.pos, c);
        run >= FALL_MIN_RUN && horiz(s.target, c) > run
    })
}

/// The fall-back, if it is due now (any stance, once per fight).
pub fn fall_back(s: &Sit, t: &Fight) -> Option<[i32; 3]> {
    let d = horiz(s.pos, s.target);
    let creeper = s.target_creeper && s.has_bow && d <= CREEPER_BACK;
    let hurt = s.health_frac < FALL_HEALTH && d <= FALL_NEAR;
    if t.fell_back || t.stance == Stance::FallBack || !(creeper || hurt) {
        return None;
    }
    retreat(s)
}

/// The stance a free guard takes against its enemy: `(stance, cell, latest end)`, `None` to stay free. `prev` is its record so far (the cooldown).
pub fn choose(s: &Sit, prev: &Fight, now: i64) -> Option<(Stance, [i32; 3], i64)> {
    if let Some(c) = fall_back(s, prev) {
        return Some((Stance::FallBack, c, now + FALL_TICKS));
    }
    if s.on_patrol {
        return None;
    }
    let d = horiz(s.pos, s.target);
    if let Some(post) = s.post.filter(|_| s.has_bow) {
        let pc = centre(post);
        // on the wall already: stay up and shoot
        if horiz(s.pos, pc) <= AT_POST && s.pos.1 - s.target.1 >= HIGH {
            return Some((Stance::HoldWall, cell(s.pos), i64::MAX));
        }
        // the alarm, the wall near, the enemy far and further from the post than the guard: up first
        let run = horiz(s.pos, pc);
        if s.alarm && pc.1 - s.target.1 >= HIGH && run > AT_POST && run <= MAN_WALL_RANGE && d > MAN_WALL_ENEMY_MIN && run + 2.0 < horiz(s.target, pc) {
            return Some((Stance::ManWall, post, now + MAN_WALL_TICKS));
        }
    }
    // stand the ground
    if now < prev.no_hold_until || s.target_player || s.target_on_other || (s.target_ranged && !s.has_bow) {
        return None;
    }
    if !(d > STAND_MIN && d <= STAND_MAX) || (s.pos.1 - s.target.1).abs() >= STAND_LEVEL {
        return None;
    }
    let near_post = s.post.is_some_and(|p| horiz(s.pos, centre(p)) <= STAND_POST);
    if !(near_post || s.alarm) {
        return None;
    }
    let sure = s.target_creeper && s.has_bow;
    if sure || s.mood < if s.alarm { STAND_MOOD_ALARM } else { STAND_MOOD } {
        let extra = (u64::from(s.mood) * 7 % (STAND_EXTRA + 1)) as i64;
        return Some((Stance::StandGround, cell(s.pos), now + STAND_TICKS + extra));
    }
    None
}

/// What a look does to a running stance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    Keep,
    /// Back to the attack goal's chase; `true`: with the stand cooldown.
    Free(bool),
    Become(Stance),
}

/// One look of a guard in a pinning stance (`t.blind` already counts this look). The fall-back is checked by the caller first.
pub fn step(t: &Fight, s: &Sit, now: i64) -> Next {
    if now >= t.until {
        return Next::Free(true);
    }
    let d = horiz(s.pos, s.target);
    let high = s.pos.1 - s.target.1 >= HIGH;
    match t.stance {
        Stance::HoldWall => {
            // no arrows: down with the sword. The enemy out of sight too long, or up on the wall: down as well.
            if !s.has_bow || t.blind >= WALL_BLIND || !high {
                return Next::Free(true);
            }
            Next::Keep
        }
        Stance::ManWall => {
            if !s.has_bow || d < MAN_WALL_ABORT || s.target_on_other {
                return Next::Free(true);
            }
            if horiz(s.pos, centre(t.at)) <= AT_POST {
                return if high { Next::Become(Stance::HoldWall) } else { Next::Free(true) };
            }
            Next::Keep
        }
        Stance::StandGround => {
            if d <= STAND_ENGAGE || s.target_on_other || d > t.start_dist + STAND_DRIFT {
                return Next::Free(true);
            }
            Next::Keep
        }
        Stance::FallBack => {
            if horiz(s.pos, centre(t.at)) <= AT_POST {
                // (the next reconsider may put it on the wall; the fall-back itself is used up)
                return Next::Free(false);
            }
            Next::Keep
        }
        Stance::Free | Stance::Watch => Next::Keep,
    }
}

impl World {
    /// The bow rules' answer for this guard against this enemy (`archers::can_shoot_now`: the guard carries a kit and the enemy is within the bow's reach).
    fn vox_tactics_bow(v: &VoxVillager, pos: (f64, f64, f64), target: (f64, f64, f64)) -> bool {
        let dist = ((pos.0 - target.0).powi(2) + (pos.1 - target.1).powi(2) + (pos.2 - target.2).powi(2)).sqrt();
        super::archers::can_shoot_now(v.flags & flag::ARCHER != 0, dist, pos.1 - target.1)
    }

    /// The situation of guard `e` against `tid`; `None` when the enemy is gone or the guard is no guard on duty.
    fn vox_tactics_sit(&mut self, e: &EntityBase, l: &LivingBase, ax: &AnimalCtx, tid: u64) -> Option<Sit> {
        let cfg = self.vox.as_ref()?.cfg.clone();
        let v = ax.vil.vox.as_deref()?;
        if v.prof != Prof::Guard || v.bandit || (super::duty::duty_applies(&cfg, v) && v.duty != duty::ON) {
            return None;
        }
        let (tx, _, tz, _, min_y, _) = self.target_body(tid)?;
        let (player, ranged, creeper, on_other) = match self.entity_map.get(&tid) {
            Some(Entity::Player(_)) => (true, false, false, false),
            Some(Entity::PathMob(m)) => {
                (false, matches!(m.kind, MobKind::Skeleton | MobKind::Witch), m.kind == MobKind::Creeper, m.mob.attack_target.is_some_and(|o| o != e.id))
            }
            _ => (false, false, false, false),
        };
        let on_patrol = self.vox_out_on_patrol(&cfg, v);
        // the cell beside the post block a guard stands on (found per look: 12 block reads at most)
        let post = v.job.map(|p| self.vox_approach((p[0], p[1], p[2]))).map(|p| [p.0, p.1, p.2]);
        Some(Sit {
            has_bow: Self::vox_tactics_bow(v, (e.x, e.y, e.z), (tx, min_y, tz)),
            alarm: self.vox_alarm_here(ax),
            on_patrol,
            post,
            bell: v.bell,
            pos: (e.x, e.y, e.z),
            target: (tx, min_y, tz),
            health_frac: if l.max_health > 0.0 { l.health / l.max_health } else { 1.0 },
            mood: mood(e.id, tid, self.day_time / 24000),
            target_player: player,
            target_ranged: ranged,
            target_creeper: creeper,
            target_on_other: on_other,
        })
    }

    /// A patrol member out with its patrol at night (the patrol's leader rules its place and its leash, `patrols.rs`).
    pub(in crate::world) fn vox_out_on_patrol(&self, cfg: &VoxConfig, v: &VoxVillager) -> bool {
        let tod = (self.day_time % 24000) as i32;
        cfg.parts.patrols_on() && v.guard.as_ref().is_some_and(|g| g.patrol != 0 && !g.garrison) && tod >= cfg.guard_patrol_start && tod < cfg.guard_patrol_end
    }

    fn vox_tactics_put(&mut self, id: u64, t: Option<Fight>) {
        let Some(vox) = self.vox.as_mut() else { return };
        match t {
            Some(t) => {
                vox.rt.tactics.fights.insert(id, t);
            }
            None => {
                vox.rt.tactics.fights.remove(&id);
            }
        }
    }

    /// The tactics tick of a villager (`mobs.rs`, after `vox_archer_tick`). A villager without a target and without a record leaves after one lookup.
    pub(in crate::world) fn vox_tactics_tick(&mut self, e: &EntityBase, l: &LivingBase, ax: &AnimalCtx) {
        let Some(vox) = self.vox.as_ref() else { return };
        if !vox.cfg.parts.guards {
            return;
        }
        let now = self.time;
        let rec = vox.rt.tactics.fights.get(&e.id).copied();
        let Some(tid) = ax.attack_target else {
            let Some(mut t) = rec else { return };
            // the fight is over
            if t.stance == Stance::Watch {
                if now >= t.until {
                    t.stance = Stance::Free;
                    t.seen = now;
                    self.vox_tactics_put(e.id, Some(t));
                }
            } else if matches!(t.stance, Stance::HoldWall | Stance::StandGround) && now - t.since >= WATCH_MIN_FIGHT {
                let c = Self::vox_cell_of(e);
                t.stance = Stance::Watch;
                t.at = [c.0, c.1, c.2];
                t.until = now + WATCH_TICKS + (mix(e.id, now as u64) % (WATCH_EXTRA + 1)) as i64;
                t.seen = now;
                self.vox_tactics_put(e.id, Some(t));
            } else if t.stance != Stance::Free {
                t.stance = Stance::Free;
                t.seen = now;
                self.vox_tactics_put(e.id, Some(t));
            } else if now - t.seen >= FORGET {
                self.vox_tactics_put(e.id, None);
            }
            return;
        };
        let same = rec.is_some_and(|t| t.target == tid && t.stance != Stance::Watch);
        if same && (now + e.id as i64) % BEAT != 0 {
            return;
        }
        if now - vox.rt.tactics.pruned >= PRUNE {
            // (records of guards that died or unloaded mid-fight)
            if let Some(vox) = self.vox.as_mut() {
                vox.rt.tactics.pruned = now;
                vox.rt.tactics.fights.retain(|_, t| now - t.seen < PRUNE);
            }
        }
        let Some(s) = self.vox_tactics_sit(e, l, ax, tid) else {
            if let Some(r) = rec {
                // (a step out of a blast under way and an archer's walk to a line of sight are the guard's own, whatever the stance: kept to their end)
                let keep = (r.back.is_some() || r.go.is_some()).then_some(Fight { back: r.back, go: r.go, intent: r.intent, target: r.target, seen: now, ..Default::default() });
                self.vox_tactics_put(e.id, keep);
            }
            return;
        };
        // a new enemy keeps the fight's memory (the used fall-back, the cooldown) and starts free
        let mut t = match rec {
            Some(t) if same => t,
            Some(t) => Fight { stance: Stance::Free, target: tid, since: now, fell_back: t.fell_back, no_hold_until: t.no_hold_until, back: t.back, intent: t.intent, go: t.go.filter(|g| g.0 == tid), ..Default::default() },
            None => Fight { target: tid, since: now, ..Default::default() },
        };
        t.seen = now;
        let free = |t: &mut Fight, cooldown: bool| {
            t.stance = Stance::Free;
            t.since = now;
            if cooldown {
                t.no_hold_until = now + HOLD_COOLDOWN;
            }
        };
        if t.stance == Stance::Free {
            if !same || (now - t.since) % RECONSIDER < BEAT {
                if let Some((st, at, until)) = choose(&s, &t, now) {
                    t = Fight { stance: st, at, since: now, until, blind: 0, start_dist: horiz(s.pos, s.target), fell_back: t.fell_back || st == Stance::FallBack, ..t };
                }
            }
        } else if let Some(c) = fall_back(&s, &t) {
            t = Fight { stance: Stance::FallBack, at: c, since: now, until: now + FALL_TICKS, fell_back: true, ..t };
        } else {
            if t.stance == Stance::HoldWall {
                t.blind = if self.mob_can_see_cached(e, l, tid) { 0 } else { t.blind + BEAT };
            }
            match step(&t, &s, now) {
                Next::Keep => {}
                Next::Free(cd) => free(&mut t, cd),
                Next::Become(st) => {
                    let c = cell(s.pos);
                    t = Fight { stance: st, at: c, since: now, until: i64::MAX, blind: 0, ..t };
                }
            }
        }
        self.vox_tactics_put(e.id, Some(t));
    }

    /// The pursuit hook of the melee and the ranged attack goal: `true` when a stance moved (or stopped) the guard this tick, so the goal's own chase is skipped.
    /// The goal still looks at the enemy, strikes within reach and shoots.
    pub(in crate::world) fn vox_tactics_move(&mut self, e: &EntityBase, l: &LivingBase, nav: &mut Navigation, ax: &AnimalCtx) -> bool {
        if self.vox.is_none() {
            return false;
        }
        // VOX-FIGHT-RB1: the record's intents in priority order; the goal looks at the target all the while (also while the guard steps back from a fuse)
        let intent = self.vox_fight_intent(e, l, nav, ax);
        if let Some(f) = self.vox.as_mut().and_then(|v| v.rt.tactics.fights.get_mut(&e.id)) {
            f.intent = intent;
        }
        intent != Intent::Chase
    }

    /// The intent that moves fighting guard `e` this tick (it is carried out here): `Chase` leaves the walk to the attack goal.
    fn vox_fight_intent(&mut self, e: &EntityBase, l: &LivingBase, nav: &mut Navigation, ax: &AnimalCtx) -> Intent {
        // 1. Evade (VOX-GUARD-DEFEND-2 / FIGHT-3): out of a lit fuse's blast range, whatever else the guard is fighting
        if self.vox_menace_backoff(e, l, nav, ax, true).is_some() {
            return Intent::Evade;
        }
        // 1b. VOX-DOOR-WARDEN hook: a guard holding a door does not chase a monster far from it, and no stance moves it off its door (a lit fuse still comes first)
        if self.vox_is_warden(e.id) {
            return if self.vox_warden_leash(e, l, nav, ax) { Intent::Stance } else { Intent::Chase };
        }
        // 2. Vantage (VOX-GUARD-TACTICS): an archer on a creeper (or a target only it can shoot) walks to a line of sight, or stands and shoots (`vantage.rs`)
        if self.vox_vantage_move(e, l, nav, ax) {
            return Intent::Vantage;
        }
        // 3. the stance
        if self.vox_stance_move(e, l, nav, ax) {
            return Intent::Stance;
        }
        // 4. VOX-FIGHT-POLISH: receive a melee monster that comes at the guard
        if self.vox_receive(e, l, ax) {
            nav.path = None;
            return Intent::Receive;
        }
        Intent::Chase
    }

    /// The `Receive` intent: the guard's target is a melee monster (no ranged or creeper kind) after this guard, level with it, within [`RECEIVE`] blocks and out of
    /// reach, and the guard holds no bow: it stands still (the goal still looks and strikes), at most [`RECEIVE_MAX`] ticks in a row. Whoever walks into reach is
    /// struck first: the guard that walks in takes the monster's blow before its own lands (both blows wait 20 ticks).
    fn vox_receive(&mut self, e: &EntityBase, l: &LivingBase, ax: &AnimalCtx) -> bool {
        if !super::combat::ab::on(super::combat::ab::RECEIVE) {
            return false;
        }
        let now = self.time;
        let ok = (|| {
            let t = ax.attack_target?;
            if l.equipment[0].as_ref().is_some_and(|s| s.id == super::fletcher::BOW) {
                return None;
            }
            let Some(Entity::PathMob(o)) = self.entity_map.get(&t) else { return None };
            if o.mob.attack_target != Some(e.id) || matches!(o.kind, MobKind::Skeleton | MobKind::Witch | MobKind::Creeper | MobKind::Blaze | MobKind::Ghast) {
                return None;
            }
            // (only for the blow that kills: in a trade of blows both land, but the one that kills first leaves the other none)
            if f64::from(o.living.health) > l.attack_damage_value().unwrap_or(1.0) {
                return None;
            }
            // (alone with it: in a crowd, standing still is standing among the others' blows. VOX-FIGHT-POLISH2: a creeper is no crowd - it strikes no blow and the
            // guard keeps out of its range anyway: A5's guard traded every blow with its zombie beside the idle creeper, dmg/k 6.0 -> 4.3)
            let melee_only = super::combat::ab::on(super::combat::ab::CROWD_MELEE);
            if self.vox_board_of(e.id).is_some_and(|b| b.threats.iter().any(|x| x.id != t && !(melee_only && x.kind == MobKind::Creeper) && (x.pos[0] - e.x).hypot(x.pos[2] - e.z) <= RECEIVE_CROWD)) {
                return None;
            }
            let d = (o.base.x - e.x).hypot(o.base.z - e.z);
            let w = f64::from(e.width) * 2.0;
            let reach = (w * w + f64::from(o.base.width)).sqrt();
            // (it walks at the guard: its own motion, not the gap - a monster thrown back by a blow is followed up, not waited for)
            let closing = d > 0.0 && (o.base.velocity_x * (e.x - o.base.x) + o.base.velocity_z * (e.z - o.base.z)) / d >= RECEIVE_CLOSING;
            (d > reach && d <= RECEIVE && closing && (o.base.y - e.y).abs() < 1.0).then_some(())
        })()
        .is_some();
        let Some(f) = self.vox.as_mut().and_then(|v| v.rt.tactics.fights.get_mut(&e.id)) else { return false };
        if !ok {
            f.recv = 0;
            return false;
        }
        if f.recv == 0 {
            f.recv = now;
        }
        now - f.recv < RECEIVE_MAX
    }

    /// VOX-FIGHT-POLISH: the walk of a guard whose record faces a point this tick (`Fight::face`) strafes: the body turns to the point (30 degrees a tick, as the
    /// movement control turns) and the forward speed is split into forward and sideways along the walk. `yaw0`: the yaw before the movement control, `walk`: its
    /// target. Runs after the movement control (`mobs.rs`), for villagers of the overhaul only; any other tick the sideways speed is 0 (as it always is for them).
    pub(in crate::world) fn vox_strafe(&self, e: &mut EntityBase, l: &mut LivingBase, yaw0: f32, walk: (f64, f64)) {
        let now = self.time;
        let face = self.vox.as_ref().and_then(|v| v.rt.tactics.fights.get(&e.id)).and_then(|f| f.face).filter(|f| f.1 == now);
        let Some((p, _)) = face.filter(|_| l.forward_speed > 0.0 && super::combat::ab::on(super::combat::ab::STRAFE)) else {
            l.sideways_speed = 0.0;
            return;
        };
        let deg = 180.0 / std::f64::consts::PI;
        let walk_yaw = ((walk.1 - e.z).atan2(walk.0 - e.x) * deg) as f32 - 90.0;
        let want = ((p[1] - e.z).atan2(p[0] - e.x) * deg) as f32 - 90.0;
        e.yaw = super::super::mobs::clamp_and_wrap(yaw0, want, 30.0);
        let d = crate::math_helper::wrap_degrees_f(walk_yaw - e.yaw) * std::f32::consts::PI / 180.0;
        let s = l.forward_speed;
        l.forward_speed = s * crate::math_helper::cos(d);
        l.sideways_speed = -s * crate::math_helper::sin(d);
    }

    /// VOX-FIGHT-POLISH: the walk of guard `id` faces `(x, z)` this tick.
    pub(in crate::world) fn vox_face(&mut self, id: u64, x: f64, z: f64) {
        let now = self.time;
        if let Some(f) = self.vox.as_mut().and_then(|v| v.rt.tactics.fights.get_mut(&id)) {
            f.face = Some(([x, z], now));
        }
    }

    /// A pinning stance walks to (or holds) its cell: `true` when it moved or stopped the guard.
    fn vox_stance_move(&mut self, e: &EntityBase, l: &LivingBase, nav: &mut Navigation, ax: &AnimalCtx) -> bool {
        let Some(t) = self.vox.as_ref().and_then(|v| v.rt.tactics.fights.get(&e.id)).copied() else { return false };
        if !t.stance.pins() || ax.attack_target != Some(t.target) {
            return false;
        }
        let to = centre(t.at);
        if horiz((e.x, e.y, e.z), to) <= ARRIVE && (e.y - to.1).abs() < 1.5 {
            nav.path = None;
            return true;
        }
        let speed = if matches!(t.stance, Stance::ManWall | Stance::FallBack) { SPEED_RUN } else { SPEED_HOLD };
        if !self.vox_walk_to(e, l, nav, to, speed, ax.safe_fall) && self.vox_walk_gave_up(e.id) {
            // no way there: the plain fight
            let now = self.time;
            self.vox_tactics_put(e.id, Some(Fight { stance: Stance::Free, since: now, seen: now, no_hold_until: now + HOLD_COOLDOWN, ..t }));
            return false;
        }
        true
    }

    /// The fight record's executor for a guard with no target (VOX-FIGHT-RB1: the top of the schedule goal's tick, which runs only for a guard without one): out of a
    /// creeper's blast range facing it (a lit fuse, or [`super::menace::KEEP`] from an unlit one), then the watch after a fight. `true`: the schedule's own walk and look
    /// are skipped this tick. (These were picks of `vox_guard_pick`; the cover of a swordsman stays a pick until the threat board, review slice 4.)
    pub(in crate::world) fn vox_fight_idle_tick(&mut self, e: &EntityBase, l: &LivingBase, nav: &mut Navigation, look: &mut super::super::ai::LookControl, ax: &AnimalCtx) -> bool {
        if self.vox.is_none() || !super::combat::is_guard(ax) {
            return false;
        }
        if let Some(c) = self.vox_menace_backoff(e, l, nav, ax, false) {
            // (backing off facing the creeper)
            look.look_at(c[0], c[1] + 1.0, c[2], 30.0, 30.0);
            return true;
        }
        // stepped out: it stays out, facing the creeper, while that is near (VOX-FIGHT-POLISH: out of its follow range after it hunted this guard)
        if let Some(shake) = self.vox.as_ref().and_then(|v| v.rt.tactics.fights.get(&e.id)).filter(|f| f.back.is_some()).map(|f| f.shake) {
            let now = self.time;
            let r = if shake { super::menace::KEEP_HUNTED } else { super::menace::KEEP } + EVADE_HOLD;
            let near = self.vox_menace_creeper_within([e.x, e.y, e.z], r);
            if let Some(f) = self.vox.as_mut().and_then(|v| v.rt.tactics.fights.get_mut(&e.id)) {
                if near.is_some() {
                    f.seen = now;
                    f.intent = Intent::Evade;
                } else {
                    f.back = None;
                    f.shake = false;
                }
            }
            if let Some(c) = near {
                nav.path = None;
                look.look_at(c[0], c[1] + 1.0, c[2], 30.0, 30.0);
                return true;
            }
        }
        // the watch after a fight (D2: an alert ends it; the watch is for a quiet village)
        let Some(c) = self.vox_tactics_watch_cell(e.id) else { return false };
        if self.vox_guard_alerted(ax).is_some() {
            return false;
        }
        if let Some(f) = self.vox.as_mut().and_then(|v| v.rt.tactics.fights.get_mut(&e.id)) {
            f.intent = Intent::Watch;
        }
        let to = centre([c.0, c.1, c.2]);
        if horiz((e.x, e.y, e.z), to) <= ARRIVE && (e.y - to.1).abs() < 1.5 {
            nav.path = None;
        } else {
            let _ = self.vox_walk_to(e, l, nav, to, SPEED_HOLD, ax.safe_fall);
        }
        true
    }

    /// Review 1124 #4: the step out of a lit fuse for a guard whose schedule goal does not run (`mobs.rs`, the villager hooks): `vox_fight_idle_tick` runs only
    /// at the top of that goal's tick.
    pub(in crate::world) fn vox_fuse_step_out(&mut self, e: &EntityBase, l: &LivingBase, nav: &mut Navigation, ax: &AnimalCtx) -> bool {
        if self.vox.is_none() || !super::combat::is_guard(ax) {
            return false;
        }
        self.vox_menace_backoff(e, l, nav, ax, true).is_some()
    }

    /// The cell a guard watches from after a fight (`vox_fight_idle_tick`), while its watch runs.
    pub(in crate::world) fn vox_tactics_watch_cell(&self, id: u64) -> Option<(i32, i32, i32)> {
        let t = self.vox.as_ref()?.rt.tactics.fights.get(&id)?;
        (t.stance == Stance::Watch && self.time < t.until).then_some((t.at[0], t.at[1], t.at[2]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A guard on the ground at its post, a zombie 10 blocks east, level, coming at the guard.
    fn sit() -> Sit {
        Sit {
            has_bow: false,
            alarm: false,
            on_patrol: false,
            post: Some([0, 64, 0]),
            bell: Some([-20, 64, 0]),
            pos: (0.5, 64.0, 0.5),
            target: (10.5, 64.0, 0.5),
            health_frac: 1.0,
            mood: 10,
            target_player: false,
            target_ranged: false,
            target_creeper: false,
            target_on_other: false,
        }
    }

    fn stance(s: &Sit) -> Stance {
        choose(s, &Fight::default(), 1000).map_or(Stance::Free, |c| c.0)
    }

    #[test]
    fn a_guard_with_a_bow_three_blocks_up_holds_the_wall_and_without_one_or_lower_it_does_not() {
        let up = Sit { has_bow: true, post: Some([0, 70, 0]), pos: (0.5, 70.0, 0.5), mood: 99, ..sit() };
        assert_eq!(stance(&up), Stance::HoldWall);
        assert_eq!(stance(&Sit { has_bow: false, ..up }), Stance::Free, "no bow: nothing to do up there");
        assert_eq!(stance(&Sit { pos: (0.5, 66.0, 0.5), post: Some([0, 66, 0]), ..up }), Stance::Free, "2 blocks up is not a wall");
        assert_eq!(stance(&Sit { pos: (8.5, 70.0, 0.5), ..up }), Stance::Free, "not on its post");
    }

    #[test]
    fn the_wall_is_left_when_the_arrows_end_the_enemy_hides_or_climbs_up() {
        let s = Sit { has_bow: true, post: Some([0, 70, 0]), pos: (0.5, 70.0, 0.5), ..sit() };
        let t = Fight { stance: Stance::HoldWall, target: 7, at: [0, 70, 0], until: i64::MAX, ..Default::default() };
        assert_eq!(step(&t, &s, 2000), Next::Keep);
        assert_eq!(step(&t, &Sit { has_bow: false, ..s }, 2000), Next::Free(true));
        assert_eq!(step(&Fight { blind: WALL_BLIND, ..t }, &s, 2000), Next::Free(true));
        assert_eq!(step(&Fight { blind: WALL_BLIND - BEAT, ..t }, &s, 2000), Next::Keep);
        assert_eq!(step(&t, &Sit { target: (1.5, 69.0, 0.5), ..s }, 2000), Next::Free(true));
    }

    #[test]
    fn at_an_alarm_a_bow_guard_runs_to_its_near_high_post_only_when_it_gets_there_first() {
        let s = Sit { has_bow: true, alarm: true, post: Some([0, 70, 0]), pos: (12.5, 64.0, 0.5), target: (40.5, 64.0, 0.5), mood: 99, ..sit() };
        assert_eq!(choose(&s, &Fight::default(), 0), Some((Stance::ManWall, [0, 70, 0], MAN_WALL_TICKS)));
        assert_eq!(stance(&Sit { alarm: false, ..s }), Stance::Free, "no alarm: no run");
        assert_eq!(stance(&Sit { has_bow: false, ..s }), Stance::Free);
        assert_eq!(stance(&Sit { target: (20.5, 64.0, 0.5), ..s }), Stance::Free, "the enemy is too close for the run");
        assert_eq!(stance(&Sit { target: (-8.5, 64.0, 0.5), ..s }), Stance::Free, "the enemy is nearer the post than the guard");
        assert_eq!(stance(&Sit { pos: (30.5, 64.0, 0.5), target: (70.5, 64.0, 0.5), ..s }), Stance::Free, "the post is too far");
        assert_eq!(stance(&Sit { post: Some([0, 65, 0]), ..s }), Stance::Free, "a low post is no wall");
        // on the way: the enemy within 5 or after somebody else ends it; the arrival becomes the hold
        let t = Fight { stance: Stance::ManWall, at: [0, 70, 0], until: MAN_WALL_TICKS, ..Default::default() };
        assert_eq!(step(&t, &s, 10), Next::Keep);
        assert_eq!(step(&t, &Sit { target: (15.5, 64.0, 0.5), ..s }, 10), Next::Free(true));
        assert_eq!(step(&t, &Sit { target_on_other: true, ..s }, 10), Next::Free(true));
        assert_eq!(step(&t, &Sit { pos: (1.5, 70.0, 0.5), ..s }, 10), Next::Become(Stance::HoldWall));
        assert_eq!(step(&t, &s, MAN_WALL_TICKS), Next::Free(true), "the run is given up");
    }

    #[test]
    fn a_guard_stands_its_ground_only_in_the_mood_near_its_post_and_against_an_enemy_that_comes_for_it() {
        let s = sit();
        assert_eq!(stance(&s), Stance::StandGround);
        assert_eq!(stance(&Sit { mood: STAND_MOOD, ..s }), Stance::Free, "not in the mood");
        assert_eq!(stance(&Sit { mood: STAND_MOOD, alarm: true, ..s }), Stance::StandGround, "an alarm steadies more of them");
        assert_eq!(stance(&Sit { mood: STAND_MOOD_ALARM, alarm: true, ..s }), Stance::Free);
        assert_eq!(stance(&Sit { pos: (30.5, 64.0, 0.5), target: (40.5, 64.0, 0.5), ..s }), Stance::Free, "away from its post");
        assert_eq!(stance(&Sit { pos: (30.5, 64.0, 0.5), target: (40.5, 64.0, 0.5), alarm: true, ..s }), Stance::StandGround, "anywhere at an alarm");
        assert_eq!(stance(&Sit { target: (4.5, 64.0, 0.5), ..s }), Stance::Free, "the enemy is on it already");
        assert_eq!(stance(&Sit { target: (20.5, 64.0, 0.5), ..s }), Stance::Free, "too far to wait for");
        assert_eq!(stance(&Sit { target_on_other: true, ..s }), Stance::Free, "the enemy is after a villager");
        assert_eq!(stance(&Sit { target_player: true, ..s }), Stance::Free, "never against a player");
        assert_eq!(stance(&Sit { target_ranged: true, ..s }), Stance::Free, "not in front of a skeleton");
        assert_eq!(stance(&Sit { target_ranged: true, has_bow: true, ..s }), Stance::StandGround, "a duel of bows");
        assert_eq!(stance(&Sit { on_patrol: true, ..s }), Stance::Free, "the patrol has its own places");
        assert_eq!(stance(&Sit { mood: 99, target_creeper: true, has_bow: true, ..s }), Stance::StandGround, "a creeper is always shot from where the guard is");
        assert_eq!(choose(&s, &Fight { no_hold_until: 1001, ..Default::default() }, 1000), None, "one stand per fight");
    }

    #[test]
    fn a_stand_ends_in_the_fight_the_rescue_the_chase_or_the_advance() {
        let s = sit();
        let (_, at, until) = choose(&s, &Fight::default(), 1000).unwrap();
        assert!((1000 + STAND_TICKS..=1000 + STAND_TICKS + STAND_EXTRA as i64).contains(&until));
        let t = Fight { stance: Stance::StandGround, at, until, start_dist: 10.0, ..Default::default() };
        assert_eq!(step(&t, &s, 1010), Next::Keep);
        assert_eq!(step(&t, &Sit { target: (4.5, 64.0, 0.5), ..s }, 1010), Next::Free(true), "the enemy arrived");
        assert_eq!(step(&t, &Sit { target_on_other: true, ..s }, 1010), Next::Free(true), "it turned on a villager");
        assert_eq!(step(&t, &Sit { target: (14.5, 64.0, 0.5), ..s }, 1010), Next::Free(true), "it walks away");
        assert_eq!(step(&t, &s, until), Next::Free(true), "it does not come: the guard advances");
    }

    #[test]
    fn a_badly_hurt_guard_falls_back_once_to_its_post_or_the_bell_and_never_through_the_enemy() {
        let hurt = Sit { health_frac: 0.28, pos: (10.5, 64.0, 0.5), target: (13.5, 64.0, 0.5), ..sit() };
        assert_eq!(choose(&hurt, &Fight::default(), 0), Some((Stance::FallBack, [0, 64, 0], FALL_TICKS)));
        assert_eq!(choose(&Sit { on_patrol: true, ..hurt }, &Fight::default(), 0).map(|c| c.0), Some(Stance::FallBack), "a patrol member too");
        assert_eq!(choose(&hurt, &Fight { fell_back: true, ..Default::default() }, 0), None, "once per fight");
        assert_eq!(stance(&Sit { health_frac: 0.5, ..hurt }), Stance::Free);
        assert_eq!(stance(&Sit { target: (20.5, 64.0, 0.5), ..hurt }), Stance::Free, "nobody is on it");
        // the post is behind the enemy: the bell
        let cut = Sit { pos: (-6.5, 64.0, 0.5), target: (-3.5, 64.0, 0.5), ..hurt };
        assert_eq!(choose(&cut, &Fight::default(), 0).map(|c| c.1), Some([-20, 64, 0]));
        // standing on its post with no bell: it fights where it is
        assert_eq!(stance(&Sit { pos: (0.5, 64.0, 0.5), target: (2.5, 64.0, 0.5), bell: None, ..hurt }), Stance::Free);
        // out of a stand as well, and the arrival frees it without the cooldown
        let t = Fight { stance: Stance::StandGround, until: 500, start_dist: 10.0, ..Default::default() };
        assert_eq!(fall_back(&hurt, &t), Some([0, 64, 0]));
        let back = Fight { stance: Stance::FallBack, at: [0, 64, 0], until: 500, fell_back: true, ..Default::default() };
        assert_eq!(fall_back(&hurt, &back), None);
        assert_eq!(step(&back, &Sit { pos: (1.5, 64.0, 0.5), ..hurt }, 10), Next::Free(false));
    }

    #[test]
    fn a_bow_guard_backs_off_from_a_creeper_that_got_close() {
        let s = Sit { has_bow: true, target_creeper: true, pos: (10.5, 64.0, 0.5), target: (14.5, 64.0, 0.5), ..sit() };
        assert_eq!(fall_back(&s, &Fight::default()), Some([0, 64, 0]));
        assert_eq!(fall_back(&Sit { has_bow: false, ..s }, &Fight::default()), None, "a sword guard goes in");
    }

    #[test]
    fn the_mood_is_fixed_for_a_guard_an_enemy_and_a_day_and_spreads_over_the_guards() {
        assert_eq!(mood(5, 9, 3), mood(5, 9, 3));
        let stands = (0..200u64).filter(|g| mood(*g, 9, 3) < STAND_MOOD).count();
        assert!((50..=110).contains(&stands), "about 40 % of the guards stand: {stands}");
        assert!((0..50).any(|d| mood(5, 9, d) < STAND_MOOD) && (0..50).any(|d| mood(5, 9, d) >= STAND_MOOD), "the same guard differs from day to day");
    }

    // ---- world tests (outlines: the fixtures are `patrols.rs` tests' `town` / `zombie_at` / `ctx` / `floor_guard`, to be shared when this is first compiled) ----

    /// With `World::new(true)` and no `w.vox`: `vox_tactics_tick` and `vox_tactics_move` return at once (`false`), `vox_tactics_watch_cell` is `None`.
    #[test]
    fn with_the_overhaul_off_nothing_runs() {
        let w = World::new(true);
        assert!(w.vox.is_none());
        assert_eq!(w.vox_tactics_watch_cell(1), None);
    }

    // TODO(first compile) a_villager_that_is_no_guard_and_a_guard_without_a_target_get_no_record: tick a farmer with a target and a guard with none: `rt.tactics.fights` is empty.
    // TODO(first compile) a_guard_on_a_tower_keeps_its_cell_while_the_zombie_walks_below: post at y+6, ARCHER flag set, 100 ticks of `vox_tactics_tick` + `vox_tactics_move`:
    //   stance HoldWall, `nav.path` None, the guard's cell unchanged; clear the flag: Free within one beat.
    // TODO(first compile) the_watch_keeps_the_guard_for_3_to_6_seconds_after_the_kill: HoldWall for 40+ ticks, target None: `vox_tactics_watch_cell` is the cell for
    //   60..=120 ticks, then None, and the record is dropped `FORGET` ticks later.
    // TODO(first compile) dead_and_unloaded_guards_records_are_pruned: a record with `seen` 1200 ticks old is gone after another guard's tick.
    // TODO(first compile) an_unreachable_post_frees_the_guard: ManWall to a post with no path: after the walk's give-up `vox_tactics_move` is false and the stance Free.
    // TODO(first compile) dimension_change_and_disconnect: a target id that is no longer in the world (`target_body` None) removes the record, no panic.
}
