//! The physics foundation (RAGDOLL V2): a fall lands with the vanilla fall distance, limbs stay apart, a body settles on stairs, floats in water,
//! falls again when the block under it goes, the get-up rule, determinism.

use super::*;

/// A fake world: solid unit blocks where `solid` says, water where `water` says.
struct Fake {
    solid: Box<dyn Fn(i32, i32, i32) -> bool>,
    water: Box<dyn Fn(i32, i32, i32) -> bool>,
    /// Extra boxes (a stair's step).
    extra: Vec<[f64; 6]>,
}

impl Env for Fake {
    fn boxes(&mut self, a: &Aabb) -> Vec<BlockBox> {
        let mut out = Vec::new();
        for x in a.min_x.floor() as i32..a.max_x.ceil() as i32 {
            for z in a.min_z.floor() as i32..a.max_z.ceil() as i32 {
                for y in a.min_y.floor() as i32 - 1..a.max_y.ceil() as i32 {
                    if (self.solid)(x, y, z) {
                        out.push(BlockBox { b: [x as f64, y as f64, z as f64, x as f64 + 1.0, y as f64 + 1.0, z as f64 + 1.0], friction: 0.6 });
                    }
                }
            }
        }
        for e in &self.extra {
            if e[0] < a.max_x && e[3] > a.min_x && e[1] < a.max_y && e[4] > a.min_y && e[2] < a.max_z && e[5] > a.min_z {
                out.push(BlockBox { b: *e, friction: 0.6 });
            }
        }
        out
    }

    fn liquid(&mut self, x: i32, y: i32, z: i32) -> Liquid {
        if (self.water)(x, y, z) {
            Liquid::Water
        } else {
            Liquid::None
        }
    }
}

fn floor_at(y0: i32) -> Fake {
    Fake { solid: Box::new(move |_, y, _| y < y0), water: Box::new(|_, _, _| false), extra: Vec::new() }
}

fn player(feet: [f64; 3], vel: [f64; 3]) -> Body {
    Body::new(&Start { rig: &PLAYER, feet, yaw_deg: 30.0, vel, seed: 7, boxed: false })
}

/// Ticks until settled (at most `max`), with the vanilla fall distance of the torso (`Entity.checkFallDamage`: grows while falling, the damage on
/// the landing tick) -> (ticks, the largest fall distance at a landing).
fn run(b: &mut Body, env: &mut dyn Env, max: usize) -> (usize, f64) {
    let mut fall = 0.0f64;
    let mut landed = 0.0f64;
    for t in 0..max {
        let o = b.tick(env);
        if o.supported {
            landed = landed.max(fall);
            fall = 0.0;
        } else if o.dy < 0.0 {
            fall -= o.dy;
        }
        if o.settled {
            return (t, landed);
        }
    }
    (max, landed)
}

#[test]
fn a_body_dropped_ten_blocks_lands_with_the_vanilla_fall_distance() {
    let mut env = floor_at(64);
    let mut b = player([0.5, 74.0, 0.5], [0.0; 3]);
    let (ticks, fall) = run(&mut b, &mut env, 600);
    assert!(ticks < 600, "settles");
    assert!((9.0..11.0).contains(&fall), "the torso fell about 10 blocks: {fall}");
    let damage = (fall as f32 - 3.0).ceil();
    assert!((6.0..=8.0).contains(&damage), "vanilla ceil(fall - 3): {damage}");
    let f = b.feet();
    assert!((f[1] - 64.0).abs() < 0.1, "lies on the floor: {f:?}");
    for i in 0..b.parts() {
        assert!(b.part_box(i)[1] > 63.95, "part {i} is not in the floor: {:?}", b.part_box(i));
    }
}

#[test]
fn the_limbs_do_not_interpenetrate() {
    let mut env = floor_at(64);
    let mut b = player([0.5, 70.0, 0.5], [0.3, 0.0, 0.1]);
    run(&mut b, &mut env, 600);
    // parts that are not joined: the legs, the arms and the legs, the head and the legs
    let centre = |i: usize| {
        let p = b.part_box(i);
        [(p[0] + p[3]) * 0.5, (p[1] + p[4]) * 0.5, (p[2] + p[5]) * 0.5]
    };
    let dist = |a: usize, c: usize| {
        let (x, y) = (centre(a), centre(c));
        ((x[0] - y[0]).powi(2) + (x[1] - y[1]).powi(2) + (x[2] - y[2]).powi(2)).sqrt()
    };
    // each limb is 0.234 blocks thick: two centres closer than 0.2 overlap
    for (a, c) in [(4, 5), (2, 4), (2, 5), (3, 4), (3, 5), (0, 4), (0, 5), (2, 3)] {
        assert!(dist(a, c) > 0.2, "parts {a} and {c} overlap: {}", dist(a, c));
    }
    // and the joints hold: each limb's pivot stays at the torso
    let (t, _) = b.frame(TORSO);
    for i in [HEAD, 2, 3, 4, 5] {
        let (p, _) = b.frame(i);
        let d = ((p[0] - t[0]).powi(2) + (p[1] - t[1]).powi(2) + (p[2] - t[2]).powi(2)).sqrt();
        assert!(d < 0.9, "part {i} stays on the body: {d}");
    }
}

#[test]
fn a_body_settles_on_stairs() {
    // a staircase going up toward +x: step k is solid up to y = 64 + k (blocks), plus a half step on each
    let mut env = Fake { solid: Box::new(|x, y, _| y < 64 + x.clamp(0, 4)), water: Box::new(|_, _, _| false), extra: Vec::new() };
    env.extra = (0..4).map(|k| [k as f64 + 0.5, 64.0 + k as f64, -10.0, k as f64 + 1.0, 64.5 + k as f64, 10.0]).collect();
    let mut b = player([2.3, 70.0, 0.5], [-0.1, 0.0, 0.0]);
    let (ticks, _) = run(&mut b, &mut env, 1200);
    assert!(ticks < 1200, "settles");
    let f = b.feet();
    assert!((63.9..69.0).contains(&f[1]), "lies on the stairs: {f:?}");
}

#[test]
fn a_body_floats_in_water() {
    let mut env = Fake { solid: Box::new(|_, y, _| y < 60), water: Box::new(|_, y, _| (60..64).contains(&y)), extra: Vec::new() };
    let mut b = player([0.5, 66.0, 0.5], [0.0; 3]);
    for _ in 0..300 {
        b.tick(&mut env);
    }
    let t = b.torso();
    assert!(t[1] > 63.4 && t[1] < 64.5, "the torso floats at the surface (64): {t:?}");
    let top = (0..b.parts()).map(|i| b.part_box(i)[4]).fold(f64::MIN, f64::max);
    assert!(top > 64.0, "a part shows above the surface: {top}");
}

#[test]
fn the_body_falls_again_when_the_block_under_it_goes() {
    let gone = std::rc::Rc::new(std::cell::Cell::new(false));
    let g = gone.clone();
    let mut env = Fake { solid: Box::new(move |_, y, _| y < 60 || (y == 63 && !g.get())), water: Box::new(|_, _, _| false), extra: Vec::new() };
    let mut b = player([0.5, 64.5, 0.5], [0.0; 3]);
    let (ticks, _) = run(&mut b, &mut env, 600);
    assert!(ticks < 600 && b.settled());
    assert!((b.feet()[1] - 64.0).abs() < 0.1);
    gone.set(true);
    for _ in 0..40 {
        b.tick(&mut env);
    }
    assert!(b.feet()[1] < 61.0, "fell through the hole to the floor below: {:?}", b.feet());
}

#[test]
fn the_get_up_rule_waits_while_falling_and_allows_it_at_rest() {
    let mut env = floor_at(64);
    let mut b = player([0.5, 80.0, 0.5], [0.0; 3]);
    for _ in 0..10 {
        b.tick(&mut env);
    }
    assert!(!b.supported());
    assert!(!b.can_get_up(), "falling: the press is queued");
    run(&mut b, &mut env, 600);
    assert!(b.can_get_up(), "resting: at once");
    // a hard shove: tumbling across the floor, not yet
    b.kick([0.8, 0.3, 0.0]);
    b.tick(&mut env);
    assert!(!b.can_get_up(), "tumbling: queued");
    // a little wobble while supported: the thresholds
    let (v, w) = b.torso_motion();
    assert!(v >= GET_UP_SPEED || w >= GET_UP_SPIN || !b.supported());
}

#[test]
fn the_simulation_is_deterministic() {
    let mut a = player([0.5, 70.0, 0.5], [0.2, 0.1, -0.3]);
    let mut b = player([0.5, 70.0, 0.5], [0.2, 0.1, -0.3]);
    let (mut ea, mut eb) = (floor_at(64), floor_at(64));
    for _ in 0..120 {
        a.tick(&mut ea);
        b.tick(&mut eb);
    }
    for i in 0..a.parts() {
        assert_eq!(a.frame(i), b.frame(i));
    }
}

#[test]
fn a_single_box_corpse_falls_and_rests() {
    let rig = [PartSpec { min: [-0.45, -0.65, -0.45], max: [0.45, 0.65, 0.45], pivot: [0.0; 3], mass: 5.0, parent: None, limits: [[0.0; 2]; 3] }];
    let mut b = Body::new(&Start { rig: &rig, feet: [0.5, 66.0, 0.5], yaw_deg: 0.0, vel: [0.2, 0.0, 0.0], seed: 3, boxed: true });
    let mut env = floor_at(64);
    let (ticks, _) = run(&mut b, &mut env, 800);
    assert!(ticks < 800);
    assert!((b.feet()[1] - 64.0).abs() < 0.1);
}

fn blocks_of(solid: impl Fn(i32, i32, i32) -> bool) -> impl FnMut(&Aabb) -> Vec<Aabb> {
    move |a: &Aabb| {
        let mut out = Vec::new();
        for x in a.min_x.floor() as i32..a.max_x.ceil() as i32 {
            for z in a.min_z.floor() as i32..a.max_z.ceil() as i32 {
                for y in a.min_y.floor() as i32..a.max_y.ceil() as i32 {
                    if solid(x, y, z) {
                        out.push(Aabb::new(x as f64, y as f64, z as f64, x as f64 + 1.0, y as f64 + 1.0, z as f64 + 1.0));
                    }
                }
            }
        }
        out
    }
}

#[test]
fn the_get_up_never_goes_through_a_ceiling() {
    // a 1-high gap (y 64) under a 1-thick ceiling (y 65), open above it: the player is not put on the roof
    let mut gap = blocks_of(|_, y, _| y < 64 || y == 65);
    let s = stand_spot([0.5, 64.0, 0.5], &mut gap);
    assert_eq!(s, None, "no spot: a standing player does not fit (never put into the gap)");
    // open floor: stands at the feet
    let mut open = blocks_of(|_, y, _| y < 64);
    assert_eq!(stand_spot([0.5, 64.0, 0.5], &mut open), Some([0.5, 64.0, 0.5]));
    // the lowest point a little in the floor block: up onto it
    let s = stand_spot([0.5, 63.9, 0.5], &mut open).expect("a spot");
    assert!((s[1] - 64.15).abs() < 1e-9, "{s:?}");
}

#[test]
fn a_blown_up_solver_is_reported_and_stops() {
    let mut env = floor_at(64);
    let mut b = player([0.5, 70.0, 0.5], [0.0; 3]);
    b.tick(&mut env);
    b.poison();
    assert!(b.tick(&mut env).broken);
    assert!(b.tick(&mut env).broken, "and stays broken");
}

/// A single block thick floor (top at y 1) and nothing below it.
fn thin_floor() -> Fake {
    Fake { solid: Box::new(|_, y, _| y == 0), water: Box::new(|_, _, _| false), extra: Vec::new() }
}

#[test]
fn a_fall_from_far_above_lands_on_a_one_block_floor() {
    for (h, vy) in [(100.0, 0.0), (140.0, 0.0), (20.0, -3.9)] {
        let mut b = player([0.5, h, 0.5], [0.0, vy, 0.0]);
        let mut env = thin_floor();
        let (ticks, _) = run(&mut b, &mut env, 800);
        let t = b.torso();
        assert!(ticks < 800, "from {h}: settles");
        assert!(t[1] > 1.0 && t[1] < 2.5, "from {h}: the torso lies on the floor, not through it: {t:?}");
        assert!(b.feet()[1] > 0.9, "from {h}: the feet are above the floor's underside: {:?}", b.feet());
    }
}

#[test]
fn a_fast_body_does_not_pass_through_a_wall() {
    let mut b = player([0.5, 5.0, 0.5], [3.9, 0.0, 0.0]);
    let mut env = Fake { solid: Box::new(|x, y, _| y == 0 || (x == 8 && (0..12).contains(&y))), water: Box::new(|_, _, _| false), extra: Vec::new() };
    for _ in 0..200 {
        b.tick(&mut env);
        assert!(b.torso()[0] < 8.0, "the torso stays on this side of the wall: {:?}", b.torso());
    }
}

/// S6: a hit that reverses a sliding body is a push, not a slam: no impact damage.
#[test]
fn a_push_that_reverses_a_sliding_body_is_no_impact() {
    let mut env = floor_at(64);
    let mut b = player([0.5, 64.0, 0.5], [1.5, 0.0, 0.0]);
    for _ in 0..3 {
        b.tick(&mut env);
    }
    let (v, _) = b.torso_motion();
    assert!(v > 0.6, "still sliding fast: {v}");
    b.kick([-(v + 0.15), 0.0, 0.0]);
    let o = b.tick(&mut env);
    assert_eq!(o.impact, 0.0, "a reversal by a kick is no slam");
}

/// S6: the drag of a liquid on a fast entry is no slam either.
#[test]
fn a_fast_entry_into_water_is_no_impact() {
    let mut env = Fake { solid: Box::new(|_, y, _| y < 40), water: Box::new(|_, y, _| (58..80).contains(&y)), extra: Vec::new() };
    let mut b = player([0.5, 64.0, 0.5], [3.0, 0.0, 0.0]);
    for _ in 0..3 {
        let o = b.tick(&mut env);
        assert_eq!(o.impact, 0.0);
    }
}

/// RAGDOLL-REST: skipping the steps of a sleeping body gives the very same outputs and frames as stepping it, through a fall, the rest, a kick, a block
/// that goes, water that comes and a rest again.
#[test]
fn a_sleeping_body_skips_its_steps_with_identical_results() {
    use std::cell::Cell;
    use std::rc::Rc;
    fn scene(floor: &Rc<Cell<i32>>, water: &Rc<Cell<i32>>) -> Fake {
        let (f, w, f2) = (floor.clone(), water.clone(), floor.clone());
        Fake { solid: Box::new(move |_, y, _| y < f.get()), water: Box::new(move |_, y, _| y < w.get() && y >= f2.get()), extra: Vec::new() }
    }
    for (boxed, seed_vel) in [(false, [0.2, 0.0, 0.0]), (true, [0.0, 0.0, 0.1])] {
        let (floor, water) = (Rc::new(Cell::new(64)), Rc::new(Cell::new(0)));
        let (floor2, water2) = (Rc::new(Cell::new(64)), Rc::new(Cell::new(0)));
        let (mut ea, mut eb) = (scene(&floor, &water), scene(&floor2, &water2));
        let rig: Vec<PartSpec> = if boxed { vec![PLAYER[TORSO]] } else { PLAYER.to_vec() };
        let start = Start { rig: &rig, feet: [0.5, 70.0, 0.5], yaw_deg: 30.0, vel: seed_vel, seed: 7, boxed };
        let (mut skipping, mut stepping) = (Body::new(&start), Body::new(&start));
        stepping.force_step = true;
        let mut asleep = 0;
        for t in 0..900 {
            match t {
                300 => {
                    skipping.kick([0.3, 0.1, 0.0]);
                    stepping.kick([0.3, 0.1, 0.0]);
                }
                450 => {
                    floor.set(60);
                    floor2.set(60);
                }
                600 => {
                    water.set(63);
                    water2.set(63);
                }
                750 => {
                    water.set(0);
                    water2.set(0);
                    skipping.bump([0.5, 61.0, 0.5], [0.05, 0.0, 0.02]);
                    stepping.bump([0.5, 61.0, 0.5], [0.05, 0.0, 0.02]);
                }
                _ => {}
            }
            let (oa, ob) = (skipping.tick(&mut ea), stepping.tick(&mut eb));
            // (bit for bit until the block goes at 450; after it the contact warm start of a woken body differs in the last digits: 1e-3 apart at most)
            assert_eq!((oa.supported, oa.in_water, oa.settled, oa.broken), (ob.supported, ob.in_water, ob.settled, ob.broken), "tick {t}: the flags (boxed {boxed})");
            assert!((oa.dy - ob.dy).abs() < 1e-3 && (oa.impact - ob.impact).abs() < 1e-3, "tick {t}: {oa:?} vs {ob:?} (boxed {boxed})");
            for i in 0..skipping.parts() {
                let ((pa, qa), (pb, qb)) = (skipping.frame(i), stepping.frame(i));
                let d = pa.iter().zip(&pb).map(|(a, b)| (a - b).abs()).fold(0.0f64, f64::max).max(qa.iter().zip(&qb).map(|(a, b)| f64::from((a - b).abs())).fold(0.0, f64::max));
                assert!(d < 1e-3, "tick {t}: part {i} differs by {d} (boxed {boxed})");
                if t < 450 {
                    assert_eq!((pa, qa), (pb, qb), "tick {t}: part {i} is bit for bit the same while nothing woke it from outside (boxed {boxed})");
                }
            }
            asleep += usize::from(oa.settled);
        }
        assert!(asleep > 300, "the scene rests for a good part of the run, or the test proves nothing: {asleep} (boxed {boxed})");
    }
}
