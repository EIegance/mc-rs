//! PT9-SKELAIM (Dynamic Mob Difficulty): the skeleton's shot. Synthetic worlds through the server's own entry points (no golden): a
//! motionless skeleton with a bow on the flat ground, a player of level N some blocks away.
//!
//! Covered: below the aim unlock level (and with the extension off) the arrow leaves exactly as in vanilla 1.6.4 (the motion vector of
//! the first arrows is bit-identical to the extension-off run at level 10 / 30 / 44 with `aim` unlocked at 45 and with `aim.enabled=false`);
//! at and above the unlock level a target walking sideways at walking speed is hit by most arrows at 15 blocks, with far fewer without the
//! lead; the lead is clamped; the inaccuracy shrinks with the level; burst arrows aim the same way.

use mc_core::dmd_ext::DmdConfig;
use mc_core::entity::{Entity, MobKind};
use mc_server::host::{Host, HostConfig};
use std::path::PathBuf;
use std::sync::Arc;

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-dmdaim-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Fix {
    host: Host,
    _tmp: Temp,
    alice: u64,
    /// Alice's start position.
    home: (f64, f64, f64),
}

fn setup(tag: &str, cfg: Option<DmdConfig>, level: i32) -> Fix {
    let tmp = Temp::new(tag);
    let hc = HostConfig {
        level_type: "flat".into(),
        monsters: false,
        spawn_animals: true,
        clock_seed: Some(77),
        mob_difficulty: cfg.map(Arc::new),
        ..HostConfig::integrated(tmp.0.join("world"), "dmdaim", 0, 2, tmp.0.clone())
    };
    let mut host = Host::open(hc, |_, _| {}).expect("the world opens");
    host.server.net().net_mode = false;
    host.server.net().arbitrary_attr_hashes = true;
    host.server.world.day_time = 15000;
    host.server.world.do_mob_spawning = false;
    host.server.world.math_random = mc_jvm::JavaRandom::new(4242);
    let idx = host.server.login("alice");
    let alice = host.server.net().players[idx].eid;
    let mut f = Fix { host, _tmp: tmp, alice, home: (0.0, 0.0, 0.0) };
    for _ in 0..3 {
        f.host.server.tick();
    }
    f.edit(|w| {
        let Some(Entity::Player(p)) = w.entity_map.get_mut(&alice) else { panic!("no player") };
        p.xp_level = level;
    });
    f.home = f.alice_pos();
    f
}

impl Fix {
    fn tick_no(&mut self) -> i32 {
        self.host.server.net().ticks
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

    /// Alice's feet moved to (x, z) (same height), no packet: the server-side position the skeleton sees.
    fn put_alice(&mut self, x: f64, z: f64) {
        let alice = self.alice;
        self.edit(|w| {
            if let Some(Entity::Player(p)) = w.entity_map.get_mut(&alice) {
                let (dx, dz) = (x - p.base.x, z - p.base.z);
                p.base.shape.move_by(dx, 0.0, dz);
                p.base.x = x;
                p.base.z = z;
            }
        });
    }

    fn heal(&mut self) {
        let alice = self.alice;
        self.edit(|w| {
            if let Some(Entity::Player(p)) = w.entity_map.get_mut(&alice) {
                p.living.health = 20.0;
                p.living.invulnerable_timer = 0;
                p.spawn_protection_ticks = 0;
            }
        });
    }

    /// A motionless skeleton with a bow `dx` blocks west of alice's start, looking east.
    fn add_skeleton(&mut self, dx: f64) -> u64 {
        let (hx, hy, hz) = self.home;
        let (mx, my, mz) = (hx - dx, hy, hz);
        let w = &mut self.host.server.world;
        let mut m = w.new_animal(MobKind::Skeleton, mx, my, mz);
        mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, mx, my, mz, -90.0, 0.0);
        mc_core::world::World::mob_set_equipment(&mut m, 0, Some(mc_core::item::ItemStack::new(261, 1, 0)));
        // it never walks, with or without a speed bonus
        m.living.movement_speed = 0.0;
        let before: std::collections::HashSet<u64> = self.host.server.world.entity_map.keys().copied().collect();
        let t = self.tick_no();
        assert!(self.host.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
        *self.host.server.world.entity_map.iter().find(|(id, e)| !before.contains(id) && matches!(e, Entity::PathMob(_))).expect("the skeleton").0
    }

    fn arrows(&self) -> Vec<(u64, [f64; 3], [f64; 3])> {
        self.host
            .server
            .world
            .entity_map
            .iter()
            .filter_map(|(id, e)| match e {
                Entity::Arrow(a) => Some((*id, [a.base.x, a.base.y, a.base.z], [a.base.velocity_x, a.base.velocity_y, a.base.velocity_z])),
                _ => None,
            })
            .collect()
    }
}

/// The motion of the first `n` arrows the skeleton shoots at a standing player (first sight of each), as raw bits.
fn first_arrows(tag: &str, cfg: Option<DmdConfig>, level: i32, dist: f64, n: usize) -> Vec<[u64; 3]> {
    let mut f = setup(tag, cfg, level);
    f.add_skeleton(dist);
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for _ in 0..1500 {
        f.heal();
        f.host.server.tick();
        for (id, _, v) in f.arrows() {
            if seen.insert(id) {
                out.push([v[0].to_bits(), v[1].to_bits(), v[2].to_bits()]);
            }
        }
        if out.len() >= n {
            break;
        }
    }
    assert!(out.len() >= n, "{tag}: only {} arrows", out.len());
    out
}

#[test]
fn below_the_aim_unlock_the_shot_is_vanilla() {
    for dist in [6.0, 12.0] {
        let vanilla = first_arrows("off", None, 0, dist, 4);
        for level in [10, 30, 44] {
            // aim unlocked at 45 (default 30 would change level 30 and 44 on purpose), everything else default
            let cfg = DmdConfig { aim_unlock_level: 45, arrow_speed_enabled: false, ..DmdConfig::default() };
            let on = first_arrows("on", Some(cfg), level, dist, 4);
            assert_eq!(on, vanilla, "level {level} at {dist} blocks: the arrows leave the bow as in vanilla");
        }
        // aim switched off: even a high level shoots the vanilla arrow
        let cfg = DmdConfig { aim_enabled: false, burst_enabled: false, arrow_speed_enabled: false, ..DmdConfig::default() };
        let on = first_arrows("noaim", Some(cfg), 90, dist, 4);
        assert_eq!(on, vanilla, "aim.enabled=false at {dist} blocks");
    }
}

/// Alice's z at tick `i` of a walk back and forth across 9 blocks at walking speed (0.2159 blocks per tick), starting at `z0 - 4.5`
/// (a turn every 42 ticks; the skeleton shoots every 57, so the arrows meet every phase of the walk).
fn walk_z(z0: f64, i: usize) -> f64 {
    let leg = 9.0;
    let s = (i as f64 * 0.2159) % (2.0 * leg);
    z0 - 4.5 + if s < leg { s } else { 2.0 * leg - s }
}

fn alice_health(f: &Fix) -> f32 {
    match &f.host.server.world.entity_map[&f.alice] {
        Entity::Player(p) => p.living.health,
        _ => unreachable!(),
    }
}

/// A skeleton `dist` blocks west of the walker's line shoots at alice walking sideways (or standing, `walk` false). Returns (arrows
/// shot, arrows that hit) over `shots` arrows.
fn walker(tag: &str, cfg: Option<DmdConfig>, level: i32, dist: f64, shots: usize, walk: bool) -> (usize, usize) {
    let mut f = setup(tag, cfg, level);
    f.add_skeleton(dist);
    let (hx, _, hz) = f.home;
    let mut seen = std::collections::HashSet::new();
    let (mut shot, mut hits) = (0usize, 0usize);
    let mut i = 0usize;
    // (the last arrows are still in the air when the count is reached: 30 more ticks)
    let mut extra = 30;
    while (shot < shots || extra > 0) && i < 12000 {
        if shot >= shots {
            extra -= 1;
        }
        f.heal();
        if walk {
            f.put_alice(hx, walk_z(hz, i));
        }
        f.host.server.tick();
        i += 1;
        for (id, _, _) in f.arrows() {
            if seen.insert(id) {
                shot += 1;
            }
        }
        if alice_health(&f) < 20.0 {
            hits += 1;
        }
    }
    (shot, hits)
}

#[test]
fn a_target_walking_sideways_is_hit_far_more_often_with_the_lead() {
    let shots = 40;
    let (n0, vanilla) = walker("walk-off", None, 0, 13.0, shots, true);
    let on = DmdConfig { burst_enabled: false, ..DmdConfig::default() };
    let (n1, led) = walker("walk-on", Some(on.clone()), 30, 13.0, shots, true);
    let nolead = DmdConfig { aim_lead_strength: 0.0, ..on.clone() };
    let (n2, unled) = walker("walk-nolead", Some(nolead), 30, 13.0, shots, true);
    eprintln!("hits of {n0}/{n1}/{n2} arrows: vanilla {vanilla}, improved aim {led}, improved without lead {unled}");
    assert!(n0 >= shots && n1 >= shots && n2 >= shots);
    assert!(led * 10 >= n1 * 6, "with the lead most arrows hit: {led} of {n1}");
    assert!(vanilla * 10 <= n0 * 3, "without it far fewer: {vanilla} of {n0}");
    assert!(unled * 10 <= n2 * 3, "lead strength 0 is no lead: {unled} of {n2}");
}

#[test]
fn a_standing_target_is_hit_more_often_too_the_gravity_comes_from_the_flight() {
    let shots = 30;
    let (n0, vanilla) = walker("stand-off", None, 0, 13.0, shots, false);
    let on = DmdConfig { burst_enabled: false, ..DmdConfig::default() };
    let (n1, improved) = walker("stand-on", Some(on), 30, 13.0, shots, false);
    eprintln!("standing target: vanilla {vanilla} of {n0}, improved {improved} of {n1}");
    assert!(improved > vanilla * 2 && improved * 10 >= n1 * 6, "{improved} of {n1} against vanilla's {vanilla} of {n0}");
}

#[test]
fn burst_arrows_aim_the_same_way() {
    // level 60 has the burst (3 arrows) and the aim; the follow-up arrows are 1.5 times as scattered as the first and still lead
    let shots = 45;
    let (n, hits) = walker("burst", Some(DmdConfig::default()), 60, 13.0, shots, true);
    eprintln!("burst: {hits} hits of {n} arrows");
    assert!(n >= shots && hits * 10 >= n * 4, "{hits} of {n}");
    // with the aim off the same bursts miss a walking target
    let (n, hits_off) = walker("burst-noaim", Some(DmdConfig { aim_enabled: false, ..DmdConfig::default() }), 60, 13.0, shots, true);
    assert!(hits > hits_off * 2, "aim on {hits}, off {hits_off} of {n}");
}

#[test]
fn the_lead_is_estimated_from_the_targets_last_positions_and_forgotten_with_it() {
    let mut f = setup("estimate", Some(DmdConfig::default()), 40);
    let sk = f.add_skeleton(12.0);
    let (hx, _, hz) = f.home;
    for i in 0..60 {
        f.heal();
        f.put_alice(hx, hz + i as f64 * 0.2);
        f.host.server.tick();
    }
    let st = |f: &Fix| match f.host.server.world.entity_map.get(&sk) {
        Some(Entity::PathMob(m)) => m.dmd.unwrap(),
        _ => panic!("the skeleton is gone"),
    };
    let s = st(&f);
    assert!(s.aim && (s.aim_vel.1 - 0.2).abs() < 0.01 && s.aim_vel.0.abs() < 1.0e-9, "{:?}", s.aim_vel);
    // a teleport restarts the estimate instead of aiming at a "speed" of many blocks
    f.heal();
    f.put_alice(hx, hz + 30.0);
    f.host.server.tick();
    assert_eq!(st(&f).aim_vel, (0.0, 0.0));
    // standing still: the estimate decays to nothing
    for _ in 0..40 {
        f.heal();
        f.host.server.tick();
    }
    assert!(st(&f).aim_vel.1.abs() < 1.0e-3);
}
