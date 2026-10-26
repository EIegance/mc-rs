//! Dynamic Mob Difficulty, the parkour leap (design 4.3, redone for PT9 after barribob's CC0 mod "Mobs Attempt Parkour", `JumpToTargetGoal`
//! and `ModUtils`): a mob of a high-level target whose path does not reach it jumps the gap, the ledge or the drop in its way. A step after
//! the goal selector (`dmd_parkour_tick`), not a goal and not an A* change.
//!
//! Every `parkour.check-interval` ticks a stuck mob (no path, or one that ends more than 1.5 blocks from the target) plans a jump:
//!  1. the places it can walk to within 8 blocks are flooded (steps up 1, down 3: the path finder's own reach);
//!  2. the cells at the edge of that area (a neighbour with nothing to stand on and no wall) are the take-off cells, nearest to the target
//!     first; from each the mod's search runs: rays within 50 degrees of the direction to the target find the brink (the last point with a
//!     floor), the columns beyond it give the landing blocks (1..5 blocks away, up to `parkour.max-drop` below, 1 above), a block the mob
//!     could walk to anyway is no landing, and a landing must bring it closer to the target;
//!  3. the candidates are scored (the walk to the take-off cell, the jump length, the drop, the distance left) and tried best first: the
//!     smallest take-off speed that lands on the middle of the block in the 1.6.4 airborne step (`v += 0.02 * dir; pos += v; v *= 0.91;
//!     vy = (vy - 0.08) * 0.98`), a walk-off with a hop of 0.1 or a jump of 0.42, then the port's own `move_collide` physics on a copy of the
//!     mob at the low and the high end of the speed noise.
//!
//! A plan is `Approach`: the mob walks the flood's route to the take-off cell (around walls, up steps), to the brink, and sets the real
//! launch velocity (horizontal along the planned direction, vertical hop or jump); then `Air` holds the full forward input until it lands.
//! The extension's Random is drawn for the speed noise only.

use super::*;
use crate::dmd_ext::{DmdMobState, LeapState, MAX_ROUTE};
use crate::entity::{Aabb, EntityBase, LivingBase};
use crate::math_helper::floor_d;
use super::ai::{MoveControl, Navigation};
use std::collections::HashMap;

/// `LivingEntity.jump`: the vertical velocity of a jump.
const JUMP_VY: f64 = 0.42f32 as f64;
/// The small hop of a walk-off (the mod's `leapTowards` with a vertical speed of 0.1): the mob leaves the ground at once, so the ground
/// friction does not eat the take-off speed.
const HOP_VY: f64 = 0.1;
/// The offsets searched, in degrees from the direction to the target, nearest first.
const ANGLES: [i32; 11] = [0, 10, -10, 20, -20, 30, -30, 40, -40, 50, -50];
/// The highest a jump can land above the take-off (a block top 1 higher, with a little room for snow).
const MAX_RISE: f64 = 1.0625;
/// The drop the mob walks down (the path finder's safe fall): the flood's reach.
const WALK_DROP: f64 = 3.0;
/// Half the mob's width: the feet keep a mob up while the centre is this far beyond the edge.
const HALF: f64 = 0.3;
/// The longest an arc is simulated.
const MAX_AIR_TICKS: i32 = 60;
/// The jump searches' simulation budget (design 5).
const MAX_SIMS: u32 = 8;
/// How far (blocks, each way) the walkable area is flooded.
const RADIUS: i32 = 8;
/// The most cells of the flood.
const MAX_CELLS: usize = 200;
/// How many take-off cells are searched.
const MAX_BRINKS: usize = 6;
/// How many landing candidates are collected before the simulation picks one.
const MAX_CANDS: usize = 16;
const DIRS: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
const NO_PARENT: u16 = u16::MAX;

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
    max_drop: f64,
    /// The mob's health: a drop is taken only when its fall damage is at most half of it.
    health: f64,
}

/// A landing: the block column, the point of it to fly to and its top.
#[derive(Clone, Copy, Debug)]
struct Landing {
    block: (i32, i32),
    aim: (f64, f64),
    top: f64,
}

/// A place the mob can walk to: its block column, the height of the floor there, the steps from the start and the cell it came from; bit
/// `k` of `gaps` says the neighbour in `DIRS[k]` has nothing to stand on and no wall in the way (a brink).
#[derive(Clone, Copy, Debug)]
struct Cell {
    x: i32,
    z: i32,
    top: f64,
    steps: u16,
    parent: u16,
    gaps: u8,
}

/// The waypoints of a walk: block x, block z and the floor height there.
type Route = [(i32, i32, f32); MAX_ROUTE];

/// A planned jump before the simulation: from `cell`'s brink point `edge` to `land`.
#[derive(Clone, Copy, Debug)]
struct Cand {
    cell: usize,
    edge: (f64, f64),
    land: Landing,
    score: f64,
}

/// The unit vector from `a` to `b` (None when they coincide).
fn unit(a: (f64, f64), b: (f64, f64)) -> Option<(f64, f64)> {
    let (dx, dz) = (b.0 - a.0, b.1 - a.1);
    let d = (dx * dx + dz * dz).sqrt();
    (d > 1.0e-6).then(|| (dx / d, dz / d))
}

fn dist(a: (f64, f64), b: (f64, f64)) -> f64 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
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

/// The airborne step in free space (design 4.3) from the brink: does a take-off at horizontal speed `h` and vertical speed `vy0` land on the
/// block whose top is `rel_top` above the feet and whose near edge is `near` away, with the centre `depth` past that edge? The first tick leaves
/// the ground (ground friction 0.546, no forward input); the rest are airborne (+0.02 forward, friction 0.91, `vy = (vy - 0.08) * 0.98`). The
/// box must not meet the block's side on the way up, nor the cliff the mob drops along (the centre is held over the take-off block until it is
/// more than half a width beyond the brink).
fn flight(h: f64, vy0: f64, rel_top: f64, near: f64, depth: f64) -> bool {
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
                return s >= near + depth;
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

/// How far into the landing block the centre should come down, best first: the middle of a block, then less.
const DEPTHS: [f64; 3] = [0.5, 0.25, 0.1];

/// The smallest take-off speed (steps of 0.01, up to `hmax`) that [`flight`] lands, preferring the middle of the block, then a walk-off with
/// a hop to a jump; `(speed, jump)`.
fn solve_speed(rel_top: f64, near: f64, hmax: f64) -> Option<(f64, bool)> {
    for depth in DEPTHS {
        for jump in [false, true] {
            if !jump && rel_top > 0.0 {
                continue;
            }
            let vy0 = if jump { JUMP_VY } else { HOP_VY };
            let mut i = 5;
            while f64::from(i) * 0.01 <= hmax + 1.0e-9 {
                let h = f64::from(i) * 0.01;
                if flight(h, vy0, rel_top, near, depth) {
                    return Some((h, jump));
                }
                i += 1;
            }
        }
    }
    None
}

/// `move_control_tick`'s yaw for a direction.
fn yaw_of(dir: (f64, f64)) -> f32 {
    (mc_jvm::strict_trig::atan2(dir.1, dir.0) * 180.0 / (std::f32::consts::PI as f64)) as f32 - 90.0f32
}

/// The waypoints of the walk to cell `at`: the corners of the route (where it turns, and the first cell at a new height, so the move control
/// jumps up the step), ending in `at` itself. `None` when there are more than [`MAX_ROUTE`].
fn route_of(cells: &[Cell], at: usize) -> Option<(Route, usize)> {
    let mut chain = Vec::new();
    let mut k = at;
    while cells[k].parent != NO_PARENT {
        chain.push(k);
        k = cells[k].parent as usize;
    }
    let start = k;
    chain.reverse();
    let mut out = [(0, 0, 0.0f32); MAX_ROUTE];
    let mut n = 0;
    for (i, &ci) in chain.iter().enumerate() {
        let c = cells[ci];
        let prev = if i == 0 { cells[start] } else { cells[chain[i - 1]] };
        let keep = match chain.get(i + 1) {
            None => true,
            Some(&ni) => {
                let nx = cells[ni];
                (nx.x - c.x, nx.z - c.z) != (c.x - prev.x, c.z - prev.z) || (c.top - prev.top).abs() > 0.05
            }
        };
        if keep {
            if n == MAX_ROUTE {
                return None;
            }
            out[n] = (c.x, c.z, c.top as f32);
            n += 1;
        }
    }
    Some((out, n))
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
    /// [`MAX_RISE`] above and `max_drop` below, headroom for the mob, not a fence top / lava / fire / cactus.
    fn dmd_landing_top(&mut self, bx: i32, bz: i32, feet: f64, height: f64, max_drop: f64) -> Option<f64> {
        let q = Aabb::new(f64::from(bx) + 0.1, feet - max_drop - 0.1, f64::from(bz) + 0.1, f64::from(bx) + 0.9, feet + MAX_RISE + height + 0.2, f64::from(bz) + 0.9);
        let mut boxes = self.get_collisions(&q);
        boxes.sort_by(|a, b| b.max_y.total_cmp(&a.max_y));
        for i in 0..boxes.len() {
            let top = boxes[i].max_y;
            let rel = top - feet;
            if !(-max_drop - 1.0e-6..=MAX_RISE).contains(&rel) {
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

    /// The flood of the places the mob can walk to from the block column (`sx`, `sz`) with the floor at `top0`: the cells (the first is the
    /// start) and an index by column. Neighbours that cannot be walked to are classified once: a gap (nothing in the way of the body) marks a
    /// brink bit on the cell next to it.
    fn dmd_walk_cells(&mut self, sx: i32, sz: i32, top0: f64, height: f64) -> (Vec<Cell>, HashMap<(i32, i32), usize>) {
        let mut cells = vec![Cell { x: sx, z: sz, top: top0, steps: 0, parent: NO_PARENT, gaps: 0 }];
        let mut index: HashMap<(i32, i32), usize> = HashMap::new();
        index.insert((sx, sz), 0);
        // a column that is no place to stand: true = a gap, false = a wall
        let mut blocked: HashMap<(i32, i32), bool> = HashMap::new();
        let mut i = 0;
        while i < cells.len() {
            let c = cells[i];
            let mut gaps = 0u8;
            for (k, (dx, dz)) in DIRS.iter().enumerate() {
                let n = (c.x + dx, c.z + dz);
                if index.contains_key(&n) || (n.0 - sx).abs() > RADIUS || (n.1 - sz).abs() > RADIUS {
                    continue;
                }
                let gap = match blocked.get(&n) {
                    Some(g) => *g,
                    None => {
                        if cells.len() >= MAX_CELLS {
                            continue;
                        }
                        if let Some(top) = self.dmd_landing_top(n.0, n.1, c.top, height, WALK_DROP) {
                            index.insert(n, cells.len());
                            cells.push(Cell { x: n.0, z: n.1, top, steps: c.steps + 1, parent: i as u16, gaps: 0 });
                            continue;
                        }
                        let g = !self.dmd_wall(f64::from(n.0) + 0.5, c.top, f64::from(n.1) + 0.5, height);
                        blocked.insert(n, g);
                        g
                    }
                };
                if gap {
                    gaps |= 1 << k;
                }
            }
            cells[i].gaps = gaps;
            i += 1;
        }
        (cells, index)
    }

    /// The brink along a ray: from `from` on the floor at `feet`, the last sample (every 1/8 block, up to 2 blocks) before the first column
    /// without a floor. `None` when a wall comes first or the floor goes on.
    fn dmd_ray_edge(&mut self, from: (f64, f64), dir: (f64, f64), feet: f64, height: f64) -> Option<(f64, f64)> {
        let mut last = from;
        let mut col = (floor_d(from.0), floor_d(from.1));
        for k in 1..=16 {
            let t = 0.125 * f64::from(k);
            let p = (from.0 + dir.0 * t, from.1 + dir.1 * t);
            let c = (floor_d(p.0), floor_d(p.1));
            if c == col {
                last = p;
                continue;
            }
            col = c;
            // (probed a little inside the new column: a sample exactly on a block boundary touches the block behind it)
            let q = (p.0 + dir.0 * 0.03, p.1 + dir.1 * 0.03);
            if self.dmd_wall(q.0, feet, q.1, height) {
                return None;
            }
            if self.dmd_supported(q.0, feet, q.1) {
                last = p;
            } else {
                return Some(last);
            }
        }
        None
    }

    /// Runs the take-off on a copy of the mob with the port's own physics (`move_collide`, ground friction, the air acceleration of a full
    /// forward input) from `from` with the feet at `feet`: does it come down on ground at or above `top` and not in lava or fire?
    #[allow(clippy::too_many_arguments)]
    fn dmd_leap_sim(&mut self, e: &EntityBase, l: &LivingBase, from: (f64, f64), feet: f64, dir: (f64, f64), h: f64, jump: bool, top: f64) -> bool {
        let mut c = e.clone();
        let dy = feet - c.shape.min_y;
        c.shape.move_by(from.0 - c.x, dy, from.1 - c.z);
        c.x = from.0;
        c.y += dy;
        c.z = from.1;
        c.velocity_x = dir.0 * h;
        c.velocity_z = dir.1 * h;
        c.velocity_y = if jump { JUMP_VY } else { HOP_VY };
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

    /// The plan for a take-off at `from` with the feet at `feet`: the speed, the jump flag and the direction, verified by the simulation at the
    /// low and the high end of the noise. Bumps the speed a few times when the simulation falls short (and eases it when the fast end
    /// overshoots). `None`: the mob cannot make it.
    #[allow(clippy::too_many_arguments)]
    fn dmd_plan(&mut self, e: &EntityBase, l: &LivingBase, from: (f64, f64), feet: f64, land: &Landing, par: Par, sims: &mut u32) -> Option<(f64, bool, (f64, f64))> {
        let dir = unit(from, land.aim)?;
        let hmax = l.speed_attribute() * par.factor;
        let rel = land.top - feet;
        let near = near_edge(from, dir, land.block);
        let (hmin, jump) = solve_speed(rel, near, hmax)?;
        let mut h = hmin * (1.0 + par.noise);
        for _ in 0..4 {
            if *sims + 2 > MAX_SIMS {
                return None;
            }
            *sims += 2;
            let lo = self.dmd_leap_sim(e, l, from, feet, dir, h * (1.0 - par.noise), jump, land.top);
            if lo && self.dmd_leap_sim(e, l, from, feet, dir, h * (1.0 + par.noise), jump, land.top) {
                return Some((h, jump, dir));
            }
            h *= if lo { 0.95 } else { 1.05 };
        }
        None
    }

    /// The jump search (design 4.3): the take-off cell and brink, the landing across or below it and the walk to it, as an `Approach`.
    fn dmd_parkour_search(&mut self, e: &EntityBase, l: &LivingBase, target: (f64, f64), par: Par) -> Option<LeapState> {
        let feet = e.shape.min_y;
        let height = f64::from(e.height);
        if !self.dmd_supported(e.x, feet, e.z) {
            return None;
        }
        let (cells, index) = self.dmd_walk_cells(floor_d(e.x), floor_d(e.z), feet, height);
        let ms = l.speed_attribute();
        let max_d = if ms < 0.24 { 3.0 } else if ms < 0.3 { 4.0 } else { 5.0 };
        let dist0 = dist((e.x, e.z), target);
        // the take-off cells: next to a gap, the cheapest way to the target first
        let mut brinks: Vec<(f64, usize)> = cells
            .iter()
            .enumerate()
            .filter(|(_, c)| c.gaps != 0)
            .map(|(i, c)| (f64::from(c.steps) + 0.5 * dist((f64::from(c.x) + 0.5, f64::from(c.z) + 0.5), target), i))
            .collect();
        brinks.sort_by(|a, b| a.0.total_cmp(&b.0));
        brinks.truncate(MAX_BRINKS);
        let mut cands: Vec<Cand> = Vec::new();
        'brinks: for &(_, ci) in &brinks {
            let c = cells[ci];
            let centre = (f64::from(c.x) + 0.5, f64::from(c.z) + 0.5);
            let base = mc_jvm::strict_trig::atan2(target.1 - centre.1, target.0 - centre.0);
            for off in ANGLES {
                let a = base + f64::from(off) * std::f64::consts::PI / 180.0;
                let dir = (mc_jvm::strict_trig::cos(a), mc_jvm::strict_trig::sin(a));
                let Some(edge) = self.dmd_ray_edge(centre, dir, c.top, height) else { continue };
                // the landing: the columns beyond the brink along the ray
                let mut prev = (floor_d(edge.0), floor_d(edge.1));
                let mut t = 0.3;
                while t <= max_d + 1.0 {
                    let jump_len = t;
                    let col = (floor_d(edge.0 + dir.0 * t), floor_d(edge.1 + dir.1 * t));
                    t += 0.25;
                    if col == prev {
                        continue;
                    }
                    prev = col;
                    if self.dmd_deadly_column(col.0, col.1, c.top) {
                        break;
                    }
                    let Some(top) = self.dmd_landing_top(col.0, col.1, c.top, height, par.max_drop) else { continue };
                    // a place the mob walks to anyway is no landing
                    if index.get(&col).is_some_and(|&k| (cells[k].top - top).abs() < 0.3) {
                        continue;
                    }
                    let drop = (c.top - top).max(0.0);
                    // (fall damage is the drop minus 3, rounded up; a mob takes no fall that costs more than half its health)
                    if (drop - 3.0).max(0.0).ceil() > par.health * 0.5 {
                        continue;
                    }
                    // the middle of the block first, then the points nearest the brink
                    let (x0, z0) = (f64::from(col.0), f64::from(col.1));
                    let mut aims = [(x0 + 0.5, z0 + 0.5), (0.0, 0.0), (0.0, 0.0)];
                    let mut near_pts = [(0.2, 0.2), (0.8, 0.2), (0.2, 0.8), (0.8, 0.8), (0.5, 0.2), (0.5, 0.8), (0.2, 0.5), (0.8, 0.5)].map(|(px, pz)| (x0 + px, z0 + pz));
                    near_pts.sort_by(|p, q| dist(*p, edge).total_cmp(&dist(*q, edge)));
                    aims[1] = near_pts[0];
                    aims[2] = near_pts[1];
                    // a landing must bring the mob closer (two blocks for a drop that hurts)
                    let need = if drop > WALK_DROP { 2.0 } else { 1.0 };
                    for aim in aims {
                        let left = dist(aim, target);
                        if left > dist0 - need {
                            continue;
                        }
                        if cands.iter().any(|k| k.cell == ci && k.land.block == col && k.land.aim == aim) {
                            continue;
                        }
                        let score = f64::from(c.steps) + 0.5 * left + jump_len + 0.3 * drop;
                        cands.push(Cand { cell: ci, edge, land: Landing { block: col, aim, top }, score });
                        if cands.len() >= MAX_CANDS {
                            break 'brinks;
                        }
                    }
                }
            }
        }
        cands.sort_by(|a, b| a.score.total_cmp(&b.score));
        let mut sims = 0u32;
        for cand in cands {
            if sims + 2 > MAX_SIMS {
                break;
            }
            let c = cells[cand.cell];
            if self.dmd_plan(e, l, cand.edge, c.top, &cand.land, par, &mut sims).is_none() {
                continue;
            }
            let Some((route, len)) = route_of(&cells, cand.cell) else { continue };
            let dir = unit(cand.edge, cand.land.aim)?;
            return Some(LeapState::Approach {
                route,
                len: len as u8,
                at: 0,
                cell_top: c.top,
                edge: cand.edge,
                dir,
                block: cand.land.block,
                aim: cand.land.aim,
                land_top: cand.land.top,
                ticks: 0,
                // (the walk takes about 4 ticks a block; this is three times that)
                limit: par.max_ticks + 12 * i32::from(c.steps),
            });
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
                Par { interval: c.parkour_check_interval, max_ticks: c.parkour_max_attempt_ticks, factor: c.parkour_max_speed_factor, noise: c.parkour_speed_noise, max_drop: f64::from(c.parkour_max_drop), health: f64::from(l.health) }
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
            LeapState::Approach { route, len, mut at, cell_top, edge, dir, block, aim, land_top, ticks, limit } => {
                let ticks = ticks + 1;
                if ticks > limit || target.is_none() || l.in_water || e.shape.min_y < cell_top - 1.6 {
                    st.leap = LeapState::None;
                    return false;
                }
                let keep = |st: &mut DmdMobState, at: u8| {
                    st.leap = LeapState::Approach { route, len, at, cell_top, edge, dir, block, aim, land_top, ticks, limit };
                };
                // the walk to the take-off cell, corner by corner
                while at < len {
                    let (wx, wz, wtop) = route[at as usize];
                    let (cx, cz) = (f64::from(wx) + 0.5, f64::from(wz) + 0.5);
                    if dist((e.x, e.z), (cx, cz)) < 0.35 {
                        at += 1;
                        continue;
                    }
                    keep(st, at);
                    mv.x = cx;
                    mv.y = f64::from(wtop);
                    mv.z = cz;
                    mv.speed = 1.0;
                    mv.moving = true;
                    return true;
                }
                // then to the brink
                let ahead = (edge.0 - e.x) * dir.0 + (edge.1 - e.z) * dir.1;
                let d_edge = dist((e.x, e.z), edge);
                if !e.on_ground || (ahead > 0.0 && d_edge > 0.12) {
                    keep(st, at);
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
                let feet = e.shape.min_y;
                let plan = self.dmd_plan(e, l, (e.x, e.z), feet, &land, par, &mut sims);
                let Some((h, jump, dir)) = plan else {
                    st.leap = LeapState::None;
                    return false;
                };
                let noise = if par.noise > 0.0 { self.dmd.as_deref().map_or(0.0, |d| (d.random.next_double() * 2.0 - 1.0) * par.noise) } else { 0.0 };
                let h = h * (1.0 + noise);
                e.velocity_x = dir.0 * h;
                e.velocity_z = dir.1 * h;
                if e.velocity_y < HOP_VY {
                    e.velocity_y = if jump { JUMP_VY } else { HOP_VY };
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
        let (h, jump) = solve_speed(0.0, 2.0, 0.37).expect("a 2-block gap is within 0.23 * 1.6");
        assert!(jump && h > 0.2 && h <= 0.37, "{h} {jump}");
        // a 4-block gap is beyond a zombie
        assert!(solve_speed(0.0, 4.0, 0.37).is_none());
    }

    #[test]
    fn a_one_block_ledge_up_needs_the_jump_and_two_up_is_out_of_reach() {
        let (_, jump) = solve_speed(1.0, 1.5, 0.37).expect("1 up, 1.5 across");
        assert!(jump);
        assert!(solve_speed(2.0, 1.5, 0.6).is_none());
    }

    #[test]
    fn a_drop_to_a_lower_ledge_is_a_hop_and_a_farther_one_a_jump() {
        let (h, jump) = solve_speed(-2.0, 1.0, 0.37).expect("2 down, 1 across");
        assert!(!jump && h <= 0.37, "{h}");
        // two across the same drop takes the jump
        let (_, jump) = solve_speed(-2.0, 2.0, 0.37).expect("2 down, 2 across");
        assert!(jump);
        // a tall cliff: the landing at its foot (one block out) is reached by a walk-off with some speed
        let (h, jump) = solve_speed(-6.0, 1.0, 0.37).expect("6 down, 1 across");
        assert!(!jump && h >= 0.05, "{h}");
    }

    #[test]
    fn the_flight_lands_short_when_slow_and_the_slowest_speed_is_monotone() {
        assert!(!flight(0.05, JUMP_VY, 0.0, 2.0, 0.5));
        assert!(flight(0.45, JUMP_VY, 0.0, 2.0, 0.5));
        let (h, jump) = solve_speed(0.0, 2.0, 0.5).unwrap();
        let vy = if jump { JUMP_VY } else { HOP_VY };
        assert!(!flight(h - 0.01, vy, 0.0, 2.0, 0.5) && flight(h, vy, 0.0, 2.0, 0.5));
    }

    #[test]
    fn the_leap_aims_for_the_middle_of_the_block_when_the_speed_allows() {
        // a 2-block gap onto a block 1 wide: the middle is 0.5 past the near edge
        let (h, jump) = solve_speed(0.0, 2.0, 0.6).unwrap();
        assert!(jump && flight(h, JUMP_VY, 0.0, 2.0, 0.5) && !flight(h, JUMP_VY, 0.0, 2.0, 0.9));
        // a speed that only just makes the edge settles for less depth
        let (hedge, _) = solve_speed(0.0, 3.0, 0.45).unwrap();
        assert!(flight(hedge, JUMP_VY, 0.0, 3.0, 0.1));
    }

    fn cell(x: i32, z: i32, top: f64, steps: u16, parent: u16) -> Cell {
        Cell { x, z, top, steps, parent, gaps: 0 }
    }

    #[test]
    fn a_route_keeps_the_corners_and_the_cells_where_the_height_changes() {
        // start (0,0), east to (3,0), up a step at (4,0), north to (4,2)
        let cells = vec![
            cell(0, 0, 4.0, 0, NO_PARENT),
            cell(1, 0, 4.0, 1, 0),
            cell(2, 0, 4.0, 2, 1),
            cell(3, 0, 4.0, 3, 2),
            cell(4, 0, 5.0, 4, 3),
            cell(4, 1, 5.0, 5, 4),
            cell(4, 2, 5.0, 6, 5),
        ];
        let (route, n) = route_of(&cells, 6).unwrap();
        // the cell where the height changes (4,0), the turn there, and the end
        assert_eq!(&route[..n], &[(4, 0, 5.0f32), (4, 2, 5.0f32)]);
        // the start itself: no walk
        assert_eq!(route_of(&cells, 0).unwrap().1, 0);
        // a straight run of any length is its end alone
        let line: Vec<Cell> = (0..8).map(|i| cell(i, 0, 4.0, i as u16, if i == 0 { NO_PARENT } else { i as u16 - 1 })).collect();
        let (route, n) = route_of(&line, 7).unwrap();
        assert_eq!((n, route[0]), (1, (7, 0, 4.0)));
        // a zigzag longer than the room for corners is refused
        let zig: Vec<Cell> = (0..13).map(|i| cell(i % 2, i / 2 + (i % 2), 4.0, i as u16, if i == 0 { NO_PARENT } else { i as u16 - 1 })).collect();
        assert!(route_of(&zig, 12).is_none());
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
