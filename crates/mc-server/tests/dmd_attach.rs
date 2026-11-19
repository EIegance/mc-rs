//! DMD-2 (Dynamic Mob Difficulty): the bonuses follow the target of a hostile mob. Synthetic worlds through the server's own entry points
//! (no golden): a superflat world at night, a player at a chosen experience level, a mob of the kind under test.
//!
//! Covered: the new AI (zombie, skeleton) and the old AI (silverfish, spider); a target found (the bonus is on in the tick the target
//! is picked), a target switch, a level change mid-fight, a target lost (creative), a config reload (the epoch), an exempt player and
//! level 0 (no modifier, no extra packet 44), the damage a hit deals, the skeleton's arrow, the NBT (nothing saved), kinds that are not
//! scaled and the extension off (`PathMob.dmd` stays `None`).

use mc_core::dmd_ext::{self, bonus, DmdConfig, Unlocks};
use mc_core::entity::{Entity, MobKind, PathMob};
use mc_server::host::{Host, HostConfig};
use std::path::PathBuf;
use std::sync::Arc;

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-dmdattach-{tag}-{}-{n}", std::process::id()));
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
    cfg: DmdConfig,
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
        ..HostConfig::integrated(tmp.0.join("world"), "dmdattach", 0, 2, tmp.0.clone())
    };
    let mut host = Host::open(hc, |_, _| {}).expect("the world opens");
    host.server.net().net_mode = false;
    host.server.net().arbitrary_attr_hashes = true;
    host.server.world.day_time = 15000;
    host.server.world.do_mob_spawning = false;
    host.server.world.math_random = mc_jvm::JavaRandom::new(4242);
    let mut fix = Fix { host, _tmp: tmp, cfg: cfg.unwrap_or_default(), players: Vec::new() };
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

    fn mob_mut(&mut self, id: u64) -> &mut PathMob {
        match self.host.server.world.entity_map.get_mut(&id) {
            Some(Entity::PathMob(m)) => m,
            _ => panic!("not a mob"),
        }
    }

    /// Packets with id 44 (entity attributes) about the mob `mob` sent to player `idx` so far.
    fn packets44(&mut self, idx: usize, mob: u64) -> usize {
        self.attr_packets(idx, mob).len()
    }

    /// The bytes of the packets with id 44 (entity attributes) about the mob `mob` sent to player `idx` so far.
    fn attr_packets(&mut self, idx: usize, mob: u64) -> Vec<Vec<u8>> {
        let nid = self.mob(mob).base.network_id;
        let about = |b: &Vec<u8>| b.len() >= 4 && i32::from_be_bytes([b[0], b[1], b[2], b[3]]) == nid;
        self.host.server.net().players[idx].sent.iter().filter(|s| s.id == 44).filter_map(|s| s.bytes.clone()).filter(about).collect()
    }

    /// Of those, the ones that carry the speed modifier of the extension (its UUID), as the amounts they list for it.
    fn dmd_speed_amounts(&mut self, idx: usize, mob: u64) -> Vec<f64> {
        let mut uuid = Vec::new();
        uuid.extend_from_slice(&dmd_ext::SPEED_UUID.0.to_be_bytes());
        uuid.extend_from_slice(&dmd_ext::SPEED_UUID.1.to_be_bytes());
        self.attr_packets(idx, mob)
            .iter()
            .filter_map(|b| b.windows(16).position(|w| w == uuid.as_slice()).map(|i| f64::from_be_bytes(b[i + 16..i + 24].try_into().unwrap())))
            .collect()
    }

    /// The level of the player `eid` for the bonuses: `None` for a creative or exempt player.
    fn scaled_level(&self, eid: u64) -> Option<i32> {
        let Entity::Player(p) = &self.host.server.world.entity_map[&eid] else { return None };
        let dmd = self.host.server.world.dmd.as_ref()?;
        if p.abilities.invulnerable || dmd.is_exempt(&p.name) {
            return None;
        }
        Some(dmd.config.effective_level(p.xp_level))
    }

    /// Asserts the mob carries exactly the modifiers of a target at `level` (`None`: none), for the kind's rules.
    fn assert_mods(&self, id: u64, level: Option<i32>, what: &str) {
        let m = self.mob(id);
        let cfg = &self.host.server.world.dmd.as_ref().expect("on").config;
        let u = level.map(|l| Unlocks::for_level(cfg, l));
        let mob = m.dmd.expect("a scaled mob has its state").mob;
        let nz = |v: f64| (v != 0.0).then_some(v);
        let want_speed = u.and_then(|u| nz(u.speed));
        let want_damage = u.and_then(|u| if dmd_ext::melee_scaled(mob) { nz(u.damage) } else { None });
        let want_follow = u.and_then(|u| if dmd_ext::new_ai(mob) { nz(u.detection_blocks) } else { None });
        let find = |l: &[mc_core::entity::AttrMod], id: (i64, i64)| l.iter().find(|a| a.id == id).map(|a| a.amount);
        assert_eq!(find(&m.living.speed_mods, dmd_ext::SPEED_UUID), want_speed, "{what}: speed");
        assert_eq!(find(&m.living.attack_mods, dmd_ext::DAMAGE_UUID), want_damage, "{what}: damage");
        assert_eq!(find(&m.living.follow_mods, dmd_ext::FOLLOW_UUID), want_follow, "{what}: follow range");
    }

    /// The tick-end invariant of a mob with an AI target: it carries the modifiers of exactly that target.
    fn assert_consistent(&self, id: u64, what: &str) {
        let m = self.mob(id);
        let target = if m.living.ai_enabled { m.mob.attack_target } else { m.mob.walk_target };
        let level = target.and_then(|t| self.scaled_level(t));
        self.assert_mods(id, level, what);
    }

    fn target(&self, id: u64) -> Option<u64> {
        let m = self.mob(id);
        if m.living.ai_enabled { m.mob.attack_target } else { m.mob.walk_target }
    }

    /// Ticks until the mob has a target (at most `max` ticks), asserting the invariant after every tick.
    fn run_until_target(&mut self, id: u64, max: usize) -> bool {
        for _ in 0..max {
            self.tick(1);
            self.assert_consistent(id, "while looking for a target");
            if self.target(id).is_some() {
                return true;
            }
        }
        false
    }
}

fn level_bonus(f: &Fix, level: i32) -> (f64, f64, f64) {
    let u = Unlocks::for_level(&f.cfg, level);
    (u.speed, u.damage, u.detection_blocks)
}

#[test]
fn a_zombie_gets_the_bonuses_of_its_target_in_the_tick_it_picks_it() {
    let mut f = setup("zombie", Some(DmdConfig::default()));
    let (a_idx, a) = f.players[0];
    f.set_level(a, 50);
    let z = f.add_mob(MobKind::Zombie, 7.0, 0.0, &[]);
    let baseline = f.packets44(a_idx, z);
    f.tick(1);
    assert!(f.mob(z).dmd.is_some(), "a scaled kind gets its state on its first tick");
    assert!(f.run_until_target(z, 60), "the zombie targets alice");
    assert_eq!(f.target(z), Some(a));
    // the bonuses of the level-50 player, exactly the curves
    let (speed, damage, follow) = level_bonus(&f, 50);
    assert_eq!(speed, bonus(&f.cfg.speed_curve(), 50));
    assert_eq!(damage, bonus(&f.cfg.damage_curve(), 50));
    assert!(speed > 0.0 && damage > 0.0 && follow > 0.0);
    f.assert_mods(z, Some(50), "level 50");
    assert_eq!(f.mob(z).dmd.unwrap().applied, Some((a, 50, 0)));
    // the attributes read the bonuses
    assert_eq!(f.mob(z).living.speed_attribute(), 0.23f32 as f64 + 0.23f32 as f64 * speed);
    assert_eq!(f.mob(z).living.attack_damage_value(), Some(3.0 + 3.0 * damage));
    assert_eq!(f.mob(z).living.follow_range(), 40.0 + follow);
    // one Packet 44 for the change, none while it stays
    f.tick(3);
    // (the zombie's first tick finds the target before its spawn packets are made: its two attribute packets list the bonus already)
    assert!(f.dmd_speed_amounts(a_idx, z).iter().all(|a| *a == speed) && !f.dmd_speed_amounts(a_idx, z).is_empty(), "the attribute packets list the new speed");
    let total = f.packets44(a_idx, z) - baseline;
    f.tick(6);
    assert_eq!(f.packets44(a_idx, z) - baseline, total, "and none while nothing changes");
    f.assert_consistent(z, "steady");
}

#[test]
fn the_hit_on_the_player_deals_the_scaled_damage() {
    let mut f = setup("hit", Some(DmdConfig::default()));
    let (_, a) = f.players[0];
    f.set_level(a, 50);
    let z = f.add_mob(MobKind::Zombie, 3.0, 0.0, &[]);
    let (_, damage, _) = level_bonus(&f, 50);
    let hp = |f: &Fix| match &f.host.server.world.entity_map[&a] {
        Entity::Player(p) => p.living.health,
        _ => unreachable!(),
    };
    let mut hit = None;
    for _ in 0..200 {
        let before = hp(&f);
        f.tick(1);
        f.assert_consistent(z, "chasing");
        if hp(&f) < before {
            hit = Some(before - hp(&f));
            break;
        }
    }
    let lost = hit.expect("the zombie hits alice");
    let want = (3.0 + 3.0 * damage) as f32;
    assert!((lost - want).abs() < 1e-3, "lost {lost}, expected {want}");
    assert!(want > 3.9, "a level-50 target takes about 4 from a zombie on Normal");
}

/// The attribute packets about the zombie in `scenario`'s timeline with the extension off (alice at level 60).
fn vanilla_attr_packets() -> usize {
    let mut f = setup("vanilla-attrs", None);
    let (a_idx, a) = f.players[0];
    f.set_level(a, 60);
    let z = f.add_mob(MobKind::Zombie, 7.0, 0.0, &[]);
    for _ in 0..60 {
        f.tick(1);
        if f.target(z).is_some() {
            break;
        }
    }
    assert!(f.target(z).is_some());
    f.tick(10);
    f.packets44(a_idx, z)
}

#[test]
fn a_level_zero_or_exempt_target_leaves_the_mob_exactly_vanilla() {
    for (tag, level, exempt) in [("lvl0", 0, false), ("exempt", 60, true)] {
        let cfg = DmdConfig { exempt_players: if exempt { vec!["alice".into()] } else { Vec::new() }, ..DmdConfig::default() };
        let mut f = setup(tag, Some(cfg));
        let (a_idx, a) = f.players[0];
        f.set_level(a, level);
        let z = f.add_mob(MobKind::Zombie, 7.0, 0.0, &[]);
        let baseline = f.packets44(a_idx, z);
        assert!(f.run_until_target(z, 60), "{tag}: the zombie targets alice");
        f.tick(10);
        f.assert_mods(z, None, tag);
        assert_eq!(baseline, 0, "{tag}: the spawn's attributes come with the first tick");
        assert!(f.dmd_speed_amounts(a_idx, z).is_empty(), "{tag}: no packet lists the extension's modifier");
        assert_eq!(f.packets44(a_idx, z), vanilla_attr_packets(), "{tag}: as many attribute packets as with the extension off");
        assert!(f.mob(z).living.speed_mods.is_empty() && f.mob(z).living.attack_mods.is_empty() && f.mob(z).living.follow_mods.is_empty(), "{tag}: no modifier of any kind");
        assert!(!f.mob(z).living.speed_dirty, "{tag}");
        // exempt: no key at all; level 0: a key, with nothing to apply
        let applied = f.mob(z).dmd.unwrap().applied;
        assert_eq!(applied.is_some(), !exempt, "{tag}");
    }
}

#[test]
fn switching_targets_reapplies_in_the_same_tick_and_losing_the_target_removes_everything() {
    let mut f = setup("switch", Some(DmdConfig::default()));
    let (a_idx, a) = f.players[0];
    let (b_idx, b) = f.login("bob");
    f.set_level(a, 50);
    f.set_level(b, 5);
    f.place_player((b_idx, b), 0.0, 3.0);
    f.tick(3);
    let z = f.add_mob(MobKind::Zombie, 6.0, 0.0, &[]);
    assert!(f.run_until_target(z, 80));
    let first = f.target(z).unwrap();
    assert!(first == a || first == b);
    let other = if first == a { b } else { a };
    let first_level = f.scaled_level(first).unwrap();
    f.assert_mods(z, Some(first_level), "first target");
    // the first target leaves the mob's reach: it moves on to the other player and the bonuses follow in the same tick
    let first_idx = if first == a { a_idx } else { b_idx };
    let (ax, ay, az) = f.player_pos(a);
    let t = f.tick_no();
    f.host.server.teleport_player_at(first_idx, t, ax + 90.0, ay, az, 0.0, 0.0);
    let mut seen_other = false;
    for _ in 0..80 {
        f.tick(1);
        f.assert_consistent(z, "after the switch");
        if f.target(z) == Some(other) {
            seen_other = true;
            f.assert_mods(z, f.scaled_level(other), "the other target");
            break;
        }
    }
    assert!(seen_other, "the zombie switches to the other player");
    f.tick(3);
    let other_idx = if other == a { a_idx } else { b_idx };
    let amounts = f.dmd_speed_amounts(other_idx, z);
    let want = Unlocks::for_level(&f.cfg, f.scaled_level(other).unwrap()).speed;
    assert!(amounts.len() >= 2 && amounts.last() == Some(&want) && amounts[0] != want, "the speed change was sent: {amounts:?}, wanted {want}");
    // the other player leaves too: nothing is left on the zombie
    let t = f.tick_no();
    f.host.server.teleport_player_at(other_idx, t, ax - 90.0, ay, az, 0.0, 0.0);
    f.tick(3);
    assert_eq!(f.target(z), None);
    f.assert_mods(z, None, "no target left");
    assert!(f.mob(z).living.speed_mods.is_empty());
}

#[test]
fn a_level_change_in_the_fight_is_applied_at_the_next_tick() {
    let mut f = setup("levels", Some(DmdConfig::default()));
    let (a_idx, a) = f.players[0];
    f.set_level(a, 50);
    let z = f.add_mob(MobKind::Zombie, 8.0, 0.0, &[]);
    assert!(f.run_until_target(z, 60));
    f.assert_mods(z, Some(50), "50");
    let packets = f.packets44(a_idx, z);
    f.set_level(a, 10);
    f.tick(1);
    f.assert_mods(z, Some(10), "10");
    f.tick(3);
    assert_eq!(f.mob(z).dmd.unwrap().applied, Some((a, 10, 0)));
    assert_eq!(f.packets44(a_idx, z), packets + 1, "one packet for the changed speed");
    f.set_level(a, 0);
    f.tick(1);
    f.assert_mods(z, None, "0");
    f.tick(3);
    assert!(f.mob(z).living.speed_mods.is_empty() && f.mob(z).living.attack_mods.is_empty() && f.mob(z).living.follow_mods.is_empty());
    assert_eq!(f.packets44(a_idx, z), packets + 2, "one packet for the removed speed");
    // the same level again changes nothing
    f.set_level(a, 0);
    f.tick(3);
    assert_eq!(f.packets44(a_idx, z), packets + 2);
}

#[test]
fn a_config_reload_bumps_the_version_and_every_mob_reapplies() {
    let mut f = setup("reload", Some(DmdConfig::default()));
    let (_, a) = f.players[0];
    f.set_level(a, 30);
    let z = f.add_mob(MobKind::Zombie, 8.0, 0.0, &[]);
    assert!(f.run_until_target(z, 60));
    f.assert_mods(z, Some(30), "before");
    let old = f.mob(z).living.speed_mods.iter().find(|m| m.id == dmd_ext::SPEED_UUID).unwrap().amount;
    let new_cfg = DmdConfig { speed_max: 0.5, damage_enabled: false, ..DmdConfig::default() };
    f.host.server.world.dmd.as_mut().unwrap().set_config(Arc::new(new_cfg.clone()));
    f.cfg = new_cfg;
    f.tick(1);
    f.assert_mods(z, Some(30), "after the reload");
    let new = f.mob(z).living.speed_mods.iter().find(|m| m.id == dmd_ext::SPEED_UUID).unwrap().amount;
    assert_eq!(new, old * 2.0, "the speed curve doubled");
    assert!(f.mob(z).living.attack_mods.is_empty(), "damage.enabled=false removed the damage bonus");
    assert_eq!(f.mob(z).dmd.unwrap().applied, Some((a, 30, 1)), "the key carries the epoch");
    // exempting the target on a reload removes everything
    let exempt = DmdConfig { exempt_players: vec!["alice".into()], ..f.cfg.clone() };
    f.host.server.world.dmd.as_mut().unwrap().set_config(Arc::new(exempt));
    f.tick(1);
    f.assert_mods(z, None, "exempted by the reload");
}

#[test]
fn mobs_that_are_not_scaled_and_a_mobs_list_without_the_kind_get_nothing() {
    let mut f = setup("kinds", Some(DmdConfig { mobs: 0b1, ..DmdConfig::default() }));
    let (_, a) = f.players[0];
    f.set_level(a, 60);
    let pig = f.add_mob(MobKind::Pig, 4.0, 0.0, &[]);
    let golem = f.add_mob(MobKind::Chicken, 5.0, 3.0, &[]);
    let creeper = f.add_mob(MobKind::Creeper, 10.0, 0.0, &[]);
    let z = f.add_mob(MobKind::Zombie, 8.0, 4.0, &[]);
    assert!(f.run_until_target(z, 60), "the zombie chases alice");
    for _ in 0..8 {
        f.tick(1);
        assert!(f.mob(pig).dmd.is_none() && f.mob(golem).dmd.is_none(), "animals are never scaled");
        // `mobs=zombie` only: the creeper has its state but never a modifier
        f.assert_mods(creeper, None, "creeper not listed");
        f.assert_consistent(z, "zombie listed");
    }
    assert!(f.mob(creeper).living.speed_mods.is_empty());
    assert!(!f.mob(z).living.speed_mods.is_empty());
}

#[test]
fn the_extension_off_never_creates_a_state() {
    let mut f = setup("off", None);
    let (_, a) = f.players[0];
    f.set_level(a, 60);
    let z = f.add_mob(MobKind::Zombie, 7.0, 0.0, &[]);
    let s = f.add_mob(MobKind::Silverfish, 3.0, 2.0, &[]);
    f.tick(60);
    assert!(f.target(z).is_some(), "the zombie chases");
    for id in [z, s] {
        let m = f.mob(id);
        assert!(m.dmd.is_none());
        assert!(m.living.speed_mods.is_empty() && m.living.attack_mods.is_empty() && m.living.follow_mods.is_empty());
    }
}

#[test]
fn the_old_ai_applies_the_bonuses_for_a_found_target_and_for_one_set_from_outside() {
    let mut f = setup("oldai", Some(DmdConfig::default()));
    let (_, a) = f.players[0];
    f.set_level(a, 50);
    // a silverfish finds the nearest player within 8
    let s = f.add_mob(MobKind::Silverfish, 4.0, 1.0, &[]);
    assert!(!f.mob(s).living.ai_enabled, "the silverfish uses the old AI");
    assert!(f.run_until_target(s, 30), "the silverfish finds alice");
    assert_eq!(f.target(s), Some(a));
    f.assert_mods(s, Some(50), "silverfish");
    let m = f.mob(s);
    let (speed, damage, _) = level_bonus(&f, 50);
    assert_eq!(m.living.speed_attribute(), m.living.movement_speed + m.living.movement_speed * speed);
    assert_eq!(m.living.attack_damage_value(), Some(1.0 + 1.0 * damage));
    assert!(m.living.follow_mods.is_empty(), "the old AI has no followRange modifier");
    // a spider (it finds no target by day-light brightness rules): a revenge target is set from outside (30 blocks: beyond 16 + the level-50 detection bonus of 9.6)
    let sp = f.add_mob(MobKind::Spider, 30.0, 0.0, &[]);
    f.tick(1);
    f.assert_mods(sp, None, "spider without a target");
    f.mob_mut(sp).mob.walk_target = Some(a);
    f.tick(1);
    f.assert_consistent(sp, "spider with a revenge target");
    assert_eq!(f.target(sp), Some(a));
    f.assert_mods(sp, Some(50), "spider");
    // the target dies away (creative): the spider loses its bonus at its next step
    let (a_idx, _) = f.players[0];
    let t = f.tick_no();
    f.host.server.set_game_mode_at(a_idx, t, 1);
    f.tick(1);
    f.assert_mods(sp, None, "spider after the target went creative");
}

#[test]
fn nothing_of_it_is_saved_to_the_world_files() {
    let mut f = setup("nbt", Some(DmdConfig::default()));
    let (_, a) = f.players[0];
    f.set_level(a, 50);
    let z = f.add_mob(MobKind::Zombie, 7.0, 0.0, &[]);
    assert!(f.run_until_target(z, 60));
    f.assert_mods(z, Some(50), "chasing");
    let e = &f.host.server.world.entity_map[&z];
    let nbt = mc_core::entity_nbt::write_entity_for_chunk(&f.host.server.world, e).expect("a mob is saved");
    let text = format!("{nbt:?}");
    assert!(text.contains("generic.movementSpeed"), "the attributes are written");
    assert!(!text.contains("DMD"), "none of the three modifiers is: {text}");
}

fn first_arrow_damage(cfg: Option<DmdConfig>, level: i32) -> f64 {
    let mut f = setup(if cfg.is_some() { "arrow-on" } else { "arrow-off" }, cfg);
    let (_, a) = f.players[0];
    f.set_level(a, level);
    let sk = f.add_mob(MobKind::Skeleton, 8.0, 0.0, &[(0, 261)]);
    let (x, y, z0) = {
        let m = f.mob(sk);
        (m.base.x, m.base.y, m.base.z)
    };
    for _ in 0..200 {
        // the skeleton is held on its spot (its walk speed differs between the runs; the shot's range must not)
        f.edit(|w| {
            if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&sk) {
                m.base.x = x;
                m.base.y = y;
                m.base.z = z0;
                m.base.velocity_x = 0.0;
                m.base.velocity_z = 0.0;
            }
        });
        f.tick(1);
        if let Some(d) = f.host.server.world.entity_map.values().find_map(|e| if let Entity::Arrow(a) = e { Some(a.damage) } else { None }) {
            return d;
        }
    }
    panic!("the skeleton never shot");
}

#[test]
fn a_skeletons_arrow_carries_the_damage_bonus_of_its_target() {
    let off = first_arrow_damage(None, 60);
    let on60 = first_arrow_damage(Some(DmdConfig::default()), 60);
    let on0 = first_arrow_damage(Some(DmdConfig::default()), 0);
    let no_arrows = first_arrow_damage(Some(DmdConfig { damage_arrows: false, ..DmdConfig::default() }), 60);
    let b = bonus(&DmdConfig::default().damage_curve(), 60);
    assert!(b > 0.3);
    assert_eq!(on60.to_bits(), (off * (1.0 + b)).to_bits(), "off {off}, on {on60}");
    assert_eq!(on0.to_bits(), off.to_bits(), "a level-0 target gets the vanilla arrow");
    assert_eq!(no_arrows.to_bits(), off.to_bits(), "damage.arrows=false");
}
