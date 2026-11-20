//! Differential tests (T2, N2): the actor of a pending effect leaves the world. The second player throws an ender pearl, shoots a
//! bow, lights a TNT block with flint and steel, throws a splash potion of harming and one of poison, a snowball and an egg and casts
//! a fishing rod, and its connection is lost (leftthrown) or it is killed and respawns (leftthrownb) while all of it is under way;
//! the first player stays (oracle/golden/worldleftthrown*.golden, ScenarioLeftthrown).

mod common;
use common::*;
use mc_core::entity::{Entity, MobKind};

fn make(run: &mut Run, kind: i32, x: f64, y: f64, z: f64) -> Entity {
    let w = &mut run.server.world;
    let mut m = match kind {
        50 => w.new_animal(MobKind::Creeper, x, y, z),
        54 => w.new_animal(MobKind::Zombie, x, y, z),
        56 => w.new_animal(MobKind::Ghast, x, y, z),
        58 => w.new_enderman(x, y, z),
        92 => w.new_animal(MobKind::Cow, x, y, z),
        90 => w.new_animal(MobKind::Pig, x, y, z),
        51 => w.new_animal(MobKind::Skeleton, x, y, z),
        120 => w.new_villager(0, x, y, z),
        95 => w.new_animal(MobKind::Wolf, x, y, z),
        98 => w.new_animal(MobKind::Ocelot, x, y, z),
        97 => w.new_snow_golem(x, y, z),
        other => panic!("mob {other}"),
    };
    mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, 0.0, 0.0);
    Entity::PathMob(Box::new(m))
}

fn run_left(golden: &str, night: bool) -> usize {
    let mut run = start(golden);
    run.server.world.spawn_animals = true;
    run.server.world.do_mob_spawning = false;
    run.server.world.pvp = true;
    // the identity hashes of the attribute instances, from the tick each player entity was added in (a respawned player
    // keeps its network id)
    let mut attr: Vec<(i32, i32, i32, i32)> = Vec::new();
    let mut seen = 0;
    for r in &run.records {
        if r.op == "tickstate" {
            seen += 1;
        } else if r.op == "attrhash" {
            attr.push((seen + 1, r.v(0).i(), r.v(1).i(), r.v(2).i()));
        }
    }
    for &(_, nid, h, sp) in attr.iter().filter(|a| a.0 <= 1) {
        run.server.net().attr_hashes.insert(nid, (h, sp));
    }
    if let Some(r) = run.records.iter().find(|r| r.op == "itemrandom") {
        run.server.world.item_random = Some(mc_jvm::JavaRandom::new(r.v(0).l()));
    }
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    let mut conn2: Option<u32> = None;
    let mut total = 0usize;
    for k in 0..ticks {
        let t = k as i32 + 1;
        for &(_, nid, h, sp) in attr.iter().filter(|a| a.0 == t && t > 1) {
            run.server.net().attr_hashes.insert(nid, (h, sp));
        }
        if t == 1 && night {
            run.server.world.day_time = 15000;
        }
        if t == 40 {
            let i = run.server.login_at("probe2", t);
            conn2 = Some(run.server.net().players[i].conn);
            for r in run.records.iter().filter(|r| r.op == "clientpkt2").cloned().collect::<Vec<_>>() {
                run.server.queue_incoming(i, r.v(0).i(), r.bytes(1).to_vec());
            }
        }
        for r in run.records.iter().filter(|r| matches!(r.op.as_str(), "wfill" | "give" | "citem" | "health" | "cmob" | "mkill" | "p2at" | "p2quit" | "p2health" | "pkill" | "wtame" | "cfire" | "p2give") && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let eid = run.eid;
            match r.op.as_str() {
                "wfill" => {
                    for x in r.v(1).i()..=r.v(4).i() {
                        for y in r.v(2).i()..=r.v(5).i() {
                            for z in r.v(3).i()..=r.v(6).i() {
                                set_block_at(&mut run, t, x, y, z, r.v(7).i(), 0, 2);
                            }
                        }
                    }
                }
                "citem" => {
                    let it = mc_core::entity::ItemEntity::new(r.v(1).d(), r.v(2).d(), r.v(3).d(), mc_core::item::ItemStack::new(r.v(4).i(), r.v(5).i(), r.v(6).i()));
                    assert!(run.server.add_entity_at(Entity::Item(it), t));
                }
                "health" => {
                    let mut changed = None;
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        if p.living.health.to_bits() != r.v(1).f_bits() {
                            changed = Some(p.base.network_id);
                        }
                        p.living.health = r.v(1).f();
                    }
                    // (the probe's setHealth wrote the data watcher: dirty, even when the tick puts the old value back)
                    if let Some(nid) = changed {
                        run.server.net().probe_mark_synced_dirty(nid, 6);
                    }
                }
                "give" => {
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        p.inventory.items[r.v(1).i() as usize] = Some(mc_core::item::ItemStack::new(r.v(2).i(), r.v(3).i(), r.v(4).i()));
                    }
                }
                "cmob" => {
                    let e = make(&mut run, r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d());
                    let nid = r.v(5).i();
                    assert!(run.server.add_entity_at(e, t));
                    let id = *run.server.world.entity_order.last().expect("the mob");
                    assert_eq!(run.server.world.entity_map[&id].base().network_id, nid, "tick {t}: the network id of the new mob");
                }
                "mkill" => {
                    // Entity.remove() between ticks: flagged dead; the world's pass drops it
                    let nid = r.v(1).i();
                    let id = *run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).expect("the mob to remove").0;
                    run.server.world.entity_map.get_mut(&id).expect("the mob").base_mut().removed = true;
                }
                "wtame" => {
                    // WolfEntity: setTamed(true) (20 maximum health), owner "probe2", 20 health - after the tracker saw the wild wolf
                    let nid = r.v(1).i();
                    let id = *run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).map(|(id, _)| id).expect("the wolf");
                    run.server.world_edit_at(t, |w| {
                        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
                            m.tame.set_tamed(true);
                            m.tame.owner = "probe2".into();
                            m.living.max_health = 20.0;
                            m.living.max_health_dirty = true;
                            m.living.health = 20.0;
                        }
                    });
                }
                "cfire" => {
                    // new SmallFireballEntity(world, x, y, z, dx, dy, dz): no shooter, the acceleration a tenth of the unit direction
                    let (x, y, z, dx, dy, dz) = (r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).d(), r.v(6).d());
                    let mut ball = mc_core::entity::FireballEntity::new(true, run.server.world.entity_randoms);
                    ball.base.set_position(x, y, z);
                    let len = mc_core::math_helper::sqrt_d(dx * dx + dy * dy + dz * dz) as f64;
                    ball.accel = (dx / len * 0.1, dy / len * 0.1, dz / len * 0.1);
                    ball.base.set_size(0.3125f32, 0.3125f32);
                    assert!(run.server.add_entity_at(Entity::Fireball(ball), t));
                }
                "p2give" => {
                    let eid2 = run.server.net().players.iter().find(|p| Some(p.conn) == conn2).map(|p| p.eid).expect("the second player");
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid2) {
                        p.inventory.items[r.v(1).i() as usize] = Some(mc_core::item::ItemStack::new(r.v(2).i(), r.v(3).i(), r.v(4).i()));
                    }
                }
                "pkill" => {
                    let idx = run.server.net().players.iter().position(|p| Some(p.conn) == conn2).expect("the second player");
                    assert_eq!(run.server.damage_player_at(idx, t, mc_core::world::mining::PlayerDamage::OutOfWorld, 100.0), r.v(1).z(), "tick {t}: the damage is taken");
                }
                "p2health" => {
                    let eid2 = run.server.net().players.iter().find(|p| Some(p.conn) == conn2).map(|p| p.eid).expect("the second player");
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid2) {
                        p.living.health = r.v(1).f();
                    }
                }
                "p2at" => {
                    let eid2 = run.server.net().players.iter().find(|p| Some(p.conn) == conn2).map(|p| p.eid).expect("the second player");
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid2) {
                        mc_core::world::World::set_position_and_angles(&mut p.base, &mut p.living, r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f(), r.v(5).f());
                    }
                    run.server.world.sync_player_pos_from_map(eid2);
                }
                _ => {
                    // the second player's connection is lost between ticks (PlayerManager.remove)
                    let idx = run.server.net().players.iter().position(|p| Some(p.conn) == conn2).expect("the second player");
                    run.server.lost_connection(idx, t);
                }
            }
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
        if let Some(conn) = conn2 {
            let net = run.server.net();
            let sent2 = net.players.iter().chain(net.departed.iter()).find(|p| p.conn == conn).expect("the second player").sent.clone();
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
        }
        total += want_for(&run.records, t).len() + want_for_tag(&run.records, t, "sent2").len();
    }
    eprintln!("{golden}: {total} packets in {ticks} ticks identical");
    total
}

#[test]
fn leftthrown_matches_oracle() {
    run_left("worldleftthrown.golden", false);
}

#[test]
fn leftthrownb_matches_oracle() {
    run_left("worldleftthrownb.golden", false);
}
