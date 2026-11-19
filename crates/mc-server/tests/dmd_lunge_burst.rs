//! DMD-5 / DMD-6 (Dynamic Mob Difficulty): the creeper lunge and the skeleton burst. Synthetic worlds through the server's own entry
//! points (no golden): a superflat world at night, alice at a chosen experience level, a creeper or a skeleton in sight of her.
//!
//! Covered: a lit creeper lunges at a level-35 player once its fuse reached `lunge.min-fuse-ticks` and respects the cooldown, not
//! at level 34, not outside the distance window, not in the air, not with the extension off or `lunge.enabled=false`, and it draws the
//! extension's Random for `lunge.chance` only then; a level-45 skeleton fires `burst.shots` arrows `burst.interval-ticks` apart and
//! reloads `burst.extra-cooldown-ticks` longer, a level-44 one keeps vanilla's cadence, a wither skeleton never bursts, a burst is
//! dropped when the target leaves the skeleton's sight, the follow-up arrows are scaled and every arrow carries the arrow damage bonus.

use mc_core::dmd_ext::DmdConfig;
use mc_core::entity::{Entity, MobKind, PathMob};
use mc_server::host::{Host, HostConfig};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-dmdlb-{tag}-{}-{n}", std::process::id()));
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
    seen_arrows: HashSet<u64>,
}

/// A superflat world on Normal at night, no natural spawning, the extension on (`cfg`) or off, and the player "alice" at `level`.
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
        ..HostConfig::integrated(tmp.0.join("world"), "dmdlb", 0, 2, tmp.0.clone())
    };
    let mut host = Host::open(hc, |_, _| {}).expect("the world opens");
    host.server.net().net_mode = false;
    host.server.net().arbitrary_attr_hashes = true;
    host.server.world.day_time = 15000;
    host.server.world.do_mob_spawning = false;
    host.server.world.math_random = mc_jvm::JavaRandom::new(4242);
    let idx = host.server.login("alice");
    let alice = host.server.net().players[idx].eid;
    let mut f = Fix { host, _tmp: tmp, alice, seen_arrows: HashSet::new() };
    for _ in 0..3 {
        f.host.server.tick();
    }
    f.edit(|w| {
        let Some(Entity::Player(p)) = w.entity_map.get_mut(&alice) else { panic!("no player") };
        p.xp_level = level;
    });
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

    /// Adds a mob of `kind` `dx` blocks east and `dy` above alice's feet.
    fn add_mob(&mut self, kind: MobKind, dx: f64, dy: f64, equip: &[(usize, i32)]) -> u64 {
        let (x, y, z) = self.alice_pos();
        let (mx, my) = (x + dx, y + dy);
        let w = &mut self.host.server.world;
        let mut m = w.new_animal(kind, mx, my, z);
        mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, mx, my, z, 0.0, 0.0);
        for &(slot, item) in equip {
            mc_core::world::World::mob_set_equipment(&mut m, slot, Some(mc_core::item::ItemStack::new(item, 1, 0)));
        }
        let before: HashSet<u64> = self.host.server.world.entity_map.keys().copied().collect();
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

    fn mob_alive(&self, id: u64) -> bool {
        matches!(self.host.server.world.entity_map.get(&id), Some(Entity::PathMob(_)))
    }

    /// The arrows added since the last call: `(id, damage)`.
    fn new_arrows(&mut self) -> Vec<(u64, f64)> {
        let mut out = Vec::new();
        for (id, e) in &self.host.server.world.entity_map {
            if let Entity::Arrow(a) = e {
                if self.seen_arrows.insert(*id) {
                    out.push((*id, a.damage));
                }
            }
        }
        out.sort_by_key(|a| a.0);
        out
    }

    fn dmd_seed(&self) -> i64 {
        self.host.server.world.dmd.as_deref().expect("the extension is on").random.internal_seed()
    }

    /// Keeps alice alive and unhurt.
    fn heal(&mut self) {
        let alice = self.alice;
        self.edit(|w| {
            if let Some(Entity::Player(p)) = w.entity_map.get_mut(&alice) {
                p.living.health = 20.0;
            }
        });
    }

    /// Ticks until the mob has an attack target (at most 20 ticks).
    fn settle(&mut self, id: u64) {
        for _ in 0..20 {
            if self.mob(id).mob.attack_target.is_some() {
                return;
            }
            self.tick();
        }
        panic!("the mob never picked a target");
    }

    /// Lights the creeper's fuse at `fuse` (the ignite goal keeps it burning while the player is in sight within 7 blocks).
    fn light(&mut self, id: u64, fuse: i32) {
        self.edit(|w| {
            if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
                m.living.creeper_fuse = Some(fuse);
                m.living.creeper_dir = 1;
            }
        });
    }
}

fn lunge_cfg() -> DmdConfig {
    DmdConfig::default()
}

/// Runs `n` ticks with the creeper's fuse set to `fuse` before each (the creeper's own tick adds 1 before its goals run, so the ignite
/// goal sees `fuse + 1`); returns the ticks (1-based) at which a lunge happened (the
/// cooldown was set) and the creeper's fuse at that tick.
fn lunges(f: &mut Fix, c: u64, fuse: i32, n: usize) -> Vec<usize> {
    let cd = f.host.server.world.dmd.as_deref().unwrap().config.lunge_cooldown_ticks;
    let mut out = Vec::new();
    for i in 1..=n {
        f.light(c, fuse);
        f.heal();
        f.tick();
        if !f.mob_alive(c) {
            break;
        }
        if f.mob(c).dmd.unwrap().lunge_cooldown == cd {
            out.push(i);
        }
    }
    out
}

#[test]
fn a_lit_creeper_lunges_at_a_level_35_player_from_a_fuse_of_10_and_rises() {
    let mut f = setup("lunge35", Some(lunge_cfg()), 35);
    let c = f.add_mob(MobKind::Creeper, 4.0, 0.0, &[]);
    f.settle(c);
    assert!(f.mob(c).dmd.unwrap().lunge, "level 35 unlocks the lunge");
    let ground = f.mob(c).base.y;
    // the fuse below the minimum: nothing
    // (the goal selector starts the ignite goal on every third tick: a few ticks per check)
    assert!(lunges(&mut f, c, 8, 4).is_empty(), "fuse 9 < 10");
    assert!((f.mob(c).base.y - ground).abs() < 0.01);
    // at 10 the creeper leaps, once, and leaves the ground
    let at = lunges(&mut f, c, 9, 4);
    assert_eq!(at.len(), 1, "fuse 10, target about 4 blocks away: {at:?}");
    assert!(f.mob(c).base.y > ground + 0.05, "the lunge lifts the creeper");
    assert!(f.mob(c).base.x < f.alice_pos().0 + 4.0, "and carries it toward alice");
}

#[test]
fn the_cooldown_is_respected_across_a_fuse_that_is_lit_again() {
    // min-distance 0 so the creeper that landed beside alice may lunge again as soon as the cooldown allows
    let cfg = DmdConfig { lunge_min_distance: 0.0, lunge_cooldown_ticks: 30, ..lunge_cfg() };
    let mut f = setup("lungecd", Some(cfg), 50);
    let c = f.add_mob(MobKind::Creeper, 4.0, 0.0, &[]);
    f.settle(c);
    let at = lunges(&mut f, c, 12, 100);
    assert!(at.len() >= 2, "the fuse is lit again and again: several lunges, got {at:?}");
    for w in at.windows(2) {
        assert!(w[1] - w[0] >= 30, "the cooldown of 30 ticks holds: {at:?}");
    }
    // with the default 80 ticks, a single one within 60 ticks
    let mut f = setup("lungecd80", Some(DmdConfig { lunge_min_distance: 0.0, ..lunge_cfg() }), 50);
    let c = f.add_mob(MobKind::Creeper, 4.0, 0.0, &[]);
    f.settle(c);
    assert_eq!(lunges(&mut f, c, 12, 60).len(), 1);
}

#[test]
fn no_lunge_below_the_unlock_level_outside_the_window_in_the_air_or_with_the_switches_off() {
    // level 34
    let mut f = setup("lunge34", Some(lunge_cfg()), 34);
    let c = f.add_mob(MobKind::Creeper, 4.0, 0.0, &[]);
    f.settle(c);
    assert!(!f.mob(c).dmd.unwrap().lunge);
    assert!(lunges(&mut f, c, 12, 15).is_empty());
    // lunge.enabled = false
    let mut f = setup("lungeoff", Some(DmdConfig { lunge_enabled: false, ..lunge_cfg() }), 60);
    let c = f.add_mob(MobKind::Creeper, 4.0, 0.0, &[]);
    f.settle(c);
    assert!(lunges(&mut f, c, 12, 15).is_empty());
    // the extension off: no state at all, and the creeper stays on the ground until it blows
    let mut f = setup("lungeext", None, 60);
    let c = f.add_mob(MobKind::Creeper, 4.0, 0.0, &[]);
    f.settle(c);
    assert!(f.mob(c).dmd.is_none());
    let ground = f.mob(c).base.y;
    for _ in 0..10 {
        f.light(c, 12);
        f.heal();
        f.tick();
        assert!(f.mob_alive(c) && f.mob(c).base.y <= ground + 0.001, "vanilla creepers do not leap");
    }
    // closer than 2 blocks (the creeper stands 1.5 blocks away): no lunge while the fuse burns
    let mut f = setup("lungenear", Some(lunge_cfg()), 60);
    let c = f.add_mob(MobKind::Creeper, 1.5, 0.0, &[]);
    f.settle(c);
    assert!(lunges(&mut f, c, 12, 2).is_empty(), "1.5 < min-distance 2.0");
    // farther than 6 blocks (6.9, still within the 7 of the fuse)
    let mut f = setup("lungefar", Some(lunge_cfg()), 60);
    let c = f.add_mob(MobKind::Creeper, 6.9, 0.0, &[]);
    f.settle(c);
    assert!(lunges(&mut f, c, 12, 2).is_empty(), "6.9 > max-distance 6.0");
    // in the air: dropped from 4 blocks up, the first ticks of the fall
    let mut f = setup("lungeair", Some(lunge_cfg()), 60);
    let c = f.add_mob(MobKind::Creeper, 4.0, 4.0, &[]);
    f.settle(c);
    assert!(!f.mob(c).base.on_ground);
    assert!(lunges(&mut f, c, 12, 3).is_empty(), "no lunge off the ground");
}

#[test]
fn the_chance_draws_the_extensions_random_only_below_1_and_only_when_a_lunge_is_otherwise_allowed() {
    // chance 1.0: no draw
    let mut f = setup("chance1", Some(lunge_cfg()), 60);
    let c = f.add_mob(MobKind::Creeper, 4.0, 0.0, &[]);
    f.settle(c);
    let before = f.dmd_seed();
    assert_eq!(lunges(&mut f, c, 12, 4).len(), 1);
    assert_eq!(f.dmd_seed(), before, "chance 1.0 draws nothing");
    // chance 0.5: a fuse below the minimum draws nothing, an eligible tick draws once
    let mut f = setup("chance05", Some(DmdConfig { lunge_chance: 0.5, ..lunge_cfg() }), 60);
    let c = f.add_mob(MobKind::Creeper, 4.0, 0.0, &[]);
    f.settle(c);
    let before = f.dmd_seed();
    assert!(lunges(&mut f, c, 5, 4).is_empty());
    assert_eq!(f.dmd_seed(), before, "not eligible: no draw");
    for _ in 0..4 {
        f.light(c, 12);
        f.heal();
        f.tick();
    }
    assert_ne!(f.dmd_seed(), before, "an eligible tick draws the chance");
}

/// A level-`level` alice and a bow skeleton `dx` blocks east of her; runs until `volleys` arrows were seen or `max` ticks passed and
/// returns the tick (1-based) of every new arrow with its damage.
fn arrows(tag: &str, cfg: Option<DmdConfig>, level: i32, dx: f64, max: usize) -> Vec<(usize, f64)> {
    let mut f = setup(tag, cfg, level);
    f.add_mob(MobKind::Skeleton, dx, 0.0, &[(0, 261)]);
    let mut out = Vec::new();
    for n in 1..=max {
        f.heal();
        f.tick();
        for (_, damage) in f.new_arrows() {
            out.push((n, damage));
        }
    }
    out
}

#[test]
fn a_level_45_skeleton_fires_three_arrows_six_ticks_apart_and_reloads_30_ticks_longer() {
    let burst = arrows("burst45", Some(DmdConfig::default()), 45, 10.0, 220);
    let vanilla = arrows("burst44", Some(DmdConfig::default()), 44, 10.0, 220);
    assert!(vanilla.len() >= 3, "level 44 shoots: {vanilla:?}");
    // level 44: one arrow per volley, every `cooldown` ticks, the same spacing between all
    let gaps: Vec<usize> = vanilla.windows(2).map(|w| w[1].0 - w[0].0).collect();
    assert!(gaps.iter().all(|g| *g > 12), "single shots, got ticks {vanilla:?}");
    // level 45: T, T+6, T+12, then the next volley after the same cooldown + 30
    let ticks: Vec<usize> = burst.iter().map(|a| a.0).collect();
    assert!(ticks.len() >= 4, "two volleys within 220 ticks: {ticks:?}");
    let t = ticks[0];
    assert_eq!(&ticks[..3], &[t, t + 6, t + 12], "three arrows six ticks apart: {ticks:?}");
    let cooldown = gaps[0];
    assert_eq!(ticks[3] - t, cooldown + 30, "the next volley after vanilla's cooldown ({cooldown}) + 30: {ticks:?}");
}

#[test]
fn the_extension_off_or_a_wither_skeleton_never_bursts() {
    let off = arrows("burstoff", None, 60, 10.0, 160);
    let gaps: Vec<usize> = off.windows(2).map(|w| w[1].0 - w[0].0).collect();
    assert!(off.len() >= 2 && gaps.iter().all(|g| *g > 12), "vanilla cadence: {off:?}");
    let none = arrows("burstswitch", Some(DmdConfig { burst_enabled: false, ..DmdConfig::default() }), 60, 10.0, 160);
    let gaps: Vec<usize> = none.windows(2).map(|w| w[1].0 - w[0].0).collect();
    assert!(none.len() >= 2 && gaps.iter().all(|g| *g > 12), "burst.enabled=false: {none:?}");
    // a wither skeleton (index 2; the real one fights with a sword) is never burst-eligible, whatever its goals
    let mut f = setup("burstwither", Some(DmdConfig::default()), 60);
    let w = f.add_mob(MobKind::Skeleton, 10.0, 0.0, &[]);
    f.edit(|world| {
        if let Some(Entity::PathMob(m)) = world.entity_map.get_mut(&w) {
            m.skeleton_type = 1;
        }
    });
    for _ in 0..60 {
        f.heal();
        f.tick();
    }
    let st = f.mob(w).dmd.unwrap();
    assert_eq!((st.mob, st.burst, st.burst_left), (2, false, 0));
}

#[test]
fn a_burst_is_dropped_when_the_target_leaves_the_skeletons_sight() {
    let mut f = setup("burstwall", Some(DmdConfig::default()), 45);
    let s = f.add_mob(MobKind::Skeleton, 10.0, 0.0, &[(0, 261)]);
    let mut first = None;
    for _ in 0..200 {
        f.heal();
        f.tick();
        if !f.new_arrows().is_empty() {
            first = Some(());
            break;
        }
    }
    assert!(first.is_some(), "the first arrow");
    assert_eq!(f.mob(s).dmd.unwrap().burst_left, 2, "two follow-ups are pending");
    // a stone wall right in front of the skeleton (west of it): alice is out of sight from the next tick
    let (ax, ay, az) = f.alice_pos();
    let (sx, sz) = (f.mob(s).base.x.floor() as i32 - 1, az.floor() as i32);
    let by = ay.floor() as i32;
    f.edit(|w| {
        for dz in -3..=3 {
            for y in by - 1..=by + 4 {
                w.set_block_with_metadata(sx, y, sz + dz, 1, 0, 2);
            }
        }
    });
    let _ = ax;
    for _ in 0..8 {
        f.heal();
        f.tick();
    }
    assert!(f.new_arrows().is_empty(), "no follow-up arrow through the wall");
    assert_eq!(f.mob(s).dmd.unwrap().burst_left, 0, "the burst was dropped");
}

#[test]
fn follow_up_arrows_are_scaled_and_every_arrow_carries_the_arrow_damage_bonus() {
    // damage.arrows on vs off, the same world: every arrow's damage differs by exactly (1 + bonus)
    let on = arrows("dmgon", Some(DmdConfig::default()), 45, 10.0, 130);
    let off = arrows("dmgoff", Some(DmdConfig { damage_arrows: false, ..DmdConfig::default() }), 45, 10.0, 130);
    assert_eq!(on.len(), off.len());
    assert!(on.len() >= 3);
    let cfg = DmdConfig::default();
    let bonus = mc_core::dmd_ext::Unlocks::for_level(&cfg, 45).damage;
    assert!(bonus > 0.0);
    for (a, b) in on.iter().zip(off.iter()) {
        assert_eq!(a.0, b.0);
        assert!((a.1 / b.1 - (1.0 + bonus)).abs() < 1e-9, "{a:?} vs {b:?}");
    }
    // burst.damage-scale: the follow-ups only
    let plain = arrows("dmgscale1", Some(DmdConfig::default()), 45, 10.0, 130);
    let scaled = arrows("dmgscale3", Some(DmdConfig { burst_damage_scale: 3.0, ..DmdConfig::default() }), 45, 10.0, 130);
    assert_eq!(plain.len(), scaled.len());
    assert_eq!(plain[0], scaled[0], "the first arrow is a normal shot");
    for i in 1..3 {
        assert!((scaled[i].1 / plain[i].1 - 3.0).abs() < 1e-9, "follow-up {i}: {:?} vs {:?}", scaled[i], plain[i]);
    }
}
