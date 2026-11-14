//! P6-6: falling into the void floods the client with `depthsuspend` particles (`doRandomDisplayTicks`: `nextInt(8) > y` is always true
//! below y 0), up to the layer's 4000; the cost per tick must stay near the vanilla `ArrayList`'s.

use super::*;
use mc_core::chunk::Chunk;

fn empty() -> World {
    let mut w = World::new(true);
    for cx in -2..=2 {
        for cz in -2..=2 {
            let mut c = Chunk::from_blocks(&vec![0u8; 16 * 16 * 128], cx, cz, true);
            c.biomes.fill(1);
            w.insert_chunk(c);
        }
    }
    w
}

/// Below y 0 every air cell of the 1000 display ticks makes a `depthsuspend` (`nextInt(8) > y`): the layer sits at its 4000 cap and each
/// new particle drops the oldest. That drop must cost what the original's `ArrayList.remove(0)` of references does (the port moved
/// whole 296-byte particles: 58 ms a tick, the client at 1 fps).
#[test]
fn the_void_keeps_the_layer_at_its_cap_without_a_stall() {
    for y in [-10.0_f64, -50.0, -200.0] {
        // (a loaded machine stretches one run, a real stall shows in every run: the best of up to three runs counts)
        let mut per_tick = f64::MAX;
        for _ in 0..if cfg!(debug_assertions) { 1 } else { 3 } {
            let mut w = empty();
            let mut pm = ParticleManager::new(21);
            pm.settings.camera = (8.5, y, 8.5);
            pm.settings.particles = 0;
            let t = std::time::Instant::now();
            for _ in 0..100 {
                pm.random_display_ticks(&mut w, 8, y as i32, 8);
                pm.tick(&mut w, None);
            }
            per_tick = per_tick.min(t.elapsed().as_secs_f64() * 1000.0 / 100.0);
            assert_eq!(pm.counts(), [MAX_PER_LAYER, 0, 0, 0], "y {y}");
            if per_tick < 15.0 {
                break;
            }
        }
        eprintln!("y {y}: {per_tick:.2} ms a tick");
        // (a wall-clock bound only in the optimised, assertion-free profile: the checked profile and a loaded machine take several times longer)
        #[cfg(not(debug_assertions))]
        assert!(per_tick < 15.0, "y {y}: {per_tick:.2} ms a tick");
    }
}

fn stone() -> World {
    let mut w = World::new(true);
    let mut blocks = vec![0u8; 16 * 16 * 128];
    for bx in 0..16 {
        for bz in 0..16 {
            for y in 0..64 {
                blocks[bx << 11 | bz << 7 | y] = 1;
            }
        }
    }
    for cx in -3..=3 {
        for cz in -3..=3 {
            let mut c = Chunk::from_blocks(&blocks, cx, cz, true);
            c.biomes.fill(1);
            w.insert_chunk(c);
        }
    }
    w
}

/// The blocks of a big blast (packet 60) around the camera: two particles each, the layer at its cap. The port's drop of the oldest was
/// O(layer) in whole particles: 2 s for 17000 blocks, 5 s for 58000.
#[test]
fn a_big_explosion_next_to_the_camera_makes_its_particles_without_a_stall() {
    let r = 20_i32;
    let mut list = Vec::new();
    for x in -r..=r {
        for y in -r..=r {
            for z in -r..=r {
                if x * x + y * y + z * z <= r * r && 40 + y < 64 {
                    list.push(mc_net::packets::BlockPos { x: 8 + x, y: 40 + y, z: 8 + z });
                }
            }
        }
    }
    // (a loaded machine stretches one run, a real stall shows in every run: the best of up to three runs counts)
    let mut ms = f64::MAX;
    let mut n_blocks = 0;
    for _ in 0..if cfg!(debug_assertions) { 1 } else { 3 } {
        let mut w = stone();
        let mut pm = ParticleManager::new(21);
        pm.settings.camera = (8.5, 40.5, 8.5);
        pm.settings.particles = 0;
        let p = mc_net::packets::Explosion { x: 8.5, y: 40.5, z: 8.5, power: 4.0, damagedBlocks: Some(list.clone()), ..Default::default() };
        let t = std::time::Instant::now();
        let crate::net_client::Event::Explosion { x, y, z, power, blocks, .. } = crate::net_client::explosion_event(&p, &mut w) else { panic!("an explosion") };
        let rec = mc_core::world::ExplosionRecord { x, y, z, power, blocks, velocities: Vec::new() };
        pm.explosion(&mut w, &rec);
        ms = ms.min(t.elapsed().as_secs_f64() * 1000.0);
        n_blocks = rec.blocks.len();
        assert_eq!(pm.counts()[0], MAX_PER_LAYER);
        if ms < 600.0 {
            break;
        }
    }
    eprintln!("{ms:.1} ms for {n_blocks} blocks");
    // (a wall-clock bound only where debug assertions are off: the checked profile takes several times longer, and a loaded VM stretches either)
    #[cfg(not(debug_assertions))]
    assert!(ms < 600.0, "{ms:.1} ms for {n_blocks} blocks");
}

/// `Explosion.damageBlocks` on the client: the sound's pitch takes two `nextFloat` before the big puff, then each block draws its three
/// position floats and the two of the speed (`nextFloat() * nextFloat() + 0.3`), in this order.
#[test]
fn an_explosion_draws_its_sound_pitch_floats_before_the_particles() {
    let mut w = empty();
    let mut pm = ParticleManager::new(21);
    pm.settings.particles = 0;
    let rec = mc_core::world::ExplosionRecord { x: 8.5, y: 40.5, z: 8.5, power: 4.0, blocks: vec![(10, 40, 9), (7, 41, 8)], velocities: Vec::new() };
    pm.explosion(&mut w, &rec);
    let mut reference = JavaRandom::new(21 ^ 0x7777_7777);
    // the sound (2), then two blocks of five draws each
    for _ in 0..2 + 2 * 5 {
        reference.next_float();
    }
    assert_eq!(pm.wrnd.next_float(), reference.next_float());
}
