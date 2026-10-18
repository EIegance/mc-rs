//! `EmitterParticle` (a critical hit's sparks, `handleEntityAnimation` 6 / 7): sixteen tries of a point in the unit sphere around the
//! target's middle on each of its three ticks, the constructor's own tick first; it draws nothing itself and goes after the third.

use super::*;

fn manager() -> ParticleManager {
    let mut pm = ParticleManager::new(5);
    pm.settings.camera = (10.0, 65.0, 10.0);
    pm.settings.particles = 0;
    pm.emit_boxes.insert(7, (10.0, 64.0, 10.0, 0.6, 1.8));
    pm
}

#[test]
fn the_constructor_ticks_and_the_third_tick_ends_it() {
    let mut w = World::new(true);
    let mut pm = manager();
    pm.add_emitter(&mut w, 7, false, (0.0, 0.0, 0.0));
    let first = pm.crit_count();
    // (a try is kept when its point is in the unit sphere: about half of sixteen)
    assert!((2..=14).contains(&first), "the constructor's tick made {first} sparks");
    assert_eq!(pm.counts()[3], 1, "the emitter is in the lit layer");
    assert!(pm.layers.iter().flatten().filter(|p| matches!(p.kind, Kind::Crit { .. })).all(|p| p.red >= 0.6), "plain crit sparks keep their grey");
    pm.tick(&mut w, None);
    assert_eq!(pm.counts()[3], 1, "alive after its second tick");
    pm.tick(&mut w, None);
    assert_eq!(pm.counts()[3], 0, "gone after its third");
    assert!(pm.crit_count() > first, "each tick made more sparks");
}

#[test]
fn the_sparks_start_inside_the_targets_box() {
    let mut w = World::new(true);
    let mut pm = manager();
    pm.add_emitter(&mut w, 7, true, (0.0, 0.0, 0.0));
    let sparks: Vec<&Particle> = pm.layers.iter().flatten().map(|b| &**b).filter(|p| matches!(p.kind, Kind::Crit { .. })).collect();
    assert!(!sparks.is_empty());
    for p in sparks {
        // (x and z within width / 4 of the target, y within height / 4 of its middle: the spark has moved once in its own constructor tick)
        assert!((p.x - 10.0).abs() < 0.15 + 0.5 && (p.z - 10.0).abs() < 0.15 + 0.5, "spark at {:.2}, {:.2}", p.x, p.z);
        assert!(p.y > 64.0 && p.y < 66.0, "spark at y {:.2}", p.y);
        assert!(p.red < 0.3, "a magicCrit spark is tinted blue-green (red {:.2})", p.red);
    }
}

#[test]
fn a_target_that_is_not_known_makes_nothing() {
    let mut w = World::new(true);
    let mut pm = manager();
    pm.add_emitter(&mut w, 99, false, (0.0, 0.0, 0.0));
    assert_eq!(pm.counts(), [0, 0, 0, 0]);
}

#[test]
fn the_emitter_follows_the_targets_box_while_it_lives() {
    let mut w = World::new(true);
    let mut pm = manager();
    pm.add_emitter(&mut w, 7, false, (0.0, 0.0, 0.0));
    let before = pm.crit_count();
    // the target moved far away: the next tick's sparks start there (and are out of the 16 blocks of the camera: none are made)
    pm.emit_boxes.insert(7, (100.0, 64.0, 100.0, 0.6, 1.8));
    pm.tick(&mut w, None);
    let far = pm.layers.iter().flatten().filter(|p| matches!(p.kind, Kind::Crit { .. }) && p.x > 50.0).count();
    assert_eq!(far, 0, "the culled sparks are not made");
    assert!(pm.crit_count() <= before, "no new spark near the camera");
}

#[test]
fn the_sparks_sit_at_the_scaled_point_and_fly_along_it() {
    // EmitterParticle.tick: the point (var2, var4, var6) of the unit sphere scales to a quarter of the target's width / height around
    // its middle, and is also the spark's velocity (the y one plus 0.2)
    let mut w = World::new(true);
    let pm = manager();
    let own = JavaRandom::new(3);
    let mut p = kinds::emitter(fx::Rnd { own: &own, math: &pm.math }, 7, false, (10.0, 64.0, 10.0, 0.6, 1.8), (0.0, 0.0, 0.0));
    p.rand = own;
    let mut spawns = Vec::new();
    for _ in 0..3 {
        kinds::tick(&mut p, &mut w, &pm.math, &mut spawns, None);
    }
    assert!(p.removed, "gone after three ticks");
    assert!(spawns.len() > 10, "{} sparks in three ticks", spawns.len());
    for s in &spawns {
        assert!((s.x - 10.0 - s.vx * 0.15).abs() < 1e-5, "x {} for vx {}", s.x, s.vx);
        assert!((s.z - 10.0 - s.vz * 0.15).abs() < 1e-5, "z {} for vz {}", s.z, s.vz);
        assert!((s.y - 64.9 - (s.vy - 0.2) * 0.45).abs() < 1e-5, "y {} for vy {}", s.y, s.vy);
        assert!(s.vx * s.vx + (s.vy - 0.2) * (s.vy - 0.2) + s.vz * s.vz <= 1.0 + 1e-9, "inside the unit sphere");
        assert_eq!(s.name, "crit");
    }
}
