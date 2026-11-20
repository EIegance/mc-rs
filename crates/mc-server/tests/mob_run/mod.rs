//! The runner of the D172 differential tests (witches, ocelots, silverfish, cave spiders, spawners, jockeys, leader zombies):
//! a copy of `golem_run` (D157) without the village records, with `minit` (a mob made, initialized, added: D172.make) and
//! more mob kinds. Everything the probe does between ticks is replayed in the order it recorded it, then the tick, then the
//! comparison of the packets of both players and every entity's state.

use crate::common::*;
use mc_core::entity::{Entity, MobKind};

/// What a test may change about the run.
#[derive(Default)]
pub struct Opts {
    /// Ticks to run (the env var `GOLEM_TICKS` lowers it).
    pub ticks: usize,
    /// Print every mob's state each tick (`GOLEM_DEBUG=1`).
    pub debug: bool,
    /// The time of day the probe sets before the first tick (`ScenarioVillage.timeOfDay`).
    pub time_of_day: Option<i64>,
    /// Run fewer ticks than the golden has (a scenario whose last tick the probe disturbs).
    pub limit: Option<usize>,
    /// Keep the bytes of packets up to this size for the first difference's printout (a debugging aid; default 300).
    pub keep_bytes: Option<usize>,
    /// Debug printout of one mob: (network id, first tick, last tick).
    pub debug_mob: Option<(i32, i32, i32)>,
    /// Coverage: the first player is sent at least this many packets of each id over the run.
    pub min_packets: &'static [(u8, usize)],
    /// Dynamic Mob Difficulty ON (the DMD-2 off-gate), in one of the ways that leave every mob vanilla: the golden must match byte for byte.
    pub dmd: Dmd,
}

/// The extension's state in a run of a golden.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Dmd {
    #[default]
    Off,
    /// The default config: the probe players are level 0 only until they earn experience.
    Default,
    /// The probe players are on `exempt.players`: the extension is on and sees them, and gives their mobs nothing.
    Exempt,
    /// Every curve starts at level 10000: whatever level the players reach, every bonus is 0.0 and is never added.
    NothingUnlocked,
}

impl Dmd {
    #[allow(dead_code)]
    pub fn config(self) -> Option<mc_core::dmd_ext::DmdConfig> {
        use mc_core::dmd_ext::DmdConfig;
        match self {
            Dmd::Off => None,
            Dmd::Default => Some(DmdConfig::default()),
            Dmd::Exempt => Some(DmdConfig { exempt_players: vec!["probe".into(), "probe2".into(), "probe3".into()], ..DmdConfig::default() }),
            Dmd::NothingUnlocked => Some(DmdConfig {
                speed_start_level: 10000,
                damage_start_level: 10000,
                detection_unlock_level: 10000,
                tracking_unlock_level: 10000,
                parkour_unlock_level: 10000,
                lunge_unlock_level: 10000,
                burst_unlock_level: 10000,
                ai_unlock_level: 10000,
                ..DmdConfig::default()
            }),
        }
    }
}

/// `Entities.create(kind, world)` of the kinds the D172 scenarios use.
fn new_mob(w: &mut mc_core::world::World, kind: i32, x: f64, y: f64, z: f64) -> mc_core::entity::PathMob {
    match kind {
        50 => w.new_animal(MobKind::Creeper, x, y, z),
        51 => w.new_animal(MobKind::Skeleton, x, y, z),
        52 => w.new_animal(MobKind::Spider, x, y, z),
        54 => w.new_animal(MobKind::Zombie, x, y, z),
        93 => w.new_animal(MobKind::Chicken, x, y, z),
        55 => w.new_animal(MobKind::Slime, x, y, z),
        57 => w.new_animal(MobKind::ZombiePigman, x, y, z),
        58 => w.new_animal(MobKind::Enderman, x, y, z),
        61 => w.new_animal(MobKind::Blaze, x, y, z),
        62 => w.new_animal(MobKind::MagmaCube, x, y, z),
        92 => w.new_animal(MobKind::Cow, x, y, z),
        96 => w.new_animal(MobKind::MushroomCow, x, y, z),
        90 => w.new_animal(MobKind::Pig, x, y, z),
        91 => w.new_animal(MobKind::Sheep, x, y, z),
        95 => w.new_animal(MobKind::Wolf, x, y, z),
        120 => w.new_villager(0, x, y, z),
        59 => w.new_animal(MobKind::CaveSpider, x, y, z),
        60 => w.new_animal(MobKind::Silverfish, x, y, z),
        66 => w.new_animal(MobKind::Witch, x, y, z),
        98 => w.new_animal(MobKind::Ocelot, x, y, z),
        94 => w.new_animal(MobKind::Squid, x, y, z),
        56 => w.new_animal(MobKind::Ghast, x, y, z),
        100 => w.new_animal(MobKind::Horse, x, y, z),
        99 => w.new_iron_golem(x, y, z),
        97 => w.new_snow_golem(x, y, z),
        k => panic!("placed entity {k} is not known"),
    }
}

/// `LivingEntity.setHealth` of a probe between ticks: the watcher entry 6 is dirty when the value changed (`DataWatcher.updateObject`).
fn set_player_health(run: &mut Run, eid: u64, hp: f32) {
    let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) else { panic!("the player") };
    let changed = p.living.health != hp;
    let nid = p.base.network_id;
    p.living.health = hp;
    if changed {
        run.server.net().probe_mark_synced_dirty(nid, 6);
    }
}

fn place_mob(run: &mut Run, t: i32, kind: i32, x: f64, y: f64, z: f64, yaw: f32) -> u64 {
    let w = &mut run.server.world;
    let mut m = new_mob(w, kind, x, y, z);
    mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
    assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
    *run.server.world.entity_order.last().expect("the new entity")
}

/// `D172.make`: `minit i:tick i:kind d:x d:y d:z f:yaw i:mode i:keep i:n (l:most l:least)*`. Mode 0: constructed, initialized, added
/// when kept (else it only took its network id and Random); mode 1: constructed, added, initialized; mode 2: constructed and
/// added only. The UUIDs the original's max health modifiers got are replayed (the probe pins them: `UUID.randomUUID` is not
/// reproducible).
fn make_mob(run: &mut Run, t: i32, r: &mc_golden::Record) -> Option<u64> {
    let (kind, x, y, z, yaw, mode, keep) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f(), r.v(6).i(), r.v(7).i() == 1);
    let n = r.v(8).i() as usize;
    let uuids: Vec<(i64, i64)> = (0..n).map(|k| (r.v(9 + 2 * k).l(), r.v(10 + 2 * k).l())).collect();
    let pin = |m: &mut mc_core::entity::PathMob| {
        assert_eq!(m.living.health_mods.len(), uuids.len(), "the max health modifiers of the new mob");
        for (md, u) in m.living.health_mods.iter_mut().zip(&uuids) {
            md.id = *u;
        }
    };
    let mut m = new_mob(&mut run.server.world, kind, x, y, z);
    mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
    match mode {
        0 => {
            run.server.world.initialize_mob(&mut m);
            pin(&mut m);
            if keep {
                assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
                Some(*run.server.world.entity_order.last().expect("the new entity"))
            } else {
                run.server.world.mob_constructed_unused();
                None
            }
        }
        1 => {
            assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
            let id = *run.server.world.entity_order.last().expect("the new entity");
            run.server.world_edit_at(t, |w| {
                let Some(Entity::PathMob(mut m)) = w.entity_map.remove(&id) else { unreachable!() };
                w.initialize_mob(&mut m);
                pin(&mut m);
                w.entity_map.insert(id, Entity::PathMob(m));
            });
            Some(id)
        }
        _ => {
            assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
            Some(*run.server.world.entity_order.last().expect("the new entity"))
        }
    }
}

/// Runs a golden of the village family and compares everything.
pub fn run(file: &str, opts: Opts) {
    let mut run = start(file);
    if let Some(cfg) = opts.dmd.config() {
        run.server.set_mob_difficulty(Some(std::sync::Arc::new(cfg)));
    }
    if let Some(n) = opts.keep_bytes {
        run.server.net().keep_bytes_up_to = n;
    }
    run.server.world.spawn_animals = true;
    // the probe turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    // the static Randoms the probe pinned (`Item.random`, `EnchantmentHelper.RANDOM`: Q1b)
    if let Some(r) = run.records.iter().find(|r| r.op == "itemrandom") {
        let seed = r.v(0).l();
        run.server.world.item_random = Some(mc_jvm::JavaRandom::new(seed));
    }
    if let Some(r) = run.records.iter().find(|r| r.op == "enchrandom") {
        run.server.world.enchant_random = Some(mc_jvm::JavaRandom::new(r.v(0).l()));
    }
    // the static Random behind `Collections.shuffle(list)` (the villagers' offers), pinned by the probe (S5: trade2)
    if let Some(r) = run.records.iter().find(|r| r.op == "shuffleseed") {
        run.server.world.shuffle_random = mc_jvm::JavaRandom::new(r.v(0).l());
    }
    // the identity hashes of the attribute instances of the entities the probe saw (the order of a HashSet of attributes): the
    // first record of an entity id counts
    {
        let mut seen = std::collections::HashSet::new();
        for r in run.records.iter().filter(|r| r.op == "attrhash") {
            let nid = r.v(0).i();
            if seen.insert(nid) {
                run.server.net().attr_hashes.insert(nid, (r.v(1).i(), r.v(2).i()));
            }
        }
    }
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    // the identity hashes of the horses' jump strength attributes (D167)
    for r in run.records.iter().filter(|r| r.op == "horsehash") {
        run.server.net().jump_hashes.insert(r.v(0).i(), r.v(1).i());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, opts.ticks);
    let limit = std::env::var("GOLEM_TICKS").ok().and_then(|v| v.parse::<usize>().ok()).unwrap_or(opts.limit.unwrap_or(ticks));
    let mut second: Option<(usize, u64)> = None;
    let mut total = 0usize;
    // the villagers and the zombie villagers placed so far (entity ids), in order
    let mut villagers: Vec<u64> = Vec::new();
    let mut zvils: Vec<u64> = Vec::new();
    let mut last_mob: u64 = 0;
    let ops = ["wfill", "wspawnernbt", "otame", "mfire", "wspawner", "vil", "vilbaby", "minit", "mobat", "zvil", "zconv", "hdiff", "wtime", "wpin", "epin", "aitem", "give", "effect", "wweather", "gtarget", "atarget", "wtame", "wtarget", "mkill", "armor", "health", "p2at", "p2health", "m197", "wtame2", "ctnt", "citem", "putlate", "pbreath", "mspecial", "mdrop"];
    #[allow(clippy::needless_range_loop)]
    for k in 0..limit {
        let t = k as i32 + 1;
        if t == 1 {
            if let Some(d) = opts.time_of_day {
                run.server.world.day_time = d;
            }
        }
        if t == 40 {
            let i = run.server.login_at("probe2", t);
            let eid = run.server.net().players[i].eid;
            for r in run.records.iter().filter(|r| r.op == "clientpkt2").cloned().collect::<Vec<_>>() {
                run.server.queue_incoming(i, r.v(0).i(), r.bytes(1).to_vec());
            }
            second = Some((i, eid));
        }
        // what the probe does between ticks, in the order it recorded it
        for r in run.records.iter().filter(|r| ops.contains(&r.op.as_str()) && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let eid = run.eid;
            match r.op.as_str() {
                "wfill" => {
                    let flags = if r.tokens.len() > 10 { r.v(9).i() } else { 2 };
                    let (x0, y0, z0, x1, y1, z1, id, meta) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i(), r.v(6).i(), r.v(7).i(), r.v(8).i());
                    for x in x0..=x1 {
                        for y in y0..=y1 {
                            for z in z0..=z1 {
                                set_block_at(&mut run, t, x, y, z, id, meta, flags);
                            }
                        }
                    }
                }
                "vil" => {
                    let (prof, x, y, z, yaw) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f());
                    let w = &mut run.server.world;
                    let mut m = w.new_villager(prof, x, y, z);
                    mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
                    assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
                    villagers.push(*run.server.world.entity_order.last().expect("the villager"));
                }
                "vilbaby" => {
                    let id = villagers[r.v(1).i() as usize];
                    run.server.world_edit_at(t, |w| w.entity_set_breeding_age(id, -24000));
                }
                "wspawnernbt" => {
                    // a spawner block whose saved tag the original wrote after setting it through readNbt
                    let (x, y, z) = (r.v(1).i(), r.v(2).i(), r.v(3).i());
                    let root = mc_core::nbt::read(r.bytes(4)).expect("the spawner's tag");
                    let (be, bx, by, bz) = mc_core::chunk::block_entity_from_nbt(&root.compound).expect("a spawner");
                    assert_eq!((bx, by, bz), (x, y, z));
                    set_block_at(&mut run, t, x, y, z, 52, 0, 2);
                    run.server.world_edit_at(t, |w| w.set_block_entity(x, y, z, be));
                }
                "otame" => {
                    // OcelotEntity: setTamed(true), setOwnerName(the player), setCatVariant(skin)
                    let (nid, skin) = (r.v(1).i(), r.v(2).i());
                    let id = *run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).map(|(id, _)| id).expect("the entity");
                    if let Some(Entity::PathMob(m)) = run.server.world.entity_map.get_mut(&id) {
                        m.tame.set_tamed(true);
                        m.tame.owner = "probe".into();
                        m.tame.variant = skin;
                    }
                }
                "mfire" => {
                    // Entity.setOnFireFor(seconds)
                    let (nid, seconds) = (r.v(1).i(), r.v(2).i());
                    let id = *run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).map(|(id, _)| id).expect("the entity");
                    let b = run.server.world.entity_map.get_mut(&id).expect("the entity").base_mut();
                    if b.on_fire_timer < seconds * 20 {
                        b.on_fire_timer = seconds * 20;
                    }
                }
                "wspawner" => {
                    // a spawner block with its fields set through readNbt (D172: ScenarioCavespider.spawner)
                    let (x, y, z, kind) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i());
                    let name = match kind {
                        51 => "Skeleton",
                        52 => "Spider",
                        54 => "Zombie",
                        59 => "CaveSpider",
                        60 => "Silverfish",
                        66 => "Witch",
                        k => panic!("a spawner of entity {k} is not known"),
                    };
                    let f = [r.v(5).i(), r.v(6).i(), r.v(7).i(), r.v(8).i(), r.v(9).i(), r.v(10).i()];
                    set_block_at(&mut run, t, x, y, z, 52, 0, 2);
                    run.server.world_edit_at(t, |w| match w.get_block_entity(x, y, z) {
                        Some(mc_core::block_entity::BlockEntity::MobSpawner(s)) => {
                            s.entity_type = name.into();
                            s.min_spawn_delay = f[0];
                            s.max_spawn_delay = f[1];
                            s.spawn_count = f[2];
                            s.max_nearby_entities = f[3];
                            s.required_player_range = f[4];
                            s.spawn_range = f[5];
                        }
                        other => panic!("no spawner: {other:?}"),
                    });
                }
                "minit" => {
                    last_mob = make_mob(&mut run, t, &r).unwrap_or(last_mob);
                }
                "mobat" => {
                    let (kind, x, y, z, yaw) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f());
                    last_mob = place_mob(&mut run, t, kind, x, y, z, yaw);
                }
                "zvil" => {
                    let (baby, weak) = (r.v(6).i() == 1, r.v(7).i());
                    let id = last_mob;
                    zvils.push(id);
                    run.server.world_edit_at(t, |w| w.zombie_make_villager(id, baby, weak));
                }
                "zconv" => {
                    let id = zvils[r.v(1).i() as usize];
                    let time = r.v(2).i();
                    run.server.world_edit_at(t, |w| w.zombie_set_conversion_time(id, time));
                }
                "hdiff" => run.server.world.difficulty = r.v(1).i(),
                "wweather" => {
                    run.server.world.weather.raining = r.v(1).i() != 0;
                    run.server.world.weather.rain_time = r.v(2).i();
                }
                "gtarget" => {
                    // MobEntity.setAttackTarget(null)
                    let nid = r.v(1).i();
                    let id = *run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).map(|(id, _)| id).expect("the entity");
                    if let Some(Entity::PathMob(m)) = run.server.world.entity_map.get_mut(&id) {
                        m.mob.attack_target = None;
                    }
                }
                "atarget" => {
                    // MobEntity.setAttackTarget(entity) (`atarget i:tick i:mob i:target`)
                    let find = |run: &Run, nid: i32| *run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).map(|(id, _)| id).expect("the entity");
                    let (a, b) = (find(&run, r.v(1).i()), find(&run, r.v(2).i()));
                    if let Some(Entity::PathMob(m)) = run.server.world.entity_map.get_mut(&a) {
                        m.mob.attack_target = Some(b);
                    }
                }
                "mkill" => {
                    // Entity.remove() between ticks: flagged dead; the world's pass drops it
                    let nid = r.v(1).i();
                    let id = *run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).expect("the mob to remove").0;
                    run.server.world.entity_map.get_mut(&id).expect("the mob").base_mut().removed = true;
                }
                "wtame" => {
                    // WolfEntity: setTamed(true) (20 maximum health), owner "probe", 20 health
                    let nid = r.v(1).i();
                    let id = *run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).map(|(id, _)| id).expect("the wolf");
                    run.server.world_edit_at(t, |w| {
                        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
                            m.tame.set_tamed(true);
                            m.tame.owner = "probe".into();
                            m.living.max_health = 20.0;
                            m.living.max_health_dirty = true;
                            m.living.health = 20.0;
                        }
                    });
                }
                "wtarget" => {
                    // PathFinderMobEntity.walkTarget = other mob (the old AI)
                    let find = |run: &Run, nid: i32| *run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).map(|(id, _)| id).expect("the entity");
                    let (a, b) = (find(&run, r.v(1).i()), find(&run, r.v(2).i()));
                    if let Some(Entity::PathMob(m)) = run.server.world.entity_map.get_mut(&a) {
                        m.mob.walk_target = Some(b);
                    }
                }
                "wtime" => run.server.world.day_time = r.v(1).l(),
                "wpin" => run.server.world.random.pin_next_int(r.v(1).i(), r.v(2).i()),
                "epin" => {
                    let nid = r.v(1).i();
                    let id = *run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).map(|(id, _)| id).expect("the pinned entity");
                    match run.server.world.entity_map.get(&id) {
                        Some(Entity::PathMob(m)) => m.living.random.pin_next_int(r.v(2).i(), r.v(3).i()),
                        _ => panic!("pinning the Random of something but a mob is not ported"),
                    }
                }
                "aitem" => {
                    let (slot, id, ench, lvl) = (r.v(1).i() as usize, r.v(2).i(), r.v(3).i(), r.v(4).i());
                    let mut st = mc_core::item::ItemStack::new(id, 1, 0);
                    if ench >= 0 {
                        mc_core::world::World::item_add_enchantment(&mut st, ench, lvl);
                    }
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        p.inventory.items[slot] = Some(st);
                    }
                }
                "give" => {
                    let (slot, id, count, meta) = (r.v(1).i() as usize, r.v(2).i(), r.v(3).i(), r.v(4).i());
                    let mut st = mc_core::item::ItemStack::new(id, count, meta);
                    // StageBase.give / the S5 probes: `i:n (i:ench i:level){n}` after the damage
                    if r.tokens.len() > 6 {
                        for k in 0..r.v(5).i() as usize {
                            mc_core::enchant::add_enchantment(&mut st, r.v(6 + 2 * k).i(), r.v(7 + 2 * k).i());
                        }
                    }
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        p.inventory.items[slot] = Some(st);
                    }
                }
                "effect" => {
                    let (id, dur, amp) = (r.v(1).i(), r.v(2).i(), r.v(3).i());
                    run.server.world_edit_at(t, |w| {
                        let Some(Entity::Player(mut p)) = w.entity_map.remove(&eid) else { panic!("the player") };
                        w.player_add_effect(&mut p, mc_core::entity::EffectInstance::new(id, dur, amp));
                        w.entity_map.insert(eid, Entity::Player(p));
                    });
                }
                // Q1b: a worn piece of the first player (`armor i:tick i:slot i:id i:n (i:ench i:level)*`)
                "armor" => {
                    // (item id 0: the piece taken off)
                    let st = (r.v(2).i() != 0).then(|| {
                        let mut st = mc_core::item::ItemStack::new(r.v(2).i(), 1, 0);
                        for k in 0..r.v(3).i() as usize {
                            mc_core::enchant::add_enchantment(&mut st, r.v(4 + 2 * k).i(), r.v(5 + 2 * k).i());
                        }
                        st
                    });
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        p.inventory.armor[r.v(1).i() as usize] = st;
                    }
                }
                // S5: the first player's air set between ticks (`LivingEntity.setBreath`: the watcher entry 1 is dirty when it changed)
                "pbreath" => {
                    let air = r.v(1).i();
                    let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) else { panic!("the player") };
                    let changed = p.living.breath != air;
                    let nid = p.base.network_id;
                    p.living.breath = air;
                    if changed {
                        run.server.net().probe_mark_synced_dirty(nid, 1);
                    }
                }
                // S5 (LootingBase): a wither skeleton (`mspecial i:tick i:nid i:1`: `setType(1)`), a slime of size 1 / 2 (codes 2 / 3) or a
                // magma cube of size 2 / 4 (codes 4 / 5: `setSize(int)`), after the mob was added and before its first tick
                "mspecial" => {
                    let nid = r.v(1).i();
                    let code = r.v(2).i();
                    let id = *run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).map(|(id, _)| id).expect("the mob");
                    run.server.world_edit_at(t, |w| {
                        let Some(Entity::PathMob(mut m)) = w.entity_map.remove(&id) else { panic!("a mob") };
                        match code {
                            1 => mc_core::world::World::skeleton_set_type(&mut m, 1),
                            2 => mc_core::world::World::slime_set_size(&mut m, 1),
                            3 => mc_core::world::World::slime_set_size(&mut m, 2),
                            4 => mc_core::world::World::slime_set_size(&mut m, 2),
                            5 => mc_core::world::World::slime_set_size(&mut m, 4),
                            other => panic!("mspecial {other} is not known"),
                        }
                        // (the attribute instance's `setBase` marks it dirty: the next flush sends the new maximum health)
                        if code >= 2 {
                            m.living.max_health_dirty = true;
                        }
                        w.entity_map.insert(id, Entity::PathMob(m));
                    });
                }
                // S5: `MobEntity.inventoryDropChances[slot]` (`mdrop i:tick i:nid i:slot f:chance`)
                "mdrop" => {
                    let nid = r.v(1).i();
                    let id = *run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).map(|(id, _)| id).expect("the mob");
                    if let Some(Entity::PathMob(m)) = run.server.world.entity_map.get_mut(&id) {
                        m.living.drop_chances[r.v(2).i() as usize] = r.v(3).f();
                    }
                }
                "health" => set_player_health(&mut run, eid, r.v(1).f()),
                // the second player put somewhere / its health (as the stage runner does)
                "p2at" => {
                    let eid2 = second.expect("the second player").1;
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid2) {
                        mc_core::world::World::set_position_and_angles(&mut p.base, &mut p.living, r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f(), r.v(5).f());
                    }
                    run.server.world.sync_player_pos_from_map(eid2);
                }
                "p2health" => set_player_health(&mut run, second.expect("the second player").1, r.v(1).f()),
                // D197.mob: a mob with worn pieces, not initialized (`m197 i:tick i:kind d:x d:y d:z f:yaw i:n (i:slot i:id i:damage
                // i:ne (i:ench i:level){ne} i:named [u:name]){n}`)
                "m197" => {
                    let (kind, x, y, z, yaw) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f());
                    let mut m = new_mob(&mut run.server.world, kind, x, y, z);
                    mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
                    let mut o = 7;
                    for _ in 0..r.v(6).i() {
                        let (slot, id, damage, ne) = (r.v(o).i() as usize, r.v(o + 1).i(), r.v(o + 2).i(), r.v(o + 3).i() as usize);
                        let mut st = mc_core::item::ItemStack::new(id, 1, damage);
                        for k in 0..ne {
                            mc_core::enchant::add_enchantment(&mut st, r.v(o + 4 + 2 * k).i(), r.v(o + 5 + 2 * k).i());
                        }
                        o += 4 + 2 * ne;
                        assert_eq!(r.v(o).i(), 0, "a named piece");
                        o += 1;
                        mc_core::world::World::mob_set_equipment(&mut m, slot, Some(st));
                    }
                    assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
                }
                // a wolf tamed by another player (`wtame2 i:tick i:nid u:owner`): setTamed(true), setOwnerName, 20 health
                "wtame2" => {
                    let nid = r.v(1).i();
                    let owner = String::from_utf16(r.units(2)).expect("an owner name");
                    let id = *run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).map(|(id, _)| id).expect("the wolf");
                    run.server.world_edit_at(t, |w| {
                        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
                            m.tame.set_tamed(true);
                            m.tame.owner = owner.clone();
                            m.living.max_health = 20.0;
                            m.living.max_health_dirty = true;
                            m.living.health = 20.0;
                        }
                    });
                }
                // B2 (crowdsoak): a primed TNT (`ctnt i:tick d:x d:y d:z i:fuse i:lit`: lit by the player or by nobody), an item entity
                // (`citem i:tick d:x d:y d:z i:id i:count i:damage`) and a block set between ticks (`putlate i:tick i:x i:y i:z i:id i:meta`)
                "ctnt" => {
                    let mut tnt = mc_core::entity::PrimedTntEntity::new(r.v(1).d(), r.v(2).d(), r.v(3).d());
                    tnt.fuse = r.v(4).i();
                    if r.tokens.len() > 5 && r.v(5).i() == 1 {
                        tnt.igniter = Some(eid);
                    }
                    assert!(run.server.add_entity_at(Entity::PrimedTnt(tnt), t));
                }
                "citem" => {
                    let it = mc_core::entity::ItemEntity::new(r.v(1).d(), r.v(2).d(), r.v(3).d(), mc_core::item::ItemStack::new(r.v(4).i(), r.v(5).i(), r.v(6).i()));
                    assert!(run.server.add_entity_at(Entity::Item(it), t));
                }
                "putlate" => set_block_at(&mut run, t, r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i(), 2),
                other => unreachable!("{other}"),
            }
        }
        set_identities(&mut run, k);
        run.server.tick();
        // MinecraftServer.tick: every 900 ticks the worlds and players are saved (after the tick): the saved stacks' tags are renamed
        // ("tag"), so the next tick's syncs see them as changed
        if t % 900 == 0 {
            run.server.world.touch_saved_tags();
        }
        check_world(&mut run, k);
        if std::env::var("MENU_DEBUG").is_ok() {
            if let Some(Entity::Player(p)) = run.server.world.entity_map.get(&run.eid) {
                let mut line = format!("dbgmenu {}", t + 1);
                if let Some(m) = p.open_menu.as_ref() {
                    for (k, s) in m.grid.iter().enumerate() {
                        if let Some(s) = s {
                            line += &format!(" {} {} {}", 1000 + k, s.id, s.size);
                        }
                    }
                }
                if let Some(s) = p.inventory.cursor.as_ref() {
                    line += &format!(" 2000 {} {}", s.id, s.size);
                }
                for (k, s) in p.inventory.items.iter().enumerate() {
                    if let Some(s) = s {
                        line += &format!(" {} {} {}", 3000 + k, s.id, s.size);
                    }
                }
                eprintln!("{line}");
            }
        }
        if opts.debug || std::env::var("GOLEM_DEBUG").is_ok() || opts.debug_mob.is_some_and(|d| t >= d.1 && t <= d.2) {
            for e in run.server.world.entities() {
                if let Entity::PathMob(m) = e {
                    if opts.debug_mob.is_some_and(|d| d.0 != m.base.network_id) && !opts.debug {
                        continue;
                    }
                    {
                        eprintln!(
                            "dbg {t} {} {:?} seed {} hp {} target {:?} active {:?} tgt {:?} nav {:?} pos {:.3} {:.3} {:.3}",
                            m.base.network_id,
                            m.kind,
                            m.living.random.internal_seed(),
                            m.living.health,
                            m.mob.attack_target,
                            m.goals.active.iter().map(|&i| format!("{:?}", m.goals.goals[i].1).chars().take(24).collect::<String>()).collect::<Vec<_>>(),
                            m.targets.active,
                            m.nav.path.as_ref().map(|p| (p.current, p.length, p.nodes.clone())),
                            m.base.x,
                            m.base.y,
                            m.base.z
                        );
                    }
                }
            }
        }
        if let Ok(v) = std::env::var("GOLEM_BLOCKS") {
            // GOLEM_BLOCKS=tick,x0,x1,z0,z1,y: the block ids (and metadata) of a region after that tick
            let a: Vec<i32> = v.split(',').map(|x| x.parse().unwrap()).collect();
            if a[0] == t {
                for z in a[3]..=a[4] {
                    let row: Vec<String> = (a[1]..=a[2]).map(|x| format!("{}:{}", run.server.world.get_block(x, a[5], z), run.server.world.get_block_metadata(x, a[5], z))).collect();
                    eprintln!("blocks z={z}: {}", row.join(" "));
                }
            }
        }
        // B2: the second player's state after the tick (`p2dbg i:tick+1 d:x d:y d:z d:vx d:vy d:vz f:health f:fall z:ground`, taken by
        // the probe before the next tick), compared field by field when the golden has it
        if let (Some((_, eid)), Some(r)) = (second, run.records.iter().find(|r| r.op == "p2dbg" && r.v(0).i() == t + 1).cloned()) {
            {
                let Some(Entity::Player(p)) = run.server.world.entity_map.get(&eid) else { panic!("tick {t}: the second player is not in the map") };
                if std::env::var("P2DBG").is_ok() || t == 311 {
                    eprintln!("p2 {t}: have {} {} {} v {} {} {}  want {} {} {} v {} {} {}", p.base.x, p.base.y, p.base.z, p.base.velocity_x, p.base.velocity_y, p.base.velocity_z, r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).d(), r.v(6).d());
                }
                let have = [p.base.x.to_bits(), p.base.y.to_bits(), p.base.z.to_bits(), p.base.velocity_x.to_bits(), p.base.velocity_y.to_bits(), p.base.velocity_z.to_bits()];
                let names = ["x", "y", "z", "vx", "vy", "vz"];
                for k in 0..6 {
                    assert_eq!(have[k], r.v(1 + k).d_bits(), "tick {t}: the second player's {} ({} vs {})", names[k], f64::from_bits(have[k]), r.v(1 + k).d());
                }
                assert_eq!(p.living.health.to_bits(), r.v(7).f_bits(), "tick {t}: the second player's health");
                assert_eq!(p.base.fall_distance.to_bits(), r.v(8).f_bits(), "tick {t}: the second player's fall distance");
            }
        }
        compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
        if let Some((_, eid)) = second {
            let net = run.server.net();
            let sent2 = net.players.iter().chain(net.departed.iter()).find(|p| p.eid == eid).expect("the second player").sent.clone();
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
        }
        total += want_for(&run.records, t).len() + want_for_tag(&run.records, t, "sent2").len();
    }
    eprintln!("{file}: {total} packets in {limit} ticks identical");
    if !opts.min_packets.is_empty() {
        let conn = run.conn;
        let net = run.server.net();
        let sent = net.players.iter().chain(net.departed.iter()).find(|p| p.conn == conn).expect("the first player").sent.clone();
        let counts: Vec<(u8, usize, usize)> = opts.min_packets.iter().map(|&(id, min)| (id, sent.iter().filter(|s| s.id == id).count(), min)).collect();
        let line: String = counts.iter().map(|(id, n, _)| format!(" {id}:{n}")).collect();
        eprintln!("{file}: packets of the first player by id:{line}");
        for (id, n, min) in counts {
            assert!(n >= min, "{file}: packet {id} was sent {n} times (at least {min} wanted); by id:{line}");
        }
    }
}
