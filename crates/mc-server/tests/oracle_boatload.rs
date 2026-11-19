//! Differential test (HAS-VEHICLES-LOAD): a boat and a minecart that enter the world as a saved chunk's entities do
//! (`WorldChunk.addEntity` + `World.loadEntities`, made from their own NBT; no vehicle was ever added with `World.addEntity`
//! in the session), then a pig and an item entity fall onto each from four blocks up (oracle/golden/worldboatload.golden,
//! ScenarioBoatload). A plain mover is blocked by a boat's collision box whether the boat was added or loaded: the fast path
//! of the collision query (`has_vehicles`) must be on for a loaded one. The packets of both connections and every entity's
//! state match the original's.

mod common;
use common::*;
use mc_core::entity::{Entity, MobKind};

#[test]
fn boatload_matches_oracle() {
    let mut run = start("worldboatload.golden");
    run.server.world.spawn_animals = true;
    // the scenario turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 80);
    let mut second: Option<u64> = None;
    let mut total = 0usize;
    let mut loaded = 0;
    let mut pig_tops: Vec<f64> = Vec::new();
    for k in 0..ticks {
        let t = k as i32 + 1;
        if t == 40 {
            let i = run.server.login_at("probe2", t);
            second = Some(run.server.net().players[i].eid);
        }
        for r in run.records.iter().filter(|r| matches!(r.op.as_str(), "wfill" | "vload" | "vmob" | "vitem") && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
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
                "vload" => {
                    // (the original made the vehicle with its constructor, wrote it and made it again from the tag)
                    let (kind, x, y, z) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d());
                    let first = if kind == 0 { run.server.world.new_boat(x, y, z) } else { run.server.world.new_minecart(0, x, y, z) };
                    run.server.world.entity_constructed_unused();
                    let nbt = mc_core::entity_nbt::write_entity(&first).expect("a vehicle is saved");
                    let fresh = run.server.world.read_entity(&nbt).expect("the vehicle is read back");
                    run.server.world_edit_at(t, |w| w.add_loaded_entity(fresh));
                    loaded += 1;
                }
                "vmob" => {
                    let (x, y, z, yaw) = (r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f());
                    let mut m = run.server.world.new_animal(MobKind::Pig, x, y, z);
                    mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
                    assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
                }
                _ => {
                    let it = mc_core::entity::ItemEntity::new(r.v(1).d(), r.v(2).d(), r.v(3).d(), mc_core::item::ItemStack::new(r.v(4).i(), r.v(5).i(), r.v(6).i()));
                    assert!(run.server.add_entity_at(Entity::Item(it), t));
                }
            }
        }
        set_identities(&mut run, k);
        run.server.tick();
        if t == 60 {
            pig_tops = run.server.world.entity_map.values().filter_map(|e| match e {
                Entity::PathMob(m) => Some(m.base.y),
                _ => None,
            }).collect();
        }
        check_world(&mut run, k);
        compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
        if let Some(eid) = second {
            let net = run.server.net();
            let sent2 = net.players.iter().chain(net.departed.iter()).find(|p| p.eid == eid).expect("the second player").sent.clone();
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
        }
        total += want_for(&run.records, t).len() + want_for_tag(&run.records, t, "sent2").len();
    }
    assert_eq!(loaded, 2);
    assert!(!pig_tops.is_empty());
    eprintln!("boatload: {total} packets in {ticks} ticks identical; the pigs' heights at tick 60: {pig_tops:?}");
}
