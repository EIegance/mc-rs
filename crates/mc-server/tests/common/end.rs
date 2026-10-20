//! The differential run of the End scenarios of D163 (`ScenarioEnd` and its subclasses). The probe's records replayed here:
//! `clientpkt` (every client packet), `setb` / `xsetb` (block sets in the overworld / the End), `held` (stacks given to the
//! player), `xmob` (mobs made in the End), `endrandom` / `itemrandom` (the pinned Randoms). Compared every tick: the
//! player's packets, the player's state, the overworld's state and the End's (World.random, scheduled ticks,
//! randomTickLCG, entities).

use super::*;
use mc_core::entity::Entity;

/// The first player's entity, in whichever dimension it is in.
pub fn player_of(run: &mut Run) -> mc_core::entity::PlayerEntity {
    let eid = run.server.net().players[run.idx].eid;
    let dim = run.server.net().players[run.idx].dim;
    let stash = run.server.net().players[run.idx].leaving_stash.clone();
    run.server.with_net_in(dim, |_net, w| match w.entity_map.get(&eid) {
        Some(Entity::Player(p)) => (**p).clone(),
        // a player that left the End and waits for its respawn: the entity the handler left (the End's pass has removed it)
        _ if stash.is_some() => *stash.unwrap(),
        _ => panic!("the player is not in its dimension {dim}"),
    })
}

/// A mob the probe made in the End with `Entities.create(kind, world)`, `setPositionAndAngles`, `initialize(null)` and
/// `addEntity`.
pub fn make_end_mob(w: &mut mc_core::world::World, kind: i32, x: f64, y: f64, z: f64, yaw: f32, init: bool) {
    let mut e = super::make_mob(w, kind, x, y, z, yaw);
    if init {
        match &mut e {
            Entity::PathMob(m) => w.initialize_mob(m),
            _ => panic!("initializing a mob of type {kind} is not ported"),
        }
    }
    assert!(w.add_entity(e));
}

/// The `xdragon` records of tick `t` (the dragon's point, wings, flags and the parts' positions) against the End's dragon.
pub fn compare_dragons(records: &[mc_golden::Record], w: &mc_core::world::World, t: i32) {
    for r in records.at_tick(t).filter(|r| r.op == "xdragon" && r.v(0).i() == t) {
        let nid = r.v(1).i();
        let Some(m) = w.entity_map.values().find_map(|e| match e {
            Entity::PathMob(m) if m.base.network_id == nid => Some(m),
            _ => None,
        }) else {
            panic!("tick {t}: the dragon {nid} is not in the End");
        };
        let d = m.living.dragon.as_ref().expect("the dragon's state");
        let got = [d.target_x, d.target_y, d.target_z];
        for (k, v) in got.iter().enumerate() {
            assert_eq!(v.to_bits(), r.v(2 + k).d_bits(), "tick {t}: the dragon's target field {k} ({v} vs {})", r.v(2 + k).d());
        }
        assert_eq!(d.wing_position.to_bits(), r.v(5).f_bits(), "tick {t}: the wing position ({} vs {})", d.wing_position, r.v(5).f());
        assert_eq!(d.last_wing_position.to_bits(), r.v(6).f_bits(), "tick {t}: the last wing position");
        assert_eq!(d.needs_new_target, r.v(7).z(), "tick {t}: needsNewTarget");
        assert_eq!(d.restrict_movement, r.v(8).z(), "tick {t}: restrictMovement");
        assert_eq!(d.latest_segment, r.v(9).i(), "tick {t}: latestSegment");
        assert_eq!(d.ticks_since_death, r.v(10).i(), "tick {t}: ticksSinceDeath");
        assert_eq!(m.living.health.to_bits(), r.v(11).f_bits(), "tick {t}: the dragon's health ({} vs {})", m.living.health, r.v(11).f());
        for (k, part) in d.parts.iter().enumerate() {
            let got = [part.x, part.y, part.z];
            for (j, v) in got.iter().enumerate() {
                assert_eq!(v.to_bits(), r.v(12 + 3 * k + j).d_bits(), "tick {t}: the dragon's part {k} field {j} ({v} vs {})", r.v(12 + 3 * k + j).d());
            }
        }
    }
}

/// What a scenario's test can look at after each tick: the run and the tick (1-based).
pub type TickHook<'a> = &'a mut dyn FnMut(&mut Run, i32);

/// Runs an End golden. `ticks_expected` is the number of ticks the probe ran. `before` runs before each tick (the run, the
/// tick). Returns the packets compared.
pub fn run_end(golden: &str, ticks_expected: usize, before: TickHook, after: TickHook) -> usize {
    run_end_world(golden, false, ticks_expected, before, after)
}

/// [`run_end`] for a world whose `spawn-monsters` is `spawn_monsters`.
pub fn run_end_world(golden: &str, spawn_monsters: bool, ticks_expected: usize, before: TickHook, after: TickHook) -> usize {
    let mut run = start_seeded(golden, 3);
    run.server.world.spawn_animals = true;
    run.server.world.spawn_monsters = spawn_monsters;
    // the probe turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    let item_seed = run.records.iter().find(|r| r.op == "itemrandom").expect("the pinned seed").v(0).l();
    run.server.world.item_random = Some(mc_jvm::JavaRandom::new(item_seed));
    let end_random = run.records.iter().find(|r| r.op == "endrandom").expect("endrandom").v(0).l();
    run.server.enable_end(3, end_random, TICK_LCG, TICK_SOUND_COOLDOWN);
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, ticks_expected);
    let states: Vec<_> = run.records.iter().filter(|r| r.op == "pstate").cloned().collect();
    assert_eq!(states.len(), ticks_expected);
    let mut total = 0usize;
    // T10b (ScenarioNp7endrain): a second player that joins at 40 and stays in the overworld (`clientpkt2`, `sent2`), as `oracle_actions` has it
    let mut second: Option<u64> = None;
    // (the last tick is not run: the probe records the End's ticking chunks - with their identity hashes - at the start of the
    // next iteration, which does not exist for it)
    #[allow(clippy::needless_range_loop)]
    for k in 0..ticks - 1 {
        let t = k as i32 + 1;
        run.server.with_end(|w| w.entity_add_log.clear());
        // stacks given to the player (in whichever dimension he is)
        for r in run.records.at_tick(t).filter(|r| r.op == "held" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let eid = run.server.net().players[run.idx].eid;
            let dim = run.server.net().players[run.idx].dim;
            let (slot, id, count, dmg) = (r.v(1).i() as usize, r.v(2).i(), r.v(3).i(), r.v(4).i());
            let mut stack = mc_core::item::ItemStack::new(id, count, dmg);
            // (an optional enchantment: `held i:tick i:slot i:id i:count i:damage i:ench i:level`)
            if r.tokens.len() > 6 {
                mc_core::world::World::item_add_enchantment(&mut stack, r.v(5).i(), r.v(6).i());
            }
            run.server.with_net_in(dim, |_net, w| match w.entity_map.get_mut(&eid) {
                Some(Entity::Player(p)) => p.inventory.items[slot] = Some(stack),
                _ => panic!("the player is not in its dimension"),
            });
        }
        // a stack the probe puts into a container of the End, and a dispenser's own Random pinned (S3: `cset i:tick i:x i:y i:z
        // i:slot i:id i:count i:damage i:0`, `dpin i:tick i:x i:y i:z l:seed`)
        for r in run.records.at_tick(t).filter(|r| matches!(r.op.as_str(), "cset" | "dpin") && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            use mc_core::block_entity::BlockEntity as B;
            let (x, y, z) = (r.v(1).i(), r.v(2).i(), r.v(3).i());
            run.server.with_end(|w| match w.get_block_entity(x, y, z) {
                Some(B::Dispenser(d)) | Some(B::Dropper(d)) if r.op == "dpin" => d.random = Some(mc_jvm::JavaRandom::new(r.v(4).l())),
                Some(B::Dispenser(d)) | Some(B::Dropper(d)) => d.inventory[r.v(4).i() as usize] = Some(mc_core::item::ItemStack::new(r.v(5).i(), r.v(6).i(), r.v(7).i())),
                other => panic!("not a container of the End: {other:?}"),
            });
        }
        // an entity of another kind the probe made in the overworld (`oent i:tick i:kind d:x d:y d:z d:vx d:vy d:vz i:extra`)
        for r in run.records.at_tick(t).filter(|r| r.op == "oent" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (kind, x, y, z, v, extra) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), (r.v(5).d(), r.v(6).d(), r.v(7).d()), r.v(8).i());
            run.server.world_edit_at(t, |w| super::add_probe_entity(w, kind, x, y, z, v, extra));
        }
        // crystals the probe made in the overworld (`setPositionAndAngles(x, y, z, yaw, 0)`, `addEntity`)
        for r in run.records.at_tick(t).filter(|r| r.op == "ocrystal" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (x, y, z, yaw) = (r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f());
            run.server.world_edit_at(t, |w| {
                let mut c = mc_core::entity::CrystalEntity::new(w.entity_randoms);
                c.place(x, y, z, yaw);
                assert!(w.add_entity(Entity::Crystal(c)));
            });
        }
        // the probe damages a crystal (`takeDamage`): it explodes
        for r in run.records.at_tick(t).filter(|r| r.op == "cdmg" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let nid = r.v(1).i();
            assert!(r.v(2).z());
            run.server.world_edit_at(t, |w| {
                let id = *w.entity_order.iter().find(|id| w.entity_map[*id].base().network_id == nid).expect("the crystal");
                assert!(w.crystal_take_damage(id));
            });
        }
        // the player is made invulnerable (`abilities.invulnerable`, server side only)
        for _ in run.records.at_tick(t).filter(|r| r.op == "invul" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let eid = run.server.net().players[run.idx].eid;
            let dim = run.server.net().players[run.idx].dim;
            run.server.with_net_in(dim, |_net, w| match w.entity_map.get_mut(&eid) {
                Some(Entity::Player(p)) => p.abilities.invulnerable = true,
                _ => panic!("the player is not in its dimension"),
            });
        }
        // NP7: the time of day (`settime i:tick l:value`) and the void damage that kills the player (`pdmg i:tick z:took`)
        for r in run.records.iter().filter(|r| r.op == "settime" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            run.server.world.day_time = r.v(1).l();
        }
        // T10b: damage that leaves the player alive (`pdmg2 i:tick f:amount z:took`)
        for r in run.records.iter().filter(|r| r.op == "pdmg2" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let idx = run.idx;
            let took = run.server.damage_player_at(idx, t, mc_core::world::mining::PlayerDamage::OutOfWorld, r.v(1).f());
            assert_eq!(took, r.v(2).z(), "tick {t}: the void damage taken");
        }
        for r in run.records.iter().filter(|r| r.op == "pdmg" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let idx = run.idx;
            let took = run.server.damage_player_at(idx, t, mc_core::world::mining::PlayerDamage::OutOfWorld, 100.0);
            assert_eq!(took, r.v(1).z(), "tick {t}: the void damage taken");
        }
        // the player's game mode set by the probe (`setGameMode`)
        for r in run.records.at_tick(t).filter(|r| r.op == "gamemode" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let idx = run.idx;
            run.server.set_game_mode_at(idx, t, r.v(1).i());
        }
        // the dragon put somewhere (`setPositionAndAngles`) or given other health (`setHealth`) by the probe
        for r in run.records.at_tick(t).filter(|r| r.op == "dmove" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (nid, x, y, z, yaw, pitch) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f(), r.v(6).f());
            run.server.world_edit_in_at(1, t, |w| {
                let id = *w.entity_order.iter().find(|id| w.entity_map[*id].base().network_id == nid).expect("the dragon");
                let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) else { panic!("not a mob") };
                mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, pitch);
            });
        }
        for r in run.records.at_tick(t).filter(|r| r.op == "dhealth" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (nid, health) = (r.v(1).i(), r.v(2).f());
            run.server.world_edit_in_at(1, t, |w| {
                let id = *w.entity_order.iter().find(|id| w.entity_map[*id].base().network_id == nid).expect("the dragon");
                let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) else { panic!("not a mob") };
                m.living.health = health.clamp(0.0, m.living.max_health);
            });
        }
        // the client is moved by the server (`networkHandler.teleport`)
        for r in run.records.at_tick(t).filter(|r| r.op == "ptp" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let idx = run.idx;
            run.server.teleport_player_at(idx, t, r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f(), r.v(5).f());
        }
        for r in run.records.at_tick(t).filter(|r| r.op == "xmob" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (kind, x, y, z, yaw, init) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f(), r.v(6).i() != 0);
            run.server.world_edit_in_at(1, t, |w| make_end_mob(w, kind, x, y, z, yaw, init));
        }
        // T10b (ScenarioNp7endrain): `EndPortalBlock.forcePlace` set (an end portal block stays where it is put in the End: `endforce i:tick`)
        for _ in run.records.at_tick(t).filter(|r| r.op == "endforce" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            run.server.with_end(|w| w.end_portal_force_place = true);
        }
        // T10b (ScenarioNp7endrain): a mob made in the End on fire (`setFire(seconds)`), the overworld's weather (`wweather i:tick i:raining i:rainTime`)
        for r in run.records.at_tick(t).filter(|r| r.op == "xmobfire" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (kind, x, y, z, yaw, seconds) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f(), r.v(6).i());
            run.server.world_edit_in_at(1, t, |w| {
                let mut e = super::make_mob(w, kind, x, y, z, yaw);
                e.base_mut().on_fire_timer = seconds * 20;
                assert!(w.add_entity(e));
            });
        }
        for r in run.records.at_tick(t).filter(|r| r.op == "wweather" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            run.server.world.weather.raining = r.v(1).i() != 0;
            run.server.world.weather.rain_time = r.v(2).i();
        }
        for r in run.records.at_tick(t).filter(|r| r.op == "xsetb" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (x, y, z, id, meta, flags) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i(), r.v(6).i());
            run.server.world_edit_in_at(1, t, |w| {
                w.set_block_with_metadata(x, y, z, id, meta, flags);
            });
        }
        for r in run.records.at_tick(t).filter(|r| r.op == "setb" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            set_block_at(&mut run, t, r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i(), r.v(6).i());
        }
        if t == 40 && run.records.iter().any(|r| r.op == "clientpkt2") {
            let i = run.server.login_at("probe2", t);
            second = Some(run.server.net().players[i].eid);
            for r in run.records.iter().filter(|r| r.op == "clientpkt2").cloned().collect::<Vec<_>>() {
                run.server.queue_incoming(i, r.v(0).i(), r.bytes(1).to_vec());
            }
        }
        before(&mut run, t);
        // the gamerule doMobSpawning, as the probe set it (it is shared by the worlds)
        for r in run.records.at_tick(t).filter(|r| r.op == "xgamerule" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let on = r.v(1).z();
            run.server.world.do_mob_spawning = on;
            run.server.with_end(|w| w.do_mob_spawning = on);
        }
        set_identities(&mut run, k);
        // the identity hashes of the End's ticking chunks, as the original had them, and of its spawner's chunk map
        let order = run.records.at_tick(t).find(|r| r.op == "xtickorder" && r.v(0).i() == t).cloned();
        let spawn_order = run.records.at_tick(t).find(|r| r.op == "xspawnorder" && r.v(0).i() == t).cloned();
        run.server.with_end(|w| {
            w.identity_override = Some(match &order {
                Some(o) => (0..(o.tokens.len() - 1) / 3).map(|j| ((o.v(1 + 3 * j).i(), o.v(2 + 3 * j).i()), o.v(3 + 3 * j).i())).collect(),
                None => Default::default(),
            });
            if let Some(o) = &spawn_order {
                w.spawn_identity_override = Some((0..(o.tokens.len() - 1) / 3).map(|j| ((o.v(1 + 3 * j).i(), o.v(2 + 3 * j).i()), o.v(3 + 3 * j).i())).collect());
            }
        });
        // (an entity the original never made has no recorded attribute hashes: let the run reach the comparison of what was added)
        for nid in 2400..5000 {
            run.server.net().attr_hashes.entry(nid).or_insert((1, 2));
        }
        run.server.tick();
        // the entities added to the End this tick, in order (the original's `xadd`: not the player)
        {
            let want: Vec<i32> = run.records.at_tick(t).filter(|r| r.op == "xadd" && r.v(0).i() == t).map(|r| r.v(1).i()).collect();
            let have: Vec<i32> = run.server.with_end(|w| w.entity_add_log.iter().map(|(n, _)| *n).collect());
            assert_eq!(have, want, "tick {t}: the entities added to the End");
        }
        check_world(&mut run, k);
        compare_estates(&run.records, &mut run.server.world, t);
        // a debugging record: the End around the player, block for block (blocks, metadata: `xdump i:tick i:cx i:cz x:blocks x:metadata`)
        let mut bad: Vec<(i32, i32, usize, usize)> = Vec::new();
        for r in run.records.at_tick(t).filter(|r| r.op == "xdump" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (cx, cz) = (r.v(1).i(), r.v(2).i());
            let (blocks, meta) = (r.bytes(3).to_vec(), r.bytes(4).to_vec());
            run.server.with_end(|w| {
                let (mut nb, mut nm) = (0, 0);
                for x in 0..16 {
                    for z in 0..16 {
                        for y in 0..128 {
                            let i = (x * 16 + z) * 128 + y;
                            let (wx, wz) = (cx * 16 + x as i32, cz * 16 + z as i32);
                            let nib = |a: &Vec<u8>| if i % 2 == 0 { a[i / 2] >> 4 } else { a[i / 2] & 15 } as i32;
                            let got = (w.get_block(wx, y as i32, wz), w.get_block_metadata(wx, y as i32, wz));
                            let want = (blocks[i] as i32, nib(&meta));
                            if got != want {
                                if nb + nm < 4 {
                                    eprintln!("End chunk {cx},{cz} at {wx},{y},{wz}: vanilla (block, meta) {want:?}, port {got:?}");
                                }
                                nb += (got.0 != want.0) as usize;
                                nm += (got.1 != want.1) as usize;
                            }
                        }
                    }
                }
                if nb + nm > 0 {
                    bad.push((cx, cz, nb, nm));
                }
            });
        }
        assert!(bad.is_empty(), "tick {t}: End chunks differ (chunk x, z, blocks, metadata): {bad:?}");
        // the End: Random, scheduled ticks, randomTickLCG, entities
        if let Some(s) = run.records.at_tick(t).find(|r| r.op == "xtickstate" && r.v(0).i() == t).cloned() {
            run.server.with_end(|w| {
                if std::env::var("END_DEBUG").is_ok() { eprintln!("tick {t}: End chunks {} random {}", w.loaded_chunk_count(), w.random.internal_seed()); }
                assert_eq!(w.scheduled_ticks().count() as i32, s.v(2).i(), "tick {t}: the End's pending scheduled ticks");
                assert_eq!(w.random.internal_seed(), s.v(1).l(), "tick {t}: the End's World.random");
                assert_eq!(w.random_tick_lcg, s.v(3).i(), "tick {t}: the End's randomTickLCG");
                compare_estates_op(&run.records, w, t, "xestate");
                compare_dragons(&run.records, w, t);
            });
        }
        compare(&mut run, t, &[]);
        if let Some(eid) = second {
            let net = run.server.net();
            let sent2 = net.players.iter().chain(net.departed.iter()).find(|p| p.eid == eid).expect("the second player").sent.clone();
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
            total += want_for_tag(&run.records, t, "sent2").len();
        }
        assert!(!run.server.net().players.is_empty(), "tick {t}: the player is gone");
        let p = player_of(&mut run);
        // (the probe's own player object is the old one after the respawn: its state is not the new player's)
        if run.records.iter().any(|r| r.op == "respawned" && r.v(0).i() <= t) {
            after(&mut run, t);
            total += want_for(&run.records, t).len();
            continue;
        }
        let s = &states[k];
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
        after(&mut run, t);
        total += want_for(&run.records, t).len();
    }
    total
}
