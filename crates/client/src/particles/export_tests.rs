//! The particles as sink instances (VK12): what `collect_layer` exports for a layer (the count after the culling, the order, the fields a
//! kind's `render` computes before its vertices), the per-tick light cache of the Vulkan path, and the two lit kinds (footprint, large
//! explosion). The GL sink's vertices are tested in `sink.rs`; `GLTRACE OK` covers the calls.

use super::collect_layer;
use super::fx::{Particle, Rnd, ViewVectors};
use super::kinds::{self, Kind};
use super::sink::{rgba_bytes, ParticleInstance, Shape};
use crate::atlas::Atlas;
use crate::frustum::Frustum;
use mc_jvm::JavaRandom;
use std::cell::Cell;
use std::collections::VecDeque;

const ORIGIN: (f64, f64, f64) = (0.0, 0.0, 0.0);
const FLAT: ViewVectors = ViewVectors { dx: 1.0, dy: 1.0, dz: 0.0, forwards: 0.0, sideways: 0.0 };

fn atlas() -> Option<Atlas> {
    let jar = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor-private/1.6.4/client.jar");
    if !jar.exists() {
        eprintln!("no client jar: skipped");
        return None;
    }
    let mut res = crate::resources::Resources::open(&jar).expect("resources");
    Some(Atlas::stitch_items(&mut res, 16384))
}

/// A camera at the origin looking down -z with a 90 degree view: visible while `|x| <= -z` and `|y| <= -z` (near 0.05, far 100).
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

fn rnd(a: i64, b: i64) -> Rnd<'static> {
    // (leaked: a few bytes per test, so the particles can borrow nothing)
    Rnd { own: Box::leak(Box::new(JavaRandom::new(a))), math: Box::leak(Box::new(JavaRandom::new(b))) }
}

fn smoke_at(x: f64, y: f64, z: f64, size: f32) -> Particle {
    let mut p = kinds::smoke(rnd(1, 2), x, y, z, 0.0, 0.0, 0.0, 1.0);
    p.x = x;
    p.y = y;
    p.z = z;
    p.last_x = x;
    p.last_y = y;
    p.last_z = z;
    p.size = size;
    p
}

fn bright(_x: i32, _y: i32, _z: i32) -> Option<(i32, f32)> {
    Some((0x0050_0070, 0.5))
}

fn layer_of(ps: Vec<Particle>) -> VecDeque<Box<Particle>> {
    ps.into_iter().map(Box::new).collect()
}

#[test]
fn a_layer_exports_its_visible_particles_in_order_and_counts_the_culled() {
    let Some(atlas) = atlas() else { return };
    let f = frustum();
    // two in view, one behind the camera, one far off to the side, one in view again
    let mut layer = layer_of(vec![smoke_at(0.0, 0.0, -5.0, 2.0), smoke_at(0.0, 0.0, 5.0, 2.0), smoke_at(1000.0, 0.0, -5.0, 2.0), smoke_at(1.0, 1.0, -8.0, 3.0), smoke_at(-2.0, 0.5, -4.0, 1.0)]);
    let mut batch = Vec::new();
    let culled = collect_layer(&mut layer, &atlas, 0.0, FLAT, ORIGIN, Some(&f), &bright, None, &mut batch);
    assert_eq!(culled, 2);
    assert_eq!(batch.len(), 3);
    // the order of the layer, positions relative to the camera, the half size 0.1 * size
    assert_eq!([0, 1, 2].map(|i| batch[i].pos), [[0.0, 0.0, -5.0], [1.0, 1.0, -8.0], [-2.0, 0.5, -4.0]]);
    // (the size is the kind's `render` size, set by `prepare`, culled particles included)
    assert_eq!([0, 1, 2].map(|i| batch[i].half), [0, 3, 4].map(|i| 0.1 * layer[i].size));
    assert!(layer.iter().all(|p| p.size != 2.0 && p.size != 3.0 && p.size != 1.0), "every particle, the culled ones too, got its render size");
    // without the frustum (the culling off) all five are exported, in order
    let culled = collect_layer(&mut layer, &atlas, 0.0, FLAT, ORIGIN, None, &bright, None, &mut batch);
    assert_eq!((culled, batch.len()), (0, 5));
    assert_eq!(batch[1].pos, [0.0, 0.0, 5.0]);
    // the batch is cleared first: a second call does not append
    collect_layer(&mut layer, &atlas, 0.0, FLAT, ORIGIN, None, &bright, None, &mut batch);
    assert_eq!(batch.len(), 5);
}

#[test]
fn the_position_is_interpolated_and_relative_to_the_camera() {
    let Some(atlas) = atlas() else { return };
    let mut p = smoke_at(10.0, 20.0, 30.0, 1.0);
    p.last_x = 8.0;
    p.last_y = 20.0;
    p.last_z = 34.0;
    let mut layer = layer_of(vec![p]);
    let mut batch = Vec::new();
    collect_layer(&mut layer, &atlas, 0.5, FLAT, (1.0, 2.0, 3.0), None, &bright, None, &mut batch);
    // last + (pos - last) * 0.5 - camera
    assert_eq!(batch[0].pos, [(9.0 - 1.0) as f32, (20.0 - 2.0) as f32, (32.0 - 3.0) as f32]);
}

#[test]
fn a_sheet_particle_exports_the_fields_of_render() {
    let Some(atlas) = atlas() else { return };
    let mut p = smoke_at(0.0, 0.0, -5.0, 2.0);
    p.red = 0.5;
    p.green = 0.25;
    p.blue = 1.0;
    p.alpha = 0.8;
    p.set_texture_coordinates(7 + 16 * 3);
    let (u0, u1, v0, v1) = p.uv(&atlas);
    let mut layer = layer_of(vec![p]);
    let mut batch = Vec::new();
    collect_layer(&mut layer, &atlas, 0.0, FLAT, ORIGIN, None, &bright, None, &mut batch);
    let i = batch[0];
    // Particle.render: vertices (u1, v1) (u1, v0) (u0, v0) (u0, v1); colour (float * 255) with the particle's alpha; the cell's light
    assert_eq!(i.uv, [u1, u0, v0, v1]);
    assert_eq!(i.color, rgba_bytes(0.5, 0.25, 1.0, 0.8));
    assert_eq!(i.color, [127, 63, 255, 204]);
    assert_eq!((i.shape, i.light, i.normal_up), (Shape::Billboard, Some(0x0050_0070), false));
}

#[test]
fn a_block_particle_exports_its_fragment_without_alpha() {
    let Some(atlas) = atlas() else { return };
    // (the items atlas has no block sprites; its "missingno" stands for the sprite, the fragment maths is the same)
    let mut p = kinds::block(rnd(3, 4), 0.0, 0.0, -5.0, 0.0, 0.0, 0.0, None);
    p.alpha = 0.3;
    p.offset_u = 1.0;
    p.offset_v = 2.0;
    let (a, b, c, d) = p.fragment_uv(&atlas);
    let mut layer = layer_of(vec![p]);
    let mut batch = Vec::new();
    collect_layer(&mut layer, &atlas, 0.0, FLAT, ORIGIN, None, &bright, None, &mut batch);
    // BlockParticle.render: (u0, v1) (u0, v0) (u1, v0) (u1, v1) of the fragment, alpha 255
    assert_eq!(batch[0].uv, [a, b, c, d]);
    assert_eq!(batch[0].color[3], 255);
}

#[test]
fn the_cell_light_is_looked_up_once_per_tick_when_cached() {
    let Some(atlas) = atlas() else { return };
    let looked = Cell::new(0);
    let light = |_x: i32, _y: i32, _z: i32| -> Option<(i32, f32)> {
        looked.set(looked.get() + 1);
        Some((0x0030_0040, 1.0))
    };
    let mut layer = layer_of((0..10).map(|i| smoke_at(i as f64, 0.0, -5.0, 1.0)).collect());
    let mut batch = Vec::new();
    // uncached (the GL path): one lookup per particle per frame
    collect_layer(&mut layer, &atlas, 0.1, FLAT, ORIGIN, None, &light, None, &mut batch);
    collect_layer(&mut layer, &atlas, 0.6, FLAT, ORIGIN, None, &light, None, &mut batch);
    assert_eq!(looked.get(), 20);
    // cached: ten lookups in the tick's first frame, none in the others, ten again in the next tick
    looked.set(0);
    collect_layer(&mut layer, &atlas, 0.1, FLAT, ORIGIN, None, &light, Some(7), &mut batch);
    assert_eq!(looked.get(), 10);
    collect_layer(&mut layer, &atlas, 0.6, FLAT, ORIGIN, None, &light, Some(7), &mut batch);
    collect_layer(&mut layer, &atlas, 0.9, FLAT, ORIGIN, None, &light, Some(7), &mut batch);
    assert_eq!(looked.get(), 10);
    assert!(batch.iter().all(|i| i.light == Some(0x0030_0040)));
    collect_layer(&mut layer, &atlas, 0.1, FLAT, ORIGIN, None, &light, Some(8), &mut batch);
    assert_eq!(looked.get(), 20);
}

#[test]
fn the_cached_light_equals_the_uncached_one_for_every_kind_that_reads_the_cell() {
    let mut kinds_list: Vec<Particle> = vec![smoke_at(0.5, 70.5, 0.5, 1.0)];
    for kind in [
        Kind::Flame { initial_size: 1.0 },
        Kind::Lava { initial_size: 1.0 },
        Kind::LiquidDrip { water: true, leak_time: 40 },
        Kind::LiquidDrip { water: false, leak_time: 40 },
        Kind::LargeExplosion { max_age: 8, scale_factor: 1.0 },
    ] {
        let mut p = smoke_at(0.5, 70.5, 0.5, 1.0);
        p.kind = kind;
        p.age = 3;
        p.lifetime = 10;
        kinds_list.push(p);
    }
    let mut portal = smoke_at(0.5, 70.5, 0.5, 1.0);
    portal.kind = Kind::Portal { initial_size: 1.0, initial: (0.0, 0.0, 0.0) };
    portal.age = 2;
    portal.lifetime = 9;
    kinds_list.push(portal);
    let light = |x: i32, y: i32, z: i32| -> Option<(i32, f32)> { Some((((x & 15) << 4) | (((y & 15) << 20) | ((z & 3) << 4)), 1.0)) };
    for tick in [0.0f32, 0.3, 0.75] {
        for p in &mut kinds_list {
            let want = kinds::light_level(p, tick, &light);
            // first frame of the tick: looked up and stored; second frame: from the store
            assert_eq!(kinds::light_level_cached(p, tick, &light, 5), want, "{:?} first", p.kind);
            assert_eq!(kinds::light_level_cached(p, tick, &light, 5), want, "{:?} second", p.kind);
            p.light_cache = None;
        }
    }
    // a particle that moved in the next tick is looked up again, not served from the old tick
    let mut p = smoke_at(0.5, 70.5, 0.5, 1.0);
    let a = kinds::light_level_cached(&mut p, 0.0, &light, 1);
    p.x = 5.5;
    assert_eq!(kinds::light_level_cached(&mut p, 0.0, &light, 1), a, "same tick: the stored figure");
    assert_ne!(kinds::light_level_cached(&mut p, 0.0, &light, 2), a, "next tick: a new lookup");
}

#[test]
fn the_footprint_exports_a_flat_dark_quad_lit_by_its_cell_brightness() {
    let Some(atlas) = atlas() else { return };
    let mut p = kinds::footstep(rnd(5, 6), 2.0, 64.0, 3.0);
    p.x = 2.0;
    p.y = 64.0;
    p.z = 3.0;
    p.age = 0;
    let i = kinds::instance(&p, &atlas, 0.0, (1.0, 60.0, 1.0), &bright, 0).expect("a footprint");
    // FootstepParticle.render: age 0 -> alpha 0.2, half size 0.125, the colour is the brightness (0.5) of the cell, no lightmap coordinate
    assert_eq!((i.shape, i.light, i.half), (Shape::Ground, None, 0.125));
    assert_eq!(i.pos, [1.0, 4.0, 2.0]);
    assert_eq!(i.color, rgba_bytes(0.5, 0.5, 0.5, 0.2));
    assert_eq!(i.uv, [0.0, 1.0, 0.0, 1.0]);
    // an unloaded chunk has brightness 0
    let dark = kinds::instance(&p, &atlas, 0.0, ORIGIN, &|_, _, _| None, 0).expect("a footprint");
    assert_eq!(dark.color[..3], [0, 0, 0]);
    // it fades with age: alpha = min(2 - 2 (age / max)^2, 1) * 0.2
    p.age = 150;
    let late = kinds::instance(&p, &atlas, 0.0, ORIGIN, &bright, 0).expect("a footprint");
    let k = (150.0f32 / 200.0) * (150.0 / 200.0);
    assert_eq!(late.color[3], rgba_bytes(0.0, 0.0, 0.0, (2.0 - k * 2.0).min(1.0) * 0.2)[3]);
}

#[test]
fn the_large_explosion_exports_one_frame_of_its_sheet_at_light_240() {
    let Some(atlas) = atlas() else { return };
    let mut p = kinds::large_explosion(rnd(7, 8), 0.0, 0.0, -5.0, 0.0);
    p.kind = Kind::LargeExplosion { max_age: 8, scale_factor: 1.5 };
    p.x = 0.0;
    p.y = 0.0;
    p.z = -5.0;
    p.last_x = 0.0;
    p.last_y = 0.0;
    p.last_z = -5.0;
    p.red = 0.5;
    p.green = 0.5;
    p.blue = 0.5;
    p.age = 4;
    // frame (4 + 0.5) * 15 / 8 = 8: column 0, row 2 of the 4 x 4 sheet
    let i = kinds::instance(&p, &atlas, 0.5, ORIGIN, &bright, 0).expect("a frame");
    assert_eq!((i.shape, i.light, i.normal_up, i.half), (Shape::Billboard, Some(240), true, 3.0));
    assert_eq!(i.uv, [0.24975, 0.0, 0.5, 0.5 + 0.24975]);
    assert_eq!(i.color, rgba_bytes(0.5, 0.5, 0.5, 1.0));
    // past the last frame nothing is drawn
    p.age = 9;
    assert!(kinds::instance(&p, &atlas, 0.5, ORIGIN, &bright, 0).is_none());
    // the emitters make no vertices
    let mut e = smoke_at(0.0, 0.0, -5.0, 1.0);
    e.kind = Kind::HugeExplosion { max_age: 8 };
    assert!(kinds::instance(&e, &atlas, 0.0, ORIGIN, &bright, 0).is_none());
}

#[test]
fn an_instance_is_plain_data() {
    // (the sinks copy instances into their own buffers: no reference, no allocation)
    fn is_copy<T: Copy + Send>() {}
    is_copy::<ParticleInstance>();
}
