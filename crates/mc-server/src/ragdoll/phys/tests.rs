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
    Body::new(&Start { rig: &PLAYER, feet, yaw_deg: 30.0, vel, seed: 7, pose: None, boxed: false })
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
    let (ticks, _) = run(&mut b, &mut env, 600);
    assert!(ticks < 600, "settles");
    // (what the server deals: the first hard contact, `ceil(fall - 3)` of a fall of about 10 blocks)
    let ev = damage_events(&mut player([0.5, 74.0, 0.5], [0.0; 3]), &mut floor_at(64), 600);
    assert!(ev.first().is_some_and(|e| (6..=8).contains(&e.1)), "vanilla ceil(fall - 3) at the first contact: {ev:?}");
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
    let mut b = Body::new(&Start { rig: &rig, feet: [0.5, 66.0, 0.5], yaw_deg: 0.0, vel: [0.2, 0.0, 0.0], seed: 3, pose: None, boxed: true });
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

// ---- PT22-RAG (0.7.22 playtest) ----

fn start(feet: [f64; 3], vel: [f64; 3], seed: u64, pose: Option<[[f32; 3]; 6]>) -> Body {
    Body::new(&Start { rig: &PLAYER, feet, yaw_deg: 0.0, vel, seed, pose, boxed: false })
}

/// The angle (radians) between two unit quaternions.
fn turn_between(a: [f32; 4], b: [f32; 4]) -> f32 {
    let dot: f32 = a.iter().zip(&b).map(|(x, y)| x * y).sum();
    2.0 * dot.abs().min(1.0).acos()
}

/// A stride: the legs and arms swung against each other.
fn stride() -> [[f32; 3]; 6] {
    let mut a = [[0.0f32; 3]; 6];
    a[0] = [0.0, 0.4, 0.0];
    a[2] = [-0.6, 0.0, 0.0];
    a[3] = [0.6, 0.0, 0.0];
    a[4] = [0.7, 0.0, 0.0];
    a[5] = [-0.7, 0.0, 0.0];
    a
}

/// R1: the body starts in the drawn pose: the pivots are the model's, the angles are the ones given.
#[test]
fn a_body_starts_in_the_pose_it_was_drawn_in() {
    let rest = start([0.5, 64.0, 0.5], [0.0; 3], 7, None);
    let posed = start([0.5, 64.0, 0.5], [0.0; 3], 7, Some(stride()));
    let want = [0.4, 0.0, 0.6, 0.6, 0.7, 0.7];
    for i in 0..6 {
        let (p0, q0) = rest.frame(i);
        let (p1, q1) = posed.frame(i);
        assert!((0..3).all(|k| (p0[k] - p1[k]).abs() < 1e-5), "part {i}: the pivot is the model's");
        let turn = turn_between(q0, q1);
        assert!((turn - want[i]).abs() < 0.02, "part {i} turned {turn}, wanted {}", want[i]);
    }
    // the same frames as the client draws (`Root::world_frame`): the model's order Rz * Ry * Rx
    let (_, q) = posed_frame(&PLAYER[2], 0.0, [0.3, -0.2, 0.1]);
    let (_, r) = rest_frame(&PLAYER[2], 0.0);
    assert!(turn_between([q.x, q.y, q.z, q.w], [r.x, r.y, r.z, r.w]) > 0.3);
    // an angle that is no number is not drawn
    let mut bad = stride();
    bad[4] = [f32::NAN, 0.0, 0.0];
    let b = start([0.5, 64.0, 0.5], [0.0; 3], 7, Some(bad));
    assert!(b.frame(4).1.iter().all(|c| c.is_finite()));
}

/// R1: walking, then the key: the body carries the walk (a body with no speed stays about where it is) and falls over, it does not stand.
#[test]
fn a_walking_body_carries_its_speed_and_falls_over() {
    let run = |vel: [f64; 3]| {
        let mut env = floor_at(64);
        let mut b = start([0.5, 64.0, 0.5], vel, 11, Some(stride()));
        let (h0, x0) = (b.torso()[1], b.torso()[2]);
        for _ in 0..40 {
            b.tick(&mut env);
        }
        (h0 - b.torso()[1], b.torso()[2] - x0, b)
    };
    let (_, still, _) = run([0.0; 3]);
    let (fell, moved, b) = run([0.0, 0.0, 0.25]);
    assert!(moved > still + 0.3, "the walk carries on: moved {moved}, standing still {still}");
    assert!(fell > 0.4, "the body fell over: the torso is {fell} lower");
    for i in 0..6 {
        assert!(b.part_box(i)[1] > 63.95, "part {i} is not in the floor");
    }
}

/// How deep (blocks) the corners of part `a`'s box are inside part `c`'s box.
fn corner_depth(b: &Body, a: usize, c: usize) -> f32 {
    let (ha, ca) = b.shapes[a];
    let (hc, cc) = b.shapes[c];
    let pa = *b.world.bodies[b.parts[a]].position();
    let pc = *b.world.bodies[b.parts[c]].position();
    let mut worst = 0.0f32;
    for k in 0..8 {
        let l = Vector::new(
            ca[0] + if k & 1 == 0 { -ha[0] } else { ha[0] },
            ca[1] + if k & 2 == 0 { -ha[1] } else { ha[1] },
            ca[2] + if k & 4 == 0 { -ha[2] } else { ha[2] },
        );
        let q = pc.inverse().transform_point(pa.transform_point(l)) - Vector::new(cc[0], cc[1], cc[2]);
        worst = worst.max((hc[0] - q.x.abs()).min(hc[1] - q.y.abs()).min(hc[2] - q.z.abs()));
    }
    worst
}

/// R2: the arms stay out of the torso through a tumble.
#[test]
fn the_arms_stay_out_of_the_torso() {
    for seed in 0..6u64 {
        let mut env = floor_at(64);
        let mut b = start([0.5, 72.0, 0.5], [0.25, 0.0, 0.1], seed, if seed % 2 == 0 { Some(stride()) } else { None });
        let mut worst = 0.0f32;
        for _ in 0..200 {
            b.tick(&mut env);
            for arm in [2, 3] {
                worst = worst.max(corner_depth(&b, arm, TORSO));
            }
        }
        assert!(worst < 0.03, "seed {seed}: an arm's corner is {worst} blocks inside the torso");
    }
}

/// The damage events the server would deal (`Entity.checkFallDamage` with `TickOut::land`, `fall_eq` as the server uses it): (tick, damage).
fn damage_events(b: &mut Body, env: &mut dyn Env, ticks: usize) -> Vec<(usize, i32)> {
    let mut fall = 0.0f64;
    let mut out = Vec::new();
    for t in 0..ticks {
        let o = b.tick(env);
        if o.fall_eq > 0.0 {
            fall = fall.max(o.fall_eq);
        }
        if o.land {
            let d = (fall - 3.0).ceil() as i32;
            if d > 0 {
                out.push((t, d));
            }
            fall = 0.0;
        } else if o.dy < 0.0 {
            fall -= o.dy;
        }
    }
    out
}

/// R4: the first hard contact hurts, whichever part lands first, with vanilla's number for a plain single impact.
#[test]
fn the_first_hard_contact_hurts_with_the_vanilla_number() {
    for seed in 0..8u64 {
        let mut env = floor_at(64);
        let mut b = start([0.5, 76.0, 0.5], [0.1, 0.0, 0.05], seed, None);
        let ev = damage_events(&mut b, &mut env, 300);
        assert!(!ev.is_empty(), "seed {seed}: no damage at all");
        // a 12 block fall: ceil(12 - 3) = 9 (the torso's drop is a little under 12)
        assert!((7..=10).contains(&ev[0].1), "seed {seed}: the first contact deals {:?}", ev);
        let rest: i32 = ev[1..].iter().map(|e| e.1).sum();
        assert!(rest <= 3, "seed {seed}: a plain landing is not hurt again and again: {ev:?}");
    }
}

/// R4: a hard stop after little height since the last contact (a bounce, a slope) still hurts like the speed it stops.
#[test]
fn a_hard_stop_hurts_even_after_little_height() {
    let mut env = floor_at(64);
    let mut b = start([0.5, 64.8, 0.5], [0.0, -1.5, 0.0], 3, None);
    let ev = damage_events(&mut b, &mut env, 60);
    assert!(ev.first().is_some_and(|e| e.1 >= 8), "a 1.5 blocks per tick stop: {ev:?}");
    // and a gentle landing does not
    let mut b = start([0.5, 64.6, 0.5], [0.0; 3], 3, None);
    assert!(damage_events(&mut b, &mut env, 100).is_empty());
}

/// R4 / R6: a fall into water hurts no one and is no hard stop.
#[test]
fn a_fall_into_deep_water_is_no_hard_stop() {
    let mut env = Fake { solid: Box::new(|_, y, _| y < 40), water: Box::new(|_, y, _| (50..64).contains(&y)), extra: Vec::new() };
    let mut b = start([0.5, 90.0, 0.5], [0.3, 0.0, 0.0], 5, None);
    let mut hard = 0;
    for _ in 0..200 {
        let o = b.tick(&mut env);
        if o.fall_eq > 0.0 && !o.in_water {
            hard += 1;
        }
    }
    assert_eq!(hard, 0, "no hard stop of the fall in the air or the water");
}

/// R5: floating in deep water, the body can get up (there is no block to rest on), and it does not flop about.
#[test]
fn a_body_floating_in_deep_water_can_get_up_and_lies_calm() {
    let mut env = Fake { solid: Box::new(|_, y, _| y < 40), water: Box::new(|_, y, _| (41..64).contains(&y)), extra: Vec::new() };
    let mut b = start([0.5, 70.0, 0.5], [0.0; 3], 9, None);
    let mut flop = 0.0f32;
    let mut n = 0;
    for t in 0..400 {
        b.tick(&mut env);
        if t >= 250 {
            flop += b.parts.iter().map(|h| b.world.bodies[*h].angvel().length()).sum::<f32>() / b.parts.len() as f32;
            n += 1;
        }
    }
    let flop = flop / n as f32;
    assert!(!b.supported(), "nothing to rest on");
    assert!(b.can_get_up(), "afloat: the get-up is allowed");
    assert!(flop < 0.35, "the limbs hardly move on the surface: {flop} rad/s on average");
    // a body falling through the air above the water has no such leave
    let air = start([0.5, 100.0, 0.5], [0.0; 3], 9, None);
    let mut falling = air;
    for _ in 0..5 {
        falling.tick(&mut env);
    }
    assert!(!falling.can_get_up());
}

/// R3: no stand spot is a hair inside the floor (a player there cannot walk); a blocked column stands aside.
#[test]
fn a_stand_spot_is_never_a_hair_inside_the_floor() {
    let mut open = blocks_of(|_, y, _| y < 64);
    for dip in [0.0005, 0.004, 0.01, 0.02] {
        let s = stand_spot([0.5, 64.0 - dip, 0.5], &mut open).expect("a spot");
        assert!(s[1] >= 64.0, "{dip}: {s:?}");
        assert!(blocks_of(|_, y, _| y < 64)(&Aabb::new(0.2, s[1], 0.2, 0.8, s[1] + 1.8, 0.8)).is_empty(), "{dip}: the box is free at {s:?}");
    }
    assert_eq!(stand_spot([0.5, 64.0, 0.5], &mut open), Some([0.5, 64.0, 0.5]));
    // a pillar beside the body reaches into the standing column at every height: the player stands to the side
    let mut pillar = blocks_of(|x, y, _| y < 64 || (x == 1 && (64..90).contains(&y)));
    let s = stand_spot([0.9, 64.0, 0.5], &mut pillar).expect("a spot aside");
    assert!(s[0] < 0.75 && (s[1] - 64.0).abs() < 0.05, "{s:?}");
    assert!(blocks_of(|x, y, _| y < 64 || (x == 1 && (64..90).contains(&y)))(&Aabb::new(s[0] - 0.3, s[1], s[2] - 0.3, s[0] + 0.3, s[1] + 1.8, s[2] + 0.3)).is_empty());
}

/// R7: a landing makes a sound: the block's cell and a speed; a body at rest makes none.
#[test]
fn a_landing_reports_the_block_it_hit_and_a_rest_is_quiet() {
    let mut env = floor_at(64);
    let mut b = start([0.5, 68.0, 0.5], [0.0; 3], 4, None);
    let mut hits = Vec::new();
    for _ in 0..80 {
        if let Some(h) = b.tick(&mut env).hit {
            hits.push(h);
        }
    }
    assert!(!hits.is_empty(), "the landing was heard");
    let big = hits.iter().fold(None::<Hit>, |a, h| if a.is_none_or(|x| h.speed > x.speed) { Some(*h) } else { a }).expect("a hit");
    assert_eq!(big.block[1], 63, "the floor block");
    assert!(big.speed > 0.2, "a landing from 4 blocks is fast: {}", big.speed);
    for _ in 0..300 {
        b.tick(&mut env);
    }
    for _ in 0..20 {
        assert!(b.tick(&mut env).hit.is_none(), "a resting body is silent");
    }
}

#[test]
fn diag_landing() {
    let mut out = String::new();
    for knobs in [0u32, 8] {
        super::KNOBS.with(|k| k.set(knobs));
        let (mut sum, mut max, mut n) = (0.0f64, 0.0f64, 0);
        let mut firsts = Vec::new();
        for h in [70.0, 76.0, 90.0] {
            for seed in 0..8u64 {
                let mut env = floor_at(64);
                let mut b = start([0.5, h, 0.5], [0.1, 0.0, 0.05], seed, None);
                let (mut first, mut y_first, mut bounce) = (false, 0.0, 0.0f64);
                for _ in 0..80 {
                    let o = b.tick(&mut env);
                    let y = b.torso()[1];
                    if !first && o.land {
                        first = true;
                        y_first = y;
                    } else if first {
                        bounce = bounce.max(y - y_first);
                    }
                }
                sum += bounce;
                max = max.max(bounce);
                n += 1;
                let mut b = start([0.5, h, 0.5], [0.1, 0.0, 0.05], seed, None);
                let ev = damage_events(&mut b, &mut floor_at(64), 300);
                firsts.push(ev.first().map_or(0, |e| e.1));
            }
        }
        out += &format!("[knobs {knobs}: mean bounce {:.2} max {max:.2} first damages {firsts:?}] ", sum / n as f64);
    }
    panic!("DIAG {out}");
}
