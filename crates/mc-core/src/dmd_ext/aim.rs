//! The improved skeleton aim (PT9-SKELAIM, an extension, not vanilla): vanilla 1.6.4 shoots at the target's position of the moment,
//! a third of its height above the feet, and raises the shot by a fifth of the distance to make up for gravity. Unlocked at a level,
//! this module also aims ahead of a moving target and takes the gravity from the arrow's own flight instead of the fifth.
//!
//! Pure functions of numbers (no world access). The arrow is flown with the port's own update (`x += v; v *= 0.99; vy -= 0.05`,
//! launch speed 1.6), the launch angle is found by bisection, and the lead is iterated on the flight time: the target is predicted at
//! `position + velocity * time-to-reach`, the angle re-solved for that point, a few rounds. The lead is clamped to `max_lead` blocks.

/// The launch speed of a skeleton's arrow (`EntityArrow(world, shooter, target, 1.6F, ...)`).
pub const ARROW_SPEED: f64 = 1.6;
const DRAG: f64 = 0.99f32 as f64;
const GRAVITY: f64 = 0.05f32 as f64;
const MAX_TICKS: usize = 100;
/// Rounds of the lead iteration (each is one angle solve and a new predicted point).
const LEAD_ROUNDS: usize = 3;
/// A target slower than this (blocks per tick) is taken as standing (position jitter, not walking).
const MIN_SPEED: f64 = 0.01;

/// What the improved aim needs of the skeleton's state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DmdAim {
    /// The target's estimated horizontal velocity, blocks per tick.
    pub vel: (f64, f64),
    /// `aim.lead-strength`.
    pub lead: f64,
    /// `aim.max-lead`, blocks.
    pub max_lead: f64,
    /// The launch speed of the arrow: 1.6 times the target's `arrow-speed` factor (the flight is solved for the speed it really gets).
    pub speed: f64,
}

/// Where to aim: the predicted horizontal position and the tangent of the launch pitch (up positive).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub x: f64,
    pub z: f64,
    pub tan_pitch: f64,
}

/// Flies an arrow launched at `speed` and `pitch` (radians, up positive) from the origin: its height above the origin when its
/// horizontal distance reaches `d`, and the (fractional) number of ticks that takes. `None`: it never gets that far.
pub fn flight(speed: f64, pitch: f64, d: f64) -> Option<(f64, f64)> {
    let (mut vh, mut vy) = (speed * pitch.cos(), speed * pitch.sin());
    let (mut x, mut y) = (0.0f64, 0.0f64);
    if d <= 0.0 {
        return Some((0.0, 0.0));
    }
    for n in 1..=MAX_TICKS {
        let (px, py) = (x, y);
        x += vh;
        y += vy;
        if x >= d {
            let f = (d - px) / (x - px);
            return Some((py + (y - py) * f, (n - 1) as f64 + f));
        }
        vh *= DRAG;
        vy *= DRAG;
        vy -= GRAVITY;
        if vh < 1.0e-6 {
            break;
        }
    }
    None
}

/// The launch pitch at which the arrow is `dy` above the origin at horizontal distance `d` (the flatter of the two solutions), with
/// its flight time in ticks. `None`: out of reach.
pub fn solve_pitch(speed: f64, d: f64, dy: f64) -> Option<(f64, f64)> {
    let err = |p: f64| flight(speed, p, d).map_or(f64::INFINITY, |(y, _)| y - dy);
    let (mut lo, mut hi) = (-1.2f64, 1.0f64);
    if err(lo) > 0.0 {
        return None;
    }
    for _ in 0..40 {
        let mid = 0.5 * (lo + hi);
        if err(mid) > 0.0 {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    let (y, t) = flight(speed, lo, d)?;
    ((y - dy).abs() < 0.05).then_some((lo, t))
}

/// The improved shot from the arrow's start height `y0` and the shooter at `from` at a target standing at `target` whose aimed-at
/// height is `aim_y`, moving at `aim.vel`. The arrow leaves one block from the shooter towards the aim point (`EntityArrow`'s
/// constructor). `None` when the aim point is out of the arrow's reach or within two blocks of the shooter: the vanilla shot is used.
pub fn solve(aim: &DmdAim, from: (f64, f64), y0: f64, target: (f64, f64), aim_y: f64) -> Option<Shot> {
    let dy = aim_y - y0;
    if (target.0 - from.0).powi(2) + (target.1 - from.1).powi(2) < 4.0 {
        // within two blocks the arrow has no flight to speak of
        return None;
    }
    let moving = (aim.vel.0 * aim.vel.0 + aim.vel.1 * aim.vel.1).sqrt() >= MIN_SPEED;
    let (mut px, mut pz) = target;
    if moving && aim.lead > 0.0 && aim.max_lead > 0.0 {
        for _ in 0..LEAD_ROUNDS {
            let d = ((px - from.0).powi(2) + (pz - from.1).powi(2)).sqrt();
            let (_, t) = solve_pitch(aim.speed, (d - 1.0).max(0.0), dy)?;
            let (mut lx, mut lz) = (aim.vel.0 * t * aim.lead, aim.vel.1 * t * aim.lead);
            let len = (lx * lx + lz * lz).sqrt();
            if len > aim.max_lead {
                lx *= aim.max_lead / len;
                lz *= aim.max_lead / len;
            }
            px = target.0 + lx;
            pz = target.1 + lz;
        }
    }
    let d = ((px - from.0).powi(2) + (pz - from.1).powi(2)).sqrt();
    if d < 1.0e-7 {
        return None;
    }
    let (pitch, _) = solve_pitch(aim.speed, (d - 1.0).max(0.0), dy)?;
    Some(Shot { x: px, z: pz, tan_pitch: pitch.tan() })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where a shot leaves and where it is `n` ticks later (the arrow's own update), with the spread left out.
    fn arrow_at(from: (f64, f64), y0: f64, shot: &Shot, n: usize) -> (f64, f64, f64) {
        let (dx, dz) = (shot.x - from.0, shot.z - from.1);
        let d = (dx * dx + dz * dz).sqrt();
        let (ux, uz) = (dx / d, dz / d);
        let len = (1.0 + shot.tan_pitch * shot.tan_pitch).sqrt();
        let (mut vx, mut vy, mut vz) = (ux / len * ARROW_SPEED, shot.tan_pitch / len * ARROW_SPEED, uz / len * ARROW_SPEED);
        let (mut x, mut y, mut z) = (from.0 + ux, y0, from.1 + uz);
        for _ in 0..n {
            x += vx;
            y += vy;
            z += vz;
            vx *= DRAG;
            vy *= DRAG;
            vz *= DRAG;
            vy -= GRAVITY;
        }
        (x, y, z)
    }

    #[test]
    fn a_longer_range_needs_a_higher_pitch_and_a_flatter_flight_arrives_sooner() {
        let p = |d| solve_pitch(ARROW_SPEED, d, 0.0).unwrap();
        assert!(p(5.0).0 < p(10.0).0 && p(10.0).0 < p(15.0).0 && p(15.0).0 < p(25.0).0);
        assert!(p(5.0).1 < p(15.0).1);
        // a flat shot at 15 blocks: ~10 ticks
        assert!((9.0..13.0).contains(&p(15.0).1), "{}", p(15.0).1);
    }

    #[test]
    fn the_solved_pitch_puts_the_arrow_on_the_aim_point() {
        for (d, dy) in [(3.0, 0.0), (8.0, -1.2), (15.0, 0.4), (20.0, 2.0), (14.0, -6.0)] {
            let (p, t) = solve_pitch(ARROW_SPEED, d, dy).expect("in reach");
            let (y, t2) = flight(ARROW_SPEED, p, d).unwrap();
            assert!((y - dy).abs() < 1.0e-6 && (t - t2).abs() < 1.0e-9, "{d} {dy}");
        }
        // far beyond what the speed can do
        assert!(solve_pitch(ARROW_SPEED, 400.0, 0.0).is_none());
    }

    #[test]
    fn a_standing_target_is_aimed_at_where_it_stands() {
        let aim = DmdAim { vel: (0.0, 0.0), lead: 1.0, max_lead: 4.0, speed: ARROW_SPEED };
        let s = solve(&aim, (0.0, 0.0), 1.5, (12.0, 3.0), 0.6).unwrap();
        assert_eq!((s.x, s.z), (12.0, 3.0));
        // and the arrow is there, at the aimed height, when it has flown the distance
        let d = (12.0f64.powi(2) + 3.0f64.powi(2)).sqrt();
        let (_, t) = solve_pitch(ARROW_SPEED, d - 1.0, 0.6 - 1.5).unwrap();
        let (x, y, z) = arrow_at((0.0, 0.0), 1.5, &s, t.round() as usize);
        assert!((y - 0.6).abs() < 0.3 && (x - 12.0).abs() < 1.7 && (z - 3.0).abs() < 0.5, "{x} {y} {z}");
    }

    #[test]
    fn a_walking_target_is_led_by_its_walk_during_the_flight() {
        let v = 0.2159; // a walking player, blocks per tick, across the line of fire
        let aim = DmdAim { vel: (0.0, v), lead: 1.0, max_lead: 6.0, speed: ARROW_SPEED };
        let s = solve(&aim, (0.0, 0.0), 1.62, (15.0, 0.0), 0.6).unwrap();
        // ~10 ticks of walking
        assert!(s.z > 1.8 && s.z < 2.8, "led {}", s.z);
        assert_eq!(s.x, 15.0);
        // simulate: at the tick the arrow's x reaches the target's x, the target is where it was aimed at
        let mut n = 1;
        while arrow_at((0.0, 0.0), 1.62, &s, n).0 < 15.0 {
            n += 1;
        }
        let (_, y, z) = arrow_at((0.0, 0.0), 1.62, &s, n);
        let target_z = v * n as f64;
        assert!((z - target_z).abs() < 0.45, "arrow z {z} at tick {n}, target z {target_z}");
        assert!((y - 0.6).abs() < 0.8, "height {y}");
    }

    #[test]
    fn the_lead_is_clamped_scaled_and_off_for_a_target_that_stands() {
        let at = |vel: (f64, f64), lead: f64, max_lead: f64| solve(&DmdAim { vel, lead, max_lead, speed: ARROW_SPEED }, (0.0, 0.0), 1.62, (15.0, 0.0), 0.6).unwrap();
        // clamped to 1 block
        assert!((at((0.0, 0.2), 1.0, 1.0).z - 1.0).abs() < 1.0e-9);
        // half the strength, half the lead
        let full = at((0.0, 0.2), 1.0, 9.0).z;
        let half = at((0.0, 0.2), 0.5, 9.0).z;
        assert!((half * 2.0 - full).abs() < 0.15, "{half} {full}");
        // no lead for strength 0, for a zero clamp and for jitter below walking
        for s in [at((0.0, 0.2), 0.0, 4.0), at((0.0, 0.2), 1.0, 0.0), at((0.0, 0.005), 1.0, 4.0), at((0.0, 0.0), 1.0, 4.0)] {
            assert_eq!((s.x, s.z), (15.0, 0.0));
        }
        // the direction of the walk decides the side
        assert!(at((0.0, -0.2), 1.0, 9.0).z < -1.0);
    }

    #[test]
    fn nothing_to_solve_on_the_shooter_or_beyond_the_arrows_reach() {
        let aim = DmdAim { vel: (0.1, 0.0), lead: 1.0, max_lead: 4.0, speed: ARROW_SPEED };
        assert!(solve(&aim, (5.0, 5.0), 1.5, (5.0, 5.0), 0.6).is_none());
        assert!(solve(&aim, (0.0, 0.0), 1.5, (400.0, 0.0), 0.6).is_none());
        // right next to it: no flight to speak of, the vanilla shot
        assert!(solve(&aim, (0.0, 0.0), 1.5, (1.0, 0.0), 0.6).is_none());
    }
}
