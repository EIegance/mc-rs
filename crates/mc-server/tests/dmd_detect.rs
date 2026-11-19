//! DMD-4 (Dynamic Mob Difficulty): detection range and through-wall tracking. Synthetic worlds through the server's own entry points
//! (no golden): a superflat world at night, players at chosen experience levels, mobs of the kind under test.
//!
//! Covered: a skeleton (new AI) notices a high-level player from beyond vanilla's range and not a low-level one, each player is tested
//! against the range of his own level, a silverfish and a spider (old AI) do the same; a zombie keeps a target it lost behind a wall for
//! `tracking.memory-ticks` (vanilla: 60) and then drops it, its path targets in between are pings of the configured inaccuracy at the
//! configured interval, it drops the target at once beyond `tracking.max-distance`, and `tracking.hear-range` acquires a player
//! without line of sight.

use mc_core::dmd_ext::{DmdConfig, Unlocks};
use mc_core::entity::{Entity, MobKind, PathMob};
use mc_server::host::{Host, HostConfig};
use std::path::PathBuf;
use std::sync::Arc;

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-dmddetect-{tag}-{}-{n}", std::process::id()));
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
    /// (player index, entity id) of each logged-in player
    players: Vec<(usize, u64)>,
}

/// A superflat world on Normal at night, no natural spawning, with the extension on (`cfg`) or off (`None`), and the player "alice".
fn setup(tag: &str, cfg: Option<DmdConfig>) -> Fix {
    let tmp = Temp::new(tag);
    let hc = HostConfig {
        level_type: "flat".into(),
        monsters: false,
        spawn_animals: true,
        clock_seed: Some(77),
        mob_difficulty: cfg.clone().map(Arc::new),
        worldgen: None,
        worldgen_bounds: None,
        content_packs: false,
        ..HostConfig::integrated(tmp.0.join("world"), "dmddetect", 0, 2, tmp.0.clone())
    };
    let mut host = Host::open(hc, |_, _| {}).expect("the world opens");
    host.server.net().net_mode = false;
    host.server.net().arbitrary_attr_hashes = true;
    host.server.world.day_time = 15000;
    host.server.world.do_mob_spawning = false;
    host.server.world.math_random = mc_jvm::JavaRandom::new(4242);
    let mut fix = Fix { host, _tmp: tmp, players: Vec::new() };
    fix.login("alice");
    for _ in 0..3 {
        fix.host.server.tick();
    }
    fix
}

impl Fix {
    fn tick_no(&mut self) -> i32 {
        self.host.server.net().ticks
    }

    fn login(&mut self, name: &str) -> (usize, u64) {
        let idx = self.host.server.login(name);
        let eid = self.host.server.net().players[idx].eid;
        self.players.push((idx, eid));
        (idx, eid)
    }

    fn tick(&mut self, n: usize) {
        for _ in 0..n {
            self.host.server.tick();
        }
    }

    fn edit(&mut self, f: impl FnOnce(&mut mc_core::world::World)) {
        let t = self.tick_no();
        self.host.server.world_edit_at(t, f);
    }

    fn set_level(&mut self, eid: u64, level: i32) {
        self.edit(|w| {
            let Some(Entity::Player(p)) = w.entity_map.get_mut(&eid) else { panic!("no player") };
            p.xp_level = level;
        });
    }

    fn player_pos(&self, eid: u64) -> (f64, f64, f64) {
        match &self.host.server.world.entity_map[&eid] {
            Entity::Player(p) => (p.base.x, p.base.y, p.base.z),
            _ => unreachable!(),
        }
    }

    /// Moves a player to `(dx, dz)` from alice's spot and lets it settle.
    fn place_player(&mut self, player: (usize, u64), dx: f64, dz: f64) {
        let (x, y, z) = self.player_pos(self.players[0].1);
        let t = self.tick_no();
        self.host.server.teleport_player_at(player.0, t, x + dx, y, z + dz, 0.0, 0.0);
    }

    /// Adds a mob of `kind` at `(dx, dz)` from alice and returns its entity id.
    fn add_mob(&mut self, kind: MobKind, dx: f64, dz: f64, equip: &[(usize, i32)]) -> u64 {
        let (x, y, z) = self.player_pos(self.players[0].1);
        let (mx, mz) = (x + dx, z + dz);
        let w = &mut self.host.server.world;
        let mut m = w.new_animal(kind, mx, y, mz);
        mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, mx, y, mz, 0.0, 0.0);
        for &(slot, item) in equip {
            mc_core::world::World::mob_set_equipment(&mut m, slot, Some(mc_core::item::ItemStack::new(item, 1, 0)));
        }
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

    fn dist(&self, a: u64, b: u64) -> f64 {
        let w = &self.host.server.world;
        let (pa, pb) = (w.entity_map[&a].base(), w.entity_map[&b].base());
        ((pa.x - pb.x).powi(2) + (pa.y - pb.y).powi(2) + (pa.z - pb.z).powi(2)).sqrt()
    }

    fn target(&self, mob: u64) -> Option<u64> {
        let m = self.mob(mob);
        if m.living.ai_enabled { m.mob.attack_target } else { m.mob.walk_target }
    }

    /// Ticks until the mob has a target (at most `max` ticks).
    fn run_until_target(&mut self, id: u64, max: usize) -> bool {
        for _ in 0..max {
            self.tick(1);
            if self.target(id).is_some() {
                return true;
            }
        }
        false
    }

    /// Fills the cube `lo..=hi` (block coordinates) with `block` (0 = air).
    fn fill(&mut self, lo: (i32, i32, i32), hi: (i32, i32, i32), block: i32) {
        self.edit(|w| {
            for x in lo.0..=hi.0 {
                for y in lo.1..=hi.1 {
                    for z in lo.2..=hi.2 {
                        w.set_block_with_metadata(x, y, z, block, 0, 2);
                    }
                }
            }
        });
    }

    /// Walls the player `eid` in (stone all around and on top, a one-block cell) or removes the walls again (`block` 0).
    fn cell(&mut self, eid: u64, block: i32) {
        let (x, y, z) = self.player_pos(eid);
        let (bx, by, bz) = (x.floor() as i32, y.floor() as i32, z.floor() as i32);
        // the ring one block out at the height of the player's feet and head, and the lid
        for dx in -1..=1 {
            for dz in -1..=1 {
                if (dx, dz) == (0, 0) {
                    self.fill((bx, by + 2, bz), (bx, by + 2, bz), block);
                    continue;
                }
                self.fill((bx + dx, by, bz + dz), (bx + dx, by + 2, bz + dz), block);
            }
        }
        self.fill((bx - 1, by + 2, bz - 1), (bx + 1, by + 2, bz + 1), block);
    }
}

const STONE: i32 = 1;

/// Alice at `level` in a world where she is the only player; a mob of `kind` `dx` blocks east of her.
fn one_player(tag: &str, cfg: DmdConfig, level: i32, kind: MobKind, dx: f64) -> (Fix, u64, u64) {
    let mut f = setup(tag, Some(cfg));
    let a = f.players[0].1;
    f.set_level(a, level);
    let m = f.add_mob(kind, dx, 0.0, &[]);
    (f, a, m)
}

#[test]
fn a_skeleton_notices_a_level_40_player_from_beyond_its_vanilla_range_and_not_a_level_10_one() {
    // detection: unlock 20, max 16, half 20 -> 8.0 blocks at level 40, none at level 10; a skeleton's range is 16
    let cfg = DmdConfig::default();
    assert_eq!(Unlocks::for_level(&cfg, 40).detection_blocks, 8.0);
    let (mut f, a, s) = one_player("skel40", cfg.clone(), 40, MobKind::Skeleton, 23.0);
    assert!(f.run_until_target(s, 60), "the skeleton targets the level-40 player");
    assert_eq!(f.target(s), Some(a));
    assert!(f.dist(s, a) > 16.0 + 4.0, "at {} blocks, beyond vanilla's 16 (the notice came before it closed in)", f.dist(s, a));
    assert_eq!(f.mob(s).living.follow_range(), 16.0 + 8.0, "and the follow range carries the bonus");

    let (mut f, _, s) = one_player("skel10", cfg, 10, MobKind::Skeleton, 23.0);
    assert!(!f.run_until_target(s, 90), "level 10: vanilla's range of 16 only");
    // (the skeleton never closes in without a target)
    assert!(f.mob(s).dmd.unwrap().detection == 0.0);
}

#[test]
fn the_extension_off_and_a_level_below_the_unlock_keep_vanillas_range() {
    let (mut f, ..) = {
        let mut f = setup("off", None);
        let a = f.players[0].1;
        f.set_level(a, 60);
        let s = f.add_mob(MobKind::Skeleton, 23.0, 0.0, &[]);
        (f, a, s)
    };
    let s = f.host.server.world.entity_map.iter().find_map(|(id, e)| matches!(e, Entity::PathMob(m) if m.kind == MobKind::Skeleton).then_some(*id)).unwrap();
    assert!(!f.run_until_target(s, 90), "extension off: a level-60 player is noticed at 16 only");
    assert!(f.mob(s).dmd.is_none());
    // level 19 is below the unlock level (20)
    let (mut f, _, s) = one_player("skel19", DmdConfig::default(), 19, MobKind::Skeleton, 23.0);
    assert!(!f.run_until_target(s, 90));
    // detection switched off
    let (mut f, _, s) = one_player("skeloff", DmdConfig { detection_enabled: false, ..DmdConfig::default() }, 60, MobKind::Skeleton, 23.0);
    assert!(!f.run_until_target(s, 90));
}

#[test]
fn each_player_is_tested_against_the_range_of_his_own_level() {
    let cfg = DmdConfig::default();
    // alice level 0 at 18 east (outside 16), bob level 60 at 20 east (range 16 + 10.67): only bob is a candidate
    let mut f = setup("two", Some(cfg.clone()));
    let (a, b) = (f.players[0], f.login("bob"));
    f.set_level(b.1, 60);
    f.place_player(b, 20.0, 0.0);
    f.tick(2);
    let s = f.add_mob(MobKind::Skeleton, -0.0, 0.0, &[]);
    // the skeleton at alice's spot would be inside her range: move her out instead
    f.place_player(a, -18.0, 0.0);
    f.tick(2);
    assert!(f.dist(s, a.1) > 17.9 && f.dist(s, b.1) > 19.9);
    assert!(f.run_until_target(s, 60));
    assert_eq!(f.target(s), Some(b.1), "the level-60 player at 20 blocks, not the level-0 one at 18");

    // the nearest candidate still wins: alice at 10 (inside vanilla's range), bob at 20
    let mut f = setup("two-near", Some(cfg));
    let (a, b) = (f.players[0], f.login("bob"));
    f.set_level(b.1, 60);
    f.place_player(b, 20.0, 0.0);
    f.tick(2);
    let s = f.add_mob(MobKind::Skeleton, 0.0, 0.0, &[]);
    f.place_player(a, -10.0, 0.0);
    f.tick(2);
    assert!(f.run_until_target(s, 60));
    assert_eq!(f.target(s), Some(a.1), "the nearest player of the candidates");
}

#[test]
fn the_old_ai_notices_a_high_level_player_from_farther_away_too() {
    // a silverfish looks 8 blocks; level 60 adds 16 * 40 / 60 = 10.67
    let (mut f, a, s) = one_player("fish60", DmdConfig::default(), 60, MobKind::Silverfish, 14.0);
    assert!(f.run_until_target(s, 30), "the silverfish targets the level-60 player at 14 blocks");
    assert_eq!(f.target(s), Some(a));
    assert!(f.mob(s).dmd.unwrap().detection > 10.0);
    let (mut f, _, s) = one_player("fish10", DmdConfig::default(), 10, MobKind::Silverfish, 14.0);
    assert!(!f.run_until_target(s, 60), "a level-10 player is only noticed within 8");
    // a spider (16 blocks, in the dark) at 20 blocks
    let (mut f, a, s) = one_player("spider60", DmdConfig::default(), 60, MobKind::Spider, 20.0);
    assert!(f.run_until_target(s, 30), "the spider targets the level-60 player at 20 blocks");
    assert_eq!(f.target(s), Some(a));
    let (mut f, _, s) = one_player("spider10", DmdConfig::default(), 10, MobKind::Spider, 20.0);
    assert!(!f.run_until_target(s, 60));
    // a sneaking player is noticed at four fifths of the sum: 8 + 10.67 = 18.67 -> 14.9 blocks; at 14 still, at 16 not
    for (dx, noticed) in [(14.0, true), (16.0, false)] {
        let (mut f, a, s) = one_player("fish-sneak", DmdConfig::default(), 60, MobKind::Silverfish, dx);
        f.edit(|w| match w.entity_map.get_mut(&a) {
            Some(Entity::Player(p)) => p.base.sneaking = true,
            _ => unreachable!(),
        });
        assert_eq!(f.run_until_target(s, 30), noticed, "sneaking, silverfish at {dx}");
    }
}

/// The zombie `z` is out of sight of alice `a` (walled in) from now on: ticks until it loses the target, at most `max`.
fn ticks_until_dropped(f: &mut Fix, z: u64, max: usize) -> Option<usize> {
    for n in 1..=max {
        f.tick(1);
        if f.target(z).is_none() {
            return Some(n);
        }
    }
    None
}

#[test]
fn a_zombie_keeps_tracking_a_player_behind_a_wall_for_the_memory_window_and_drops_it_after() {
    let cfg = DmdConfig::default();
    assert_eq!((cfg.tracking_unlock_level, cfg.tracking_memory_ticks, cfg.tracking_refresh_ticks, cfg.tracking_inaccuracy), (25, 200, 40, 3.0));
    let (mut f, a, z) = one_player("track30", cfg, 30, MobKind::Zombie, 9.0);
    assert!(f.run_until_target(z, 60));
    assert_eq!(f.target(z), Some(a));
    assert!(f.mob(z).dmd.unwrap().tracking, "level 30 unlocks tracking (25)");
    f.cell(a, STONE);
    // the ping history: every change of the ping position
    let mut pings: Vec<(usize, (f64, f64, f64))> = Vec::new();
    let mut dropped = None;
    for n in 1..=260 {
        f.tick(1);
        let st = f.mob(z).dmd.unwrap();
        if let Some(p) = st.ping_pos {
            if pings.last().map(|l| l.1) != Some(p) {
                pings.push((n, p));
            }
        }
        if f.target(z).is_none() {
            dropped = Some(n);
            break;
        }
    }
    let dropped = dropped.expect("the zombie gives up in the end");
    assert!((199..=205).contains(&dropped), "vanilla gives up at ~61, the level-30 target is remembered 200 ticks: dropped after {dropped}");
    // pings: the first right after vanilla's own window, then every 40 ticks
    let at: Vec<usize> = pings.iter().map(|p| p.0).collect();
    assert_eq!(at.len(), 4, "pings at {at:?}");
    assert!((60..=66).contains(&at[0]), "first ping after vanilla's window: {at:?}");
    for w in at.windows(2) {
        assert_eq!(w[1] - w[0], 40, "refresh interval: {at:?}");
    }
    // each ping is within the inaccuracy of alice's feet (x and z), never her exact position
    let (ax, ay, az) = f.player_pos(a);
    for (n, p) in &pings {
        assert!((p.0 - ax).abs() <= 3.0 && (p.2 - az).abs() <= 3.0, "ping {n} at {p:?} vs alice {ax},{az}");
        assert!(p.0 != ax || p.2 != az);
        assert!((p.1 - ay).abs() < 0.01, "at her feet level");
    }
    // the zombie never comes through the stone
    assert!(f.dist(z, a) > 1.5);
}

#[test]
fn without_the_unlock_the_zombie_gives_up_after_vanillas_60_ticks() {
    // level 24 is below the tracking unlock (25)
    let (mut f, a, z) = one_player("track24", DmdConfig { ai_enabled: false, ..DmdConfig::default() }, 24, MobKind::Zombie, 9.0);
    assert!(f.run_until_target(z, 60));
    assert!(!f.mob(z).dmd.unwrap().tracking);
    f.cell(a, STONE);
    let n = ticks_until_dropped(&mut f, z, 150).expect("dropped");
    assert!((59..=66).contains(&n), "vanilla: dropped after {n}");
    // the extension off: the same
    let mut f = setup("track-off", None);
    let a = f.players[0].1;
    f.set_level(a, 60);
    let z = f.add_mob(MobKind::Zombie, 9.0, 0.0, &[]);
    assert!(f.run_until_target(z, 60));
    f.cell(a, STONE);
    let n = ticks_until_dropped(&mut f, z, 150).expect("dropped");
    assert!((59..=66).contains(&n), "extension off: dropped after {n}");
    // tracking.enabled = false
    let (mut f, a, z) = one_player("track-disabled", DmdConfig { tracking_enabled: false, ai_enabled: false, ..DmdConfig::default() }, 60, MobKind::Zombie, 9.0);
    assert!(f.run_until_target(z, 60));
    f.cell(a, STONE);
    let n = ticks_until_dropped(&mut f, z, 150).expect("dropped");
    assert!((59..=66).contains(&n), "tracking disabled: dropped after {n}");
}

#[test]
fn seeing_the_player_again_resets_the_memory_window() {
    let (mut f, a, z) = one_player("track-reset", DmdConfig::default(), 30, MobKind::Zombie, 9.0);
    assert!(f.run_until_target(z, 60));
    f.cell(a, STONE);
    f.tick(150);
    assert!(f.target(z).is_some(), "still remembered after 150 ticks");
    assert!(f.mob(z).dmd.unwrap().unseen >= 140);
    f.cell(a, 0);
    f.tick(2);
    assert_eq!(f.mob(z).dmd.unwrap().unseen, 0, "in sight again");
    assert_eq!(f.mob(z).dmd.unwrap().ping_pos, None);
    f.cell(a, STONE);
    f.tick(150);
    assert!(f.target(z).is_some(), "a new window of 200: 150 more ticks are fine");
}

#[test]
fn an_unseen_target_beyond_the_max_distance_is_dropped_at_once() {
    // detection at level 30 is 16 * 10 / 30 = 5.33: a zombie (40) finds the player at 36 blocks
    let (mut f, a, z) = one_player("track-far", DmdConfig::default(), 30, MobKind::Zombie, 36.0);
    assert!(f.run_until_target(z, 60), "noticed at 36 blocks (40 + 5.33)");
    assert!(f.dist(z, a) > 33.0);
    f.cell(a, STONE);
    let n = ticks_until_dropped(&mut f, z, 20).expect("dropped at once, not after 200");
    assert!(n <= 4, "dropped after {n} ticks");
}

#[test]
fn hear_range_notices_a_walled_in_player_of_a_tracking_level() {
    let hear = DmdConfig { tracking_hear_range: 12.0, ..DmdConfig::default() };
    for (tag, cfg, level, heard) in [("hear", hear.clone(), 30, true), ("hear0", DmdConfig::default(), 30, false), ("hear-lvl", hear.clone(), 24, false)] {
        let mut f = setup(tag, Some(cfg));
        let a = f.players[0].1;
        f.set_level(a, level);
        f.cell(a, STONE);
        f.tick(2);
        let z = f.add_mob(MobKind::Zombie, 8.0, 0.0, &[]);
        assert_eq!(f.run_until_target(z, 60), heard, "{tag}");
        if heard {
            f.tick(100);
            assert!(f.target(z).is_some(), "a heard player is not dropped for being out of sight");
        }
    }
    // beyond the hear range: not noticed
    let mut f = setup("hear-far", Some(hear));
    let a = f.players[0].1;
    f.set_level(a, 30);
    f.cell(a, STONE);
    f.tick(2);
    let z = f.add_mob(MobKind::Zombie, 16.0, 0.0, &[]);
    assert!(!f.run_until_target(z, 60));
}

#[test]
fn the_extensions_own_random_serves_the_pings_and_vanillas_stays_untouched() {
    // two runs that differ only in the extension's inaccuracy draw: the mob's own Random is in the same state at the end of the
    // window, because the pings are drawn from the extension's Random (vanilla draws are the same count either way)
    let run = |inaccuracy: f64| {
        let cfg = DmdConfig { tracking_inaccuracy: inaccuracy, ..DmdConfig::default() };
        let (mut f, a, z) = one_player("track-rand", cfg, 30, MobKind::Zombie, 9.0);
        assert!(f.run_until_target(z, 60));
        f.cell(a, STONE);
        f.tick(100);
        (f.mob(z).living.random.internal_seed(), f.host.server.world.dmd.as_ref().unwrap().random.internal_seed())
    };
    let (mob_a, ext_a) = run(3.0);
    let (mob_b, ext_b) = run(0.5);
    assert_eq!(mob_a, mob_b, "the zombie's own Random does not depend on the pings");
    assert_eq!(ext_a, ext_b, "two draws per ping in both runs (the values differ, the count does not)");
}
