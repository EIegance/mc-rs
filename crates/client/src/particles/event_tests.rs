//! P24: the particles the client makes of the server's events: the splash potion (`WorldRenderer.doWorldEvent` 2002), the note of every
//! note block instrument (`NoteBlock.doEvent`), and the death status, which makes no particle (the puffs are `tickPostDeath`'s).

use super::*;
use crate::render_world::Colormaps;
use mc_core::chunk::Chunk;
use mc_core::world::EntityEvent;

/// A stone plateau (y 0..=63) over 5 x 5 chunks around the origin.
fn plateau() -> World {
    plateau_topped(1)
}

/// The plateau with `top` (block id) in its top layer, y 63 (a sapling, a crop, grass on the top).
fn plateau_topped(top: u8) -> World {
    let mut w = World::new(true);
    let mut blocks = vec![0u8; 16 * 16 * 128];
    for bx in 0..16 {
        for bz in 0..16 {
            for y in 0..64 {
                blocks[bx << 11 | bz << 7 | y] = if y == 63 { top } else { 1 };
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

fn colors() -> Colormaps {
    Colormaps { grass: vec![0xFF48B518; 256 * 256], foliage: vec![0xFF48B518; 256 * 256] }
}

fn manager() -> ParticleManager {
    let mut pm = ParticleManager::new(21);
    pm.settings.camera = (8.5, 66.0, 8.5);
    pm.settings.particles = 0;
    pm
}

fn spells(pm: &ParticleManager) -> Vec<&Particle> {
    pm.layers[0].iter().map(|b| &**b).filter(|p| matches!(p.kind, Kind::Spell { .. })).collect()
}

/// `doWorldEvent(2002)`: 8 chips of the bottle (`iconcrack_373_<data>`), then 100 `spell` (`instantSpell` for an instant effect) on a ring of
/// radius up to 4: `r = nextDouble() * 4`, an angle, the particle at a tenth of the ring over the floor + 0.3, the velocity along the ring
/// (`cos * r, 0.01 + nextDouble() * 0.5, sin * r`), the colour of the potion times `0.75 + nextFloat() * 0.25`, the velocity multiplied by `r`.
/// The reference is the original's loop written out again on a second manager with the same seeds.
#[test]
fn a_splash_potion_throws_eight_chips_and_a_hundred_spells_on_the_ring() {
    for (data, instant) in [(16389, true), (16386, false)] {
        let mut w = plateau();
        let mut pm = manager();
        pm.world_event(&mut w, &colors(), 2002, 8, 65, 8, data);
        assert_eq!(pm.layers[2].len(), 8, "{data}: the chips of the bottle");
        assert_eq!(spells(&pm).len(), 100, "{data}");
        assert_eq!(pm.counts()[0], 100);

        let mut reference = manager();
        let mut w2 = plateau();
        let name = format!("iconcrack_373_{data}");
        for _ in 0..8 {
            let g = (reference.wrnd.next_gaussian() * 0.15, reference.wrnd.next_double() * 0.2, reference.wrnd.next_gaussian() * 0.15);
            reference.try_add(&mut w2, &name, 8.0, 65.0, 8.0, g.0, g.1, g.2);
        }
        let color = mc_core::potion::color(data);
        let (r, g, b) = (((color >> 16) & 0xFF) as f32 / 255.0, ((color >> 8) & 0xFF) as f32 / 255.0, (color & 0xFF) as f32 / 255.0);
        let mut rings = Vec::new();
        for _ in 0..100 {
            let radius = reference.wrnd.next_double() * 4.0;
            let angle = reference.wrnd.next_double() * std::f64::consts::PI * 2.0;
            let vx = angle.cos() * radius;
            let vy = 0.01 + reference.wrnd.next_double() * 0.5;
            let vz = angle.sin() * radius;
            let place = reference.try_add(&mut w2, if instant { "instantSpell" } else { "spell" }, 8.0 + vx * 0.1, 65.0 + 0.3, 8.0 + vz * 0.1, vx, vy, vz).expect("made");
            let shade = 0.75 + reference.wrnd.next_float() * 0.25;
            let p = reference.at_mut(place).unwrap();
            p.set_color(r * shade, g * shade, b * shade);
            p.multiply_velocity(radius as f32);
            rings.push((radius, shade));
        }
        let (a, e) = (spells(&pm), spells(&reference));
        for (i, (p, q)) in a.iter().zip(e.iter()).enumerate() {
            assert_eq!((p.x, p.y, p.z), (q.x, q.y, q.z), "{data}: spell {i} place");
            assert_eq!((p.velocity_x, p.velocity_y, p.velocity_z), (q.velocity_x, q.velocity_y, q.velocity_z), "{data}: spell {i} velocity");
            assert_eq!((p.red, p.green, p.blue, p.lifetime), (q.red, q.green, q.blue, q.lifetime), "{data}: spell {i}");
            assert!(matches!(p.kind, Kind::Spell { misc_tex_offset } if misc_tex_offset == if instant { 144 } else { 128 }), "{data}: {:?}", p.kind);
            let (radius, shade) = rings[i];
            assert!(((p.x - 8.0).powi(2) + (p.z - 8.0).powi(2)).sqrt() <= radius * 0.1 + 1e-9, "{data}: on the ring");
            assert_eq!(p.y, 65.0 + 0.3);
            assert!((0.75..1.0).contains(&shade));
            assert_eq!(p.red, r * shade);
        }
        // the spread: the particles with the long radius carry on a long way (a ring of 4 reaches several blocks before it dies)
        let mut reach = 0.0f64;
        for _ in 0..60 {
            pm.tick(&mut w, None);
            for p in spells(&pm) {
                reach = reach.max(((p.x - 8.0).powi(2) + (p.z - 8.0).powi(2)).sqrt());
            }
        }
        assert!(reach > 2.5, "{data}: the farthest spell got {reach:.2} blocks away");
    }
}

/// `LivingEntity.doEvent(3)` plays the death sound and sets the health; it makes no particle. The hearts of status 7 still do.
#[test]
fn the_death_status_makes_no_particles() {
    let mut w = plateau();
    let mut pm = manager();
    assert!(!pm.entity_status(&mut w, 3, 8.5, 65.0, 8.5, 0.6, 1.8));
    assert_eq!(pm.counts(), [0, 0, 0, 0]);
    assert!(pm.entity_status(&mut w, 7, 8.5, 65.0, 8.5, 0.6, 1.8));
    assert_eq!(pm.counts().iter().sum::<usize>(), 7);
}

/// `NoteBlock.doEvent(type, pitch)`: the note goes up for each of the five instruments (harp, bass drum, snare, clicks, bass guitar), at
/// the block's top (x + 0.5, y + 1.2, z + 0.5) with the pitch / 24 as its x velocity - which colours it. Another block's event makes none.
#[test]
fn a_note_block_adds_its_note_for_every_instrument() {
    let mut w = plateau();
    let mut pm = manager();
    pm.settings.camera = (5.5, 70.0, 5.5);
    for kind in 0..5 {
        w.entity_events.push(EntityEvent::BlockEvent { x: 5 + kind, y: 70, z: 5, block: 25, kind, data: 6 * kind + 1 });
    }
    w.entity_events.push(EntityEvent::BlockEvent { x: 5, y: 70, z: 5, block: 54, kind: 1, data: 1 });
    pm.drain_events(&mut w, &colors());
    let notes: Vec<&Particle> = pm.layers.iter().flatten().map(|b| &**b).filter(|p| matches!(p.kind, Kind::Note { .. })).collect();
    assert_eq!(notes.len(), 5, "one per instrument, none for the chest");
    for (kind, p) in notes.iter().enumerate() {
        let kind = kind as i32;
        assert_eq!((p.x, p.y, p.z), (5.0 + kind as f64 + 0.5, 70.0 + 1.2, 5.5), "instrument {kind}");
        let v = ((6 * kind + 1) as f64 / 24.0) as f32;
        let pi = std::f32::consts::PI;
        assert_eq!(p.red, mc_core::math_helper::sin((v + 0.0f32) * pi * 2.0f32) * 0.65f32 + 0.35f32, "instrument {kind}");
        assert_eq!(p.green, mc_core::math_helper::sin((v + 0.33333334f32) * pi * 2.0f32) * 0.65f32 + 0.35f32);
        assert_eq!(p.blue, mc_core::math_helper::sin((v + 0.6666667f32) * pi * 2.0f32) * 0.65f32 + 0.35f32);
        assert_eq!(p.lifetime, 6);
    }
}

/// `ItemDye.onItemUse` with bone meal -> `world.doEvent(2005, x, y, z, 0)` -> `WorldRenderer.doWorldEvent` -> `DyeItem.spawnParticles(world, x, y,
/// z, 0)`: 15 happy villagers (`happyVillager`, DepthSuspend) over the block at (x, y, z) when the block is there. Each draws its velocity
/// (three gaussians times 0.02) and then its place (x + nextFloat, y + nextFloat * maxY, z + nextFloat), in that order. The reference is the
/// original's loop written out on a second manager with the same seed, for a sapling, stone, grass and wheat on the top layer.
#[test]
fn bone_meal_makes_fifteen_happy_villagers_over_the_block() {
    for id in [6u8, 1, 2, 59] {
        let mut w = plateau_topped(id);
        let mut pm = manager();
        pm.world_event(&mut w, &colors(), 2005, 8, 63, 8, 0);
        let villagers: Vec<&Particle> = pm.layers[0].iter().map(|b| &**b).filter(|p| matches!(p.kind, Kind::DepthSuspend)).collect();
        assert_eq!(villagers.len(), 15, "block {id}: the villagers");
        assert_eq!(pm.counts()[0], 15, "block {id}: all in the particles layer");

        let mut reference = manager();
        let mut w2 = plateau_topped(id);
        let max_y = crate::block_render_table::by_id(id as i32).map_or(1.0, |b| b.shape[4]);
        for _ in 0..15 {
            let vx = reference.wrnd.next_gaussian() * 0.02;
            let vy = reference.wrnd.next_gaussian() * 0.02;
            let vz = reference.wrnd.next_gaussian() * 0.02;
            let px = 8.0 + reference.wrnd.next_float() as f64;
            let py = 63.0 + reference.wrnd.next_float() as f64 * max_y;
            let pz = 8.0 + reference.wrnd.next_float() as f64;
            reference.try_add(&mut w2, "happyVillager", px, py, pz, vx, vy, vz);
        }
        let e: Vec<&Particle> = reference.layers[0].iter().map(|b| &**b).filter(|p| matches!(p.kind, Kind::DepthSuspend)).collect();
        for (i, (p, q)) in villagers.iter().zip(e.iter()).enumerate() {
            assert_eq!((p.x, p.y, p.z), (q.x, q.y, q.z), "block {id}: villager {i} place");
            assert_eq!((p.velocity_x, p.velocity_y, p.velocity_z), (q.velocity_x, q.velocity_y, q.velocity_z), "block {id}: villager {i} velocity");
            assert_eq!((p.red, p.green, p.blue), (1.0, 1.0, 1.0), "block {id}: villager {i} colour");
            assert!((8.0..9.0).contains(&p.x) && (8.0..9.0).contains(&p.z), "block {id}: villager {i} over the block");
            assert!((63.0..63.0 + max_y).contains(&p.y), "block {id}: villager {i} height {}", p.y);
        }
    }
    // the event of a cell with no block (`block == 0`) makes none
    let mut w = plateau_topped(0);
    let mut pm = manager();
    pm.world_event(&mut w, &colors(), 2005, 8, 63, 8, 0);
    assert_eq!(pm.counts(), [0, 0, 0, 0]);
}
