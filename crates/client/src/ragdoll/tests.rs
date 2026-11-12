//! RAGDOLL RD-1: the physics (rest, sleep, rigidity, joints, limits, anchor, stability), the pose conversion, the get-up blend, the end
//! conditions, the knock-back, the published frames and the model's override.

use super::math::*;
use super::pose::*;
use super::sim::*;
use super::*;
use crate::entity_model::{Anim, Humanoid};
use mc_core::entity::Aabb;

fn floor(top: f64) -> Vec<Aabb> {
    vec![Aabb::new(-40.0, top - 4.0, -40.0, 40.0, top, 40.0)]
}

/// Collision boxes of a fixed list inside the asked region.
fn blocks_of(list: Vec<Aabb>) -> impl FnMut(&Aabb) -> Vec<Aabb> {
    move |b: &Aabb| list.iter().filter(|c| c.max_x > b.min_x && c.min_x < b.max_x && c.max_y > b.min_y && c.min_y < b.max_y && c.max_z > b.min_z && c.min_z < b.max_z).copied().collect()
}

fn standing(feet: V3, yaw: f64) -> [Frame; PARTS] {
    standing_frames(&player_rig(), &Root { origin: feet, yaw_deg: yaw })
}

fn body_at(feet: V3, vel: V3, seed: u32) -> Body {
    Body::new(&player_rig(), standing(feet, 0.0), vel, seed, 0.0)
}

fn run(b: &mut Body, list: Vec<Aabb>, feet: V3, ticks: usize) {
    let mut f = blocks_of(list);
    for _ in 0..ticks {
        b.tick(&mut f, &Anchor { feet });
    }
}

fn status() -> Status {
    Status { feet: [0.0, 64.0, 0.0], dimension: 0, entity: 7, dead: false, spectator: false, sleeping: false, riding: false, move_down: false }
}

fn limp_at(st: &Status) -> Limp {
    Limp::start(&player_rig(), standing(st.feet, 0.0), st, ZERO, 1, 0.0)
}

fn no_blocks() -> impl FnMut(&Aabb) -> Vec<Aabb> {
    |_: &Aabb| Vec::new()
}

// ---- physics ----

#[test]
fn a_body_dropped_on_a_floor_rests_on_it_and_sleeps_within_70_ticks() {
    for seed in [1u32, 2, 3, 99, 12345] {
        let feet = [0.0, 64.0, 0.0];
        let mut b = body_at([0.0, 64.5, 0.0], ZERO, seed);
        let mut f = blocks_of(floor(64.0));
        let mut slept = None;
        let mut moves = Vec::new();
        for t in 0..70 {
            b.tick(&mut f, &Anchor { feet });
            moves.push((b.last_move * 1000.0).round() / 1000.0);
            // (the fall's impact may press a part in for a tick or two; at rest it is within a centimetre)
            let tol = if b.asleep { 0.03 } else { 0.15 };
            assert!(b.lowest() > 64.0 - tol, "seed {seed} tick {t}: the body is {} into the floor", 64.0 - b.lowest());
            if b.asleep && slept.is_none() {
                slept = Some(t);
            }
        }
        assert!(slept.is_some(), "seed {seed}: still moving after 70 ticks: moves per tick {moves:?}");
        assert!(b.lowest() < 64.0 + 0.05, "it rests on the floor, not above it: {}", b.lowest());
        // it fell over: the torso is low (standing it is 0.9 above the feet)
        assert!(b.torso()[1] < 64.75, "seed {seed}: the torso is at {}", b.torso()[1]);
    }
}

#[test]
fn parts_keep_their_size_and_joints_stay_closed_after_settling() {
    let feet = [0.0, 64.0, 0.0];
    let mut b = body_at([0.0, 64.5, 0.0], ZERO, 5);
    let mut f = blocks_of(floor(64.0));
    for t in 0..80 {
        b.tick(&mut f, &Anchor { feet });
        if b.asleep {
            assert!(b.max_deviation() < 0.03, "tick {t}: a particle is {} off its part's rigid fit", b.max_deviation());
        }
    }
    assert!(b.asleep, "it rests after 80 ticks");
    for (i, g) in b.joint_gaps().iter().enumerate() {
        assert!(*g < 0.03, "joint {i} is open by {g}");
    }
    // the fitted boxes are the model's boxes: the head is a cube of 8 pixels
    let c = b.corners(HEAD);
    let edge = len(sub(c[1], c[0])).min(len(sub(c[2], c[0]))).min(len(sub(c[4], c[0])));
    assert!((edge - 8.0 * PIXEL * K).abs() < 1e-6, "{edge}");
}

#[test]
fn the_swing_limits_hold() {
    // an arm turned 175 degrees about x from the torso (past its 150 degrees), in free fall: the limit pulls it back
    let rig = player_rig();
    let mut frames = standing([0.0, 70.0, 0.0], 0.0);
    let turn = Q::from_axis_angle([1.0, 0.0, 0.0], 175f64.to_radians());
    let at = frames[R_ARM].pos;
    frames[R_ARM] = Frame { pos: at, rot: turn.mul(frames[R_ARM].rot) };
    let mut b = Body::new(&rig, frames, ZERO, 1, 0.0);
    assert!(b.swing(R_ARM) > 170f64.to_radians());
    run(&mut b, Vec::new(), [0.0, 70.0, 0.0], 6);
    assert!(b.swing(R_ARM) < 153f64.to_radians(), "{}", b.swing(R_ARM).to_degrees());
    // a leg thrown 90 degrees back (past its 40) comes forward
    let mut frames = standing([0.0, 70.0, 0.0], 0.0);
    frames[R_LEG] = Frame { pos: frames[R_LEG].pos, rot: Q::from_axis_angle([1.0, 0.0, 0.0], 90f64.to_radians()).mul(frames[R_LEG].rot) };
    let mut b = Body::new(&rig, frames, ZERO, 1, 0.0);
    run(&mut b, Vec::new(), [0.0, 70.0, 0.0], 1);
    assert!(b.swing(R_LEG) < 70f64.to_radians(), "{}", b.swing(R_LEG).to_degrees());
    // (the leg then swings down like a pendulum, but never past its forward limit)
    run(&mut b, Vec::new(), [0.0, 70.0, 0.0], 8);
    assert!(b.swing(R_LEG) < 115f64.to_radians(), "{}", b.swing(R_LEG).to_degrees());
    // after settling on a floor no limb is past its limit (a few degrees of slack for the blocks)
    let mut b = body_at([0.0, 64.5, 0.0], ZERO, 3);
    run(&mut b, floor(64.0), [0.0, 64.0, 0.0], 80);
    assert!(b.swing(HEAD) < 58f64.to_radians(), "head {}", b.swing(HEAD).to_degrees());
    assert!(b.swing(L_ARM) < 158f64.to_radians() && b.swing(R_ARM) < 158f64.to_radians());
}

#[test]
fn a_body_over_a_ledge_tips_off_it() {
    // the floor ends at x = 1; the body lies with most of it past the edge: it tips down instead of resting flat
    let list = vec![Aabb::new(-40.0, 60.0, -40.0, 1.0, 64.0, 40.0), Aabb::new(-40.0, 40.0, -40.0, 40.0, 60.0, 40.0)];
    let feet = [0.9, 64.0, 0.0];
    let frames = lying_frames(&player_rig(), [1.6, 64.0, 0.0], 90.0);
    let mut b = Body::new(&player_rig(), frames, ZERO, 1, 90.0);
    let before = b.lowest();
    run(&mut b, list, feet, 60);
    assert!(b.lowest() < before - 0.3, "it stayed on the ledge: lowest {} (was {before})", b.lowest());
    assert!(b.lowest() > 59.99, "and it did not go through the lower floor: {}", b.lowest());
}

#[test]
fn the_anchor_keeps_the_torso_near_a_pushed_entity() {
    let mut b = body_at([0.0, 64.0, 0.0], ZERO, 4);
    let mut f = blocks_of(floor(64.0));
    // the entity is pushed along x by 0.3 blocks a tick for 30 ticks, then stops
    for t in 0..70 {
        let x = (t.min(30) as f64) * 0.3;
        let feet = [x, 64.0, 0.0];
        b.tick(&mut f, &Anchor { feet });
        if t > 3 {
            let d = (b.torso()[0] - x).hypot(b.torso()[2]);
            assert!(d < 1.0, "tick {t}: the torso is {d} blocks from the entity");
        }
    }
}

#[test]
fn bodies_stay_finite_and_bounded_for_ten_seconds_in_tight_places() {
    // a one block high tunnel (the body cannot fit), a corner, and open ground; several seeds, with and without speed
    let tunnel = vec![Aabb::new(-40.0, 63.0, -40.0, 40.0, 64.0, 40.0), Aabb::new(-40.0, 65.0, -40.0, 40.0, 66.0, 40.0), Aabb::new(-40.0, 63.0, -40.0, -0.5, 66.0, 40.0), Aabb::new(0.5, 63.0, -40.0, 40.0, 66.0, 40.0)];
    let corner = vec![Aabb::new(-40.0, 60.0, -40.0, 40.0, 64.0, 40.0), Aabb::new(-40.0, 64.0, -40.0, -0.6, 70.0, 40.0), Aabb::new(-40.0, 64.0, -40.0, 40.0, 70.0, -0.6)];
    let open = floor(64.0);
    for (name, list) in [("tunnel", tunnel), ("corner", corner), ("open", open)] {
        for (seed, vel) in [(1u32, ZERO), (2, [0.2, 0.0, 0.0]), (3, [0.0, -0.8, 0.3]), (4, [0.0, 0.5, 0.0])] {
            let feet = [0.0, 64.0, 0.0];
            let mut b = body_at([0.0, 64.2, 0.0], vel, seed);
            let mut f = blocks_of(list.clone());
            let mut last = b.centre();
            for t in 0..200 {
                b.tick(&mut f, &Anchor { feet });
                for fr in b.frames() {
                    assert!(finite(fr.pos) && fr.rot.w.is_finite(), "{name} seed {seed} tick {t}: not finite");
                }
                let c = b.centre();
                assert!(len(sub(c, feet)) < 6.5, "{name} seed {seed} tick {t}: flung to {c:?}");
                assert!(len(sub(c, last)) < 1.5, "{name} seed {seed} tick {t}: moved {} in a tick", len(sub(c, last)));
                last = c;
            }
        }
    }
}

#[test]
fn a_body_that_goes_bad_is_rebuilt_lying_flat() {
    let feet = [0.0, 64.0, 0.0];
    let mut b = body_at([0.0, 64.5, 0.0], ZERO, 6);
    run(&mut b, floor(64.0), feet, 5);
    // far from the player (more than 6 blocks): rebuilt at the feet, lying
    let mut f = blocks_of(floor(64.0));
    b.tick(&mut f, &Anchor { feet: [20.0, 64.0, 0.0] });
    assert_eq!(b.rebuilds, 1);
    assert!(len(sub(b.torso(), [20.0, 64.0, 0.0])) < 1.5, "{:?}", b.torso());
    assert!(b.torso()[1] < 65.0 && b.lowest() > 63.97);
    run(&mut b, floor(64.0), [20.0, 64.0, 0.0], 30);
    assert!(b.lowest() > 63.97 && b.lowest() < 64.05, "{}", b.lowest());
}

#[test]
fn a_real_world_stops_the_body() {
    let mut w = mc_core::world::World::new(true);
    for cx in -2..=2 {
        for cz in -2..=2 {
            w.insert_chunk(mc_core::chunk::Chunk::empty(cx, cz));
        }
    }
    for x in -16..16 {
        for z in -16..16 {
            w.set_block_with_metadata(x, 63, z, 1, 0, 3);
        }
    }
    let st = status();
    let mut limp = Limp::start(&player_rig(), standing([0.0, 65.0, 0.0], 0.0), &st, ZERO, 8, 0.0);
    for t in 0..40 {
        assert_eq!(limp.tick(&st, &mut |b| w.get_block_collisions(b)), None);
        assert!(limp.body.lowest() > 64.0 - if limp.body.asleep { 0.03 } else { 0.15 }, "tick {t}: {}", limp.body.lowest());
    }
    // (nothing loaded around: an unloaded world has no boxes and the body just falls, without a panic)
    let mut w = mc_core::world::World::new(true);
    let mut limp = limp_at(&st);
    for _ in 0..5 {
        let _ = limp.tick(&st, &mut |b| w.get_block_collisions(b));
    }
}

// ---- pose conversion ----

fn posed(anim: &Anim) -> Humanoid {
    let mut h = Humanoid::biped(0.0);
    h.setup(anim);
    h
}

fn walking() -> Anim {
    Anim { walk: 3.3, speed: 0.8, bob: 41.0, yaw: 20.0, pitch: -12.0, attack: 0.0, item_right: 1, ..Default::default() }
}

fn flat(h: &Humanoid) -> Vec<mc_model::mesh::Vertex> {
    let parts = [&h.head, &h.hat, &h.body, &h.right_arm, &h.left_arm, &h.right_leg, &h.left_leg].map(|p| p.clone());
    mc_model::mesh::flatten(&parts, K as f32)
}

#[test]
fn frames_captured_from_a_posed_humanoid_give_the_same_vertices_back() {
    let h = posed(&walking());
    let want = flat(&h);
    // `flatten` is the render chain with the origin at 0 and a model turned by 180 - yaw = 0
    let root = Root { origin: ZERO, yaw_deg: 180.0 };
    let animated = poses_of(&h);
    let lp = LimpPose { frames: frames_of(&root, &animated), blend: 0.0, root };
    let mut h2 = posed(&Anim::default());
    let out = lp.apply(&animated);
    for (p, pose) in [&mut h2.head, &mut h2.hat, &mut h2.body, &mut h2.right_arm, &mut h2.left_arm, &mut h2.right_leg, &mut h2.left_leg].into_iter().zip(out) {
        (p.x, p.y, p.z) = (pose.pivot[0], pose.pivot[1], pose.pivot[2]);
        (p.rotation_x, p.rotation_y, p.rotation_z) = (pose.rot[0], pose.rot[1], pose.rot[2]);
    }
    let got = flat(&h2);
    assert_eq!(want.len(), got.len());
    let worst = want.iter().zip(&got).flat_map(|(a, b)| (0..3).map(move |k| (a.pos[k] - b.pos[k]).abs())).fold(0.0f32, f32::max);
    assert!(worst < 1e-4, "{worst}");
}

#[test]
fn a_frame_places_the_model_part_where_the_renderer_draws_it() {
    // the right arm: its eight box corners from the frame (rig box, world scale) are the vertices `flatten` draws
    let h = posed(&walking());
    let root = Root { origin: ZERO, yaw_deg: 180.0 };
    let f = frames_of(&root, &poses_of(&h))[R_ARM];
    let rig = player_rig();
    let rp = &rig.parts[R_ARM];
    let mut corners = Vec::new();
    for i in 0..8 {
        let c = |a: usize, bit: usize| if (i >> bit) & 1 == 1 { rp.max[a] } else { rp.min[a] };
        corners.push(add(f.pos, f.rot.rotate(mul([c(0, 0), c(1, 1), c(2, 2)], PIXEL * K))));
    }
    let verts = mc_model::mesh::flatten(std::slice::from_ref(&h.right_arm), K as f32);
    for c in &corners {
        let near = verts.iter().map(|v| len(sub([v.pos[0] as f64, v.pos[1] as f64, v.pos[2] as f64], *c))).fold(f64::MAX, f64::min);
        assert!(near < 1e-4, "corner {c:?} is {near} from the nearest drawn vertex");
    }
}

#[test]
fn the_getup_blend_runs_from_the_ragdoll_to_exactly_the_animated_pose() {
    let h = posed(&walking());
    let animated = poses_of(&h);
    let root = Root { origin: [5.0, 64.0, 5.0], yaw_deg: 33.0 };
    let lying = lying_frames(&player_rig(), [5.0, 64.0, 5.0], 33.0);
    let mut lp = LimpPose { frames: lying, blend: 0.0, root };
    // blend 0: the ragdoll (the torso is where the frame says)
    let at0 = lp.apply(&animated);
    let back = root.world_frame(at0[2].pivot, at0[2].rot);
    assert!(len(sub(back.pos, lying[BODY].pos)) < 1e-4);
    // blend 1: the animated pose, bit for bit
    lp.blend = 1.0;
    assert_eq!(lp.apply(&animated), animated);
    // between: the torso moves monotonically from the lying frame toward the standing one
    let standing_torso = root.world_frame(animated[2].pivot, animated[2].rot).pos;
    let mut last = f64::MAX;
    for i in 0..=10 {
        lp.blend = i as f32 / 10.0;
        let p = lp.apply(&animated);
        let at = root.world_frame(p[2].pivot, p[2].rot).pos;
        let d = len(sub(at, standing_torso));
        assert!(d <= last + 1e-9, "blend {i}: {d} > {last}");
        last = d;
    }
    assert!(last < 1e-4);
}

// ---- model override ----

#[test]
fn without_a_limp_pose_the_model_is_untouched_and_a_limp_one_is_undone_the_next_time() {
    let a = walking();
    let fresh = posed(&a);
    let state = |h: &Humanoid| [&h.head, &h.hat, &h.body, &h.right_arm, &h.left_arm, &h.right_leg, &h.left_leg].map(|p| [p.x, p.y, p.z, p.rotation_x, p.rotation_y, p.rotation_z]);
    // a model that never saw a limp pose is the vanilla one, call after call
    let mut h = posed(&a);
    h.setup(&a);
    assert_eq!(state(&h), state(&fresh));
    // a limp pose moves the parts ...
    let root = Root { origin: ZERO, yaw_deg: 0.0 };
    let limp = Anim { limp: Some(LimpPose { frames: lying_frames(&player_rig(), ZERO, 0.0), blend: 0.0, root }), ..a.clone() };
    h.setup(&limp);
    assert_ne!(state(&h), state(&fresh));
    // ... and the next vanilla setup puts every pivot back (the leg's x is not reset by the animation itself)
    h.setup(&a);
    assert_eq!(state(&h), state(&fresh));
}

// ---- life of a body ----

#[test]
fn the_key_again_starts_the_blend_and_it_ends_after_six_ticks() {
    let st = status();
    let mut l = limp_at(&st);
    assert!(l.is_limp());
    assert_eq!(l.tick(&st, &mut no_blocks()), None);
    l.get_up();
    assert!(!l.is_limp());
    let p = l.published(0.5);
    assert!(!p.limp && p.blend > 0.0 && p.blend < 0.2, "{}", p.blend);
    let mut ticks = 0;
    let end = loop {
        ticks += 1;
        if let Some(e) = l.tick(&st, &mut no_blocks()) {
            break e;
        }
        assert!(ticks < 20);
    };
    assert_eq!((end, ticks), (End::Done, GET_UP_TICKS as usize));
}

#[test]
fn a_movement_key_gets_you_up_but_not_the_one_that_was_held_at_the_collapse() {
    let mut st = status();
    st.move_down = true;
    let mut l = limp_at(&st);
    for _ in 0..5 {
        assert_eq!(l.tick(&st, &mut no_blocks()), None);
        assert!(l.is_limp(), "the held key that ran you in does not count");
    }
    st.move_down = false;
    l.tick(&st, &mut no_blocks());
    assert!(l.is_limp());
    st.move_down = true;
    l.tick(&st, &mut no_blocks());
    assert!(!l.is_limp(), "pressed again: up");
}

#[test]
fn the_end_conditions_end_the_body_at_once() {
    let st = status();
    type Case = (&'static str, fn(&mut Status), End);
    let cases: [Case; 7] = [
        ("death", |s| s.dead = true, End::Died),
        ("respawn", |s| s.entity = 8, End::Respawn),
        ("dimension", |s| s.dimension = -1, End::Dimension),
        ("teleport", |s| s.feet = [9.0, 64.0, 0.5], End::Teleport),
        ("spectator", |s| s.spectator = true, End::Spectator),
        ("sleeping", |s| s.sleeping = true, End::Sleeping),
        ("mounting", |s| s.riding = true, End::Mounted),
    ];
    for (name, change, want) in cases {
        let mut l = limp_at(&st);
        assert_eq!(l.tick(&st, &mut no_blocks()), None, "{name}");
        let mut now = st;
        change(&mut now);
        assert_eq!(l.tick(&now, &mut no_blocks()), Some(want), "{name}");
    }
    // 8 blocks or less is a push, not a teleport
    let mut l = limp_at(&st);
    let mut now = st;
    now.feet = [7.9, 64.0, 0.0];
    assert_eq!(l.tick(&now, &mut no_blocks()), None);
}

#[test]
fn a_hit_knocks_a_resting_body_along() {
    let st = status();
    let mut l = Limp::start(&player_rig(), standing([0.0, 64.5, 0.0], 0.0), &st, ZERO, 2, 0.0);
    let mut f = blocks_of(floor(64.0));
    for _ in 0..80 {
        l.tick(&st, &mut f);
    }
    assert!(l.body.asleep, "it rests first");
    let x0 = l.body.torso()[0];
    // the entity gets 0.5 knock-back along +x: its feet move and the velocity jumps
    let mut now = st;
    for k in 1..=6 {
        now.feet[0] = 0.5 * k as f64 * 0.5;
        l.tick(&now, &mut f);
    }
    assert!(!l.body.asleep);
    assert!(l.body.torso()[0] > x0 + 0.3, "{} -> {}", x0, l.body.torso()[0]);
}

#[test]
fn published_frames_reach_the_renderer_and_a_clear_removes_them() {
    // (one test touches the shared table, with an id nobody else uses)
    let id = 0xA11CE_u64;
    let st = Status { entity: id, ..status() };
    let mut b = Bodies::default();
    b.map.insert(id, limp_at(&st));
    assert!(published(id).is_none());
    b.publish(0.5);
    let p = published(id).expect("published");
    assert!(p.limp && p.blend == 0.0);
    assert!(published(id + 1).is_none());
    b.clear();
    assert!(published(id).is_none());
}

#[test]
fn the_key_is_unbound_by_default_and_the_twenty_third_binding() {
    let dir = std::env::temp_dir().join(format!("mcr-ragdoll-key-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let o = crate::options::GameOptions::new(&dir);
    assert_eq!((o.keys[KEY_INDEX].name, o.keys[KEY_INDEX].code), ("key.ragdoll", NO_KEY));
    assert_eq!(KEY_INDEX, crate::inv_sort::DEPOSIT_KEY_INDEX + 1);
    assert!(unbindable(KEY_NAME));
    let _ = std::fs::remove_dir_all(&dir);
}
