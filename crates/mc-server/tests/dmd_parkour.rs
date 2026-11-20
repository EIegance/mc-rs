//! DMD-7 (Dynamic Mob Difficulty): the parkour leap. Synthetic worlds through the server's own entry points (no golden): two stone
//! platforms high above a superflat world (a pit far deeper than any mob's safe fall between them, so the path finder cannot cross), a
//! zombie on one, a level-N player on the other.
//!
//! Covered: a 2-block gap is jumped by a level-30 zombie that reaches the player within 200 ticks, and left alone at level 29, with the
//! extension off, with `parkour.enabled=false` and by a spider; a one-up ledge across a gap is jumped with a vertical speed of 0.42; a lava
//! gap, a fence line, a fence row beyond a gap and a ceiling over the gap are not; the landing the search planned is where the mob lands
//! (the simulation against the port's own movement); the search runs once per `parkour.check-interval`; creepers and skeletons jump too;
//! the extension's Random is drawn only for the speed noise.

use mc_core::dmd_ext::{DmdConfig, LeapState};
use mc_core::entity::{Entity, MobKind, PathMob};
use mc_server::host::{Host, HostConfig};
use std::path::PathBuf;
use std::sync::Arc;

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-dmdpk-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The block layer of the platforms (feet at `TOP + 1`); the ground of the superflat world is 20 blocks below.
const TOP: i32 = 24;

struct Fix {
    host: Host,
    _tmp: Temp,
    alice: u64,
    alice_idx: usize,
    /// The block x / z of the scene's origin.
    x0: i32,
    z0: i32,
}

fn setup(tag: &str, cfg: Option<DmdConfig>, level: i32) -> Fix {
    let tmp = Temp::new(tag);
    let hc = HostConfig {
        level_type: "flat".into(),
        monsters: false,
        spawn_animals: true,
        clock_seed: Some(77),
        mob_difficulty: cfg.map(Arc::new),
        worldgen: None,
        worldgen_bounds: None,
        content_packs: false,
        ..HostConfig::integrated(tmp.0.join("world"), "dmdpk", 0, 2, tmp.0.clone())
    };
    let mut host = Host::open(hc, |_, _| {}).expect("the world opens");
    host.server.net().net_mode = false;
    host.server.net().arbitrary_attr_hashes = true;
    host.server.world.day_time = 15000;
    host.server.world.do_mob_spawning = false;
    host.server.world.math_random = mc_jvm::JavaRandom::new(4242);
    let idx = host.server.login("alice");
    let alice = host.server.net().players[idx].eid;
    let mut f = Fix { host, _tmp: tmp, alice, alice_idx: idx, x0: 0, z0: 0 };
    for _ in 0..3 {
        f.host.server.tick();
    }
    f.edit(|w| {
        let Some(Entity::Player(p)) = w.entity_map.get_mut(&alice) else { panic!("no player") };
        p.xp_level = level;
    });
    let (x, _, z) = f.alice_pos();
    f.x0 = x.floor() as i32;
    f.z0 = z.floor() as i32;
    f
}

impl Fix {
    fn tick_no(&mut self) -> i32 {
        self.host.server.net().ticks
    }

    fn tick(&mut self) {
        self.host.server.tick();
    }

    fn edit(&mut self, f: impl FnOnce(&mut mc_core::world::World)) {
        let t = self.tick_no();
        self.host.server.world_edit_at(t, f);
    }

    fn alice_pos(&self) -> (f64, f64, f64) {
        match &self.host.server.world.entity_map[&self.alice] {
            Entity::Player(p) => (p.base.x, p.base.y, p.base.z),
            _ => unreachable!(),
        }
    }

    fn set_block(&mut self, x: i32, y: i32, z: i32, id: i32) {
        self.edit(|w| {
            w.set_block_with_metadata(x, y, z, id, 0, 2);
        });
    }

    /// Two platforms along x: A (west) up to the gap, `gap` columns without a floor, B from there (its top `b_rise` above A's), all 9
    /// blocks wide in z. The gap starts at `x0 - 4`.
    fn build(&mut self, gap: i32, b_rise: i32) -> (i32, i32) {
        let (x0, z0) = (self.x0, self.z0);
        let (g0, g1) = (x0 - 4, x0 - 4 + gap);
        self.edit(|w| {
            for z in z0 - 4..=z0 + 4 {
                for x in x0 - 18..g0 {
                    w.set_block_with_metadata(x, TOP, z, 1, 0, 2);
                }
                for x in g1..x0 + 10 {
                    for y in TOP..=TOP + b_rise {
                        w.set_block_with_metadata(x, y, z, 1, 0, 2);
                    }
                }
            }
        });
        (g0, g1)
    }

    /// Puts alice on platform B, 5 blocks beyond the gap.
    fn place_alice(&mut self, g1: i32, b_rise: i32) {
        let t = self.tick_no();
        let (x, y, z) = ((g1 + 5) as f64 + 0.5, (TOP + b_rise + 1) as f64, self.z0 as f64 + 0.5);
        self.host.server.teleport_player_at(self.alice_idx, t, x, y, z, 0.0, 0.0);
    }

    /// Adds a mob of `kind` on platform A at block x `x`.
    fn add_mob(&mut self, kind: MobKind, x: i32) -> u64 {
        self.add_mob_at(kind, x as f64 + 0.5, (TOP + 1) as f64, self.z0 as f64 + 0.5)
    }

    /// Adds a mob of `kind` at (`mx`, `my`, `mz`).
    fn add_mob_at(&mut self, kind: MobKind, mx: f64, my: f64, mz: f64) -> u64 {
        let w = &mut self.host.server.world;
        let mut m = w.new_animal(kind, mx, my, mz);
        mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, mx, my, mz, -90.0, 0.0);
        let before: std::collections::HashSet<u64> = self.host.server.world.entity_map.keys().copied().collect();
        let t = self.tick_no();
        assert!(self.host.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
        *self
            .host
            .server
            .world
            .entity_map
            .iter()
            .find(|(id, e)| !before.contains(id) && matches!(e, Entity::PathMob(_)))
            .expect("the mob")
            .0
    }

    fn mob(&self, id: u64) -> &PathMob {
        match self.host.server.world.entity_map.get(&id) {
            Some(Entity::PathMob(m)) => m,
            _ => panic!("mob {id} is gone or not a mob"),
        }
    }

    fn alive(&self, id: u64) -> bool {
        matches!(self.host.server.world.entity_map.get(&id), Some(Entity::PathMob(_)))
    }

    fn heal(&mut self) {
        let alice = self.alice;
        self.edit(|w| {
            if let Some(Entity::Player(p)) = w.entity_map.get_mut(&alice) {
                p.living.health = 20.0;
            }
        });
    }

    fn leaps(&self) -> u64 {
        self.host.server.world.dmd.as_deref().map_or(0, |d| d.parkour_leaps)
    }

    fn searches(&self) -> u64 {
        self.host.server.world.dmd.as_deref().map_or(0, |d| d.parkour_searches)
    }

    /// Ticks until `done` or `max` ticks; keeps alice alive. Returns the ticks run.
    fn run(&mut self, max: usize, mut done: impl FnMut(&Fix) -> bool) -> usize {
        for i in 0..max {
            self.heal();
            self.tick();
            if done(self) {
                return i + 1;
            }
        }
        max
    }
}

/// The standard scene: a 2-block gap, a zombie 10 blocks west of it, alice on the far platform.
fn gap_scene(tag: &str, cfg: Option<DmdConfig>, level: i32, kind: MobKind) -> (Fix, u64, i32) {
    let mut f = setup(tag, cfg, level);
    let (_, g1) = f.build(2, 0);
    f.place_alice(g1, 0);
    let mob = f.add_mob(kind, f.x0 - 14);
    (f, mob, g1)
}

fn crossed(f: &Fix, mob: u64, g1: i32) -> bool {
    f.alive(mob) && f.mob(mob).base.x > g1 as f64
}

#[test]
fn a_level_30_zombie_jumps_a_two_block_gap_and_reaches_the_player() {
    let (mut f, z, g1) = gap_scene("gap30", Some(DmdConfig::default()), 30, MobKind::Zombie);
    let n = f.run(200, |f| crossed(f, z, g1));
    assert!(n < 200 && crossed(&f, z, g1), "the zombie must be across the gap within 200 ticks (x = {})", f.mob(z).base.x);
    assert!(f.leaps() >= 1 && f.mob(z).dmd.unwrap().parkour, "leaps {} searches {} state {:?} x {}", f.leaps(), f.searches(), f.mob(z).dmd, f.mob(z).base.x);
    // and it keeps walking to alice on the far platform
    f.run(120, |f| {
        let (ax, _, _) = f.alice_pos();
        f.alive(z) && (f.mob(z).base.x - ax).abs() < 2.5
    });
    assert!(f.alive(z) && (f.mob(z).base.x - f.alice_pos().0).abs() < 2.5, "reaches the player after the landing");
}

#[test]
fn level_29_the_extension_off_the_switch_off_and_a_spider_stay_where_they_are() {
    let cases: [(&str, Option<DmdConfig>, i32, MobKind); 4] = [
        ("l29", Some(DmdConfig::default()), 29, MobKind::Zombie),
        ("off", None, 60, MobKind::Zombie),
        ("sw", Some(DmdConfig { parkour_enabled: false, ..DmdConfig::default() }), 60, MobKind::Zombie),
        ("spider", Some(DmdConfig::default()), 60, MobKind::Spider),
    ];
    for (tag, cfg, level, kind) in cases {
        let (mut f, z, g1) = gap_scene(tag, cfg, level, kind);
        f.run(300, |f| crossed(f, z, g1));
        assert!(!crossed(&f, z, g1), "{tag}: no jump");
        assert_eq!(f.leaps(), 0, "{tag}");
        assert_eq!(f.searches(), 0, "{tag}: no search at all");
        if let Some(st) = f.mob(z).dmd {
            assert!(!st.parkour, "{tag}");
            assert_eq!(st.leap, LeapState::None);
        }
    }
}

#[test]
fn a_one_up_ledge_across_a_gap_is_jumped_with_the_jump_speed() {
    let mut f = setup("ledge", Some(DmdConfig::default()), 40);
    let (_, g1) = f.build(1, 1);
    f.place_alice(g1, 1);
    let z = f.add_mob(MobKind::Zombie, f.x0 - 14);
    // run to the take-off; the tick of the leap lifts the zombie by the jump speed
    let mut lift = None;
    let mut prev_y = f.mob(z).base.y;
    for _ in 0..300 {
        f.heal();
        let before = f.leaps();
        f.tick();
        let y = f.mob(z).base.y;
        if f.leaps() > before {
            lift = Some(y - prev_y);
            break;
        }
        prev_y = y;
    }
    let lift = lift.expect("the zombie leaps");
    assert!((lift - 0.42f32 as f64).abs() < 1.0e-6, "vy 0.42 on the take-off tick, lifted {lift}");
    f.run(120, |f| crossed(f, z, g1));
    assert!(crossed(&f, z, g1), "and lands on the ledge");
    // (the zombie passes the ledge's edge in the air: let it come down)
    f.run(15, |_| false);
    assert!((f.mob(z).base.shape.min_y - (TOP + 2) as f64).abs() < 1.0e-6, "on top of the ledge");
}

#[test]
fn a_lava_gap_a_fence_line_a_fence_row_beyond_the_gap_and_a_ceiling_get_no_jump() {
    // lava in the gap: it is searched, and refused
    let (mut f, z, g1) = gap_scene("lava", Some(DmdConfig::default()), 60, MobKind::Zombie);
    let (g0, z0) = (g1 - 2, f.z0);
    f.edit(|w| {
        for zz in z0 - 4..=z0 + 4 {
            for x in g0..g1 {
                w.set_block_with_metadata(x, TOP, zz, 11, 0, 2);
            }
        }
    });
    f.run(300, |f| crossed(f, z, g1));
    assert!(!crossed(&f, z, g1) && f.leaps() == 0, "lava below");
    assert!(f.searches() > 0, "the mob looked for a jump and found none");
    // a fence line across a continuous platform: there is no gap to jump and a fence is 1.5 high
    let mut f = setup("fence", Some(DmdConfig::default()), 60);
    let (_, g1) = f.build(0, 0);
    f.place_alice(g1, 0);
    let (x0, z0) = (f.x0, f.z0);
    for z in z0 - 4..=z0 + 4 {
        f.set_block(x0 - 4, TOP + 1, z, 85);
    }
    let z = f.add_mob(MobKind::Zombie, x0 - 14);
    f.run(300, |f| f.mob(z).base.x > (x0 - 3) as f64);
    assert!(f.mob(z).base.x < (x0 - 4) as f64 && f.leaps() == 0, "the fence holds: x = {}", f.mob(z).base.x);
    assert!(f.mob(z).base.x > (x0 - 7) as f64, "the zombie walked up to the fence: x = {}", f.mob(z).base.x);
    // a gap with a fence row on the first block beyond it: not a landing
    let (mut f, z, g1) = gap_scene("fencerow", Some(DmdConfig::default()), 60, MobKind::Zombie);
    for zz in f.z0 - 4..=f.z0 + 4 {
        f.set_block(g1, TOP + 1, zz, 85);
    }
    f.run(300, |f| crossed(f, z, g1));
    assert!(!crossed(&f, z, g1) && f.leaps() == 0, "no leap onto a fence");
    assert!(f.searches() > 0 && f.mob(z).base.x > (g1 - 4) as f64, "it searched at the brink");
    // a ceiling over the gap, two blocks above the feet: no room for the jump
    let (mut f, z, g1) = gap_scene("ceiling", Some(DmdConfig::default()), 60, MobKind::Zombie);
    let (x0, z0) = (f.x0, f.z0);
    f.edit(|w| {
        for zz in z0 - 4..=z0 + 4 {
            for x in x0 - 9..x0 + 2 {
                w.set_block_with_metadata(x, TOP + 3, zz, 1, 0, 2);
            }
        }
    });
    f.run(300, |f| crossed(f, z, g1));
    assert!(!crossed(&f, z, g1) && f.leaps() == 0, "a low ceiling stops the leap");
    assert!(f.searches() > 0);
}

#[test]
fn the_planned_landing_is_where_the_mob_lands() {
    let (mut f, z, g1) = gap_scene("sim", Some(DmdConfig::default()), 40, MobKind::Zombie);
    let mut plan = None;
    let mut airborne_seen = false;
    for _ in 0..300 {
        f.heal();
        f.tick();
        let m = f.mob(z);
        if let Some(st) = m.dmd {
            match st.leap {
                LeapState::Approach { block, land_top, .. } => plan = Some((block, land_top)),
                LeapState::Air { .. } => airborne_seen = true,
                LeapState::None if airborne_seen => break,
                LeapState::None => {}
            }
        }
    }
    let ((bx, bz), top) = plan.expect("a leap was planned");
    assert!(airborne_seen);
    let m = f.mob(z);
    assert!(m.base.on_ground, "landed");
    assert!((m.base.shape.min_y - top).abs() < 1.0e-6, "on the planned top {top}, feet at {}", m.base.shape.min_y);
    assert!(bx >= g1 && (m.base.x - (bx as f64 + 0.5)).abs() < 1.6 && (m.base.z.floor() as i32 - bz).abs() <= 1, "landed at {} {} for the block {bx} {bz}", m.base.x, m.base.z);
}

#[test]
fn the_search_runs_once_per_check_interval() {
    for interval in [10, 25] {
        let cfg = DmdConfig { parkour_check_interval: interval, ..DmdConfig::default() };
        let (mut f, z, g1) = gap_scene("interval", Some(cfg), 60, MobKind::Zombie);
        // a lava gap: the mob stands at the brink, searches and finds nothing, again and again
        let (g0, z0) = (g1 - 2, f.z0);
        f.edit(|w| {
            for zz in z0 - 4..=z0 + 4 {
                for x in g0..g1 {
                    w.set_block_with_metadata(x, TOP, zz, 11, 0, 2);
                }
            }
        });
        // let the zombie walk to the brink first
        f.run(150, |f| f.mob(z).base.x > (g0 - 2) as f64);
        let s0 = f.searches();
        f.run(200, |_| false);
        let n = f.searches() - s0;
        let want = 200 / interval as u64;
        assert!(n >= want - 1 && n <= want + 1, "interval {interval}: {n} searches in 200 ticks, expected about {want}");
    }
}

#[test]
fn creepers_and_skeletons_jump_too() {
    for kind in [MobKind::Creeper, MobKind::Skeleton] {
        let (mut f, m, _g1) = gap_scene("kinds", Some(DmdConfig::default()), 50, kind);
        f.run(300, |f| f.leaps() >= 1);
        assert!(f.leaps() >= 1, "{kind:?} leaps");
        let _ = m;
    }
}

#[test]
fn the_extensions_random_is_drawn_for_the_speed_noise_only() {
    let seed = |f: &Fix| f.host.server.world.dmd.as_deref().unwrap().random.internal_seed();
    let (mut f, z, g1) = gap_scene("noise0", Some(DmdConfig { parkour_speed_noise: 0.0, ..DmdConfig::default() }), 40, MobKind::Zombie);
    let before = seed(&f);
    f.run(250, |f| crossed(f, z, g1));
    assert!(crossed(&f, z, g1), "a noiseless leap still lands");
    assert_eq!(seed(&f), before, "no noise, no draw");
    let (mut f, z, g1) = gap_scene("noise1", Some(DmdConfig::default()), 40, MobKind::Zombie);
    let before = seed(&f);
    f.run(250, |f| crossed(f, z, g1));
    assert!(crossed(&f, z, g1) && f.leaps() == 1);
    assert_ne!(seed(&f), before, "one draw per leap");
}

// ---- PT9-PARKOUR: the redo (barribob's JumpToTargetGoal + a flood of the walkable area) ------------------------------------------------

#[test]
fn the_leap_leaves_with_horizontal_speed_and_lands_inside_the_far_block() {
    let (mut f, z, g1) = gap_scene("pt9-gap", Some(DmdConfig::default()), 40, MobKind::Zombie);
    let (mut takeoff_vx, mut landed_x, mut airborne) = (None, None, false);
    for _ in 0..400 {
        f.heal();
        let before = f.leaps();
        f.tick();
        let m = f.mob(z);
        if f.leaps() > before {
            // the tick of the leap: the horizontal speed is the leap's (after one tick of ground friction), not a hop in place
            takeoff_vx = Some((m.base.velocity_x, m.base.x));
        }
        airborne |= !m.base.on_ground;
        if takeoff_vx.is_some() && airborne && m.base.on_ground {
            landed_x = Some(m.base.x);
            break;
        }
    }
    let (vx, x_takeoff) = takeoff_vx.expect("the zombie leaps");
    assert!(vx > 0.1, "horizontal speed on the take-off tick: {vx}");
    let landed = landed_x.expect("and comes down");
    assert!(landed > g1 as f64 + 0.25 && landed < g1 as f64 + 3.0, "landed at {landed}, the far block starts at {g1}");
    assert!(x_takeoff < (g1 - 1) as f64 + 0.5, "took off at the brink: {x_takeoff}");
}

/// Platform A (west) at the usual height ends at the cliff `g0`; platform B east of it is `drop` blocks lower (9 blocks wide in z).
fn build_cliff(f: &mut Fix, drop: i32) -> i32 {
    let (x0, z0) = (f.x0, f.z0);
    let g0 = x0 - 4;
    f.edit(|w| {
        for z in z0 - 4..=z0 + 4 {
            for x in x0 - 18..g0 {
                w.set_block_with_metadata(x, TOP, z, 1, 0, 2);
            }
            for x in g0..x0 + 10 {
                w.set_block_with_metadata(x, TOP - drop, z, 1, 0, 2);
            }
        }
    });
    g0
}

/// A zombie on platform A a few blocks from the cliff and alice, who first stands beside it on A (so that it targets her: vanilla only
/// picks targets within 4 blocks above or below) and is then put on the lower platform `alice_dx` blocks beyond the cliff.
fn cliff_scene(tag: &str, cfg: Option<DmdConfig>, drop: i32, alice_dx: i32) -> (Fix, u64, i32) {
    let mut f = setup(tag, cfg, 40);
    let g0 = build_cliff(&mut f, drop);
    let t = f.tick_no();
    let z0 = f.z0 as f64 + 0.5;
    f.host.server.teleport_player_at(f.alice_idx, t, (g0 - 9) as f64 + 0.5, (TOP + 1) as f64, z0 + 2.0, 0.0, 0.0);
    let mob = f.add_mob(MobKind::Zombie, g0 - 7);
    f.run(6, |_| false);
    let t = f.tick_no();
    let (x, y) = ((g0 + alice_dx) as f64 + 0.5, (TOP - drop + 1) as f64);
    f.host.server.teleport_player_at(f.alice_idx, t, x, y, z0, 0.0, 0.0);
    (f, mob, g0)
}

#[test]
fn a_zombie_on_a_high_ledge_steps_off_and_goes_for_the_player_below() {
    // 3 blocks (walkable, the path finder would do it), 5 (beyond the safe fall: the old search never tried) and the default maximum of 6
    for drop in [3, 5, 6] {
        let (mut f, z, g0) = cliff_scene(&format!("pt9-cliff{drop}"), Some(DmdConfig::default()), drop, 6);
        let n = f.run(400, |f| f.alive(z) && f.mob(z).base.x > (g0 + 1) as f64 && f.mob(z).base.on_ground);
        assert!(n < 400, "drop {drop}: the zombie must be down on the lower platform (x = {})", f.mob(z).base.x);
        let m = f.mob(z);
        assert!((m.base.shape.min_y - (TOP - drop + 1) as f64).abs() < 1.0e-6, "drop {drop}: on the lower platform");
        // and keeps going to the player
        f.run(200, |f| f.alive(z) && (f.mob(z).base.x - f.alice_pos().0).abs() < 2.5);
        assert!((f.mob(z).base.x - f.alice_pos().0).abs() < 2.5, "drop {drop}: reaches the player");
        if drop > 3 {
            assert!(f.leaps() >= 1, "drop {drop}: it jumped");
        }
    }
}

/// A wounded zombie (health `hp`: the path finder's safe fall is health - 6.6 + 3, so 4 at 8 health) at a `drop` cliff, down or not within 400 ticks.
fn wounded_at_cliff(tag: &str, cfg: DmdConfig, drop: i32, hp: f32) -> (bool, u64) {
    let (mut f, z, g0) = cliff_scene(tag, Some(cfg), drop, 6);
    f.edit(|w| {
        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&z) {
            m.living.health = hp;
        }
    });
    f.run(400, |f| f.alive(z) && f.mob(z).base.x > (g0 + 1) as f64);
    (f.alive(z) && f.mob(z).base.x > (g0 + 1) as f64, f.leaps())
}

#[test]
fn a_mob_takes_a_drop_only_within_parkour_max_drop_and_what_its_health_can_stand() {
    // 8 health: fall damage up to 4 (half of it) = a drop of 7; the path finder alone would only do 4 (safe fall 4)
    let (down, leaps) = wounded_at_cliff("pt9-hp-6", DmdConfig::default(), 6, 8.0);
    assert!(down && leaps >= 1, "a 6-block drop costs 3 of 8: it steps off");
    let (down, leaps) = wounded_at_cliff("pt9-hp-10", DmdConfig::default(), 10, 8.0);
    assert!(!down && leaps == 0, "a 10-block drop costs 7 of 8: it stays");
    // parkour.max-drop caps it
    let (down, leaps) = wounded_at_cliff("pt9-hp-cap", DmdConfig { parkour_max_drop: 4, ..DmdConfig::default() }, 6, 8.0);
    assert!(!down && leaps == 0, "parkour.max-drop=4 refuses 6 blocks");
    // a mob in full health walks off a cliff the path finder accepts (safe fall 16), with or without the extension's help
    let (down, _) = wounded_at_cliff("pt9-hp-full", DmdConfig::default(), 10, 20.0);
    assert!(down);
}

#[test]
fn a_zombie_on_a_pillar_jumps_down_and_walks_to_the_player() {
    let mut f = setup("pt9-pillar", Some(DmdConfig::default()), 40);
    let (x0, z0) = (f.x0, f.z0);
    // 6 blocks over the ground (the flat world's top is y = 4), 3 x 3 on top
    f.edit(|w| {
        for x in x0 - 13..=x0 - 11 {
            for z in z0 - 1..=z0 + 1 {
                for y in 4..=9 {
                    w.set_block_with_metadata(x, y, z, 1, 0, 2);
                }
            }
        }
    });
    // alice starts on the pillar beside the zombie (so that it targets her), then stands on the ground 12 blocks away
    let t = f.tick_no();
    f.host.server.teleport_player_at(f.alice_idx, t, (x0 - 13) as f64 + 0.5, 10.0, z0 as f64 + 0.5, 0.0, 0.0);
    let z = f.add_mob_at(MobKind::Zombie, (x0 - 12) as f64 + 0.5, 10.0, z0 as f64 + 0.5);
    f.run(6, |_| false);
    let t = f.tick_no();
    f.host.server.teleport_player_at(f.alice_idx, t, x0 as f64 + 0.5, 4.0, z0 as f64 + 0.5, 0.0, 0.0);
    f.run(600, |f| f.alive(z) && f.mob(z).base.shape.min_y < 5.0 && f.mob(z).base.on_ground);
    assert!(f.alive(z) && f.mob(z).base.shape.min_y < 5.0, "off the pillar: x = {}", f.mob(z).base.x);
    assert!((f.mob(z).base.shape.min_y - 4.0).abs() < 1.0e-6, "on the ground: x {} y {}", f.mob(z).base.x, f.mob(z).base.shape.min_y);
    assert!(f.leaps() >= 1);
    f.run(300, |f| f.alive(z) && (f.mob(z).base.x - f.alice_pos().0).abs() < 2.5);
    assert!((f.mob(z).base.x - f.alice_pos().0).abs() < 2.5, "and on to the player");
}

/// The gap scene with a 3-high wall 3 blocks before the gap, across all but the two southern lanes. The zombie sees alice first (she
/// stands next to it), then she is put on the far platform: it keeps its target (tracking) though the wall hides her.
fn wall_scene(cfg: DmdConfig, tag: &str) -> (Fix, u64, i32) {
    let mut f = setup(tag, Some(cfg), 40);
    let (_, g1) = f.build(2, 0);
    let (x0, z0) = (f.x0, f.z0);
    f.edit(|w| {
        for zz in z0 - 4..=z0 + 2 {
            for y in TOP + 1..=TOP + 3 {
                w.set_block_with_metadata(x0 - 8, y, zz, 1, 0, 2);
            }
        }
    });
    let t = f.tick_no();
    f.host.server.teleport_player_at(f.alice_idx, t, (x0 - 12) as f64 + 0.5, (TOP + 1) as f64, z0 as f64 + 0.5, 0.0, 0.0);
    let z = f.add_mob(MobKind::Zombie, x0 - 14);
    f.run(6, |_| false);
    f.place_alice(g1, 0);
    (f, z, g1)
}

#[test]
fn a_wall_with_an_opening_beside_it_does_not_stop_the_leap_across_the_gap_behind_it() {
    let (mut f, z, g1) = wall_scene(DmdConfig::default(), "pt9-wall");
    f.run(600, |f| crossed(f, z, g1));
    assert!(crossed(&f, z, g1), "around the wall and over the gap: x = {}", f.mob(z).base.x);
    assert!(f.leaps() >= 1);
}

/// The cost of the search: a zombie stands at the brink of a lava gap (every search floods the platform and finds no landing) and
/// searches every tick; the same scene with parkour off is the control. Run with `--ignored --nocapture`.
#[test]
#[ignore]
fn the_cost_of_one_search() {
    let run = |parkour: bool| {
        let cfg = DmdConfig { parkour_check_interval: 1, parkour_enabled: parkour, ..DmdConfig::default() };
        let (mut f, z, g1) = gap_scene("pt9-cost", Some(cfg), 60, MobKind::Zombie);
        let (g0, z0) = (g1 - 2, f.z0);
        f.edit(|w| {
            for zz in z0 - 4..=z0 + 4 {
                for x in g0..g1 {
                    w.set_block_with_metadata(x, TOP, zz, 11, 0, 2);
                }
            }
        });
        f.run(120, |_| false);
        let s0 = f.searches();
        let t0 = std::time::Instant::now();
        f.run(300, |_| false);
        let _ = z;
        (t0.elapsed().as_secs_f64() * 1000.0 / 300.0, f.searches() - s0)
    };
    let (off, _) = run(false);
    let (on, searches) = run(true);
    eprintln!("tick {off:.3} ms with parkour off, {on:.3} ms with a search every tick ({searches} searches): {:.3} ms per search", (on - off) * 300.0 / searches.max(1) as f64);
}

#[test]
fn a_mob_walks_the_flooded_route_around_a_pit_to_the_take_off_cell() {
    // the take-off is not where the mob stands: an L-shaped platform, the gap at the far end of the arm, the player beyond it. The mob
    // starts at the corner of the L, so the route to the take-off cell turns once.
    let mut f = setup("pt9-route", Some(DmdConfig::default()), 40);
    let (x0, z0) = (f.x0, f.z0);
    f.edit(|w| {
        // the arm along z (3 wide) from the start to the north, then the arm along x to the gap
        for x in x0 - 14..=x0 - 12 {
            for z in z0 - 2..=z0 + 8 {
                w.set_block_with_metadata(x, TOP, z, 1, 0, 2);
            }
        }
        for x in x0 - 14..x0 - 3 {
            for z in z0 + 6..=z0 + 8 {
                w.set_block_with_metadata(x, TOP, z, 1, 0, 2);
            }
        }
        // platform B across a 2-gap at the end of the x arm, level with alice
        for x in x0 - 1..=x0 + 6 {
            for z in z0 + 4..=z0 + 10 {
                w.set_block_with_metadata(x, TOP, z, 1, 0, 2);
            }
        }
    });
    let t = f.tick_no();
    f.host.server.teleport_player_at(f.alice_idx, t, (x0 + 3) as f64 + 0.5, (TOP + 1) as f64, (z0 + 7) as f64 + 0.5, 0.0, 0.0);
    let z = f.add_mob_at(MobKind::Zombie, (x0 - 13) as f64 + 0.5, (TOP + 1) as f64, z0 as f64 + 0.5);
    f.run(600, |f| f.alive(z) && f.mob(z).base.x > (x0 - 1) as f64);
    assert!(f.alive(z) && f.mob(z).base.x > (x0 - 1) as f64, "across: x = {}", f.mob(z).base.x);
    assert!(f.leaps() >= 1);
}
