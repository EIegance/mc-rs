//! `sim=` scenes (P18b): the camera's player of a viewed scene walks for real.
//!
//! The oracle (`SceneShot`) lets its client player stand pinned until client tick `base`, then ticks it with the key script of the scene
//! (`InputClientPlayerEntity.tick` on the integrated server's chunks) and freezes the client after live tick `freeze`; the frame is
//! drawn at the scene's partial tick between the last two ticks. The port ticks its own body the way a server game does
//! (`tick_remote_body`: the angles, [`third_person::pose_before`], `WalkClient::tick`, [`third_person::pose_after`]) on the chunks of the
//! saved world, so the camera (`prev`, `pos`), the first person eye (`eyeHeightSneakOffset`) and the limbs of the third person body
//! are what its production code makes of those keys.

use super::*;
use mc_core::entity::PlayerEntity;
use mc_core::world::{WalkClient, WalkKeys};

/// `f b l r j s`: the keys of one script entry.
fn keys_of(s: &str) -> WalkKeys {
    WalkKeys { forward: s.contains('f'), back: s.contains('b'), left: s.contains('l'), right: s.contains('r'), jump: s.contains('j'), sneak: s.contains('s'), sprint: false }
}

/// The keys live tick `n` reads: the last script entry at or before it.
fn keys_at(sim: &crate::worlds::SceneSim, n: i32) -> WalkKeys {
    sim.keys.iter().filter(|(t, _)| *t <= n).max_by_key(|(t, _)| *t).map_or_else(WalkKeys::default, |(_, k)| keys_of(k))
}

/// One live tick of the scene's body, in the order of a server game's `tick_remote_body`: the mouse's angles, the previous angles of the
/// pose, the body's tick for the keys, the pose after it.
fn tick_body(w: &mut World, b: &mut PlayerEntity, walk: &mut WalkClient, camera: (f64, f64, f64, f32, f32), keys: &WalkKeys) {
    b.base.yaw = camera.3;
    b.living.pitch = camera.4;
    third_person::pose_before(b);
    walk.tick(w, b, keys);
    third_person::pose_after(b);
}

/// The camera's player after `sim.freeze` live ticks from the pinned pose, and where it was before the last one.
fn run(w: &mut World, sim: &crate::worlds::SceneSim, camera: (f64, f64, f64, f32, f32)) -> Option<(Box<PlayerEntity>, (f64, f64, f64))> {
    let Entity::Player(mut b) = crate::scene_entities::own_player(camera) else { return None };
    // (the oracle's scene world is a creative one)
    crate::survival::set_mode(&mut b, true);
    let mut walk = WalkClient::default();
    let mut prev = (b.base.x, b.base.y, b.base.z);
    for n in 1..=sim.freeze {
        prev = (b.base.x, b.base.y, b.base.z);
        tick_body(w, &mut b, &mut walk, camera, &keys_at(sim, n));
    }
    Some((b, prev))
}

impl Game {
    /// Ticks the camera's player `sim.freeze` times from the scene's pinned pose and leaves the camera, the previous tick's place and the
    /// body of the third person view as that left them.
    pub fn run_scene_sim(&mut self, sim: &crate::worlds::SceneSim, camera: (f64, f64, f64, f32, f32)) {
        let mut w = World::new(true);
        for c in self.view_chunks.values() {
            w.insert_chunk(c.clone());
        }
        let Some((b, prev)) = run(&mut w, sim, camera) else { return };
        self.pos = (b.base.x, b.base.y, b.base.z);
        self.prev = prev;
        self.scene_prev = Some(prev);
        self.yaw = camera.3;
        self.pitch = camera.4;
        self.last_yaw = camera.3;
        self.last_pitch = camera.4;
        self.scene_body = Some(b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worlds::SceneSim;

    /// A flat world: a stone floor at y 3 (its top at 4.0) under the chunks around the origin, as the scene world's grass.
    fn floor_world() -> World {
        let mut blocks = vec![0u8; 16 * 16 * 256];
        for bx in 0..16 {
            for bz in 0..16 {
                blocks[bx << 11 | bz << 7 | 3] = 1;
            }
        }
        let mut w = World::new(true);
        for cx in 0..3 {
            for cz in 0..3 {
                w.insert_chunk(mc_core::chunk::Chunk::from_blocks(&blocks, cx, cz, true));
            }
        }
        w
    }

    /// The scene's camera: an eye 1.62 above the floor (a hair more: the first tick must not start inside it).
    const CAMERA: (f64, f64, f64, f32, f32) = (16.5, 5.620001, 20.5, 0.0, 10.0);

    #[test]
    fn the_key_script_holds_an_entry_until_the_next() {
        let sim = SceneSim { keys: vec![(3, "s".into()), (13, String::new())], freeze: 14 };
        assert!(!keys_at(&sim, 2).sneak);
        assert!(keys_at(&sim, 3).sneak && keys_at(&sim, 12).sneak);
        assert!(!keys_at(&sim, 13).sneak);
        let both = SceneSim { keys: vec![(1, "fj".into())], freeze: 1 };
        let k = keys_at(&both, 1);
        assert!(k.forward && k.jump && !k.back && !k.left && !k.right && !k.sneak);
        let jump = SceneSim { keys: vec![(1, "j".into())], freeze: 1 };
        let k = keys_at(&jump, 1);
        assert!(k.jump && !k.forward && !k.sneak);
    }

    /// P18b (the user's F5 report): the local player's `limbSwing` advanced twice a tick - once in the body's tick (`living_travel`, the end
    /// of `LivingEntity.travel`) and once more in the pose after it - so the legs ran at twice the speed. The oracle's client walks the
    /// same keys (`sim_walk_f5_*`): `limbSwingAmount` follows the tick's distance by 0.4, `limbSwing` adds it once.
    #[test]
    fn a_walking_body_swings_its_limbs_once_a_tick() {
        let mut w = floor_world();
        let sim = SceneSim { keys: vec![(3, "f".into())], freeze: 12 };
        let Entity::Player(mut b) = crate::scene_entities::own_player(CAMERA) else { panic!("a player") };
        let mut walk = WalkClient::default();
        // (a body that has some turning to do: its angle of the tick before is what the pose keeps)
        b.living.body_yaw = 10.0;
        b.living.last_body_yaw = 10.0;
        let mut moved = 0;
        for n in 1..=sim.freeze {
            let (x0, z0) = (b.base.x, b.base.z);
            let (speed0, progress0) = (b.living.walk_animation_speed, b.living.walk_animation_progress);
            let body0 = b.living.body_yaw;
            tick_body(&mut w, &mut b, &mut walk, CAMERA, &keys_at(&sim, n));
            let (dx, dz) = (b.base.x - x0, b.base.z - z0);
            let target = (((dx * dx + dz * dz).sqrt() as f32) * 4.0f32).min(1.0);
            let speed = speed0 + (target - speed0) * 0.4f32;
            let l = &b.living;
            assert_eq!(l.last_walk_animation_speed, speed0, "tick {n}");
            assert_eq!(l.walk_animation_speed, speed, "tick {n}");
            assert_eq!(l.walk_animation_progress, progress0 + speed, "tick {n}");
            // (`World.tickEntity` counts the tick, `Entity.baseTick` keeps the body's angles of the tick before)
            assert_eq!(b.base.ticks, 200 + n, "tick {n}");
            assert_eq!(l.last_body_yaw, body0, "tick {n}");
            moved += (dz > 0.0) as i32;
        }
        assert!(moved >= 8, "the body walked: {moved} ticks of 12");
        assert!(b.living.walk_animation_speed > 0.5, "the amount settles near 0.86 at a walk: {}", b.living.walk_animation_speed);
    }

    /// The pose after a tick leaves the limbs alone (the body's own tick swung them); a rider's tick, which runs no travel of the port's,
    /// swings them itself - once.
    #[test]
    fn the_pose_after_a_tick_does_not_swing_but_a_ride_tick_swings_once() {
        let mut w = floor_world();
        let Entity::Player(mut b) = crate::scene_entities::own_player(CAMERA) else { panic!("a player") };
        let _ = &mut w;
        b.living.walk_animation_speed = 0.5;
        b.living.last_walk_animation_speed = 0.1;
        b.living.walk_animation_progress = 3.0;
        third_person::pose_after(&mut b);
        assert_eq!((b.living.walk_animation_speed, b.living.walk_animation_progress), (0.5, 3.0));
        // (`Entity.rideTick`: nothing moved the body, the amount falls by 0.4 of itself)
        third_person::ride_tick(&mut b, true);
        assert_eq!(b.living.last_walk_animation_speed, 0.5);
        assert_eq!(b.living.walk_animation_speed, 0.5 + (0.0 - 0.5) * 0.4f32);
        assert_eq!(b.living.walk_animation_progress, 3.0 + b.living.walk_animation_speed);
    }

    /// `Entity.move` multiplies `eyeHeightSneakOffset` by 0.4 every tick and the sneak key sets it to 0.2 first: the eye sinks 0.08 in the
    /// tick the key goes down and rises by what is left of the offset (0.048, 0.019, 0.008 ...) after it. The oracle's camera does the
    /// same (`sim_sneak_on*` / `sim_sneak_off*`: the frames between two ticks are pixel for pixel the same); the port draws the
    /// previous tick's eye and this one's, which is the whole of the smoothing vanilla has.
    #[test]
    fn the_eye_sinks_in_one_tick_and_rises_by_a_decaying_offset() {
        let mut w = floor_world();
        let sim = SceneSim { keys: vec![(3, "s".into()), (13, String::new())], freeze: 17 };
        let Entity::Player(mut b) = crate::scene_entities::own_player(CAMERA) else { panic!("a player") };
        let mut walk = WalkClient::default();
        let mut eyes = Vec::new();
        for n in 1..=sim.freeze {
            tick_body(&mut w, &mut b, &mut walk, CAMERA, &keys_at(&sim, n));
            eyes.push(b.base.y);
        }
        assert_eq!(eyes.len(), 17);
        let floor = 4.0 + 1.62f32 as f64;
        // standing: the eye is 1.62 above the floor; sneaking from tick 3: 0.08 lower, and it stays
        assert!((eyes[1] - floor).abs() < 1e-6, "{eyes:?}");
        for e in &eyes[2..12] {
            assert!((e - (floor - 0.08)).abs() < 1e-6, "{eyes:?}");
        }
        // let go at tick 13: the offset 0.08 decays by 0.4 a tick
        let mut off = 0.08f64;
        for e in &eyes[12..] {
            off *= 0.4;
            assert!((e - (floor - off)).abs() < 1e-5, "{eyes:?}");
        }
    }

    /// P18c: the crouch camera in live play, frame by frame. The original client (`sim_live_sneak`: the real game loop at about 140 frames
    /// a second, the sneak key down from live tick 10 to 29) drew these eye heights (relative to the standing eye) at these partial
    /// ticks; the port's tick states and the frame's lerp give the same numbers: down in the one tick the key goes down, up over the
    /// decaying offset (0.048, 0.019, 0.008 ...) in the ticks after it. `(ticks after the edge, partial tick, vanilla eye)`.
    #[test]
    fn the_live_crouch_curve_is_the_originals_frame_by_frame() {
        const DOWN: [(usize, f32, f64); 9] = [
            (0, 0.08502746f32, -0.006802196984148523),
            (0, 0.5603606f32, -0.044828852011814746),
            (0, 0.8657432f32, -0.06925946249041637),
            (1, 0.037520885f32, -0.08000000566244125),
            (1, 0.53376764f32, -0.08000000566244125),
            (1, 0.99184155f32, -0.08000000566244125),
            (2, 0.16361928f32, -0.08000000566244125),
            (2, 0.6407796f32, -0.08000000566244125),
            (2, 0.96524864f32, -0.08000000566244125),
        ];
        const UP: [(usize, f32, f64); 15] = [
            (0, 0.14955485f32, -0.07282137230670038),
            (0, 0.63138235f32, -0.04969365043156948),
            (0, 0.939752f32, -0.03489190660043029),
            (1, 0.0939368f32, -0.03019641485588309),
            (1, 0.5950374f32, -0.020575282883401158),
            (1, 0.90340704f32, -0.014654585580698765),
            (2, 0.057591796f32, -0.012357695599646945),
            (2, 0.57796544f32, -0.008361225884313761),
            (2, 0.8477889f32, -0.0062889818534968),
            (3, 0.02124679f32, -0.005054730192409096),
            (3, 0.5030743f32, -0.00357455606778867),
            (3, 0.98490185f32, -0.0020943817600622694),
            (4, 0.1390866f32, -0.001877090594378572),
            (4, 0.6209141f32, -0.0012850209164838589),
            (4, 0.94855684f32, -0.0008824134857112753),
        ];
        let mut w = floor_world();
        // the key down for live ticks 10 to 29 (the scene's script `10:s;30:`), 12 ticks after it
        let sim = SceneSim { keys: vec![(10, "s".into()), (30, String::new())], freeze: 42 };
        let Entity::Player(mut b) = crate::scene_entities::own_player(CAMERA) else { panic!("a player") };
        let mut walk = WalkClient::default();
        // (`tick_world`: the previous tick's place is kept before the body ticks)
        let mut places = Vec::new();
        for n in 1..=sim.freeze {
            let prev = (b.base.x, b.base.y, b.base.z);
            tick_body(&mut w, &mut b, &mut walk, CAMERA, &keys_at(&sim, n));
            places.push((prev, (b.base.x, b.base.y, b.base.z)));
        }
        let standing = places[8].1 .1;
        for (edge, curve) in [(10usize, &DOWN[..]), (30, &UP[..])] {
            for &(after, partial, vanilla) in curve {
                let (prev, pos) = places[edge - 1 + after];
                let eye = lerp_camera(prev, pos, partial).1 - standing;
                assert!((eye - vanilla).abs() < 1e-6, "tick {edge}+{after} partial {partial}: port {eye} vanilla {vanilla}");
            }
        }
    }

    /// P18d: sneaking while walking (the user's "the camera animates like a view bobbing when I crouch"). `Entity.move` adds no walk distance
    /// (`makesSteps() && !var20`: `var20` = on the ground, sneaking, a player) and plays no step sound while a player sneaks on the ground:
    /// the bobbing's phase stands still and its amplitude (`bob`, eased 0.4 of the way to the horizontal speed) decays to the sneaking
    /// speed's 0.0354 instead of the walk's 0.1. The original's live game (`sim_live_sneakwalk`: a double-tap sprint at tick 10, forward + sneak
    /// from tick 34 to 63, forward to 93) logged these ticks' `walkDistance` / `lastWalkDistance` / `bob` / `lastBob` / sprinting.
    #[test]
    fn a_sneaking_player_adds_no_walk_distance_and_the_bobbing_follows_the_originals() {
        // (live tick, walkDistance, lastWalkDistance, bob, lastBob, sprinting) after that tick
        #[rustfmt::skip]
        const VANILLA: [(i32, f32, f32, f32, f32, bool); 20] = [
            (13, 0.22643898f32, 0.19933881f32, 0.037239797f32, 0.04562555f32, false),
            (14, 0.31767568f32, 0.22643898f32, 0.05555404f32, 0.037239797f32, true),
            (16, 0.58930624f32, 0.4439309f32, 0.083999455f32, 0.07333243f32, true),
            (20, 1.2375897f32, 1.0712633f32, 0.09792633f32, 0.096543886f32, true),
            (30, 2.918838f32, 2.7504728f32, 0.09998746f32, 0.0999791f32, true),
            (33, 3.4239433f32, 3.255574f32, 0.09999729f32, 0.09999549f32, true),
            (34, 3.4239433f32, 3.4239433f32, 0.09988172f32, 0.09999729f32, false),
            (35, 3.4239433f32, 3.4239433f32, 0.0881263f32, 0.09988172f32, false),
            (36, 3.4239433f32, 3.4239433f32, 0.07469245f32, 0.0881263f32, false),
            (40, 3.4239433f32, 3.4239433f32, 0.04361543f32, 0.04798395f32, false),
            (50, 3.4239433f32, 3.4239433f32, 0.035433106f32, 0.03548069f32, false),
            (63, 3.4239433f32, 3.4239433f32, 0.03535783f32, 0.035357904f32, false),
            (64, 3.503958f32, 3.4239433f32, 0.050340027f32, 0.03535783f32, false),
            (65, 3.606446f32, 3.503958f32, 0.067509644f32, 0.050340027f32, false),
            (70, 4.223096f32, 4.094892f32, 0.097473554f32, 0.09578925f32, false),
            (90, 6.811827f32, 6.6823115f32, 0.099999905f32, 0.099999845f32, false),
            (93, 7.200374f32, 7.0708585f32, 0.09999998f32, 0.099999964f32, false),
            (94, 7.2710896f32, 7.200374f32, 0.0857404f32, 0.09999998f32, false),
            (95, 7.3097f32, 7.2710896f32, 0.06549851f32, 0.0857404f32, false),
            (100, 7.352008f32, 7.352008f32, 0.00856564f32, 0.014276068f32, false),
        ];
        let mut w = floor_world();
        let script = [(10, "f"), (12, ""), (14, "f"), (34, "fs"), (64, "f"), (94, "")];
        let sim = SceneSim { keys: script.iter().map(|&(t, k)| (t, k.to_string())).collect(), freeze: 100 };
        let Entity::Player(mut b) = crate::scene_entities::own_player(CAMERA) else { panic!("a player") };
        crate::survival::set_mode(&mut b, true);
        let mut walk = WalkClient::default();
        let near = |a: f32, b: f32| (a - b).abs() <= 2e-6 + 1e-5 * b.abs();
        for n in 1..=sim.freeze {
            // (`Game::tick_world` keeps the walk distance before the body's tick: `lastWalkDistance`)
            let last = b.base.walk_distance;
            tick_body(&mut w, &mut b, &mut walk, CAMERA, &keys_at(&sim, n));
            if let Some(&(_, wd, lwd, bob, lbob, sprint)) = VANILLA.iter().find(|v| v.0 == n) {
                let got = (b.base.walk_distance, last, b.bob, b.last_bob);
                assert!(near(got.0, wd) && near(got.1, lwd) && near(got.2, bob) && near(got.3, lbob), "tick {n}: port {got:?} vanilla {:?}", (wd, lwd, bob, lbob));
                assert_eq!(b.base.sprinting, sprint, "tick {n}: sprinting");
            }
        }
    }

    /// The camera of a `sim=` scene is drawn between the last two ticks: `run` hands back where the body was before the last one.
    #[test]
    fn the_scene_keeps_the_place_before_its_last_tick() {
        let mut w = floor_world();
        let sim = SceneSim { keys: vec![(1, "s".into())], freeze: 1 };
        let (b, prev) = run(&mut w, &sim, CAMERA).expect("a player");
        assert!(prev.1 > b.base.y, "the eye was higher before the last tick: {prev:?} {}", b.base.y);
        let sim = SceneSim { keys: vec![(1, "s".into())], freeze: 6 };
        let (b, prev) = run(&mut w, &sim, CAMERA).expect("a player");
        assert_eq!(prev.1, b.base.y, "the offset is steady while the key is held");
        // (the oracle's scene world is a creative one)
        assert!(b.abilities.creative_mode && b.abilities.allow_flying && !b.abilities.flying);
    }

    /// `limbSwingAmount` aims at four times the distance of the tick, at most 1.
    #[test]
    fn the_limb_swing_aims_at_four_times_the_distance_up_to_one() {
        let Entity::Player(mut b) = crate::scene_entities::own_player(CAMERA) else { panic!("a player") };
        // (an eighth of a block: the amount aims at 0.5)
        b.living.last_x = b.base.x - 0.125;
        third_person::swing_limbs(&mut b);
        assert_eq!(b.living.walk_animation_speed, 0.5f32 * 0.4f32);
        // (and the same along z)
        b.living.walk_animation_speed = 0.0;
        b.living.last_x = b.base.x;
        b.living.last_z = b.base.z - 0.125;
        third_person::swing_limbs(&mut b);
        assert_eq!(b.living.walk_animation_speed, 0.5f32 * 0.4f32);
        b.living.last_z = b.base.z;
        b.living.walk_animation_speed = 0.0;
        b.living.walk_animation_progress = 0.0;
        b.living.last_x = b.base.x - 2.0;
        third_person::swing_limbs(&mut b);
        assert_eq!(b.living.walk_animation_speed, 0.4f32, "a long move aims at 1, not at 8");
        assert_eq!(b.living.walk_animation_progress, 0.4f32);
        // (between 1 and 2: 0.375 of a block is 1.5)
        b.living.walk_animation_speed = 0.0;
        b.living.last_x = b.base.x - 0.375;
        third_person::swing_limbs(&mut b);
        assert_eq!(b.living.walk_animation_speed, 0.4f32);
    }

    /// `LivingEntity.tick`'s body turn: a body that moved 0.1 in x and z turns towards 45 degrees behind its yaw (`atan2(dz, dx) - 90`):
    /// 0.3 of the way.
    #[test]
    fn the_body_turns_towards_where_it_moved() {
        let Entity::Player(mut b) = crate::scene_entities::own_player(CAMERA) else { panic!("a player") };
        b.living.body_yaw = 0.0;
        b.living.last_x = b.base.x - 0.1;
        b.living.last_z = b.base.z - 0.1;
        third_person::pose_after(&mut b);
        assert!((b.living.body_yaw - -13.5).abs() < 1e-3, "{}", b.living.body_yaw);
    }
}
