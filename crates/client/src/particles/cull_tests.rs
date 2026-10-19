//! The particle frustum culling (VK1, not vanilla, changes no pixel): the bound of a billboard encloses the corners `render` builds, a
//! particle wholly outside the view is skipped, one that touches the view (or lies within the margin of it) is not, and the kinds that draw
//! anything but one quad are never skipped.

use super::fx::{Particle, Rnd, ViewVectors};
use super::kinds::{self, Kind, CULL_MARGIN};
use crate::frustum::Frustum;
use mc_jvm::JavaRandom;

/// A camera at the origin looking down -z with a 90 degree view, square: visible while `|x| <= -z` and `|y| <= -z` (near 0.05, far 100).
fn frustum() -> Frustum {
    let (n, f) = (0.05f32, 100.0f32);
    let mut p = [0f32; 16];
    p[0] = 1.0;
    p[5] = 1.0;
    p[10] = (f + n) / (n - f);
    p[11] = -1.0;
    p[14] = 2.0 * f * n / (n - f);
    let mut m = [0f32; 16];
    for i in 0..4 {
        m[i * 5] = 1.0;
    }
    Frustum::from_matrices(&p, &m)
}

/// A smoke particle (sheet, a billboard) at a place, sized `size`, with its last place the same (no interpolation).
fn smoke_at(x: f64, y: f64, z: f64, size: f32) -> Particle {
    let (own, math) = (JavaRandom::new(1), JavaRandom::new(2));
    let mut p = kinds::smoke(Rnd { own: &own, math: &math }, x, y, z, 0.0, 0.0, 0.0, 1.0);
    p.x = x;
    p.y = y;
    p.z = z;
    p.last_x = x;
    p.last_y = y;
    p.last_z = z;
    p.size = size;
    p
}

fn initial_size_of_flame(p: &Particle) -> f32 {
    match p.kind {
        Kind::Flame { initial_size } => initial_size,
        _ => panic!("a flame"),
    }
}

/// Billboard vectors that make a quad of half-size 0.1 * size along x and y only.
const FLAT: ViewVectors = ViewVectors { dx: 1.0, dy: 1.0, dz: 0.0, forwards: 0.0, sideways: 0.0 };
const ORIGIN: (f64, f64, f64) = (0.0, 0.0, 0.0);

#[test]
fn the_bound_is_the_corners_box_plus_the_margin() {
    let p = smoke_at(3.0, 4.0, -5.0, 2.0);
    let (min, max) = kinds::billboard_bounds(&p, 0.0, FLAT, ORIGIN).unwrap();
    // the quad: x 2.8..3.2, y 3.8..4.2, z -5 (a 0.2 half-size)
    let want_min = [2.8 - CULL_MARGIN, 3.8 - CULL_MARGIN, -5.0 - CULL_MARGIN];
    let want_max = [3.2 + CULL_MARGIN, 4.2 + CULL_MARGIN, -5.0 + CULL_MARGIN];
    for i in 0..3 {
        assert!((min[i] - want_min[i]).abs() < 1e-5, "min {i}: {} vs {}", min[i], want_min[i]);
        assert!((max[i] - want_max[i]).abs() < 1e-5, "max {i}: {} vs {}", max[i], want_max[i]);
    }
    assert_eq!(CULL_MARGIN, 0.0625);
}

#[test]
fn the_bound_encloses_the_corners_for_any_view_size_and_place() {
    // a spread of camera angles (all five view vectors), sizes (also a negative one: a lava particle can shrink past zero), places, and
    // the interpolated position between two ticks
    let mut seed = 12345u64;
    let mut next = move || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut tightest = f64::MAX;
    for _ in 0..500 {
        let view = ViewVectors::from_angles((next() * 360.0) as f32, (next() * 180.0 - 90.0) as f32, next() < 0.5);
        let mut p = smoke_at((next() - 0.5) * 100.0, (next() - 0.5) * 100.0, (next() - 0.5) * 100.0, ((next() - 0.2) * 14.0) as f32);
        p.last_x = p.x + (next() - 0.5) * 2.0;
        p.last_y = p.y + (next() - 0.5) * 2.0;
        p.last_z = p.z + (next() - 0.5) * 2.0;
        let cam = ((next() - 0.5) * 100.0, (next() - 0.5) * 100.0, (next() - 0.5) * 100.0);
        let tick = next() as f32;
        let (min, max) = kinds::billboard_bounds(&p, tick, view, cam).unwrap();
        for c in p.corners(tick, view, cam) {
            for i in 0..3 {
                assert!(min[i] <= c[i] && c[i] <= max[i], "corner {c:?} outside {min:?} {max:?}");
                tightest = tightest.min((c[i] - min[i]).min(max[i] - c[i]));
            }
        }
    }
    // (the box is the corners' box and nothing more than the margin)
    assert!((tightest - CULL_MARGIN).abs() < 1e-9, "the tightest corner is {tightest} inside the box");
}

#[test]
fn a_particle_in_front_is_kept_and_one_behind_or_far_aside_is_skipped() {
    let f = frustum();
    let at = |x: f64, y: f64, z: f64| kinds::outside_view(&smoke_at(x, y, z, 1.0), 0.0, FLAT, ORIGIN, &f);
    assert!(!at(0.0, 0.0, -10.0), "in front");
    assert!(!at(9.0, -9.0, -10.0), "inside the corner of the view");
    assert!(at(0.0, 0.0, 10.0), "behind the camera");
    assert!(at(30.0, 0.0, -10.0), "far to the right");
    assert!(at(-30.0, 0.0, -10.0), "far to the left");
    assert!(at(0.0, 30.0, -10.0), "far above");
    assert!(at(0.0, -30.0, -10.0), "far below");
    assert!(at(0.0, 0.0, -300.0), "beyond the far plane");
}

#[test]
fn the_margin_keeps_a_quad_that_just_misses_the_view() {
    // the right plane is x = -z. At z = -10 the quad (half-size 0.1) spans x - 0.1 .. x + 0.1; the box adds the margin on every side, and along the
    // 45 degree plane that is twice the margin: the box still reaches in while x - 0.1 - 0.0625 < 10 + 0.0625, that is x < 10.225
    let f = frustum();
    let at = |x: f64| kinds::outside_view(&smoke_at(x, 0.0, -10.0, 1.0), 0.0, FLAT, ORIGIN, &f);
    assert!(!at(10.0), "the quad touches the plane");
    assert!(!at(10.05), "the quad is in by a hair");
    assert!(!at(10.1), "the quad's corner sits on the plane");
    assert!(!at(10.2), "the quad misses by 0.1 but the margin keeps it");
    assert!(at(10.3), "beyond the margin");
    assert!(at(11.0));
}

#[test]
fn the_kinds_that_draw_more_than_one_quad_are_never_skipped() {
    let f = frustum();
    let (own, math) = (JavaRandom::new(3), JavaRandom::new(4));
    let r = || Rnd { own: &own, math: &math };
    // far behind the camera, where every billboard is skipped
    let footstep = kinds::footstep(r(), 0.0, 0.0, 500.0);
    let large = kinds::large_explosion(r(), 0.0, 0.0, 500.0, 1.0);
    let huge = kinds::huge_explosion(r(), 0.0, 0.0, 500.0);
    for p in [&footstep, &large, &huge] {
        assert!(!kinds::is_billboard(&p.kind), "{:?}", p.kind);
        assert!(kinds::billboard_bounds(p, 0.0, FLAT, ORIGIN).is_none());
        assert!(!kinds::outside_view(p, 0.0, FLAT, ORIGIN, &f));
    }
    let behind = smoke_at(0.0, 0.0, 500.0, 1.0);
    assert!(kinds::is_billboard(&behind.kind) && kinds::outside_view(&behind, 0.0, FLAT, ORIGIN, &f));
    let emitter = kinds::emitter(r(), 1, false, (0.0, 0.0, 0.0, 0.6, 1.8), (0.0, 0.0, 0.0));
    assert!(!kinds::is_billboard(&emitter.kind));
    // every other kind is a billboard
    for kind in [Kind::Block, Kind::Item, Kind::Explosion, Kind::RainSplash, Kind::WaterSplash, Kind::Suspended, Kind::WaterBubble, Kind::DepthSuspend] {
        assert!(kinds::is_billboard(&kind), "{kind:?}");
    }
}

#[test]
fn prepare_sets_the_size_a_culled_particle_keeps() {
    let (own, math) = (JavaRandom::new(5), JavaRandom::new(6));
    let r = || Rnd { own: &own, math: &math };
    // smoke: the size is initialSize * the fade (full once age / lifetime * 32 >= 1)
    let mut s = kinds::smoke(r(), 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0);
    let Kind::Smoke { initial_size } = s.kind else { panic!("a smoke particle") };
    s.age = s.lifetime / 2;
    s.size = 99.0;
    kinds::prepare(&mut s, 0.0);
    assert_eq!(s.size, initial_size);
    // age 0 and no partial tick: the fade is 0
    s.age = 0;
    kinds::prepare(&mut s, 0.0);
    assert_eq!(s.size, 0.0);
    // flame: initialSize * (1 - x * x * 0.5), 1 at age 0
    let mut fl = kinds::flame(r(), 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    let Kind::Flame { initial_size } = fl.kind else { panic!("a flame") };
    fl.size = 99.0;
    kinds::prepare(&mut fl, 0.0);
    assert_eq!(fl.size, initial_size);
    // lava: initialSize * (1 - x * x) with x = (age + tick) / lifetime
    let mut lava = kinds::lava(r(), 0.0, 0.0, 0.0);
    let Kind::Lava { initial_size } = lava.kind else { panic!("lava") };
    lava.age = lava.lifetime / 2;
    let x = (lava.age as f32 + 0.5) / lava.lifetime as f32;
    kinds::prepare(&mut lava, 0.5);
    assert_eq!(lava.size, initial_size * (1.0 - x * x));
    // flame at the same point: initialSize * (1 - x * x * 0.5)
    fl.age = fl.lifetime / 2;
    let x = (fl.age as f32 + 0.5) / fl.lifetime as f32;
    kinds::prepare(&mut fl, 0.5);
    assert_eq!(fl.size, initial_size_of_flame(&fl) * (1.0 - x * x * 0.5));
    // a cloud: baseScale * the fade (0 at age 0, the full scale once age / lifetime * 32 >= 1)
    let mut cloud = kinds::cloud(r(), 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    let Kind::Cloud { base_scale } = cloud.kind else { panic!("a cloud") };
    cloud.size = 99.0;
    kinds::prepare(&mut cloud, 0.0);
    assert_eq!(cloud.size, 0.0);
    cloud.age = cloud.lifetime;
    kinds::prepare(&mut cloud, 0.0);
    assert_eq!(cloud.size, base_scale);
    // a footprint's size is not touched
    let mut foot = kinds::footstep(r(), 0.0, 0.0, 0.0);
    foot.size = 7.0;
    kinds::prepare(&mut foot, 0.5);
    assert_eq!(foot.size, 7.0);
    // preparing twice gives the same size (the manager prepares once, `render` once more for the lit pass)
    let mut a = kinds::smoke(r(), 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0);
    a.age = 5;
    kinds::prepare(&mut a, 0.3);
    let once = a.size;
    kinds::prepare(&mut a, 0.3);
    assert_eq!(a.size, once);
}

#[test]
fn a_skipped_particle_keeps_its_size_and_a_kept_one_is_not_skipped_without_a_frustum() {
    let f = frustum();
    let behind = |size: f32| {
        // (the same particle each time: its constructor draws from fresh seeds)
        let (own, math) = (JavaRandom::new(7), JavaRandom::new(8));
        let mut p = kinds::flame(Rnd { own: &own, math: &math }, 0.0, 0.0, 50.0, 0.0, 0.0, 0.0);
        p.x = 0.0;
        p.y = 0.0;
        p.z = 50.0;
        p.last_x = 0.0;
        p.last_y = 0.0;
        p.last_z = 50.0;
        p.size = size;
        p
    };
    // behind the camera: skipped with a frustum, and the size is the one `render` sets
    let mut p = behind(99.0);
    assert!(kinds::prepare_and_cull(&mut p, 0.0, FLAT, ORIGIN, Some(&f)));
    assert_ne!(p.size, 99.0);
    // the same particle without a frustum (culling off): drawn, with the same size
    let mut q = behind(99.0);
    assert!(!kinds::prepare_and_cull(&mut q, 0.0, FLAT, ORIGIN, None));
    assert_eq!(q.size, p.size);
    // in front of the camera: drawn either way
    let mut ahead = smoke_at(0.0, 0.0, -10.0, 1.0);
    assert!(!kinds::prepare_and_cull(&mut ahead, 0.0, FLAT, ORIGIN, Some(&f)));
}

#[test]
fn the_corners_are_the_vertices_render_builds() {
    // a quad of half-size 1 (0.1 * 10) at (1, 2, 3): the corners in vertex order, with every view vector set
    let p = smoke_at(1.0, 2.0, 3.0, 10.0);
    let view = ViewVectors { dx: 0.5, dy: 0.25, dz: -0.5, forwards: 0.125, sideways: 0.25 };
    let c = p.corners(0.0, view, ORIGIN);
    let want = [[0.375, 1.75, 3.25], [0.625, 2.25, 3.75], [1.625, 2.25, 2.75], [1.375, 1.75, 2.25]];
    for (got, want) in c.iter().zip(want) {
        for i in 0..3 {
            assert!((got[i] - want[i]).abs() < 1e-5, "{c:?}");
        }
    }
    // relative to the camera and interpolated between the two ticks
    let mut q = smoke_at(1.0, 2.0, 3.0, 10.0);
    q.last_x = 0.0;
    let c = q.corners(0.5, view, (0.5, 0.0, 0.0));
    assert!((c[0][0] - (0.375 - 0.5 - 0.5)).abs() < 1e-5, "{c:?}");
}
