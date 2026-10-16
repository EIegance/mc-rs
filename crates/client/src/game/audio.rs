//! The game's side of the sound system (D177): what `Minecraft.runTick` / `GameRenderer` / `WorldRenderer.doEvent` do with it.
//! The world's audible events (`EntityEvent::Sound`, `WorldEvent`, `GlobalEvent`; the sandbox world is its own server) become
//! `ClientWorld.playSound` and `WorldRenderer.doEvent` calls on the engine of `sound.rs`.

use super::Game;
use crate::sound::{self, SoundEngine};
use crate::Ctx;
use mc_core::world::EntityEvent;
use mc_jvm::JavaRandom;

/// `MusicDiscItem` ids: `RECORD_13` is 2000 + 256 and so on.
const RECORDS: [&str; 12] = ["13", "cat", "blocks", "chirp", "far", "mall", "mellohi", "stal", "strad", "ward", "11", "wait"];

/// `WorldRenderer.doEvent` / `doGlobalEvent` (the sound part; the particles are not ported) and `ClientWorld.playSound` for
/// one event the world made. `rng` is `world.random` and `Math.random()` of the original, which only vary the pitch.
pub fn play_event(e: &mut SoundEngine, camera: (f64, f64, f64), ev: &EntityEvent, rng: &JavaRandom) {
    match *ev {
        EntityEvent::Sound { name, x, y, z, volume, pitch, .. } => e.client_play(camera, x, y, z, name, volume, pitch, false),
        EntityEvent::WorldEvent { event, x, y, z, data, .. } => {
            let (xd, yd, zd) = (x as f64, y as f64, z as f64);
            let c = (xd + 0.5, yd + 0.5, zd + 0.5);
            // `(var7.nextFloat() - var7.nextFloat()) * 0.2F + 1.0F`
            let spread = |rng: &JavaRandom| (rng.next_float() - rng.next_float()) * 0.2f32 + 1.0f32;
            let door = |rng: &JavaRandom| rng.next_float() * 0.1f32 + 0.9f32;
            let at = |e: &mut SoundEngine, p: (f64, f64, f64), name: &str, v: f32, pitch: f32| e.client_play(camera, p.0, p.1, p.2, name, v, pitch, false);
            match event {
                1000 => at(e, (xd, yd, zd), "random.click", 1.0, 1.0),
                1001 => at(e, (xd, yd, zd), "random.click", 1.0, 1.2),
                1002 => at(e, (xd, yd, zd), "random.bow", 1.0, 1.2),
                1003 => {
                    let open = (rng.next_float() as f64) < 0.5;
                    let p = door(rng);
                    at(e, c, if open { "random.door_open" } else { "random.door_close" }, 1.0, p);
                }
                1004 => {
                    let p = 2.6f32 + (rng.next_float() - rng.next_float()) * 0.8f32;
                    at(e, c, "random.fizz", 0.5, p)
                }
                1005 => {
                    let rec = data.checked_sub(2256).and_then(|i| RECORDS.get(i as usize).copied());
                    // `playRecordMusic(record)`: the overlay text, then the engine's `playRecord`
                    if let Some(r) = rec {
                        e.overlay = Some(format!("Now playing: C418 - {r}"));
                    }
                    e.play_record(rec, x as f32, y as f32, z as f32);
                }
                1007 => at(e, c, "mob.ghast.charge", 10.0, spread(rng)),
                1008 => at(e, c, "mob.ghast.fireball", 10.0, spread(rng)),
                1009 => at(e, c, "mob.ghast.fireball", 2.0, spread(rng)),
                1010 => at(e, c, "mob.zombie.wood", 2.0, spread(rng)),
                1011 => at(e, c, "mob.zombie.metal", 2.0, spread(rng)),
                1012 => at(e, c, "mob.zombie.woodbreak", 2.0, spread(rng)),
                1014 => at(e, c, "mob.wither.shoot", 2.0, spread(rng)),
                1015 => at(e, c, "mob.bat.takeoff", 0.05, spread(rng)),
                1016 => at(e, c, "mob.zombie.infect", 2.0, spread(rng)),
                1017 => at(e, c, "mob.zombie.unfect", 2.0, spread(rng)),
                1020 => at(e, c, "random.anvil_break", 1.0, door(rng)),
                1021 => at(e, c, "random.anvil_use", 1.0, door(rng)),
                1022 => at(e, c, "random.anvil_land", 0.3, door(rng)),
                2001 => block_break(e, data & 4095, x, y, z),
                2002 => at(e, c, "random.glass", 1.0, door(rng)),
                _ => {}
            }
        }
        EntityEvent::GlobalEvent { event, x, y, z, .. } if event == 1013 || event == 1018 => {
            // the sound comes from 2 blocks away from the camera, towards the event
            let (dx, dy, dz) = (x as f64 - camera.0, y as f64 - camera.1, z as f64 - camera.2);
            let d = (dx * dx + dy * dy + dz * dz).sqrt();
            let mut p = camera;
            if d > 0.0 {
                p = (p.0 + dx / d * 2.0, p.1 + dy / d * 2.0, p.2 + dz / d * 2.0);
            }
            let (name, v) = if event == 1013 { ("mob.wither.spawn", 1.0) } else { ("mob.enderdragon.end", 5.0) };
            e.client_play(camera, p.0, p.1, p.2, name, v, 1.0, false);
        }
        _ => {}
    }
}

/// The world logs its events for the particles while the client ticks it (`log_changes`), and then they do not reach `heard`:
/// the sounds, world events and global events among them are copied there (the queue keeps them for the particles).
///
/// The sandbox world is the server's and the client's copy of its entities in one, so what only the client's copy of an entity
/// plays is made here too (`rng` is that copy's Random): a zombie's cure starting (status 16: `ZombieEntity.doEvent`) and the
/// ender dragon's wings (`mobTick` with `world.isMultiplayer`).
pub fn hear_logged(w: &mut mc_core::world::World, rng: &JavaRandom) {
    if !w.log_sounds {
        return;
    }
    let mut extra = Vec::new();
    for ev in &w.entity_events {
        match *ev {
            EntityEvent::Sound { .. } | EntityEvent::WorldEvent { .. } | EntityEvent::GlobalEvent { .. } => w.heard.push(*ev),
            EntityEvent::Status { entity, status: 16 } => {
                let zombie = w.entity_map.values().find_map(|e| match e {
                    mc_core::entity::Entity::PathMob(c) if c.kind == mc_core::entity::MobKind::Zombie && c.base.network_id == entity => Some((c.base.x, c.base.y, c.base.z)),
                    _ => None,
                });
                if let Some((x, y, z)) = zombie {
                    // `playSound(x + 0.5, y + 0.5, z + 0.5, "mob.zombie.remedy", 1.0F + nextFloat(), nextFloat() * 0.7F + 0.3F, false)`
                    let volume = 1.0f32 + rng.next_float();
                    let pitch = rng.next_float() * 0.7f32 + 0.3f32;
                    extra.push(EntityEvent::Sound { name: "mob.zombie.remedy", x: x + 0.5, y: y + 0.5, z: z + 0.5, volume, pitch, except: None });
                }
            }
            _ => {}
        }
    }
    for e in w.entity_map.values() {
        if let mc_core::entity::Entity::PathMob(c) = e {
            if let Some(d) = c.living.dragon.as_ref() {
                if wing_downbeat(d.last_wing_position, d.wing_position) {
                    let pitch = 0.8f32 + rng.next_float() * 0.3f32;
                    extra.push(EntityEvent::Sound { name: "mob.enderdragon.wings", x: c.base.x, y: c.base.y, z: c.base.z, volume: 5.0, pitch, except: None });
                }
            }
        }
    }
    w.heard.extend(extra);
}

/// `EnderDragonEntity.mobTick` (the client's copy): `cos(wingPosition * PI * 2) >= -0.3` after `cos(lastWingPosition * PI * 2) <= -0.3`.
fn wing_downbeat(last_wing_position: f32, wing_position: f32) -> bool {
    let wing = mc_core::math_helper::cos(wing_position * std::f32::consts::PI * 2.0f32);
    let last = mc_core::math_helper::cos(last_wing_position * std::f32::consts::PI * 2.0f32);
    last <= -0.3f32 && wing >= -0.3f32
}

/// The rockets of the world before its tick: network id, place and what their explosions will be (the entity is gone when the tick's
/// status 17 comes out).
pub type Rockets = Vec<(i32, (f64, f64, f64), Vec<(i8, bool)>)>;

pub fn rockets_of(w: &mc_core::world::World) -> Rockets {
    w.entity_map
        .values()
        .filter_map(|e| match e {
            mc_core::entity::Entity::Firework(f) => {
                let fireworks = f.item.as_ref().and_then(|i| i.nbt.as_ref()).and_then(|n| n.get_compound("Fireworks"));
                Some((f.base.network_id, (f.base.x, f.base.y, f.base.z), crate::particles::fireworks::explosions_of(fireworks)))
            }
            _ => None,
        })
        .collect()
}

/// `FireworksEntity.doEvent(17)` on the client's copy: the rocket's status makes a starter (`addFireworksParticle`) at the rocket.
pub fn firework_starters(w: &mc_core::world::World, rockets: &Rockets, particles: &mut crate::particles::ParticleManager) {
    for ev in &w.entity_events {
        if let EntityEvent::Status { entity, status: 17 } = *ev {
            if let Some((_, pos, explosions)) = rockets.iter().find(|r| r.0 == entity) {
                particles.add_firework_starter(*pos, explosions);
            }
        }
    }
}

/// World event 2001: `soundEngine.play(break sound, x + 0.5F, ..., (volume + 1) / 2, pitch * 0.8)` (no distance check).
pub fn block_break(e: &mut SoundEngine, id: i32, x: i32, y: i32, z: i32) {
    if id > 0 {
        if let Some(b) = mc_core::block::by_id(id) {
            let s = &b.sounds;
            e.play(s.break_sound, x as f32 + 0.5f32, y as f32 + 0.5f32, z as f32 + 0.5f32, (s.volume + 1.0f32) / 2.0f32, s.pitch * 0.8f32);
        }
    }
}

/// `ClientPlayerInteractionManager.tickBlockMining`: the step sound of the block every fourth mining tick.
pub fn mining_hit(e: &mut SoundEngine, id: i32, x: i32, y: i32, z: i32) {
    if let Some(b) = mc_core::block::by_id(id) {
        let s = &b.sounds;
        e.play(s.step_sound, x as f32 + 0.5f32, y as f32 + 0.5f32, z as f32 + 0.5f32, (s.volume + 1.0f32) / 8.0f32, s.pitch * 0.5f32);
    }
}

impl Game {
    /// One tick of the sound system: the world's audible events of the last tick, the delayed sounds, the music timer, the
    /// sliders of the options.
    pub(super) fn audio_tick(&mut self, ctx: &Ctx, paused: bool) {
        if sound::with(|_| ()).is_none() {
            self.particles.sounds.clear();
            return;
        }
        sound::set_volumes(ctx.options.sound, ctx.options.music);
        let camera = self.pos;
        let in_world = self.world.is_some();
        let events: Vec<EntityEvent> = match self.world.as_mut() {
            Some(w) => {
                w.log_sounds = true;
                std::mem::take(&mut w.heard)
            }
            None => Vec::new(),
        };
        // the body sends its step, hurt and fall sounds (`PlayerEntity.playSound`; the engine plays them for the one player)
        if let Some(b) = self.body.as_mut() {
            b.living.sends_sounds = true;
        }
        let rng = &self.drop_random;
        let client_sounds = std::mem::take(&mut self.particles.sounds);
        let (carts, player_key, player_pos) = self.cart_views();
        sound::with(|e| {
            e.advance_tick();
            // `SoundEngine.pause()` while the game menu is up: the looping sources hold still
            e.pause_loops(paused);
            for ev in &events {
                play_event(e, camera, ev, rng);
            }
            // the random displays (fire, water, lava, the portal) and the rain: `ClientWorld.playSound(..., false)`
            for s in &client_sounds {
                e.client_play(camera, s.x, s.y, s.z, s.name, s.volume, s.pitch, s.far);
            }
            if !paused {
                e.tick_delayed();
                if in_world {
                    e.tick_music();
                    // `MinecartEntity.tick`: the client's minecarts roll
                    e.tick_carts(&carts, player_key, player_pos);
                }
            }
        });
        self.take_record_overlay();
    }

    /// The minecarts the client has (the sandbox world's, or the server game's entities) as `MinecartSoundInstance` reads them, and the
    /// player's network id and place.
    fn cart_views(&self) -> (Vec<sound::CartView>, i32, [f32; 3]) {
        use mc_core::entity::Entity;
        let (player_key, player_pos, vehicle) = match self.body.as_ref() {
            Some(b) => (b.base.network_id, [b.base.x as f32, b.base.y as f32, b.base.z as f32], b.base.vehicle),
            None => (0, [0.0; 3], None),
        };
        let mut out = Vec::new();
        let view = |key: i32, m: &mc_core::entity::MinecartEntity, riding: bool, player_key: i32| sound::CartView {
            key,
            pos: [m.base.x as f32, m.base.y as f32, m.base.z as f32],
            velocity: (m.base.velocity_x, m.base.velocity_z),
            removed: m.base.removed,
            riding,
            player_key,
            player_pos,
        };
        if let Some(r) = self.remote.as_ref() {
            for (id, e) in r.net.entities.map.iter() {
                if let Entity::Minecart(m) = &e.entity {
                    out.push(view(*id, m, r.vehicle == Some(*id), r.info.entity_id));
                }
            }
            return (out, r.info.entity_id, player_pos);
        }
        if let Some(w) = self.world.as_ref() {
            for e in w.entity_map.values() {
                if let Entity::Minecart(m) = e {
                    out.push(view(m.base.network_id, m, vehicle == Some(m.base.id), player_key));
                }
            }
        }
        (out, player_key, player_pos)
    }

    /// The jukebox's "Now playing" text the engine was handed by a world event: `GameGui.setRecordPlayingOverlay`.
    pub(super) fn take_record_overlay(&mut self) {
        if let Some(text) = sound::with(|e| e.overlay.take()).flatten() {
            self.player.borrow_mut().set_overlay_message(&text, true);
        }
    }

    /// `GameRenderer.tickRain` on the client's world (`world.getRain(1.0F)`): the splashes and the rain's sound.
    pub(super) fn tick_rain(&mut self, ctx: &Ctx) {
        let Some(w) = self.world.as_mut() else { return };
        let rain = w.weather.prev_rain + (w.weather.rain - w.weather.prev_rain) * 1.0f32;
        self.particles.settings.camera = self.pos;
        self.particles.tick_rain(w, self.pos, rain, ctx.options.fancy_graphics, self.render_ticks);
    }

    /// `soundEngine.update(player, partialTick)` once per frame.
    pub fn audio_frame(&self, partial: f32) {
        let t = partial as f64;
        let pos = (
            self.prev.0 + (self.pos.0 - self.prev.0) * t,
            self.prev.1 + (self.pos.1 - self.prev.1) * t,
            self.prev.2 + (self.pos.2 - self.prev.2) * t,
        );
        let yaw = self.last_yaw + (self.yaw - self.last_yaw) * partial;
        let pitch = self.last_pitch + (self.pitch - self.last_pitch) * partial;
        sound::with(|e| e.update(pos, yaw, pitch));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::NullOutput;

    fn engine() -> SoundEngine {
        let d = tempfile::tempdir().unwrap().keep();
        for f in ["sound/random/door_open.ogg", "sound/random/door_close.ogg", "sound/dig/stone1.ogg", "sound/step/stone1.ogg", "sound/random/click.ogg", "records/cat.ogg", "sound/random/pop.ogg", "sound/random/fizz.ogg"] {
            let p = d.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"x").unwrap();
        }
        SoundEngine::scan(&d, Box::new(NullOutput::default()), 1)
    }

    #[test]
    fn world_events_become_their_sounds() {
        let mut e = engine();
        let rng = JavaRandom::new(5);
        let cam = (0.0, 0.0, 0.0);
        play_event(&mut e, cam, &EntityEvent::WorldEvent { event: 1000, x: 1, y: 2, z: 3, data: 0, except: None }, &rng);
        play_event(&mut e, cam, &EntityEvent::WorldEvent { event: 1003, x: 1, y: 2, z: 3, data: 0, except: None }, &rng);
        play_event(&mut e, cam, &EntityEvent::WorldEvent { event: 2001, x: 1, y: 2, z: 3, data: 1, except: None }, &rng);
        play_event(&mut e, cam, &EntityEvent::WorldEvent { event: 1005, x: 1, y: 2, z: 3, data: 2257, except: None }, &rng);
        play_event(&mut e, cam, &EntityEvent::Sound { name: "random.pop", x: 2.0, y: 0.0, z: 0.0, volume: 0.2, pitch: 1.5, except: Some(3) }, &rng);
        let names: Vec<_> = e.log.iter().map(|p| (p.name.as_str(), p.volume)).collect();
        assert_eq!(names[0], ("random.click", 1.0));
        assert!(names[1].0 == "random.door_open" || names[1].0 == "random.door_close");
        // stone: volume 1, so (1 + 1) / 2 = 1 at pitch 1 * 0.8
        assert_eq!(names[2], ("dig.stone", 1.0));
        assert_eq!(e.log[2].pitch, 0.8);
        assert_eq!(e.log[2].pos, Some([1.5, 2.5, 3.5]));
        assert_eq!(names[3].0, "cat");
        assert_eq!(names[4], ("random.pop", 0.2));
    }

    #[test]
    fn a_fire_put_out_is_the_fizz_of_world_event_1004() {
        // WorldRenderer.doEvent 1004: playSound(x + 0.5F, y + 0.5F, z + 0.5F, "random.fizz", 0.5F, 2.6F + (r - r) * 0.8F); the
        // pitch is clamped to paulscode's [0.5, 2.0] (Source.setPitch), so every fizz is at 2.0
        let mut e = engine();
        let rng = JavaRandom::new(9);
        let expect = JavaRandom::new(9);
        let raw = 2.6f32 + (expect.next_float() - expect.next_float()) * 0.8f32;
        play_event(&mut e, (0.0, 0.0, 0.0), &EntityEvent::WorldEvent { event: 1004, x: 1, y: 2, z: 3, data: 0, except: None }, &rng);
        let p = e.log.last().expect("the fizz");
        assert_eq!((p.name.as_str(), p.volume), ("random.fizz", 0.5));
        assert_eq!(p.pitch, raw.clamp(0.5, 2.0));
        assert_eq!(p.pitch, 2.0, "2.6 +- 0.8 is above paulscode's ceiling");
        assert_eq!(p.pos, Some([1.5, 2.5, 3.5]));
    }

    #[test]
    fn mining_hits_are_an_eighth_loud_at_half_pitch() {
        let mut e = engine();
        mining_hit(&mut e, 1, 4, 5, 6);
        let p = e.log.last().unwrap();
        assert_eq!((p.name.as_str(), p.volume, p.pitch), ("step.stone", 0.25, 0.5));
    }

    #[test]
    fn the_dragons_wings_beat_once_a_cycle_when_the_cosine_climbs_through_minus_03() {
        // cos(0.5 * 2 pi) = -1 (the wings down), cos(0.6 * 2 pi) = -0.81, cos(0.7 * 2 pi) = -0.31, cos(0.72 * 2 pi) = -0.21
        assert!(!wing_downbeat(0.6, 0.65));
        assert!(wing_downbeat(0.6, 0.72));
        assert!(!wing_downbeat(0.72, 0.8), "already above the line");
        assert!(!wing_downbeat(0.0, 0.1), "going down through it is no beat");
        let beats = (0..1000).filter(|i| wing_downbeat(*i as f32 * 0.01, (*i + 1) as f32 * 0.01)).count();
        assert_eq!(beats, 10, "once a cycle of 1.0");
    }

    #[test]
    fn far_sounds_are_not_played() {
        let mut e = engine();
        let rng = JavaRandom::new(5);
        play_event(&mut e, (100.0, 0.0, 0.0), &EntityEvent::Sound { name: "random.pop", x: 0.0, y: 0.0, z: 0.0, volume: 1.0, pitch: 1.0, except: None }, &rng);
        assert!(e.log.is_empty());
    }

    /// A stone plateau (y 0..=63) over 3 x 3 chunks, a survival body on it.
    fn plateau_body() -> (mc_core::world::World, Box<mc_core::entity::PlayerEntity>) {
        let mut w = mc_core::world::World::new(true);
        let mut blocks = vec![0u8; 16 * 16 * 128];
        for bx in 0..16 {
            for bz in 0..16 {
                for y in 0..64 {
                    blocks[bx << 11 | bz << 7 | y] = 1;
                }
            }
        }
        for cx in -1..=1 {
            for cz in -1..=1 {
                w.insert_chunk(mc_core::chunk::Chunk::from_blocks(&blocks, cx, cz, true));
            }
        }
        w.spawn_point = (8, 63, 8);
        let mut b = crate::survival::make_body(&mut w, "t", (8, 63, 8), false);
        crate::survival::place(&mut b, 8.5, 64.0, 8.5, 0.0, 0.0);
        w.log_sounds = true;
        (w, b)
    }

    fn heard_names(w: &mut mc_core::world::World) -> Vec<(&'static str, f32, f32)> {
        std::mem::take(&mut w.heard)
            .into_iter()
            .filter_map(|e| match e {
                EntityEvent::Sound { name, volume, pitch, .. } => Some((name, volume, pitch)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_logged_sounds_reach_the_engine_and_stay_for_the_particles() {
        let mut w = mc_core::world::World::new(true);
        w.log_sounds = true;
        w.log_changes = true;
        w.entity_notify(EntityEvent::Sound { name: "dig.stone", x: 1.0, y: 2.0, z: 3.0, volume: 1.0, pitch: 0.8, except: None });
        w.entity_notify(EntityEvent::WorldEvent { event: 1003, x: 1, y: 2, z: 3, data: 0, except: Some(4) });
        w.entity_notify(EntityEvent::Status { entity: 1, status: 2 });
        assert!(w.heard.is_empty(), "while the world logs its changes nothing reaches `heard` by itself");
        hear_logged(&mut w, &JavaRandom::new(1));
        assert_eq!(w.heard.len(), 2, "the sound and the world event, not the status");
        assert_eq!(w.entity_events.len(), 3, "the particles still find all of them");
        // (a world that does not log sounds hears nothing)
        let mut off = mc_core::world::World::new(true);
        off.log_changes = true;
        off.entity_notify(EntityEvent::Sound { name: "dig.stone", x: 1.0, y: 2.0, z: 3.0, volume: 1.0, pitch: 0.8, except: None });
        hear_logged(&mut off, &JavaRandom::new(1));
        assert!(off.heard.is_empty());
    }

    #[test]
    fn a_landing_makes_the_fall_sound_by_its_height_and_the_blocks_step_sound() {
        // `LivingEntity.takeFallDamage`: ceil(distance - 3) > 4 is the big fall; then the block's step sound at 0.5 volume, 0.75 pitch
        for (blocks_fallen, expected) in [(2.5f64, None), (6.9, Some("damage.fallsmall")), (7.5, Some("damage.fallbig"))] {
            let (mut w, mut b) = plateau_body();
            w.player_client_check_fall(&mut b, -blocks_fallen, false);
            assert!(heard_names(&mut w).is_empty());
            w.player_client_check_fall(&mut b, 0.0, true);
            let sounds = heard_names(&mut w);
            match expected {
                None => assert!(sounds.is_empty(), "a fall under 3 blocks is silent: {sounds:?}"),
                Some(name) => assert_eq!(sounds, vec![(name, 1.0, 1.0), ("step.stone", 0.5, 0.75)]),
            }
            assert_eq!(b.base.fall_distance, 0.0);
        }
        // a player that may fly takes no fall
        let (mut w, mut b) = plateau_body();
        b.abilities.allow_flying = true;
        w.player_client_check_fall(&mut b, -9.0, false);
        w.player_client_check_fall(&mut b, 0.0, true);
        assert!(heard_names(&mut w).is_empty());
    }

    #[test]
    fn an_item_in_use_bites_every_fourth_tick_from_25_and_never_finishes_on_the_client() {
        let (mut w, mut b) = plateau_body();
        b.inventory.items[0] = Some(mc_core::item::ItemStack::new(322, 2, 0));
        b.selected_slot = 0;
        let mut timer = 32;
        let mut eats = Vec::new();
        for tick in 0..40 {
            assert!(w.player_client_use_tick(&mut b, 0, &mut timer));
            for s in heard_names(&mut w) {
                assert_eq!(s.0, "random.eat");
                assert!(s.1 == 0.5 || s.1 == 1.0, "0.5 + 0.5 * nextInt(2)");
                assert!((0.8..1.2).contains(&s.2));
                eats.push(tick);
            }
        }
        // timers 24, 20, ... 0, -4 (the timer runs on below zero until the server's status 9 ends it)
        assert_eq!(eats, vec![8, 12, 16, 20, 24, 28, 32, 36]);
        assert_eq!(b.inventory.items[0].as_ref().map(|s| s.size), Some(2), "the server eats it, not the client");
        // the last bites of the status: sixteen crumbs, one sound
        w.player_client_finish_using(&mut b, 0);
        assert_eq!(heard_names(&mut w).iter().map(|s| s.0).collect::<Vec<_>>(), vec!["random.eat"]);
        // another slot selected: the use is over
        b.selected_slot = 1;
        assert!(!w.player_client_use_tick(&mut b, 0, &mut timer));
    }

    #[test]
    fn a_drink_makes_its_sound_on_every_bite_tick_and_the_hurt_sound_is_damage_hit() {
        let (mut w, mut b) = plateau_body();
        b.inventory.items[0] = Some(mc_core::item::ItemStack::new(335, 1, 0));
        b.selected_slot = 0;
        let mut timer = 24;
        for _ in 0..5 {
            w.player_client_use_tick(&mut b, 0, &mut timer);
        }
        let sounds = heard_names(&mut w);
        assert_eq!(sounds.len(), 2, "timers 24 and 20");
        for s in sounds {
            assert_eq!((s.0, s.1), ("random.drink", 0.5));
            assert!((0.9..1.0).contains(&s.2));
        }
        w.player_client_hurt_sound(&mut b);
        let hurt = heard_names(&mut w);
        assert_eq!((hurt[0].0, hurt[0].1), ("damage.hit", 1.0));
        assert!((0.8..1.2).contains(&hurt[0].2));
    }
}
