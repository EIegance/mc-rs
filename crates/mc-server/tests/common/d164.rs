//! The scenario runner of the D164 tests (hanging entities, anvil, ender chest, beacon): a generic replay of a
//! `Scenario` golden (ScenarioHanging ...): the stage the probe built (`wfill`), what it gave the player (`give`,
//! `givecolor`, `health`), items it dropped (`itemat`), the client's packets (both players), then every tick compared:
//! both connections' packets, every entity's state, the first player's state and finally its save data.

#![allow(dead_code)]

use super::*;
use mc_core::entity::Entity;
use mc_core::item::ItemStack;

/// Scenario hooks: `before(run, t)` runs after the standard replay of tick `t`'s records and before the tick;
/// `after(run, t)` after the tick's world checks.
pub type Hook<'a> = Box<dyn FnMut(&mut Run, i32) + 'a>;

pub struct Hooks<'a> {
    pub before: Hook<'a>,
    pub after: Hook<'a>,
}

impl Hooks<'_> {
    pub fn none() -> Self {
        Hooks { before: Box::new(|_, _| {}), after: Box::new(|_, _| {}) }
    }
}

/// Replays the golden `golden` (`ticks_expected` ticks); returns the number of packets compared.
pub fn run_scenario(golden: &str, ticks_expected: usize, label: &str, mut hooks: Hooks) -> usize {
    let mut run = start(golden);
    run.server.world.spawn_animals = true;
    // the scenario turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    if let Some(r) = run.records.iter().find(|r| r.op == "itemrandom") {
        run.server.world.item_random = Some(mc_jvm::JavaRandom::new(r.v(0).l()));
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
    assert_eq!(ticks, ticks_expected);
    let states: Vec<_> = run.records.iter().filter(|r| r.op == "pstate").cloned().collect();
    assert_eq!(states.len(), ticks);
    let mut second: Option<(usize, u64)> = None;
    let mut total = 0usize;
    #[allow(clippy::needless_range_loop)]
    for k in 0..ticks {
        let t = k as i32 + 1;
        if t == 40 {
            let i = run.server.login_at("probe2", t);
            let eid = run.server.net().players[i].eid;
            for r in run.records.iter().filter(|r| r.op == "clientpkt2").cloned().collect::<Vec<_>>() {
                run.server.queue_incoming(i, r.v(0).i(), r.bytes(1).to_vec());
            }
            second = Some((i, eid));
        }
        // the stage the probe built at this tick (flags 2: no neighbour updates), in record order
        for r in run.records.at_tick(t).filter(|r| r.op == "wfill" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            for x in r.v(1).i()..=r.v(4).i() {
                for y in r.v(2).i()..=r.v(5).i() {
                    for z in r.v(3).i()..=r.v(6).i() {
                        set_block_at(&mut run, t, x, y, z, r.v(7).i(), r.v(8).i(), r.v(9).i());
                    }
                }
            }
        }
        // the mobs the probe placed, before their tick
        for r in run.records.at_tick(t).filter(|r| r.op == "mobat" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (kind, x, y, z, yaw) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f());
            let e = {
                let w = &mut run.server.world;
                make_mob(w, kind, x, y, z, yaw)
            };
            assert!(run.server.add_entity_at(e, t));
        }
        // an entity of another kind the probe made (`oent i:tick i:kind d:x d:y d:z d:vx d:vy d:vz i:extra`)
        for r in run.records.at_tick(t).filter(|r| r.op == "oent" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (kind, x, y, z, v, extra) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), (r.v(5).d(), r.v(6).d(), r.v(7).d()), r.v(8).i());
            run.server.world_edit_at(t, |w| add_probe_entity(w, kind, x, y, z, v, extra));
        }
        // `Entity.remove()` between ticks (T2: `mkill i:tick i:networkId`): flagged removed; the world's pass drops it
        for r in run.records.at_tick(t).filter(|r| r.op == "mkill" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let nid = r.v(1).i();
            let id = *run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).expect("the entity to remove").0;
            run.server.world.entity_map.get_mut(&id).expect("the entity").base_mut().removed = true;
        }
        // horses the probe set up (D167): type, variant, tame, the attribute bases (negative: kept), the health
        for r in run.records.at_tick(t).filter(|r| r.op == "horsemod" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let nid = r.v(1).i();
            let id = *run
                .server
                .world
                .entity_map
                .iter()
                .find(|(_, e)| matches!(e, Entity::PathMob(m) if m.base.network_id == nid))
                .map(|(id, _)| id)
                .expect("the horse");
            if let Some(Entity::PathMob(m)) = run.server.world.entity_map.get_mut(&id) {
                let l = &mut m.living;
                let h = l.horse.as_mut().expect("a horse");
                h.htype = r.v(2).i();
                h.variant = r.v(3).i();
                if r.v(4).i() != 0 {
                    h.set_flag(2, true);
                    h.owner = "probe".to_string();
                }
                let (hp, speed, jump) = (r.v(5).d(), r.v(6).d(), r.v(7).d());
                if hp >= 0.0 {
                    h.max_health_base = Some(hp);
                    l.max_health = hp as f32;
                    l.health = l.max_health;
                }
                if speed >= 0.0 {
                    l.movement_speed = speed;
                }
                if jump >= 0.0 {
                    // (setBase marks the attribute dirty only when the value changes)
                    let h = l.horse.as_mut().expect("a horse");
                    if jump != h.jump_base {
                        h.jump_base = jump;
                        h.note_changed("horse.jumpStrength");
                    }
                }
            }
        }
        // levels the probe gave the player (ServerPlayerEntity.addXp: lastSentXp = -1)
        for r in run.records.at_tick(t).filter(|r| r.op == "xplevels" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let eid = run.eid;
            let n = r.v(1).i();
            run.server.world_edit_at(t, |w| {
                if let Some(Entity::Player(mut p)) = w.entity_map.remove(&eid) {
                    w.player_add_levels(&mut p, n);
                    w.entity_map.insert(eid, Entity::Player(p));
                }
            });
            let idx = run.idx;
            run.server.net().players[idx].last_sent_xp = -1;
        }
        // item entities the probe dropped into the world
        for r in run.records.at_tick(t).filter(|r| r.op == "itemat" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let it = mc_core::entity::ItemEntity::new(r.v(1).d(), r.v(2).d(), r.v(3).d(), ItemStack::new(r.v(4).i(), r.v(5).i(), r.v(6).i()));
            assert!(run.server.add_entity_at(Entity::Item(it), t));
        }
        // what the probe gave the player or set (health) before this tick
        let eid = run.eid;
        for r in run.records.at_tick(t).filter(|r| matches!(r.op.as_str(), "give" | "givecolor" | "givenbt" | "health" | "wweather") && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            if r.op == "wweather" {
                run.server.world.weather.raining = r.v(1).i() != 0;
                run.server.world.weather.rain_time = r.v(2).i();
                continue;
            }
            if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                if r.op == "give" {
                    let (slot, id) = (r.v(1).i() as usize, r.v(2).i());
                    p.inventory.items[slot] = if id < 0 { None } else { Some(ItemStack::new(id, r.v(3).i(), r.v(4).i())) };
                } else if r.op == "givenbt" {
                    // an ItemStack with its tag, as ItemStack.writeNbt saved it
                    let c = mc_core::nbt::read(r.bytes(2)).expect("a compound").compound;
                    p.inventory.items[r.v(1).i() as usize] = mc_core::chunk::read_item_stack_pub(&c).expect("a stack");
                } else if r.op == "givecolor" {
                    // ArmorItem.setColor: the tag's "display" holds the "color"
                    let mut st = ItemStack::new(r.v(2).i(), 1, 0);
                    let mut tag = mc_core::nbt::NbtCompound::new();
                    let mut display = mc_core::nbt::NbtCompound::new();
                    display.put("color", mc_core::nbt::Nbt::Int(r.v(3).i()));
                    tag.put("display", mc_core::nbt::Nbt::Compound(display));
                    st.nbt = Some(tag);
                    p.inventory.items[r.v(1).i() as usize] = Some(st);
                } else {
                    p.living.health = r.v(1).f();
                }
            }
        }
        (hooks.before)(&mut run, t);
        set_identities(&mut run, k);
        run.server.tick();
        // MinecraftServer.tick: every 900 ticks the worlds and players are saved (after the tick)
        if t % 900 == 0 {
            run.server.world.touch_saved_tags();
        }
        check_world(&mut run, k);
        compare_estates(&run.records, &mut run.server.world, t);
        (hooks.after)(&mut run, t);
        check_player_state(&run, &states[k], t);
        compare(&mut run, t, &[]);
        if let Some((_, eid)) = second {
            let net = run.server.net();
            let sent2 = net.players.iter().chain(net.departed.iter()).find(|p| p.eid == eid).expect("the second player").sent.clone();
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
        }
        total += want_for(&run.records, t).len() + want_for_tag(&run.records, t, "sent2").len();
    }
    // the first player's save data (players/NAME.dat)
    let want = run.records.iter().find(|r| r.op == "playernbt").expect("playernbt").bytes(0).to_vec();
    let eid = run.eid;
    let mut have = match &run.server.world.entity_map[&eid] {
        Entity::Player(p) => mc_core::entity_nbt::write_player(p),
        _ => unreachable!(),
    };
    // the probe zeroes every UUID of the player's data (EntityNbtProbe.zeroUuids: the player's own, the attribute modifiers',
    // and the stacks' tags it reaches by reference)
    zero_all_uuids(&mut have);
    let ours = mc_core::nbt::write_ref(&mc_jvm::JString::from(""), &have).expect("encodes");
    if ours != want {
        let w = mc_core::nbt::read(&want).unwrap().compound;
        for (k, v) in w.iter() {
            match have.get_j(k) {
                None => eprintln!("missing {k}"),
                Some(o) if format!("{o:?}") != format!("{v:?}") => eprintln!("{k}: want {v:?} have {o:?}"),
                _ => {}
            }
        }
        for (k, _) in have.iter() {
            if w.get_j(k).is_none() {
                eprintln!("extra {k}");
            }
        }
        panic!("the player's NBT differs");
    }
    // COV3b: the ender chest's contents (`EnderItems`) read back into a new player and written again: the same bytes
    if label == "enderchest" {
        let root = mc_core::nbt::read(&want).unwrap().compound;
        assert!(root.contains("EnderItems"), "the save data holds the ender chest");
        let spawn = run.server.world.spawn_point;
        let mut fresh = run.server.world.new_server_player("probe", spawn, 16, 0);
        mc_core::entity_nbt::read_player(&mut fresh, &root).expect("the player data reads");
        assert!(fresh.ender_items.iter().any(|s| s.is_some()), "the ender items were read");
        let mut again = mc_core::entity_nbt::write_player(&fresh);
        zero_all_uuids(&mut again);
        // (the rest of the data - the held tool's attribute modifier - is put back by the player's tick, not by reading)
        assert_eq!(format!("{:?}", again.get("EnderItems")), format!("{:?}", root.get("EnderItems")), "the ender items read back and written again");
    }
    eprintln!("{label}: {total} packets in {ticks} ticks identical");
    total
}

/// `EntityNbtProbe.zeroUuids`: every `UUIDMost` / `UUIDLeast` long of the compound, at any depth (through lists and compounds),
/// is zero.
pub fn zero_all_uuids(c: &mut mc_core::nbt::NbtCompound) {
    let keys: Vec<String> = c.iter().map(|(k, _)| k.to_string_lossy()).collect();
    for key in keys {
        match c.get_mut(&key) {
            Some(mc_core::nbt::Nbt::Long(v)) if key == "UUIDMost" || key == "UUIDLeast" => *v = 0,
            Some(mc_core::nbt::Nbt::Compound(sub)) => zero_all_uuids(sub),
            Some(mc_core::nbt::Nbt::List(l)) => zero_list(l),
            _ => {}
        }
    }
}

fn zero_list(l: &mut mc_core::nbt::NbtList) {
    for e in l.elements.iter_mut() {
        match e {
            mc_core::nbt::Nbt::Compound(c) => zero_all_uuids(c),
            mc_core::nbt::Nbt::List(sub) => zero_list(sub),
            _ => {}
        }
    }
}

/// The first player's state after tick `t`: position, velocity, fall distance, health, food, saturation, exhaustion.
fn check_player_state(run: &Run, s: &mc_golden::Record, t: i32) {
    match &run.server.world.entity_map[&run.eid] {
        Entity::Player(p) => {
            let have: Vec<u64> = vec![
                p.base.x.to_bits(),
                p.base.y.to_bits(),
                p.base.z.to_bits(),
                p.base.yaw.to_bits() as u64,
                p.living.pitch.to_bits() as u64,
                p.base.velocity_x.to_bits(),
                p.base.velocity_y.to_bits(),
                p.base.velocity_z.to_bits(),
                p.base.fall_distance.to_bits() as u64,
                p.base.on_ground as u64,
                p.living.health.to_bits() as u64,
                p.food_level as u64,
                p.saturation.to_bits() as u64,
                p.exhaustion.to_bits() as u64,
            ];
            let want: Vec<u64> = vec![
                s.v(1).d_bits(),
                s.v(2).d_bits(),
                s.v(3).d_bits(),
                s.v(4).f_bits() as u64,
                s.v(5).f_bits() as u64,
                s.v(7).d_bits(),
                s.v(8).d_bits(),
                s.v(9).d_bits(),
                s.v(10).f_bits() as u64,
                s.v(11).z() as u64,
                s.v(12).f_bits() as u64,
                s.v(13).i() as u64,
                s.v(14).f_bits() as u64,
                s.v(15).f_bits() as u64,
            ];
            let names = ["x", "y", "z", "yaw", "pitch", "vx", "vy", "vz", "fall", "onGround", "health", "food", "saturation", "exhaustion"];
            for i in 0..have.len() {
                assert_eq!(have[i], want[i], "tick {t}: the player state field {} (f32 / f64 as raw bits)", names[i]);
            }
        }
        _ => unreachable!(),
    }
}


/// The horses' save data the probe recorded before tick `t` (`entnbt`, D157.dumpNbt) against the port's, and reading it back
/// and saving it again against the second record.
pub fn check_horse_nbt(run: &mut Run, t: i32) {
            // the horses' save data, recorded by the probe before this tick, and what reading it back makes
            let wants: Vec<_> = run.records.at_tick(t).filter(|r| r.op == "entnbt" && r.v(0).i() == t).cloned().collect();
            if wants.is_empty() {
                return;
            }
            let have: Vec<_> = run
                .server
                .world
                .entity_order
                .iter()
                .filter_map(|id| match &run.server.world.entity_map[id] {
                    e @ mc_core::entity::Entity::PathMob(m) if m.kind == mc_core::entity::MobKind::Horse => Some(e.clone()),
                    _ => None,
                })
                .collect();
            assert_eq!(have.len(), wants.len(), "tick {t}: the horses");
            let ids: Vec<_> = have.iter().map(|e| e.base().network_id).collect();
            for (i, r) in wants.iter().enumerate() {
                let e = &have[i];
                // Entity.writeNbt writes a ridden entity too (writeNbtIfNotMount, the chunk's save, does not)
                let mut unmounted = e.clone();
                unmounted.base_mut().rider = None;
                let mut n = mc_core::entity_nbt::write_entity(&unmounted).expect("saved");
                zero_uuids(&mut n);
                let ours = mc_core::nbt::write_ref(&mc_jvm::JString::from(""), &n).expect("encodes");
                if ours != r.bytes(2) {
                    let w = mc_core::nbt::read(r.bytes(2)).unwrap().compound;
                    for (k, v) in w.iter() {
                        match n.get_j(k) {
                            None => eprintln!("missing {k}"),
                            Some(o) if format!("{o:?}") != format!("{v:?}") => eprintln!("{k}: want {v:?} have {o:?}"),
                            _ => {}
                        }
                    }
                    for (k, _) in n.iter() {
                        if w.get_j(k).is_none() {
                            eprintln!("extra {k}");
                        }
                    }
                    panic!("tick {t}: the saved horse {} differs", ids[i]);
                }
                // reading it back and saving it again gives the second record
                let back = run.server.world.read_entity(&mc_core::nbt::read(r.bytes(2)).unwrap().compound).expect("a horse is read");
                let mut again = mc_core::entity_nbt::write_entity(&back).expect("saved");
                zero_uuids(&mut again);
                let ours2 = mc_core::nbt::write_ref(&mc_jvm::JString::from(""), &again).expect("encodes");
                assert_eq!(ours2, r.bytes(3), "tick {t}: horse {} read back and saved again", ids[i]);
            }
        }

fn zero_uuids(n: &mut mc_core::nbt::NbtCompound) {
    n.put("UUIDMost", mc_core::nbt::Nbt::Long(0));
    n.put("UUIDLeast", mc_core::nbt::Nbt::Long(0));
}
