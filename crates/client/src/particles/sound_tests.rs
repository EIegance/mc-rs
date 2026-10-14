//! The sounds the random displays and the rain ask for (D213): the formulas of `FireBlock`, `LiquidBlock`, `PortalBlock` and
//! `GameRenderer.tickRain` (volume and pitch ranges, places, who draws what).

use super::*;
use mc_core::chunk::Chunk;

/// A stone plateau (y 0..=63) over 5 x 5 chunks around the origin, plains biomes.
fn plateau() -> World {
    let mut w = World::new(true);
    let mut blocks = vec![0u8; 16 * 16 * 128];
    for bx in 0..16 {
        for bz in 0..16 {
            for y in 0..64 {
                blocks[bx << 11 | bz << 7 | y] = 1;
            }
        }
    }
    for cx in -2..=2 {
        for cz in -2..=2 {
            let mut c = Chunk::from_blocks(&blocks, cx, cz, true);
            c.biomes.fill(1);
            w.insert_chunk(c);
        }
    }
    w
}

/// The sounds `random_display_ticks` made around (8, 65, 8) in `ticks` ticks.
fn display_sounds(w: &mut World, ticks: usize) -> Vec<ClientSound> {
    let mut pm = ParticleManager::new(11);
    pm.settings.camera = (8.5, 66.0, 8.5);
    pm.settings.particles = 2;
    for _ in 0..ticks {
        pm.random_display_ticks(w, 8, 65, 8);
    }
    std::mem::take(&mut pm.sounds)
}

#[test]
fn fire_crackles_at_its_centre_with_volume_one_to_two() {
    let mut w = plateau();
    w.set_block_with_metadata(8, 64, 8, 87, 0, 3);
    w.set_block_with_metadata(8, 65, 8, 51, 0, 2);
    let s = display_sounds(&mut w, 600);
    let fire: Vec<_> = s.iter().filter(|s| s.name == "fire.fire").collect();
    assert!(!fire.is_empty(), "a fire cell is picked now and then ({} sounds)", s.len());
    for f in &fire {
        assert_eq!((f.x, f.y, f.z), (8.5, 65.5, 8.5));
        assert!((1.0..2.0).contains(&f.volume) && (0.3..1.0).contains(&f.pitch), "{f:?}");
    }
}

#[test]
fn flowing_water_but_not_a_source_plays_the_flow_sound() {
    let mut w = plateau();
    w.set_block_with_metadata(8, 64, 8, 8, 3, 2);
    w.set_block_with_metadata(9, 64, 8, 9, 0, 2);
    let s = display_sounds(&mut w, 6000);
    let water: Vec<_> = s.iter().filter(|s| s.name == "liquid.water").collect();
    assert!(!water.is_empty());
    for f in &water {
        // only the flowing cell (metadata 3) makes it, at its centre
        assert_eq!((f.x, f.y, f.z), (8.5, 64.5, 8.5));
        assert!((0.75..1.0).contains(&f.volume) && (0.5..1.5).contains(&f.pitch), "{f:?}");
    }
}

#[test]
fn lava_with_air_above_pops_and_crackles() {
    let mut w = plateau();
    w.set_block_with_metadata(8, 64, 8, 11, 0, 2);
    let s = display_sounds(&mut w, 6000);
    let pops: Vec<_> = s.iter().filter(|s| s.name == "liquid.lavapop").collect();
    let crackles: Vec<_> = s.iter().filter(|s| s.name == "liquid.lava").collect();
    assert!(!pops.is_empty() && !crackles.is_empty(), "{} pops, {} crackles", pops.len(), crackles.len());
    for p in &pops {
        assert!((8.0..9.0).contains(&p.x) && p.y == 65.0 && (8.0..9.0).contains(&p.z), "{p:?}");
        assert!((0.2..0.4).contains(&p.volume) && (0.9..1.05).contains(&p.pitch), "{p:?}");
    }
    for c in &crackles {
        // `playSound(x, y, z, ...)` of the cell's corner
        assert_eq!((c.x, c.y, c.z), (8.0, 64.0, 8.0));
        assert!((0.2..0.4).contains(&c.volume) && (0.9..1.05).contains(&c.pitch), "{c:?}");
    }
    // a roof over the lava stops both
    let mut w = plateau();
    w.set_block_with_metadata(8, 64, 8, 11, 0, 2);
    w.set_block_with_metadata(8, 65, 8, 1, 0, 2);
    assert!(display_sounds(&mut w, 3000).iter().all(|s| s.name != "liquid.lavapop" && s.name != "liquid.lava"));
}

#[test]
fn the_portal_hums_at_half_volume() {
    let mut w = plateau();
    w.set_block_with_metadata(8, 65, 8, 90, 0, 2);
    let s = display_sounds(&mut w, 3000);
    let hum: Vec<_> = s.iter().filter(|s| s.name == "portal.portal").collect();
    assert!(!hum.is_empty());
    for h in &hum {
        assert_eq!((h.x, h.y, h.z, h.volume), (8.5, 65.5, 8.5, 0.5));
        assert!((0.8..1.2).contains(&h.pitch), "{h:?}");
    }
}

fn rain_run(ticks: std::ops::Range<i32>, rain: f32, fancy: bool) -> Vec<(i32, ClientSound)> {
    let mut w = plateau();
    let mut pm = ParticleManager::new(5);
    let camera = (8.5, 65.62, 8.5);
    pm.settings.camera = camera;
    let mut out = Vec::new();
    for t in ticks {
        pm.tick_rain(&mut w, camera, rain, fancy, t);
        for s in std::mem::take(&mut pm.sounds) {
            out.push((t, s));
        }
    }
    out
}

#[test]
fn rain_patters_every_few_ticks_from_a_splash_within_10_blocks() {
    let sounds = rain_run(1..201, 1.0, true);
    {
        let mut w = plateau();
        eprintln!("height {} biome {} block {}", w.get_precipitation_height(8, 8), w.get_biome(8, 8).id, w.get_block(8, 63, 8));
    }
    // `nextInt(3) < weatherSoundAttempts++`: never on the first tick of a run, and then within three ticks of the last
    assert!(sounds.first().is_some_and(|(t, _)| *t > 1));
    let mut last = 1;
    for (t, s) in &sounds {
        assert!(t - last <= 4, "a gap of {} ticks", t - last);
        last = *t;
        assert_eq!((s.name, s.volume, s.pitch), ("ambient.weather.rain", 0.2, 1.0), "{s:?}");
        assert!((s.x - 8.5).abs() <= 11.0 && (s.z - 8.5).abs() <= 11.0 && (s.y - 64.1).abs() < 1.0e-4, "{s:?}");
    }
    assert!(sounds.len() > 60, "{} sounds in 200 ticks", sounds.len());
}

#[test]
fn rain_is_a_pure_function_of_the_tick_and_stops_when_it_stops() {
    let a = rain_run(1..60, 1.0, true);
    let b = rain_run(1..60, 1.0, true);
    assert_eq!(a, b, "the Random is reseeded from the tick count each tick");
    assert!(rain_run(1..60, 0.0, true).is_empty());
    // the fast graphics halve the rain (25 drops a tick instead of 100); it still patters
    assert!(rain_run(1..200, 1.0, false).len() > 40);
}

#[test]
fn rain_under_a_roof_is_quieter_and_lower() {
    // a roof of stone over the camera (y 67), the camera under it: the splash is above the eyes only when the sound's height is
    // more than a block above them, which a splash on the plateau (y 64) never is: the loud variant plays
    let mut w = plateau();
    w.set_block_with_metadata(8, 67, 8, 1, 0, 2);
    let mut pm = ParticleManager::new(5);
    let camera = (8.5, 65.62, 8.5);
    pm.settings.camera = camera;
    for t in 1..100 {
        pm.tick_rain(&mut w, camera, 1.0, true, t);
    }
    assert!(pm.sounds.iter().all(|s| s.volume == 0.2));
    // a splash high above the covered camera (a hill nearby) is the muffled sound: volume 0.1 at pitch 0.5
    let mut w = plateau();
    for x in 12..=14 {
        for z in 4..=12 {
            for y in 64..72 {
                w.set_block_with_metadata(x, y, z, 1, 0, 2);
            }
        }
    }
    w.set_block_with_metadata(8, 67, 8, 1, 0, 2);
    let mut pm = ParticleManager::new(5);
    pm.settings.camera = camera;
    for t in 1..400 {
        pm.tick_rain(&mut w, camera, 1.0, true, t);
    }
    let quiet = pm.sounds.iter().filter(|s| s.volume == 0.1).count();
    assert!(quiet > 0, "some of the {} sounds come from the hill's top and are muffled", pm.sounds.len());
    assert!(pm.sounds.iter().all(|s| (s.volume, s.pitch) == (0.1, 0.5) || (s.volume, s.pitch) == (0.2, 1.0)));
}
