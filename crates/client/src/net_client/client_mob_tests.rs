//! The client's own tick of the mobs a server game shows (D237 follow-ups): what `EndermanEntity`, `SnowGolemEntity`,
//! `HorseBaseEntity` and `SpiderEntity` do on a vanilla client between the server's packets, from synced data to state, particles and
//! sounds. The draws are checked against an independent replay of the original's order on a copy of the entity's own `Random`.

use super::entities::Entities;
use mc_core::entity::{Entity, PathMob};
use mc_core::world::World;
use mc_jvm::JavaRandom;
use mc_net::packets::{SyncedEntry, SyncedValue};

fn world() -> World {
    let mut w = World::new(true);
    for cx in 0..4 {
        for cz in 0..4 {
            w.insert_chunk(mc_core::chunk::Chunk::empty(cx, cz));
        }
    }
    w
}

/// A stone floor at y = 3 (the feet stand on y = 4), and the biome of every column (12: ice plains, 2: desert).
fn floor(w: &mut World, biome: u8) {
    for x in 0..40 {
        for z in 0..40 {
            w.set_block_with_metadata(x, 3, z, 1, 0, 0);
        }
    }
    for cx in 0..4 {
        for cz in 0..4 {
            w.chunk_mut(cx, cz).expect("a chunk").biomes.iter_mut().for_each(|b| *b = biome);
        }
    }
}

/// A data packet's entries: a byte (type 0) or an int (type 2) each.
fn data(entries: &[(i32, SyncedValue)]) -> Option<Vec<Option<SyncedEntry>>> {
    Some(
        entries
            .iter()
            .map(|(id, v)| Some(SyncedEntry { type_: if matches!(v, SyncedValue::Int(_)) { 2 } else { 0 }, id: *id, value: Some(v.clone()), dirty: true }))
            .collect(),
    )
}

fn mob(e: &Entities, id: i32) -> &PathMob {
    let Entity::PathMob(m) = &e.map[&id].entity else { panic!("a mob") };
    m
}

/// A replica of a mob's Random and of its ambient-sound timer, advanced by the draws the original makes in a tick.
struct Replay {
    rng: JavaRandom,
    delay: i32,
    interval: i32,
}

impl Replay {
    fn of(e: &Entities, id: i32) -> Self {
        let m = mob(e, id);
        Self { rng: m.living.random.clone(), delay: m.mob.ambient_sound_delay, interval: m.living.ambient_interval }
    }

    /// `MobEntity.baseTick`: `nextInt(1000) < ambientSoundDelay++`, then (the sound) the two floats of the pitch and the delay `-interval`.
    fn ambient(&mut self) {
        let before = self.delay;
        self.delay += 1;
        if self.rng.next_int_bounded(1000) < before {
            self.delay = -self.interval;
            self.rng.next_float();
            self.rng.next_float();
        }
    }
}

/// The two `portal` particles of `EndermanEntity.mobTick` (six doubles each) on a replica, round the place `pos`.
fn replay_portal_pair(rep: &JavaRandom, pos: (f64, f64, f64), width: f64, height: f64) -> Vec<((f64, f64, f64), (f64, f64, f64))> {
    (0..2)
        .map(|_| {
            let x = pos.0 + (rep.next_double() - 0.5) * width;
            let y = pos.1 + rep.next_double() * height - 0.25;
            let z = pos.2 + (rep.next_double() - 0.5) * width;
            let vx = (rep.next_double() - 0.5) * 2.0;
            let vy = -rep.next_double();
            let vz = (rep.next_double() - 0.5) * 2.0;
            ((x, y, z), (vx, vy, vz))
        })
        .collect()
}

/// Pins the entity's own Random, so a run is the same every time.
fn seed(e: &mut Entities, id: i32, seed: i64) {
    let Entity::PathMob(m) = &mut e.map.get_mut(&id).expect("the mob").entity else { panic!("a mob") };
    m.living.random.set_seed(seed);
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

const ENDERMAN: i32 = 58;
const SPIDER: i32 = 52;
const SNOW_GOLEM: i32 = 97;
const HORSE: i32 = 100;

/// A calm enderman on a client: no `walkTarget`, no sun, no carrying - but the two portal particles every tick, drawn from its own Random
/// after the ambient-sound draw of `MobEntity.baseTick`, and (angry or not) nothing else.
#[test]
fn a_dry_enderman_draws_two_portal_particles_a_tick_in_the_originals_order() {
    let mut w = world();
    floor(&mut w, 12);
    let mut e = Entities::new();
    assert!(e.add_mob(5, ENDERMAN, (8 * 32, 4 * 32, 8 * 32), 0, 0, 0, &None));
    seed(&mut e, 5, 11);
    // one replica for the whole run: a draw too many or too few anywhere in a tick shows in the next
    let mut rp = Replay::of(&e, 5);
    for tick in 0..60 {
        if tick == 30 {
            // a data packet rebuilds the entity: the Random and the ambient timer go on
            e.data(5, &data(&[(0, SyncedValue::Byte(0))]));
        }
        let (pos, width, height) = {
            let m = mob(&e, 5);
            ((m.base.x, m.base.y, m.base.z), m.base.width as f64, m.base.height as f64)
        };
        let ps = e.tick(&mut w);
        rp.ambient();
        let want = replay_portal_pair(&rp.rng, pos, width, height);
        assert_eq!(mob(&e, 5).mob.ambient_sound_delay, rp.delay, "tick {tick}");
        let got: Vec<_> = ps.iter().filter(|p| p.name == "portal").collect();
        assert_eq!(got.len(), 2, "two a tick");
        for (g, (p, v)) in got.iter().zip(want) {
            assert_eq!((g.pos, g.vel), (p, v));
        }
    }
}

/// A burning enderman: `isOnFire()` is the synced flag, and `EndermanEntity.mobTick` teleports it on a client as well (not guarded by
/// `isMultiplayer`): the 64 tries of a random spot, and on a success the trail of 128 portal particles from the old place to the new
/// one and the portal sound at both ends, every draw in the original's order.
#[test]
fn a_burning_enderman_teleports_on_the_client_with_its_trail_and_both_sounds() {
    let mut w = world();
    floor(&mut w, 12);
    let mut e = Entities::new();
    assert!(e.add_mob(5, ENDERMAN, (8 * 32, 4 * 32, 8 * 32), 0, 0, 0, &None));
    seed(&mut e, 5, 12);
    e.data(5, &data(&[(0, SyncedValue::Byte(1))]));
    let mut teleported = false;
    for _ in 0..400 {
        let (pos, width, height, eye) = {
            let m = mob(&e, 5);
            ((m.base.x, m.base.y, m.base.z), m.base.width as f64, m.base.height as f64, m.base.eye_height as f64)
        };
        let mut rp = Replay::of(&e, 5);
        e.sounds.clear();
        let ps = e.tick(&mut w);
        rp.ambient();
        let rep = &rp.rng;
        let pair = replay_portal_pair(rep, pos, width, height);
        let portal: Vec<_> = ps.iter().filter(|p| p.name == "portal").collect();
        for (g, (p, v)) in portal.iter().zip(&pair) {
            assert_eq!((g.pos, g.vel), (*p, *v));
        }
        // teleport(): x, y (nextInt(64) - 32), z
        let tx = pos.0 + (rep.next_double() - 0.5) * 64.0;
        let ty = pos.1 + (rep.next_int_bounded(64) - 32) as f64;
        let tz = pos.2 + (rep.next_double() - 0.5) * 64.0;
        if portal.len() == 2 {
            assert!(!e.sounds.iter().any(|s| s.name == "mob.endermen.portal"), "a failed try is silent");
            continue;
        }
        assert_eq!(portal.len(), 130, "the pair, then the trail");
        let m = mob(&e, 5);
        let (x1, y1, z1) = (m.base.x, m.base.y, m.base.z);
        assert!(near(x1, tx) && near(z1, tz), "the spot of the draws: {x1} {z1} against {tx} {tz} (y {ty} sunk to {y1})");
        assert!(y1 <= ty, "it sinks to the ground, never up");
        for (i, g) in portal[2..].iter().enumerate() {
            let t = i as f64 / (128.0 - 1.0);
            let vx = (rep.next_float() - 0.5f32) * 0.2f32;
            let vy = (rep.next_float() - 0.5f32) * 0.2f32;
            let vz = (rep.next_float() - 0.5f32) * 0.2f32;
            let px = pos.0 + (x1 - pos.0) * t + (rep.next_double() - 0.5) * width * 2.0;
            let py = pos.1 + (y1 - pos.1) * t + rep.next_double() * height;
            let pz = pos.2 + (z1 - pos.2) * t + (rep.next_double() - 0.5) * width * 2.0;
            assert!(near(g.pos.0, px) && near(g.pos.1, py) && near(g.pos.2, pz), "trail {i}: {:?} against {:?}", g.pos, (px, py, pz));
            assert_eq!(g.vel, (vx as f64, vy as f64, vz as f64), "trail {i}");
        }
        let sounds: Vec<_> = e.sounds.iter().filter(|s| s.name == "mob.endermen.portal").collect();
        assert_eq!(sounds.len(), 2, "world.playSound at the old place, the entity's own at the new");
        assert_eq!(sounds[0].pos, pos);
        assert!(near(sounds[1].pos.0, x1) && near(sounds[1].pos.2, z1) && near(sounds[1].pos.1, y1 - eye), "{:?}", sounds[1].pos);
        assert_eq!((sounds[0].volume, sounds[0].pitch, sounds[1].volume, sounds[1].pitch), (1.0, 1.0, 1.0, 1.0));
        teleported = true;
        break;
    }
    assert!(teleported, "one of 400 tries found a spot");
}

/// The angry flag (synced data 18) is the client's `DataWatcher` entry: `if isAngry() && !attackedByPlayer && nextInt(100) == 0
/// setAngry(false)` calms it on this side alone (a client never has `attackedByPlayer`), and a later data packet that does not carry
/// entry 18 keeps it calm.
#[test]
fn an_angry_enderman_calms_down_by_itself_on_the_client() {
    let mut w = world();
    floor(&mut w, 12);
    let mut e = Entities::new();
    assert!(e.add_mob(5, ENDERMAN, (8 * 32, 4 * 32, 8 * 32), 0, 0, 0, &None));
    seed(&mut e, 5, 13);
    e.data(5, &data(&[(18, SyncedValue::Byte(1))]));
    assert!(mob(&e, 5).living.ender_angry);
    let mut rp = Replay::of(&e, 5);
    let mut calmed = false;
    for _ in 0..3000 {
        let (pos, width, height) = {
            let m = mob(&e, 5);
            ((m.base.x, m.base.y, m.base.z), m.base.width as f64, m.base.height as f64)
        };
        e.tick(&mut w);
        rp.ambient();
        replay_portal_pair(&rp.rng, pos, width, height);
        let roll = rp.rng.next_int_bounded(100) == 0;
        assert_eq!(mob(&e, 5).mob.ambient_sound_delay, rp.delay);
        assert_eq!(mob(&e, 5).living.ender_angry, !roll, "calm exactly when the 1 in 100 roll hits");
        if roll {
            calmed = true;
            break;
        }
    }
    assert!(calmed);
    assert!(matches!(e.map[&5].data.get(&18), Some(SyncedValue::Byte(0))));
    // another entry arrives (the flags): the rebuild reads entry 18 as the client left it
    e.data(5, &data(&[(0, SyncedValue::Byte(0))]));
    assert!(!mob(&e, 5).living.ender_angry);
}

/// The block an enderman carries is synced data 16 (id) and 17 (metadata): `EndermanRenderer` draws `renderBlockAsItem(block, meta)`.
#[test]
fn an_enderman_shows_the_block_and_metadata_of_its_synced_data() {
    let mut w = world();
    floor(&mut w, 12);
    let mut e = Entities::new();
    assert!(e.add_mob(5, ENDERMAN, (8 * 32, 4 * 32, 8 * 32), 0, 0, 0, &data(&[(16, SyncedValue::Byte(86)), (17, SyncedValue::Byte(3))])));
    e.tick(&mut w);
    let m = mob(&e, 5);
    assert_eq!((m.ender.carried_block, m.ender.carried_meta), (86, 3));
    e.data(5, &data(&[(16, SyncedValue::Byte(0))]));
    e.tick(&mut w);
    assert_eq!(mob(&e, 5).ender.carried_block, 0);
}

/// `SnowGolemEntity.mobTick`: the trail is an unguarded `world.setBlock`, so the client lays a snow layer (78) on each of the four cells
/// round its feet in a cold biome - and none in a hot one.
#[test]
fn a_snow_golem_lays_its_own_trail_on_the_client_world_in_a_cold_biome_only() {
    // (biome, the golem's x and z in 1/32 blocks, the cells that get a layer)
    let cases: [(u8, i32, Vec<(i32, i32)>); 3] = [
        (12, 8 * 32, vec![(7, 7), (7, 8), (8, 7), (8, 8)]),
        (2, 8 * 32, vec![]),
        // 8.5 +- 0.25 is the one cell 8 in both directions
        (12, 8 * 32 + 16, vec![(8, 8)]),
    ];
    for (biome, at, cells) in cases {
        let mut w = world();
        floor(&mut w, biome);
        let mut e = Entities::new();
        assert!(e.add_mob(5, SNOW_GOLEM, (at, 4 * 32, at), 0, 0, 0, &None));
        e.tick(&mut w);
        let mut laid = Vec::new();
        for x in 6..11 {
            for z in 6..11 {
                if w.get_block(x, 4, z) == 78 {
                    laid.push((x, z));
                }
            }
        }
        assert_eq!(laid, cells, "biome {biome} at {at}");
    }
}

fn flags(v: i32) -> Option<Vec<Option<SyncedEntry>>> {
    data(&[(16, SyncedValue::Int(v))])
}

fn horse_state(e: &Entities, id: i32) -> &mc_core::entity::HorseState {
    mob(e, id).living.horse.as_ref().expect("a horse")
}

/// `HorseBaseEntity.tick`: the three progresses follow the synced flags (32 the head to the grass, 64 rearing, 128 the mouth) with the
/// original's float formulas; rearing puts the head up at once; a data packet in between keeps them.
#[test]
fn a_horse_steps_its_grass_rearing_and_mouth_progresses_from_the_synced_flags() {
    let mut w = world();
    floor(&mut w, 12);
    let mut e = Entities::new();
    assert!(e.add_mob(5, HORSE, (8 * 32, 4 * 32, 8 * 32), 0, 0, 0, &flags(2 | 32 | 128)));
    let up = |v: f32, k: f32| {
        let mut v = v;
        v += (1.0f32 - v) * k + 0.05f32;
        v.min(1.0)
    };
    let down = |v: f32, k: f32| {
        let mut v = v;
        v += (0.0f32 - v) * k - 0.05f32;
        v.max(0.0)
    };
    let (mut grass, mut mouth) = (0.0f32, 0.0f32);
    for _ in 0..4 {
        let (last_grass, last_mouth) = (grass, mouth);
        e.tick(&mut w);
        grass = up(grass, 0.4);
        mouth = up(mouth, 0.7);
        let h = horse_state(&e, 5);
        assert!(h.anim_driven);
        assert_eq!((h.grass_anim, h.last_grass_anim, h.eating_anim, h.last_eating_anim), (grass, last_grass, mouth, last_mouth));
    }
    // rearing (flag 64): the head leaves the grass at once, the front rises
    e.data(5, &flags(2 | 64));
    let (mut angry, mut last_angry) = (0.0f32, 0.0f32);
    for _ in 0..3 {
        e.tick(&mut w);
        last_angry = angry;
        angry = up(angry, 0.4);
        mouth = down(mouth, 0.7);
        let h = horse_state(&e, 5);
        assert_eq!((h.grass_anim, h.last_grass_anim), (0.0, 0.0));
        assert_eq!((h.angry_anim, h.last_angry_anim), (angry, last_angry));
        assert_eq!(h.eating_anim, mouth);
    }
    // calm again: the front falls by 0.8 a^3 - a
    e.data(5, &flags(2));
    for _ in 0..3 {
        e.tick(&mut w);
        last_angry = angry;
        angry = (angry + ((0.8f32 * angry * angry * angry - angry) * 0.6f32 - 0.05f32)).max(0.0);
        let h = horse_state(&e, 5);
        assert_eq!((h.angry_anim, h.last_angry_anim), (angry, last_angry));
    }
    assert!(angry < 1.0 && last_angry > angry);
}

/// `HorseBaseEntity.mobTick` on a client: `nextInt(200) == 0` sets the rearing counter `type` to 1, `tick` counts it on to 8 and back to
/// 0 (so it reads 2 after the tick that set it). The flags the server owns are never set by the client's own copy of the sounds and
/// timers (`setEating`, `updateAnger`, the grazing: all `!isMultiplayer`), and the client plays the ambient and hurt sounds itself.
#[test]
fn a_horse_counts_its_rearing_timer_and_leaves_the_servers_flags_alone() {
    let mut w = world();
    floor(&mut w, 12);
    let mut e = Entities::new();
    assert!(e.add_mob(5, HORSE, (8 * 32, 4 * 32, 8 * 32), 0, 0, 0, &flags(2)));
    seed(&mut e, 5, 14);
    let (mut before, mut starts, mut ambient, mut rebuilt) = (0, 0, 0, false);
    for _ in 0..4000 {
        if before == 4 && !rebuilt {
            // a data packet rebuilds the horse: the timer goes on
            rebuilt = true;
            e.data(5, &flags(2));
            assert_eq!(horse_state(&e, 5).rear_counter, 4);
        }
        e.tick(&mut w);
        let h = horse_state(&e, 5);
        let after = h.rear_counter;
        let counted_on = if before == 8 { 0 } else { before + 1 };
        assert!(after == 2 || (before > 0 && after == counted_on) || (before == 0 && after == 0), "{before} -> {after}");
        if after == 2 {
            starts += 1;
        }
        before = after;
        assert_eq!(h.flags, 2, "the client's copy never eats, grazes or rears by itself");
        ambient += e.sounds.drain(..).filter(|s| s.name == "mob.horse.idle").count();
    }
    assert!(starts >= 5, "about one tick in 200 starts it: {starts}");
    assert!(ambient > 0, "MobEntity.baseTick plays the ambient sound on a client too");
    // status 2: the hurt sound, and still no flag
    e.event(5, 2);
    let names: Vec<_> = e.sounds.drain(..).map(|s| s.name).collect();
    assert_eq!(names, vec!["mob.horse.hit"]);
    assert_eq!(horse_state(&e, 5).flags, 2);
}

/// A rearing horse lifts its rider (`HorseBaseEntity.updateRiderPositon`: 0.7 forwards, 0.15 up, by the previous tick's progress).
#[test]
fn a_rearing_horse_lifts_and_pushes_back_its_remote_rider() {
    let mut w = world();
    floor(&mut w, 12);
    let mut e = Entities::new();
    e.own_id = Some(1);
    assert!(e.add_mob(5, HORSE, (8 * 32, 4 * 32, 8 * 32), 0, 0, 0, &flags(2 | 4)));
    e.add_player(9, "Rider", (8 * 32, 5 * 32, 8 * 32), 0, 0, 0, &None);
    e.attach(9, 5, 1);
    for _ in 0..3 {
        e.tick(&mut w);
    }
    let rest = {
        let Entity::Player(p) = &e.map[&9].entity else { panic!("a player") };
        (p.base.x, p.base.y, p.base.z)
    };
    assert_eq!(horse_state(&e, 5).last_angry_anim, 0.0);
    e.data(5, &flags(2 | 4 | 64));
    for k in 0..4 {
        e.tick(&mut w);
        let (a, by, hx, hz) = {
            let m = mob(&e, 5);
            (m.living.horse.as_ref().expect("a horse").last_angry_anim, m.living.body_yaw, m.base.x, m.base.z)
        };
        let Entity::Player(p) = &e.map[&9].entity else { panic!("a player") };
        if k == 0 {
            assert_eq!(a, 0.0, "the first tick: the previous progress is 0");
            assert!(near(p.base.y, rest.1));
            continue;
        }
        assert!(a > 0.0);
        let rad = std::f32::consts::PI / 180.0;
        let (s, c) = (mc_core::math_helper::sin(by * rad), mc_core::math_helper::cos(by * rad));
        let lift = (0.15f32 * a) as f64;
        let back = (0.7f32 * a) as f64;
        assert!((p.base.y - (rest.1 + lift)).abs() < 1e-5, "up by 0.15 a: {} against {}", p.base.y, rest.1 + lift);
        assert!((p.base.x - (hx + back * s as f64)).abs() < 1e-5 && (p.base.z - (hz - back * c as f64)).abs() < 1e-5, "pushed by 0.7 a along the body");
    }
}

/// `SpiderEntity.isClimbing()` is synced data 16 bit 0: a climbing spider's client physics clamp the horizontal velocity to 0.15 and
/// turn a push into a wall into a climb (`velocityY = 0.2`).
#[test]
fn a_spider_climbs_when_the_synced_flag_says_so() {
    let mut w = world();
    floor(&mut w, 12);
    // a wall at x = 9 in front of both spiders (z = 8 and z = 12), three blocks high
    for z in [8, 12] {
        for y in 4..7 {
            w.set_block_with_metadata(9, y, z, 1, 0, 0);
        }
    }
    let mut e = Entities::new();
    assert!(e.add_mob(5, SPIDER, (264, 4 * 32, 8 * 32), 0, 0, 0, &data(&[(16, SyncedValue::Byte(1))])));
    assert!(e.add_mob(6, SPIDER, (264, 4 * 32, 12 * 32), 0, 0, 0, &data(&[(16, SyncedValue::Byte(0))])));
    assert!(mob(&e, 5).living.climbing_wall && !mob(&e, 6).living.climbing_wall);
    // a spider far from the wall: the clamp alone
    assert!(e.add_mob(7, SPIDER, (3 * 32, 4 * 32, 20 * 32), 0, 0, 0, &data(&[(16, SyncedValue::Byte(1))])));
    assert!(e.add_mob(8, SPIDER, (3 * 32, 4 * 32, 24 * 32), 0, 0, 0, &None));
    for id in [5, 6, 7, 8] {
        e.velocity(id, (2400, 0, 0));
    }
    e.tick(&mut w);
    let (climber, walker) = (mob(&e, 5), mob(&e, 6));
    assert!(climber.base.colliding_horizontally && walker.base.colliding_horizontally);
    assert!(climber.base.velocity_y > 0.1, "pushing into a wall while climbing: up ({})", climber.base.velocity_y);
    assert!(walker.base.velocity_y < 0.0, "a spider that does not climb only falls ({})", walker.base.velocity_y);
    assert!(mob(&e, 7).base.x - 3.0 <= 0.15 + 1e-6, "the clamp of 0.15: {}", mob(&e, 7).base.x);
    assert!(mob(&e, 8).base.x - 3.0 > 0.2, "{}", mob(&e, 8).base.x);
    // the flag follows later packets (and a rebuild keeps it)
    e.data(5, &data(&[(16, SyncedValue::Byte(0))]));
    assert!(!mob(&e, 5).living.climbing_wall);
    e.data(5, &data(&[(16, SyncedValue::Byte(1))]));
    assert!(mob(&e, 5).living.climbing_wall);
}

/// `MobEntity.baseTick` on a client: the ambient sound is played by the copy itself (the server's packet comes besides).
#[test]
fn a_remote_pig_plays_its_own_ambient_sound() {
    let mut w = world();
    floor(&mut w, 12);
    let mut e = Entities::new();
    assert!(e.add_mob(5, 90, (8 * 32, 4 * 32, 8 * 32), 0, 0, 0, &None));
    seed(&mut e, 5, 15);
    let mut said = 0;
    for _ in 0..600 {
        e.tick(&mut w);
        said += e.sounds.drain(..).filter(|s| s.name == "mob.pig.say").count();
    }
    assert!(said >= 2, "{said}");
}

/// `nextInt(1000) < ambientSoundDelay++` is strict: with the delay at 0 a draw of 0 does not sound. Over many seeds the boundary draw
/// comes up, and the timer follows the replay in each.
#[test]
fn the_ambient_roll_is_strictly_below_the_delay() {
    let mut w = world();
    floor(&mut w, 12);
    let mut e = Entities::new();
    assert!(e.add_mob(5, 90, (8 * 32, 4 * 32, 8 * 32), 0, 0, 0, &None));
    let mut boundary = 0;
    for s in 0..6000 {
        seed(&mut e, 5, s);
        {
            let Entity::PathMob(m) = &mut e.map.get_mut(&5).expect("the pig").entity else { panic!("a mob") };
            m.mob.ambient_sound_delay = 0;
        }
        let mut rp = Replay::of(&e, 5);
        if rp.rng.clone().next_int_bounded(1000) == 0 {
            boundary += 1;
        }
        e.tick(&mut w);
        rp.ambient();
        assert_eq!(mob(&e, 5).mob.ambient_sound_delay, rp.delay, "seed {s}");
        e.sounds.clear();
    }
    assert!(boundary > 0, "no seed drew the boundary value");
}
