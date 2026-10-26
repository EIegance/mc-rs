//! Dynamic Mob Difficulty, the parkour leap (design 4.3): a mob of a high-level target whose path does not reach it jumps the gap or the
//! ledge in its way. A step after the goal selector (`dmd_parkour_tick`), not a goal and not an A* change: every `parkour.check-interval`
//! ticks a stuck mob scans 19 directions for the brink of a gap, picks a landing block 1..5 blocks beyond, and solves the smallest
//! take-off speed with the 1.6.4 airborne step (`v += 0.02 * dir; pos += v; v *= 0.91; vy = (vy - 0.08) * 0.98`); a plan is committed only
//! after the port's own `move_collide` physics, run on a copy of the mob, lands on the block. Then the mob walks to the brink
//! (`Approach`) and leaps (`Air`: full forward input until it lands). The extension's Random is drawn for the speed noise only.

use super::*;
use crate::dmd_ext::{DmdMobState, LeapState};
use crate::entity::{Aabb, EntityBase, LivingBase};
use crate::math_helper::floor_d;
use super::ai::{MoveControl, Navigation};

/// `LivingEntity.jump`: the vertical velocity of a jump.
const JUMP_VY: f64 = 0.42f32 as f64;
/// The vertical velocity of a mob standing on the ground (gravity after a collision zeroed it): a walk-off starts with it.
const GROUND_VY: f64 = -0.0784;
/// The directions searched, in degrees from the direction to the target, nearest first.
const OFFSETS: [i32; 19] = [0, 5, -5, 10, -10, 15, -15, 20, -20, 25, -25, 30, -30, 35, -35, 40, -40, 45, -45];
/// The highest a jump can land above the take-off (a block top 1 higher, with a little room for snow).
const MAX_RISE: f64 = 1.0625;
/// The farthest drop a leap lands on.
const MAX_DROP: f64 = 3.0;
/// Half the mob's width: the feet keep a mob up while the centre is this far beyond the edge.
const HALF: f64 = 0.3;
/// The longest an arc is simulated.
const MAX_AIR_TICKS: i32 = 40;
/// The jump searches' simulation budget (design 5).
const MAX_SIMS: u32 = 8;

fn is_hazard_ground(id: i32) -> bool {
    // lava, fire, cactus, and the fences / gates / walls whose collision box is 1.5 high
    matches!(id, 10 | 11 | 51 | 81 | 85 | 107 | 113 | 139)
}

fn is_hazard_cell(id: i32) -> bool {
    matches!(id, 10 | 11 | 51)
}

/// The parkour settings of the config, copied out so no borrow of the world is held.
#[derive(Clone, Copy)]
struct Par {
    interval: i32,
    max_ticks: i32,
    factor: f64,
    noise: f64,
}

/// A landing: the block column, the point of it to fly to and its top.
#[derive(Clone, Copy, Debug)]
struct Landing {
    block: (i32, i32),
    aim: (f64, f64),
    top: f64,
}

/// The unit vector from `a` to `b` (None when they coincide).
fn unit(a: (f64, f64), b: (f64, f64)) -> Option<(f64, f64)> {
    let (dx, dz) = (b.0 - a.0, b.1 - a.1);
    let d = (dx * dx + dz * dz).sqrt();
    (d > 1.0e-6).then(|| (dx / d, dz / d))
}

/// How far along `dir` from `edge` the landing block starts (its nearest corner).
fn near_edge(edge: (f64, f64), dir: (f64, f64), block: (i32, i32)) -> f64 {
    let mut best = f64::MAX;
    for (cx, cz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        let p = ((block.0 + cx) as f64 - edge.0) * dir.0 + ((block.1 + cz) as f64 - edge.1) * dir.1;
        best = best.min(p);
    }
    best
}

/// The airborne step in free space (design 4.3) from the brink: does a take-off at horizontal speed `h` and vertical speed `vy0` land
/// on the block whose top is `rel_top` above the feet and whose near edge is `near` away? The first tick leaves the ground (ground friction
/// 0.546, no forward input); the rest are airborne (+0.02 forward, friction 0.91, `vy = (vy - 0.08) * 0.98`). The centre has to pass
/// `near + 0.1` when the feet come down to the top; the box must not meet the block's side on the way up.
fn flight(h: f64, vy0: f64, rel_top: f64, near: f64) -> bool {
    let (mut s, mut y, mut vh, mut vy) = (0.0f64, 0.0f64, h, vy0);
    let side = near - HALF;
    for t in 0..MAX_AIR_TICKS {
        if t > 0 {
            vh += 0.02;
        }
        let falling = vy < 0.0;
        s += vh;
        y += vy;
        vh *= if t == 0 { 0.546 } else { 0.91 };
        vy = (vy - 0.08) * 0.98f32 as f64;
        if s <= HALF && y < 0.0 {
            // still over the take-off block
            y = 0.0;
        }
        let over = s > side;
        if falling {
            if over && y <= rel_top {
                return s >= near + 0.1;
            }
            if !over && y < rel_top - 1.0 {
                return false;
            }
        } else if over && y < rel_top {
            return false;
        }
    }
    false
}

/// The smallest take-off speed (steps of 0.01, up to `hmax`) that [`flight`] lands, preferring a walk-off to a jump; `(speed, jump)`.
fn solve_speed(rel_top: f64, near: f64, hmax: f64, vy_now: f64) -> Option<(f64, bool)> {
    for jump in [false, true] {
        if !jump && rel_top > 0.0 {
            continue;
        }
        let vy0 = if jump { JUMP_VY } else { vy_now };
        let mut i = 5;
        while f64::from(i) * 0.01 <= hmax + 1.0e-9 {
            let h = f64::from(i) * 0.01;
            if flight(h, vy0, rel_top, near) {
                return Some((h, jump));
            }
            i += 1;
        }
    }
    None
}

/// `move_control_tick`'s yaw for a direction.
fn yaw_of(dir: (f64, f64)) -> f32 {
    (mc_jvm::strict_trig::atan2(dir.1, dir.0) * 180.0 / (std::f32::consts::PI as f64)) as f32 - 90.0f32
}

impl World {
    /// Does something solid hold a point-sized foot at (`x`, `z`) with its feet at `feet`?
    fn dmd_supported(&mut self, x: f64, feet: f64, z: f64) -> bool {
        let q = Aabb::new(x - 0.01, feet - 0.25, z - 0.01, x + 0.01, feet - 0.02, z + 0.01);
        !self.get_collisions(&q).is_empty()
    }

    /// Does a wall stand where the mob's body would be at (`x`, `z`)?
    fn dmd_wall(&mut self, x: f64, feet: f64, z: f64, height: f64) -> bool {
        let q = Aabb::new(x - HALF, feet + 0.05, z - HALF, x + HALF, feet + height - 0.05, z + HALF);
        !self.get_collisions(&q).is_empty()
    }

    /// The top of the highest standing place in the block column (`bx`, `bz`) a mob with its feet at `feet` can land on: not more than
    /// [`MAX_RISE`] above and [`MAX_DROP`] below, headroom for the mob, not a fence top / lava / fire / cactus.
    fn dmd_landing_top(&mut self, bx: i32, bz: i32, feet: f64, height: f64) -> Option<f64> {
        let q = Aabb::new(f64::from(bx) + 0.1, feet - MAX_DROP - 0.1, f64::from(bz) + 0.1, f64::from(bx) + 0.9, feet + MAX_RISE + height + 0.2, f64::from(bz) + 0.9);
        let mut boxes = self.get_collisions(&q);
        boxes.sort_by(|a, b| b.max_y.total_cmp(&a.max_y));
        for i in 0..boxes.len() {
            let top = boxes[i].max_y;
            let rel = top - feet;
            if !(-MAX_DROP - 1.0e-6..=MAX_RISE).contains(&rel) {
                continue;
            }
            if boxes.iter().any(|o| o.max_y > top + 1.0e-9 && o.min_y < top + height - 1.0e-9) {
                continue;
            }
            let ground = self.get_block(bx, floor_d(top - 1.0e-6), bz);
            if is_hazard_ground(ground) || is_hazard_cell(self.get_block(bx, floor_d(top + 1.0e-6), bz)) || is_hazard_cell(self.get_block(bx, floor_d(top + 1.0e-6) + 1, bz)) {
                return None;
            }
            return Some(top);
        }
        None
    }

    /// Lava or cactus in the top cells of a gap column: nobody jumps over that.
    fn dmd_deadly_column(&mut self, bx: i32, bz: i32, feet: f64) -> bool {
        let y0 = floor_d(feet);
        (y0 - 4..=y0).any(|y| matches!(self.get_block(bx, y, bz), 10 | 11 | 81))
    }

    /// Runs the take-off on a copy of the mob with the port's own physics (`move_collide`, ground friction, the air acceleration of a full
    /// forward input) from `from`: does it come down on ground at or above `top` and not in lava or fire?
    #[allow(clippy::too_many_arguments)]
    fn dmd_leap_sim(&mut self, e: &EntityBase, l: &LivingBase, from: (f64, f64), dir: (f64, f64), h: f64, jump: bool, top: f64) -> bool {
        let mut c = e.clone();
        c.shape.move_by(from.0 - c.x, 0.0, from.1 - c.z);
        c.x = from.0;
        c.z = from.1;
        c.velocity_x = dir.0 * h;
        c.velocity_z = dir.1 * h;
        if jump {
            c.velocity_y = JUMP_VY;
        }
        c.on_ground = true;
        let target_yaw = yaw_of(dir);
        let mut airborne = false;
        for t in 0..MAX_AIR_TICKS {
            if t > 0 && !c.on_ground {
                c.yaw = super::mobs::clamp_and_wrap(c.yaw, target_yaw, 30.0);
                Self::update_velocity(&mut c, 0.0, 1.0, l.speed_in_air);
            }
            let friction = self.ground_friction(&c);
            let (vx, vy, vz) = (c.velocity_x, c.velocity_y, c.velocity_z);
            let m = self.move_collide(&mut c, vx, vy, vz);
            Self::move_zero_velocity(&mut c, &m);
            c.velocity_y -= 0.08;
            c.velocity_y *= 0.98f32 as f64;
            c.velocity_x *= f64::from(friction);
            c.velocity_z *= f64::from(friction);
            if !c.on_ground {
                airborne = true;
            } else if airborne || t >= 3 {
                break;
            }
        }
        if !(c.on_ground && airborne && c.shape.min_y >= top - 0.02) {
            return false;
        }
        let (bx, by, bz) = (floor_d(c.x), floor_d(c.shape.min_y + 0.01), floor_d(c.z));
        !is_hazard_cell(self.get_block(bx, by, bz)) && !is_hazard_ground(self.get_block(bx, floor_d(c.shape.min_y - 0.01), bz))
    }

    /// The plan for a take-off at `from`: the speed, the jump flag and the direction, verified by the simulation at the low and the high
    /// end of the noise. Bumps the speed a few times when the simulation falls short. `None`: the mob cannot make it.
    #[allow(clippy::too_many_arguments)]
    fn dmd_plan(&mut self, e: &EntityBase, l: &LivingBase, from: (f64, f64), land: &Landing, par: Par, sims: &mut u32) -> Option<(f64, bool, (f64, f64))> {
        let dir = unit(from, land.aim)?;
        let hmax = l.speed_attribute() * par.factor;
        let rel = land.top - e.shape.min_y;
        let near = near_edge(from, dir, land.block);
        let vy_now = if e.on_ground { GROUND_VY } else { e.velocity_y };
        let (hmin, jump) = solve_speed(rel, near, hmax, vy_now)?;
        let mut h = hmin * (1.0 + par.noise);
        for _ in 0..4 {
            if *sims + 2 > MAX_SIMS {
                return None;
            }
            *sims += 2;
            let lo = self.dmd_leap_sim(e, l, from, dir, h * (1.0 - par.noise), jump, land.top);
            if lo && self.dmd_leap_sim(e, l, from, dir, h * (1.0 + par.noise), jump, land.top) {
                return Some((h, jump, dir));
            }
            if !lo {
                h *= 1.05;
            } else {
                // the fast end overshoots: a slower leap cannot be told apart from the slow end failing; give this landing up
                return None;
            }
        }
        None
    }

    /// The jump search (design 4.3): the brink of a gap towards the target and a landing across it, as an `Approach`.
    fn dmd_parkour_search(&mut self, e: &EntityBase, l: &LivingBase, target: (f64, f64), par: Par) -> Option<LeapState> {
        let feet = e.shape.min_y;
        let height = f64::from(e.height);
        if !self.dmd_supported(e.x, feet, e.z) {
            return None;
        }
        let ms = l.speed_attribute();
        let max_d = if ms < 0.24 { 3.0 } else if ms < 0.3 { 4.0 } else { 5.0 };
        let base = mc_jvm::strict_trig::atan2(target.1 - e.z, target.0 - e.x);
        let dist0 = ((target.0 - e.x).powi(2) + (target.1 - e.z).powi(2)).sqrt();
        let mut sims = 0u32;
        for off in OFFSETS {
            let a = base + f64::from(off) * std::f64::consts::PI / 180.0;
            let dir = (mc_jvm::strict_trig::cos(a), mc_jvm::strict_trig::sin(a));
            // the brink: the last sample before the first column without a floor
            let mut last = (e.x, e.z);
            let mut col = (floor_d(e.x), floor_d(e.z));
            let mut edge = None;
            for k in 1..=16 {
                let t = 0.125 * f64::from(k);
                let p = (e.x + dir.0 * t, e.z + dir.1 * t);
                let c = (floor_d(p.0), floor_d(p.1));
                if c == col {
                    last = p;
                    continue;
                }
                col = c;
                if self.dmd_wall(p.0, feet, p.1, height) {
                    break;
                }
                if self.dmd_supported(p.0, feet, p.1) {
                    last = p;
                } else {
                    edge = Some(last);
                    break;
                }
            }
            let Some(edge) = edge else { continue };
            let edge_col = (floor_d(edge.0), floor_d(edge.1));
            // the landing: the columns beyond the brink along the ray
            let mut prev = edge_col;
            let mut lowest = f64::MAX;
            let mut t = 0.3;
            while t <= max_d + 1.0 {
                let c = (floor_d(edge.0 + dir.0 * t), floor_d(edge.1 + dir.1 * t));
                t += 0.25;
                if c == prev {
                    continue;
                }
                prev = c;
                if self.dmd_deadly_column(c.0, c.1, feet) {
                    break;
                }
                let top = self.dmd_landing_top(c.0, c.1, feet, height);
                let seen_gap = lowest;
                lowest = lowest.min(top.unwrap_or(f64::NEG_INFINITY));
                let Some(top) = top else { continue };
                // a landing needs a gap before it: some column on the way is lower than the landing by a block, or has no floor
                if seen_gap > top - 0.9 {
                    continue;
                }
                // the points of the block nearest the brink: corners and edge middles, 0.2 inside
                let mut aims = [(0.0, 0.0); 8];
                let (x0, z0) = (f64::from(c.0), f64::from(c.1));
                let pts = [(0.2, 0.2), (0.8, 0.2), (0.2, 0.8), (0.8, 0.8), (0.5, 0.2), (0.5, 0.8), (0.2, 0.5), (0.8, 0.5)];
                for (i, (px, pz)) in pts.iter().enumerate() {
                    aims[i] = (x0 + px, z0 + pz);
                }
                aims.sort_by(|p, q| {
                    let dp = (p.0 - edge.0).powi(2) + (p.1 - edge.1).powi(2);
                    let dq = (q.0 - edge.0).powi(2) + (q.1 - edge.1).powi(2);
                    dp.total_cmp(&dq)
                });
                for aim in aims.iter().take(2) {
                    // a landing must bring the mob a block closer
                    if ((aim.0 - target.0).powi(2) + (aim.1 - target.1).powi(2)).sqrt() > dist0 - 1.0 {
                        continue;
                    }
                    let land = Landing { block: c, aim: *aim, top };
                    if sims + 2 > MAX_SIMS {
                        return None;
                    }
                    if self.dmd_plan(e, l, edge, &land, par, &mut sims).is_some() {
                        let d = unit(edge, land.aim)?;
                        return Some(LeapState::Approach { edge, dir: d, block: land.block, aim: land.aim, land_top: land.top, ticks: 0 });
                    }
                }
            }
        }
        None
    }

    /// Is the path unable to bring the mob to the target? No path, or its last node more than 1.5 blocks (horizontal) from the target's block.
    fn dmd_path_falls_short(nav: &Navigation, target: (f64, f64)) -> bool {
        match &nav.path {
            Some(p) if p.len() > 0 => {
                let (x, _, z) = p.nodes[p.len() - 1];
                let (dx, dz) = (f64::from(x - floor_d(target.0)), f64::from(z - floor_d(target.1)));
                (dx * dx + dz * dz).sqrt() > 1.5
            }
            _ => true,
        }
    }

    /// The parkour step of one mob tick, after the goal selector and before the navigation (design 4.3). Returns true while a leap runs:
    /// the caller then skips `nav_tick`.
    pub(super) fn dmd_parkour_tick(&mut self, e: &mut EntityBase, l: &mut LivingBase, nav: &mut Navigation, mv: &mut MoveControl, st: &mut DmdMobState, target: Option<u64>) -> bool {
        if !st.parkour {
            return false;
        }
        let par = match self.dmd.as_deref() {
            Some(d) if d.mob_on(st) => {
                let c = &d.config;
                Par { interval: c.parkour_check_interval, max_ticks: c.parkour_max_attempt_ticks, factor: c.parkour_max_speed_factor, noise: c.parkour_speed_noise }
            }
            _ => return false,
        };
        match st.leap {
            LeapState::None => {
                if st.parkour_check > 0 {
                    st.parkour_check -= 1;
                    return false;
                }
                st.parkour_check = (par.interval - 1).max(0);
                let Some(t) = target else { return false };
                if !e.on_ground || l.in_water || self.is_in_lava(e) {
                    return false;
                }
                let Some((tx, _, tz, _, _, _)) = self.target_body(t) else { return false };
                let (dx, dz) = (tx - e.x, tz - e.z);
                if dx * dx + dz * dz <= 4.0 || !Self::dmd_path_falls_short(nav, (tx, tz)) {
                    return false;
                }
                if let Some(d) = self.dmd.as_deref_mut() {
                    d.parkour_searches += 1;
                }
                if let Some(plan) = self.dmd_parkour_search(e, l, (tx, tz), par) {
                    st.leap = plan;
                    // the walk to the brink starts this tick
                    return self.dmd_parkour_tick(e, l, nav, mv, st, target);
                }
                false
            }
            LeapState::Approach { edge, dir, block, aim, land_top, ticks } => {
                let ticks = ticks + 1;
                if ticks > par.max_ticks || target.is_none() || !e.on_ground || l.in_water {
                    st.leap = LeapState::None;
                    return false;
                }
                let ahead = (edge.0 - e.x) * dir.0 + (edge.1 - e.z) * dir.1;
                let dist = ((edge.0 - e.x).powi(2) + (edge.1 - e.z).powi(2)).sqrt();
                if ahead > 0.0 && dist > 0.12 {
                    st.leap = LeapState::Approach { edge, dir, block, aim, land_top, ticks };
                    mv.x = edge.0;
                    mv.y = e.shape.min_y;
                    mv.z = edge.1;
                    mv.speed = 1.0;
                    mv.moving = true;
                    return true;
                }
                // at the brink: plan again from where the mob really stands and go
                let land = Landing { block, aim, top: land_top };
                let mut sims = 0;
                let plan = self.dmd_plan(e, l, (e.x, e.z), &land, par, &mut sims);
                let Some((h, jump, dir)) = plan else {
                    st.leap = LeapState::None;
                    return false;
                };
                let noise = if par.noise > 0.0 { self.dmd.as_deref().map_or(0.0, |d| (d.random.next_double() * 2.0 - 1.0) * par.noise) } else { 0.0 };
                let h = h * (1.0 + noise);
                e.velocity_x = dir.0 * h;
                e.velocity_z = dir.1 * h;
                if jump {
                    e.velocity_y = JUMP_VY;
                }
                e.velocity_dirty = true;
                nav.path = None;
                mv.moving = false;
                if let Some(d) = self.dmd.as_deref_mut() {
                    d.parkour_leaps += 1;
                }
                st.leap = LeapState::Air { dir, ticks: 0, airborne: false };
                true
            }
            LeapState::Air { dir, ticks, airborne } => {
                let ticks = ticks + 1;
                let airborne = airborne || !e.on_ground;
                if ticks >= MAX_AIR_TICKS || (airborne && e.on_ground) || (!airborne && ticks >= 5) {
                    st.leap = LeapState::None;
                    st.parkour_check = (par.interval - 1).max(0);
                    nav.path = None;
                    return false;
                }
                st.leap = LeapState::Air { dir, ticks, airborne };
                if !e.on_ground {
                    // a full forward input: the move control's speed times the movement speed is exactly 1
                    mv.x = e.x + dir.0 * 3.0;
                    mv.y = e.shape.min_y;
                    mv.z = e.z + dir.1 * 3.0;
                    mv.speed = 1.0 / l.speed_attribute();
                    mv.moving = true;
                } else {
                    mv.moving = false;
                }
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flat_jump_clears_a_gap_the_walk_off_cannot() {
        // 2 blocks of gap: the near edge of the landing block is 2 away, the top level with the feet
        let (h, jump) = solve_speed(0.0, 2.0, 0.37, GROUND_VY).expect("a 2-block gap is within 0.23 * 1.6");
        assert!(jump && h > 0.2 && h <= 0.37, "{h} {jump}");
        // a 4-block gap is beyond a zombie
        assert!(solve_speed(0.0, 4.0, 0.37, GROUND_VY).is_none());
    }

    #[test]
    fn a_one_block_ledge_up_needs_the_jump_and_two_up_is_out_of_reach() {
        let (_, jump) = solve_speed(1.0, 1.5, 0.37, GROUND_VY).expect("1 up, 1.5 across");
        assert!(jump);
        assert!(solve_speed(2.0, 1.5, 0.6, GROUND_VY).is_none());
    }

    #[test]
    fn a_drop_to_a_lower_ledge_can_be_walked_off() {
        let (h, jump) = solve_speed(-2.0, 1.0, 0.37, GROUND_VY).expect("2 down, 1 across");
        assert!(!jump && h <= 0.37, "{h}");
        // two across the same drop takes the jump
        let (_, jump) = solve_speed(-2.0, 2.0, 0.37, GROUND_VY).expect("2 down, 2 across");
        assert!(jump);
    }

    #[test]
    fn the_flight_lands_short_when_slow_and_the_slowest_speed_is_monotone() {
        assert!(!flight(0.05, JUMP_VY, 0.0, 2.0));
        assert!(flight(0.3, JUMP_VY, 0.0, 2.0));
        let (h, _) = solve_speed(0.0, 2.0, 0.5, GROUND_VY).unwrap();
        assert!(!flight(h - 0.01, JUMP_VY, 0.0, 2.0) && flight(h, JUMP_VY, 0.0, 2.0));
    }

    #[test]
    fn the_hazards_are_lava_fire_cactus_and_fence_tops() {
        for id in [10, 11, 51, 81, 85, 107, 113, 139] {
            assert!(is_hazard_ground(id), "{id}");
        }
        assert!(!is_hazard_ground(1) && !is_hazard_ground(44));
        assert!(is_hazard_cell(10) && is_hazard_cell(51) && !is_hazard_cell(8));
    }
}
