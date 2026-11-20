//! The runner of the D157 differential tests (golems, zombie villagers, the siege): the village scenarios of the probe
//! (`ScenarioVillage` and its variants, D150) with everything the probe does between ticks replayed in the order it recorded it
//! (`wfill`, `vil`, `vilbaby`, `mobat`, `zvil`, `zconv`, `hdiff`, `wtime`, `wpin`, `epin`, `aitem`, `effect`), then the
//! tick, then the comparison of the packets of both players, every entity's state and the village collection (and the
//! siege's fields where recorded).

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
}

fn place_mob(run: &mut Run, t: i32, kind: i32, x: f64, y: f64, z: f64, yaw: f32) -> u64 {
    let w = &mut run.server.world;
    let mut m = match kind {
        54 => w.new_animal(MobKind::Zombie, x, y, z),
        99 => w.new_iron_golem(x, y, z),
        97 => w.new_snow_golem(x, y, z),
        k => panic!("placed entity {k} is not known"),
    };
    mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
    assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
    *run.server.world.entity_order.last().expect("the new entity")
}

/// Runs a golden of the village family and compares everything.
pub fn run(file: &str, opts: Opts) {
    let mut run = start(file);
    run.server.world.spawn_animals = true;
    // the probe turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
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
    let ops = ["wfill", "vil", "vilbaby", "mobat", "zvil", "zconv", "hdiff", "wtime", "wpin", "epin", "aitem", "give", "effect", "wweather", "gtarget", "mkill"];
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
        // the village collection as the original had it before this tick
        if let Some(want) = run.records.iter().find(|r| r.op == "villages" && r.v(0).i() == t).cloned() {
            let w = &run.server.world;
            let have: Vec<i32> = std::iter::once(w.villages.list.len() as i32)
                .chain(w.villages.list.iter().flat_map(|&v| {
                    let v = &w.villages.arena[v];
                    [v.center.0, v.center.1, v.center.2, v.radius, v.doors.len() as i32, v.population_size]
                }))
                .collect();
            let wanted: Vec<i32> = (1..want.tokens.len()).map(|i| want.v(i).i()).collect();
            assert_eq!(have, wanted, "tick {t}: the villages (count, then centre, radius, doors, population each)");
        }
        if let Some(want) = run.records.iter().find(|r| r.op == "siege" && r.v(0).i() == t).cloned() {
            let s = &run.server.world.siege;
            let have = [s.state, s.ready as i32, s.zombie_count, s.cooldown];
            let wanted = [want.v(1).i(), want.v(2).i(), want.v(3).i(), want.v(4).i()];
            assert_eq!(have, wanted, "tick {t}: the siege (state, ready, zombieCount, cooldown)");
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
                "mkill" => {
                    // Entity.remove() between ticks: flagged dead; the world's pass drops it (variants leftgolem*)
                    let nid = r.v(1).i();
                    let id = *run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).expect("the mob to remove").0;
                    run.server.world.entity_map.get_mut(&id).expect("the mob").base_mut().removed = true;
                }
                "vilbaby" => {
                    let id = villagers[r.v(1).i() as usize];
                    run.server.world_edit_at(t, |w| w.entity_set_breeding_age(id, -24000));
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
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        p.inventory.items[slot] = Some(mc_core::item::ItemStack::new(id, count, meta));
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
                other => unreachable!("{other}"),
            }
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        if opts.debug || std::env::var("GOLEM_DEBUG").is_ok() {
            for e in run.server.world.entities() {
                if let Entity::PathMob(m) = e {
                    if matches!(m.kind, MobKind::Villager | MobKind::Zombie | MobKind::IronGolem | MobKind::SnowGolem) {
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
}
