//! VOX fisher (user idea 2026-11-17: "a fisherman that actually fishes"), part of `vox-village-work` (alpha 5; off: the station's daily catch of `stores.rs`, untouched).
//!
//! In its work window a fisherman walks to a fishing spot on the shore (a bank, a dock or a pier edge with open water in front), stands facing the water with the
//! rod, casts, waits for a bite, strikes and reels in; the catch goes into its pocket (what a full pocket cannot hold lies at its feet) and counts towards the
//! day's catch (`1 + level` fish, thinned by the village's missing links, the station's number before the fisher). With the day's catch in, it winds the line up
//! and works at its station, where the store takes the catch on to the larder (`deliver.rs`), as before. Small moments: about one bite in five gets away, one in
//! [`fx::BIG_ONE_IN`] is a big one that fights (tugs, splashes) and lands two fish, and after a run of empty casts (or now and then after a catch) it moves to
//! another spot. All of it is seen, never told: the stance, the rod, the bobber, the splashes, the catch held up.
//!
//! The spots: one scan of the square around the station ([`SPOT_RADIUS`]) for water surfaces with a standable bank behind them and at least [`MIN_REACH`]
//! blocks of open surface in front; the best [`MAX_SPOTS`] spots, at least 3 blocks apart, are kept per fisherman (runtime, `VoxRuntime::fishing`). A list is
//! made once (and again only when the station moves, or the next day when none was found); a spot is checked with two block reads at each cast and dropped when
//! its water is gone or its walk fails. Two fishermen never stand on one spot. Nothing is scanned per tick.
//!
//! The bobber is the hook int of the villager (`vox_ext::fishing`, metadata index 21); no entity. A reload in the middle of the fishing loses only the throw:
//! the fish caught that day are saved (`Fish`, `FishDay`), the fisherman walks to a spot again and casts anew.
//!
//! Random draws: all from the fisherman's own Random (`LivingBase::random`), only with the overhaul on.

use super::super::ai::{LookControl, Navigation};
use super::places::Kind;
use super::schedule::{add_item, vox_mut};
use super::stores::{pos_hash, thin};
use super::*;
use crate::bp_ext::fishing::WaterCell;
use crate::vox_ext::fishing::{self as fx, state};
use crate::vox_ext::types::{act, flag};

/// What the rod brings in, and what goes into the pocket for it (the village eats cooked fish; the station stored cooked fish before the fisher).
const RAW_FISH: i32 = 349;
const COOKED_FISH: i32 = 350;
const ROD: i32 = 346;
/// The square around the station that is searched for spots (the role's water lies within `role.large-radius`, 8).
pub const SPOT_RADIUS: i32 = 12;
/// The band of heights (from the station's) the water surface is looked for in.
const SPOT_UP: i32 = 2;
const SPOT_DOWN: i32 = 4;
/// The spots a fisherman keeps.
pub const MAX_SPOTS: usize = 4;
/// Open water surface cells in front of a spot: at least, and counted up to.
pub const MIN_REACH: i32 = 3;
const MAX_REACH: i32 = 6;
/// Spots of one list stand at least this far apart (squared, horizontal): a move to another spot is a walk one sees.
const SPOT_GAP2: i32 = 9;
/// Squared horizontal distance to the spot's cell centre at which the fisherman has arrived, and beyond which (pushed away) it walks back.
const ARRIVE2: f64 = 1.0;
const LEAVE2: f64 = 2.5 * 2.5;
/// Ticks the walk to a spot may take before the spot is given up for today.
const WALK_TICKS: i64 = 600;
/// The runtime table is pruned of dead fishermen when it grows past this.
const PRUNE_AT: usize = 64;

/// A fishing spot: the cell the fisherman stands on, the direction it faces, the open surface cells in front of it, the water's level, and whether the far
/// water is open water (modern `FishingHook.calculateOpenWater`: the treasure of a backport loot table needs it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    pub stand: [i32; 3],
    pub dir: [i32; 2],
    pub reach: i32,
    pub water_y: i32,
    pub open: bool,
}

/// The stage of a fisherman's throw (the hook int shows its own, coarser stage).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    /// On the way to the spot (or not there yet).
    #[default]
    Walk,
    /// At the spot, settling before the cast.
    Ready,
    Cast,
    Float,
    /// A fish bites: the strike comes at `react_at`, the fish lets go at `until`.
    Bite,
    /// A big one fights until `until`.
    Fight,
    /// The fish got away: the bobber floats a moment before the empty line comes in.
    Missed,
    Reel,
    /// The catch is held up.
    Landed,
}

/// A fisherman's fishing (runtime, `VoxRuntime::fishing` by entity id).
#[derive(Clone, Debug, Default)]
pub struct Fishing {
    /// The station the list was made around, and the day it was made.
    pub job: [i32; 3],
    pub day: i64,
    /// Best first, at most [`MAX_SPOTS`].
    pub spots: Vec<Spot>,
    /// The spot in use (an index into `spots`).
    pub cur: Option<usize>,
    pub stage: Stage,
    /// The world time the stage ends.
    pub until: i64,
    /// `Stage::Bite`: the world time of the strike (a strike at or after `until` is too late).
    pub react_at: i64,
    /// The world time the stage (the walk, the fight) started.
    pub started: i64,
    /// The world time of the last goal tick (a gap: the goal did not run meanwhile, a walk starts over).
    pub last: i64,
    /// Where the hook is on the water (world coordinates).
    pub target: (f64, f64, f64),
    /// Empty casts in a row.
    pub misses: u8,
    /// What the reel brings in (already in the pocket; kept for the show).
    pub catch: Vec<ItemStack>,
}

/// The fish of the day already caught with the rod (none on another day).
pub fn fish_today(v: &VoxVillager, day: i64) -> i32 {
    if v.fish_day == day {
        i32::from(v.fish)
    } else {
        0
    }
}

/// The day's catch of a fisherman of `level` at the station `job`: [`fx::base_quota`] thinned by the village's missing links (`loss` percent; hashed by the
/// station and the day, no Random draw).
pub fn day_quota(cfg: &VoxConfig, level: i32, loss: i32, job: [i32; 3], day: i64) -> i32 {
    thin(fx::base_quota(level, cfg.parts.village_life), loss, pos_hash(job), day)
}

/// The fish a stack counts for towards the day's catch.
pub fn fish_in(s: &ItemStack) -> i32 {
    if matches!(s.id, RAW_FISH | COOKED_FISH) {
        s.size
    } else {
        0
    }
}

/// The spots of a list from the scored candidates `(score, squared distance to the station, spot)`: best score first, then the nearest, then by position;
/// at most [`MAX_SPOTS`], each at least 3 blocks from the ones taken before it.
pub fn choose_spots(mut c: Vec<(i32, i32, Spot)>) -> Vec<Spot> {
    c.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.stand.cmp(&b.2.stand)).then(a.2.dir.cmp(&b.2.dir)));
    let mut out: Vec<Spot> = Vec::new();
    for (_, _, s) in c {
        if out.len() >= MAX_SPOTS {
            break;
        }
        if out.iter().all(|o| (o.stand[0] - s.stand[0]).pow(2) + (o.stand[2] - s.stand[2]).pow(2) >= SPOT_GAP2) {
            out.push(s);
        }
    }
    out
}

fn passable(id: i32) -> bool {
    // air, tall grass, the flowers
    matches!(id, 0 | 31 | 37 | 38)
}

fn solid(id: i32) -> bool {
    id > 0 && crate::block::by_id(id).is_some_and(|b| b.is_solid)
}

/// Writes the hook int (a write only when it changes, so the shared record is not copied every tick).
fn set_hook(ax: &mut AnimalCtx, h: i32) {
    if ax.vil.vox.as_deref().is_some_and(|v| v.hook != h) {
        vox_mut(ax).hook = h;
    }
}

fn rel(e: &EntityBase, p: (f64, f64, f64)) -> (f64, f64, f64) {
    (p.0 - e.x, p.1 - e.y, p.2 - e.z)
}

impl World {
    /// A block id of a loaded cell, 0 outside the world, -1 in an unloaded chunk (not the dawn scan's counted read).
    fn fish_block(&mut self, x: i32, y: i32, z: i32) -> i32 {
        if !self.y_in_world(y) {
            return 0;
        }
        if self.chunks.get(&(x >> 4, z >> 4)).is_none() {
            return -1;
        }
        self.get_block(x, y, z)
    }

    /// A water source whose top is open (air or a lily pad above): a place a bobber floats.
    fn fish_surface(&mut self, x: i32, y: i32, z: i32) -> bool {
        matches!(self.fish_block(x, y, z), 8 | 9) && self.get_block_metadata(x, y, z) == 0 && matches!(self.fish_block(x, y + 1, z), 0 | 111)
    }

    /// Feet at `(x, y, z)`: a solid block below, room for the body.
    fn fish_standable(&mut self, x: i32, y: i32, z: i32) -> bool {
        let below = self.fish_block(x, y - 1, z);
        solid(below) && passable(self.fish_block(x, y, z)) && passable(self.fish_block(x, y + 1, z))
    }

    /// The open surface cells in a row in front of `stand` along `dir`, at the water's level `wy` (up to [`MAX_REACH`]).
    fn fish_reach(&mut self, stand: [i32; 3], dir: [i32; 2], wy: i32) -> i32 {
        let mut k = 0;
        while k < MAX_REACH && self.fish_surface(stand[0] + dir[0] * (k + 1), wy, stand[2] + dir[1] * (k + 1)) {
            k += 1;
        }
        k
    }

    /// The open surface cells beside the line 2 and 3 blocks out (0..=4): the room a cast has to either side.
    fn fish_width(&mut self, stand: [i32; 3], dir: [i32; 2], wy: i32) -> i32 {
        let (px, pz) = (dir[1], dir[0]);
        let mut n = 0;
        for k in 2..=3 {
            for side in [-1, 1] {
                if self.fish_surface(stand[0] + dir[0] * k + px * side, wy, stand[2] + dir[1] * k + pz * side) {
                    n += 1;
                }
            }
        }
        n
    }

    /// Modern's open water check at the hook's cell `c` (`bp_ext::fishing::open_water`): water sources under, air or lily pads over a 5 x 5 area.
    fn fish_open(&mut self, c: [i32; 3]) -> bool {
        crate::bp_ext::fishing::open_water((c[0], c[1], c[2]), |x, y, z| match self.fish_block(x, y, z) {
            0 | 111 => WaterCell::Above,
            8 | 9 if self.get_block_metadata(x, y, z) == 0 => WaterCell::Inside,
            _ => WaterCell::Invalid,
        })
    }

    /// The fishing spots around the station `job`, best first (one pass over the square: the top water surface of each column, then the banks of those cells
    /// that have one; loaded cells only).
    pub(in crate::world) fn vox_fish_scan(&mut self, job: [i32; 3]) -> Vec<Spot> {
        let mut cands: Vec<(i32, i32, Spot)> = Vec::new();
        for dz in -SPOT_RADIUS..=SPOT_RADIUS {
            for dx in -SPOT_RADIUS..=SPOT_RADIUS {
                let (x, z) = (job[0] + dx, job[2] + dz);
                // the top water surface of the column within the band
                let mut wy = None;
                let mut y = job[1] + SPOT_UP;
                while y >= job[1] - SPOT_DOWN {
                    match self.fish_block(x, y, z) {
                        0 | 111 => y -= 1,
                        8 | 9 => {
                            if self.fish_surface(x, y, z) {
                                wy = Some(y);
                            }
                            break;
                        }
                        _ => break,
                    }
                }
                let Some(wy) = wy else { continue };
                for dir in [[1, 0], [-1, 0], [0, 1], [0, -1]] {
                    // the bank behind this water cell, looking along `dir` over it
                    let (bx, bz) = (x - dir[0], z - dir[1]);
                    let at_level = self.fish_block(bx, wy + 1, bz);
                    let feet = if solid(at_level) {
                        // a pier or a high bank: it stands on the block above the water's level
                        wy + 2
                    } else if passable(at_level) {
                        // a shore or a dock at the water's level (open water there has no floor: not standable)
                        wy + 1
                    } else {
                        continue;
                    };
                    if !self.fish_standable(bx, feet, bz) {
                        continue;
                    }
                    let stand = [bx, feet, bz];
                    let reach = self.fish_reach(stand, dir, wy);
                    if reach < MIN_REACH {
                        continue;
                    }
                    let width = self.fish_width(stand, dir, wy);
                    let d2 = (bx - job[0]).pow(2) + (feet - job[1]).pow(2) + (bz - job[2]).pow(2);
                    cands.push((reach * 2 + width, d2, Spot { stand, dir, reach, water_y: wy, open: false }));
                }
            }
        }
        let mut spots = choose_spots(cands);
        for s in spots.iter_mut() {
            s.open = self.fish_open([s.stand[0] + s.dir[0] * s.reach, s.water_y, s.stand[2] + s.dir[1] * s.reach]);
        }
        spots
    }

    /// The fishing part of the schedule's pick (work window, a fisherman with a station, `vox-village-work`): the cell of its spot while the day's catch is not
    /// in, `None` when the catch is in or no free spot exists (it works at its station then). Makes the list on the first ask; otherwise two map lookups.
    pub(in crate::world) fn vox_fish_pick(&mut self, cfg: &VoxConfig, e: &EntityBase, v: &VoxVillager, job: [i32; 3]) -> Option<(i32, i32, i32)> {
        let (now, day) = (self.time, self.day_time / 24000);
        if v.work_day == day {
            return None;
        }
        let loss = self.vox_prod_loss(job);
        // (the last fish of the day is counted when it is hooked: the goal stays through the reel and the landing, which end the day's work (`work_day`))
        let landing = self.vox.as_ref()?.rt.fishing.get(&e.id).is_some_and(|f| matches!(f.stage, Stage::Reel | Stage::Landed) && f.day == day);
        if !landing && fish_today(v, day) >= day_quota(cfg, v.level, loss, job, day) {
            return None;
        }
        let rescan = match self.vox.as_ref()?.rt.fishing.get(&e.id) {
            None => true,
            Some(f) => f.job != job || (f.spots.is_empty() && f.day != day),
        };
        if rescan {
            let spots = self.vox_fish_scan(job);
            let w = self.vox.as_mut()?;
            if w.rt.fishing.len() > PRUNE_AT {
                let live: std::collections::HashSet<u64> = self.entity_map.keys().copied().collect();
                w.rt.fishing.retain(|k, _| live.contains(k));
            }
            w.rt.fishing.insert(e.id, Fishing { job, day, spots, started: now, ..Default::default() });
            // (a new list has no spot in use: the old one is free)
            self.place_slot_release(e.id, Kind::Shore);
        }
        let taken = self.fish_taken(e.id);
        let f = self.vox.as_mut()?.rt.fishing.get_mut(&e.id)?;
        if let Some(s) = f.cur.and_then(|i| f.spots.get(i)) {
            if !taken.contains(&s.stand) {
                return Some((s.stand[0], s.stand[1], s.stand[2]));
            }
        }
        // (a spot another fisherman took meanwhile, or none yet: the first free one)
        f.cur = None;
        let Some(i) = (0..f.spots.len()).find(|&i| !taken.contains(&f.spots[i].stand)) else {
            self.place_slot_release(e.id, Kind::Shore);
            return None;
        };
        f.cur = Some(i);
        f.stage = Stage::Walk;
        f.started = now;
        let s = f.spots[i].stand;
        self.place_slot_claim(e.id, shore_key(s), 1);
        Some((s[0], s[1], s[2]))
    }

    /// Whether the fisherman is reeling in or holding up the day's last catch (VOX places P4: urgent work, so it stays away from a gathering).
    pub(in crate::world) fn vox_fish_landing(&self, id: u64) -> bool {
        let day = self.day_time / 24000;
        self.vox.as_ref().and_then(|w| w.rt.fishing.get(&id)).is_some_and(|f| matches!(f.stage, Stage::Reel | Stage::Landed) && f.day == day)
    }

    /// The spots the other fishermen stand on (or walk to): the `Shore` places of `places_slots.rs` (VOX places P5); a fisherman that is gone (dead, unloaded) holds none.
    fn fish_taken(&self, me: u64) -> Vec<[i32; 3]> {
        self.place_slots_held_by_others(me, Kind::Shore)
    }

    /// The spot in use (`f.cur`) is the fisherman's `Shore` place: claimed when it is set, let go when it is not.
    fn fish_hold(&mut self, me: u64, f: &Fishing) {
        match f.cur.and_then(|i| f.spots.get(i)) {
            Some(s) => {
                self.place_slot_claim(me, shore_key(s.stand), 1);
            }
            None => self.place_slot_release(me, Kind::Shore),
        }
    }

    /// The schedule goal's stop: the line comes in (no bobber left on the water), the throw starts over at the next visit; the spot list is kept.
    pub(in crate::world) fn vox_fish_stop(&mut self, id: u64, ax: &mut AnimalCtx) {
        set_hook(ax, 0);
        let now = self.time;
        if let Some(f) = self.vox.as_mut().and_then(|w| w.rt.fishing.get_mut(&id)) {
            if f.stage != Stage::Walk {
                f.stage = Stage::Walk;
                f.started = now;
                f.catch.clear();
            }
        }
    }

    /// The goal tick of `PHASE_FISH` (`target` is the spot's cell, as the pick gave it).
    #[allow(clippy::too_many_arguments)]
    pub(in crate::world) fn vox_fish_goal_tick(&mut self, cfg: &VoxConfig, e: &mut EntityBase, l: &mut LivingBase, nav: &mut Navigation, look: &mut LookControl, ax: &mut AnimalCtx, target: (i32, i32, i32)) {
        let Some(mut f) = self.vox.as_mut().and_then(|w| w.rt.fishing.remove(&e.id)) else { return };
        self.vox_fish_step(cfg, e, l, nav, look, ax, target, &mut f);
        self.fish_hold(e.id, &f);
        if let Some(w) = self.vox.as_mut() {
            w.rt.fishing.insert(e.id, f);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn vox_fish_step(&mut self, cfg: &VoxConfig, e: &mut EntityBase, l: &mut LivingBase, nav: &mut Navigation, look: &mut LookControl, ax: &mut AnimalCtx, target: (i32, i32, i32), f: &mut Fishing) {
        let (now, day) = (self.time, self.day_time / 24000);
        let Some(spot) = f.cur.and_then(|i| f.spots.get(i)).copied() else { return };
        // (the pick moved on to another spot: the goal restarts at its next check)
        if (spot.stand[0], spot.stand[1], spot.stand[2]) != target {
            return;
        }
        let (sx, sy, sz) = (spot.stand[0] as f64 + 0.5, spot.stand[1] as f64, spot.stand[2] as f64 + 0.5);
        let h2 = (e.x - sx).powi(2) + (e.z - sz).powi(2);
        // (the give-up clock of a walk runs from the goal's first tick: yesterday's walk, or one before the gathering, is not this one)
        if f.stage == Stage::Walk && now - f.last > 1 {
            f.started = now;
        }
        f.last = now;
        if f.stage == Stage::Walk {
            if h2 <= ARRIVE2 && (e.y - sy).abs() < 1.5 {
                // arrived: it stands facing the water, the rod in hand
                nav.path = None;
                if ax.vil.vox.as_deref().is_some_and(|v| v.flags & flag::WORKED == 0) {
                    vox_mut(ax).flags |= flag::WORKED;
                }
                let yaw = fx::yaw_facing(spot.dir[0], spot.dir[1]);
                e.yaw = yaw;
                l.body_yaw = yaw;
                l.head_yaw = yaw;
                super::show::set_activity(ax, act::WORK);
                Self::vox_intent_arrived(ax);
                set_hook(ax, fx::pack(state::NONE, true, (0.0, 0.0, 0.0)));
                f.stage = Stage::Ready;
                f.misses = 0;
                f.until = now + i64::from(fx::SETTLE_MIN + l.random.next_int_bounded(fx::SETTLE_SPREAD));
            } else {
                super::show::set_activity(ax, act::IDLE);
                set_hook(ax, 0);
                let stuck = now - f.started > WALK_TICKS
                    || ((nav.is_done() || (now + e.id as i64) % 40 == 0) && !self.vox_walk_to(e, l, nav, (sx, sy, sz), self.vox_pace(e, ax), ax.safe_fall) && self.vox_walk_gave_up(e.id));
                if stuck {
                    // (a spot it cannot reach is off the list for today; the next pick takes another one, or the station)
                    Self::fish_drop_spot(f, day);
                }
            }
            return;
        }
        if h2 > LEAVE2 {
            // pushed off the spot: the line comes in, it walks back
            set_hook(ax, 0);
            f.stage = Stage::Walk;
            f.started = now;
            return;
        }
        // facing the water: the bobber while it is out, else the water in front
        let watch = if matches!(f.stage, Stage::Cast | Stage::Float | Stage::Bite | Stage::Fight | Stage::Missed | Stage::Reel) {
            f.target
        } else {
            (sx + f64::from(spot.dir[0]) * 3.0, f64::from(spot.water_y) + fx::SURFACE, sz + f64::from(spot.dir[1]) * 3.0)
        };
        look.look_at(watch.0, watch.1, watch.2, 10.0, 30.0);
        super::show::set_activity(ax, act::WORK);
        // the bobber lies where it landed: pushed about by another villager (up to `LEAVE2`), the offset from the fisherman follows, so the
        // bobber does not move with him (audit F1; `set_hook` writes only when the eighth-block offset changes, the client keeps the bite's
        // timing for an offset-only change)
        // (CAST too, so a push during the flight retargets it; only a move of 2 or more eighths is written, so a fisherman on an eighth-block
        // boundary does not flip the offset every tick)
        if let Some(h) = ax.vil.vox.as_deref().map(|v| fx::unpack(v.hook)).filter(|h| h.fishing && matches!(h.state, state::CAST | state::FLOAT | state::BITE)) {
            let new = rel(e, f.target);
            if (h.off.0 - new.0).abs() >= 0.25 || (h.off.1 - new.1).abs() >= 0.25 || (h.off.2 - new.2).abs() >= 0.25 {
                set_hook(ax, fx::pack(h.state, true, new));
            }
        }
        let due = now >= f.until;
        let stage = f.stage;
        match stage {
            Stage::Walk => {}
            Stage::Ready if due => self.fish_cast(e, l, ax, f, spot, day),
            Stage::Cast if due => {
                // the bobber lands: a splash
                let (x, y, z) = f.target;
                let pitch = 1.0 + (l.random.next_float() - l.random.next_float()) * 0.4;
                self.fish_sound(f.target, "liquid.splash", 0.25, pitch);
                self.send_particles("splash", x, y + 0.1, z, 4, 0.1, 0.0, 0.1, 0.0);
                set_hook(ax, fx::pack(state::FLOAT, true, rel(e, f.target)));
                // the wait for a bite (modern's 100 to 600 ticks), 3/5 of it in rain
                let mut wait = crate::bp_ext::fishing::initial_wait(&l.random, 0).max(20);
                if self.is_raining_at(floor_d(x), floor_d(y) + 1, floor_d(z)) {
                    wait = fx::rain_wait(wait);
                }
                f.stage = Stage::Float;
                f.until = now + i64::from(wait);
            }
            Stage::Float if due => {
                // a bite: the bobber goes under with a splash and bubbles
                let (x, y, z) = f.target;
                let big = l.random.next_int_bounded(fx::BIG_ONE_IN) == 0;
                let pitch = 1.0 + (l.random.next_float() - l.random.next_float()) * 0.4;
                self.fish_sound(f.target, "random.splash", 0.25, pitch);
                self.send_particles("bubble", x, y - 0.1, z, 6, 0.15, 0.05, 0.15, 0.1);
                self.send_particles("splash", x, y + 0.1, z, 8, 0.15, 0.0, 0.15, 0.0);
                set_hook(ax, fx::pack(state::BITE, true, rel(e, f.target)));
                f.started = now;
                if big {
                    // a big one: it fights, and it is never lost
                    f.stage = Stage::Fight;
                    f.until = now + i64::from(fx::FIGHT_MIN + l.random.next_int_bounded(fx::FIGHT_SPREAD));
                } else {
                    let window = fx::BITE_MIN + l.random.next_int_bounded(fx::BITE_SPREAD);
                    let react = fx::REACT_MIN + l.random.next_int_bounded(fx::REACT_SPREAD);
                    f.stage = Stage::Bite;
                    f.until = now + i64::from(window);
                    f.react_at = now + i64::from(react);
                }
            }
            Stage::Bite => {
                if f.react_at < f.until && now >= f.react_at {
                    self.fish_strike(cfg, e, l, ax, f, spot, false, day);
                } else if due {
                    // too slow: the fish lets go, the bobber pops up, the empty line comes in after a moment
                    set_hook(ax, fx::pack(state::FLOAT, true, rel(e, f.target)));
                    f.misses = f.misses.saturating_add(1);
                    f.stage = Stage::Missed;
                    f.until = now + i64::from(fx::MISS_TICKS);
                }
            }
            Stage::Fight => {
                if due {
                    self.fish_strike(cfg, e, l, ax, f, spot, true, day);
                } else if now > f.started && (now - f.started) % fx::TUG_EVERY == 0 {
                    // the tugs of the fight: a pull of the arms, a splash at the bobber
                    let (x, y, z) = f.target;
                    self.vox_swing(e, l);
                    self.fish_sound(f.target, "random.splash", 0.15, 1.2);
                    self.send_particles("splash", x, y + 0.1, z, 5, 0.2, 0.0, 0.2, 0.0);
                }
            }
            Stage::Missed if due => {
                self.vox_swing(e, l);
                set_hook(ax, fx::pack(state::REEL, true, rel(e, f.target)));
                f.catch.clear();
                f.stage = Stage::Reel;
                f.until = now + i64::from(fx::REEL_TICKS);
            }
            Stage::Reel if due => {
                if let Some(first) = f.catch.first() {
                    // the catch held up (the hand shows it until the landed stage ends; `show::tick_held` leaves it)
                    let mut held = first.copy();
                    held.size = 1;
                    l.equipment[0] = Some(held);
                    l.drop_chances[0] = 0.0;
                    let pitch = ((l.random.next_float() - l.random.next_float()) * 0.7 + 1.0) * 2.0;
                    self.living_sound(e, crate::villager_sound::tagged(crate::villager_sound::Kind::Work, "random.pop"), 0.2, pitch);
                    set_hook(ax, fx::pack(state::LANDED, true, (0.0, 0.0, 0.0)));
                    f.stage = Stage::Landed;
                    f.until = now + i64::from(fx::LANDED_TICKS);
                } else {
                    set_hook(ax, fx::pack(state::NONE, true, (0.0, 0.0, 0.0)));
                    f.stage = Stage::Ready;
                    f.until = now + i64::from(fx::SETTLE_MIN + l.random.next_int_bounded(fx::SETTLE_SPREAD));
                    if f.misses >= fx::MISSES_TO_MOVE {
                        // nothing bites here today: another spot
                        self.fish_move(f, e.id, now);
                    }
                }
            }
            Stage::Landed if due => {
                l.equipment[0] = Some(ItemStack::new(ROD, 1, 0));
                l.drop_chances[0] = 0.0;
                f.catch.clear();
                let level = ax.vil.vox.as_deref().map_or(1, |v| v.level);
                let caught = ax.vil.vox.as_deref().map_or(0, |v| fish_today(v, day));
                if caught >= day_quota(cfg, level, self.vox_prod_loss(f.job), f.job, day) {
                    // the day's catch is in: the line is wound up and the fisherman goes to its station (the store, the deliveries)
                    vox_mut(ax).work_day = day;
                    set_hook(ax, 0);
                    f.stage = Stage::Walk;
                    f.started = now;
                    return;
                }
                set_hook(ax, fx::pack(state::NONE, true, (0.0, 0.0, 0.0)));
                f.stage = Stage::Ready;
                f.until = now + i64::from(fx::SETTLE_MIN + l.random.next_int_bounded(fx::SETTLE_SPREAD));
                if l.random.next_int_bounded(fx::MOVE_ONE_IN) == 0 {
                    // now and then it tries its luck elsewhere
                    self.fish_move(f, e.id, now);
                }
            }
            _ => {}
        }
    }

    /// The cast: 2 blocks out up to the spot's reach, one cell to either side when there is water there, a little scatter inside the cell; the arm swing and the
    /// rod's sound (1.6.4 `FishingRodItem.use`: `random.bow`, 0.5, `0.4 / (nextFloat * 0.4 + 0.8)`). A spot whose water is gone is dropped.
    #[allow(clippy::too_many_arguments)]
    fn fish_cast(&mut self, e: &EntityBase, l: &mut LivingBase, ax: &mut AnimalCtx, f: &mut Fishing, spot: Spot, day: i64) {
        let now = self.time;
        let k = (2 + l.random.next_int_bounded((spot.reach - 1).max(1))).min(spot.reach);
        let side = l.random.next_int_bounded(3) - 1;
        let (px, pz) = (spot.dir[1], spot.dir[0]);
        let line = [spot.stand[0] + spot.dir[0] * k, spot.water_y, spot.stand[2] + spot.dir[1] * k];
        let mut c = [line[0] + px * side, line[1], line[2] + pz * side];
        if side != 0 && !self.fish_surface(c[0], c[1], c[2]) {
            c = line;
        }
        if !self.fish_surface(c[0], c[1], c[2]) {
            // the water is gone (built over, drained): not this spot today
            set_hook(ax, 0);
            Self::fish_drop_spot(f, day);
            return;
        }
        let jx = (f64::from(l.random.next_float()) - 0.5) * 0.6;
        let jz = (f64::from(l.random.next_float()) - 0.5) * 0.6;
        f.target = (f64::from(c[0]) + 0.5 + jx, f64::from(c[1]) + fx::SURFACE, f64::from(c[2]) + 0.5 + jz);
        self.vox_swing(e, l);
        let pitch = 0.4 / (l.random.next_float() * 0.4 + 0.8);
        self.living_sound(e, crate::villager_sound::tagged(crate::villager_sound::Kind::Work, "random.bow"), 0.5, pitch);
        set_hook(ax, fx::pack(state::CAST, true, rel(e, f.target)));
        f.stage = Stage::Cast;
        f.until = now + i64::from(fx::CAST_TICKS);
    }

    /// The strike: the catch of the fishing loot table (a content pack's, or the `bp_fishing` backport's with its junk and treasure; else 1.6.4's raw fish), and
    /// a big one lands an extra fish. It goes into the pocket at once (fish as cooked fish, so an interrupted reel loses nothing), what does not fit lies at the
    /// fisherman's feet; the reel flies the bobber back.
    #[allow(clippy::too_many_arguments)]
    fn fish_strike(&mut self, cfg: &VoxConfig, e: &EntityBase, l: &mut LivingBase, ax: &mut AnimalCtx, f: &mut Fishing, spot: Spot, big: bool, day: i64) {
        let now = self.time;
        self.vox_swing(e, l);
        let ctx = crate::loot::Context { open_water: spot.open, ..Default::default() };
        let mut catch = match self.fishing_loot() {
            Some(h) => h.drops(&l.random, &ctx),
            None => vec![ItemStack::new(RAW_FISH, 1, 0)],
        };
        catch.retain(|s| s.size > 0);
        if big {
            catch.push(ItemStack::new(RAW_FISH, 1, 0));
        }
        let mut fish = 0;
        for st in &catch {
            let put = if st.id == RAW_FISH { ItemStack::new(COOKED_FISH, st.size, 0) } else { st.copy() };
            fish += fish_in(&put);
            let rest = add_item(cfg, &mut vox_mut(ax).inventory, put.copy());
            if rest > 0 {
                // (a full pocket: the catch lies at the feet, it is not lost)
                let mut left = put.copy();
                left.size = rest;
                self.vox_drop_at(e, left);
            }
        }
        if fish > 0 {
            let v = vox_mut(ax);
            let had = fish_today(v, day);
            v.fish = (had + fish).clamp(0, 255) as u8;
            v.fish_day = day;
            f.misses = 0;
        } else {
            f.misses = f.misses.saturating_add(1);
        }
        f.catch = catch;
        set_hook(ax, fx::pack(state::REEL, true, rel(e, f.target)));
        f.stage = Stage::Reel;
        f.until = now + i64::from(fx::REEL_TICKS);
    }

    /// Moves to the next free spot of the list (after the one in use); false when there is none. The goal restarts with the pick's new target.
    fn fish_move(&mut self, f: &mut Fishing, me: u64, now: i64) -> bool {
        let Some(cur) = f.cur else { return false };
        let taken = self.fish_taken(me);
        let n = f.spots.len();
        let Some(i) = (1..n).map(|k| (cur + k) % n).find(|&i| !taken.contains(&f.spots[i].stand)) else { return false };
        f.cur = Some(i);
        f.stage = Stage::Walk;
        f.started = now;
        f.misses = 0;
        true
    }

    /// The spot in use comes off the list (its water is gone, or its walk failed); an empty list is made again only the next day.
    fn fish_drop_spot(f: &mut Fishing, day: i64) {
        if let Some(i) = f.cur.take() {
            if i < f.spots.len() {
                f.spots.remove(i);
            }
        }
        f.day = day;
        f.stage = Stage::Walk;
    }

    /// A sound at a place on the water (heard by the players near it).
    fn fish_sound(&mut self, at: (f64, f64, f64), name: &'static str, volume: f32, pitch: f32) {
        self.entity_notify(EntityEvent::Sound { name: crate::villager_sound::tagged(crate::villager_sound::Kind::Work, name), x: at.0, y: at.1, z: at.2, volume, pitch, except: None });
    }
}

/// The `Shore` place of the fishing stand cell `c`.
fn shore_key(c: [i32; 3]) -> super::places_slots::SlotKey {
    super::places_slots::SlotKey { kind: super::places::Kind::Shore, at: c, epoch: 0 }
}
