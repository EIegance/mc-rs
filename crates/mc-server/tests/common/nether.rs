//! The differential run of the Nether scenarios of D158 (`ScenarioNether` and its subclasses): the portal journey of
//! `oracle_portal.rs`, then whatever the scenario does in the Nether. The probe's records replayed here: `clientpkt`
//! (every client packet), `setb` / `nfill` / `nsetb` (block sets), `held` / `nheld` (stacks given to the player), `nmob`
//! (mobs made in the Nether). Compared every tick: the player's packets, the player's state, the overworld's state and the
//! Nether's (World.random, scheduled ticks, randomTickLCG, entities).

use super::*;
use mc_core::entity::{Entity, MobKind};

/// The first player's entity, in whichever dimension it is in.
pub fn player_of(run: &mut Run) -> mc_core::entity::PlayerEntity {
    let eid = run.server.net().players[run.idx].eid;
    if let Some(Entity::Player(p)) = run.server.world.entity_map.get(&eid) {
        return (**p).clone();
    }
    run.server.with_nether(|w| match w.entity_map.get(&eid) {
        Some(Entity::Player(p)) => (**p).clone(),
        _ => panic!("the player is in neither world"),
    })
}

/// A mob the probe made with `Entities.create(kind, world)`, `setSize` (slimes), `setPositionAndAngles`, `initialize(null)`
/// and `addEntity`.
#[allow(clippy::too_many_arguments)]
pub fn make_mob(w: &mut mc_core::world::World, kind: i32, x: f64, y: f64, z: f64, yaw: f32, init: bool, size: i32) {
    let k = match kind {
        57 => MobKind::ZombiePigman,
        62 => MobKind::MagmaCube,
        56 => MobKind::Ghast,
        61 => MobKind::Blaze,
        51 => MobKind::Skeleton,
        90 => MobKind::Pig,
        93 => MobKind::Chicken,
        55 => MobKind::Slime,
        other => panic!("the probe made an entity of type {other}, which is not ported"),
    };
    let mut m = w.new_animal(k, x, y, z);
    if size >= 0 {
        mc_core::world::World::slime_set_size(&mut m, size);
    }
    mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
    if init {
        w.initialize_mob(&mut m);
    }
    assert!(w.add_entity(Entity::PathMob(Box::new(m))));
}

/// What a scenario's test can look at after each tick: the run and the tick (1-based).
pub type TickHook<'a> = &'a mut dyn FnMut(&mut Run, i32);

/// Runs a Nether golden: `ticks` is the number of ticks the probe ran, `expect_log` the Nether's `PortalForcer` paths.
/// Returns (packets compared, ticks the player spent in the Nether).
pub fn run_nether(golden: &str, ticks_expected: usize, expect_log: &[&str], hook: TickHook) -> (usize, usize) {
    run_nether_world(golden, 3, false, ticks_expected, expect_log, hook)
}

/// [`run_nether`] for a world of seed `seed`, with `spawn_monsters` as server.properties had it.
pub fn run_nether_world(golden: &str, seed: i64, spawn_monsters: bool, ticks_expected: usize, expect_log: &[&str], hook: TickHook) -> (usize, usize) {
    run_nether_inner(golden, seed, spawn_monsters, ticks_expected, expect_log, true, &mut |_, _| {}, hook)
}

/// [`run_nether`] for a scenario in which the player never leaves the overworld (nobody is in the Nether).
pub fn run_nether_stay(golden: &str, ticks_expected: usize, expect_log: &[&str], hook: TickHook) -> usize {
    run_nether_inner(golden, 3, false, ticks_expected, expect_log, false, &mut |_, _| {}, hook).0
}

/// [`run_nether`] with `pre` run right after each tick has been run, before anything is compared (a scenario's own state checks: they name
/// the first difference before the packets and entities do).
pub fn run_nether_pre(golden: &str, ticks_expected: usize, expect_log: &[&str], pre: TickHook, hook: TickHook) -> (usize, usize) {
    run_nether_inner(golden, 3, false, ticks_expected, expect_log, true, pre, hook)
}

#[allow(clippy::too_many_arguments)]
fn run_nether_inner(golden: &str, seed: i64, spawn_monsters: bool, ticks_expected: usize, expect_log: &[&str], needs_nether: bool, pre: TickHook, hook: TickHook) -> (usize, usize) {
    let mut run = start_seeded(golden, seed);
    run.server.world.spawn_animals = true;
    run.server.world.spawn_monsters = spawn_monsters;
    // the probe turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    let item_seed = run.records.iter().find(|r| r.op == "itemrandom").expect("the pinned seed").v(0).l();
    run.server.world.item_random = Some(mc_jvm::JavaRandom::new(item_seed));
    let nether_random = run.records.iter().find(|r| r.op == "netherrandom").expect("netherrandom").v(0).l();
    run.server.enable_nether(seed, nether_random, TICK_LCG, TICK_SOUND_COOLDOWN);
    // the identity hashes of horses' jump strength attributes (`horsehash i:nid i:hash`)
    for r in run.records.iter().filter(|r| r.op == "horsehash") {
        run.server.net().jump_hashes.insert(r.v(0).i(), r.v(1).i());
    }
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    // (the identity hashes of the attribute sets of the mobs the probe's world generation made: `attrhash i:nid i:h1 i:h2`)
    for r in run.records.iter().filter(|r| r.op == "attrhash").cloned().collect::<Vec<_>>() {
        run.server.net().attr_hashes.entry(r.v(0).i()).or_insert((r.v(1).i(), r.v(2).i()));
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, ticks_expected);
    let states: Vec<_> = run.records.iter().filter(|r| r.op == "pstate").cloned().collect();
    assert_eq!(states.len(), ticks_expected);
    let mut exp_rand: Option<(i64, i64)> = None;
    let mut total = 0usize;
    let mut in_nether = 0;
    // (the last tick is not run: the probe records the Nether's ticking chunks - with their identity hashes - at the start of the
    // next iteration, which does not exist for it)
    #[allow(clippy::needless_range_loop)]
    for k in 0..ticks - 1 {
        let t = k as i32 + 1;
        // (what is added to the Nether from here to the end of the tick is compared below)
        run.server.with_nether(|w| w.entity_add_log.clear());
        if t == 2 {
            // the iron-free part of the probe's tick 2: flint and steel in the first slot, a diamond sword in the second
            let eid = run.server.net().players[run.idx].eid;
            if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                p.inventory.items[0] = Some(mc_core::item::ItemStack::new(259, 1, 0));
                p.inventory.items[1] = Some(mc_core::item::ItemStack::new(276, 1, 0));
            }
        }
        // stacks given to the player (in whichever dimension he is)
        for r in run.records.at_tick(t).filter(|r| r.op == "nheld" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let eid = run.server.net().players[run.idx].eid;
            let (slot, id, count, dmg) = (r.v(1).i() as usize, r.v(2).i(), r.v(3).i(), r.v(4).i());
            let mut stack = mc_core::item::ItemStack::new(id, count, dmg);
            // (an optional enchantment: `nheld i:tick i:slot i:id i:count i:damage i:ench i:level`)
            if r.tokens.len() > 6 {
                mc_core::world::World::item_add_enchantment(&mut stack, r.v(5).i(), r.v(6).i());
            }
            let done = match run.server.world.entity_map.get_mut(&eid) {
                Some(Entity::Player(p)) => {
                    p.inventory.items[slot] = Some(stack.clone());
                    true
                }
                _ => false,
            };
            if !done {
                run.server.with_nether(|w| match w.entity_map.get_mut(&eid) {
                    Some(Entity::Player(p)) => p.inventory.items[slot] = Some(stack),
                    _ => panic!("the player is in neither world"),
                });
            }
        }
        // a stack the probe puts into a container of the Nether, and a dispenser's own Random pinned (S3: `cset i:tick i:x i:y i:z
        // i:slot i:id i:count i:damage i:0`, `dpin i:tick i:x i:y i:z l:seed`)
        for r in run.records.at_tick(t).filter(|r| matches!(r.op.as_str(), "cset" | "dpin") && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            use mc_core::block_entity::BlockEntity as B;
            let (x, y, z) = (r.v(1).i(), r.v(2).i(), r.v(3).i());
            run.server.with_nether(|w| match w.get_block_entity(x, y, z) {
                Some(B::Dispenser(d)) | Some(B::Dropper(d)) if r.op == "dpin" => d.random = Some(mc_jvm::JavaRandom::new(r.v(4).l())),
                Some(B::Dispenser(d)) | Some(B::Dropper(d)) => d.inventory[r.v(4).i() as usize] = Some(mc_core::item::ItemStack::new(r.v(5).i(), r.v(6).i(), r.v(7).i())),
                Some(B::Chest(c)) => c.inventory[r.v(4).i() as usize] = Some(mc_core::item::ItemStack::new(r.v(5).i(), r.v(6).i(), r.v(7).i())),
                other => panic!("not a container of the Nether: {other:?}"),
            });
        }
        // a console line the scenario queues (D208: console i:tick u:<UTF-16>; it runs at the end of the tick's worlds)
        for r in run.records.at_tick(t).filter(|r| r.op == "console" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let line = String::from_utf16(r.units(1)).expect("a console line");
            run.server.net().pending_console.push(line);
        }
        // the mobs the probe makes in the Nether
        for r in run.records.at_tick(t).filter(|r| r.op == "nmob"&& r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (kind, x, y, z, yaw, init, size) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f(), r.v(6).i() != 0, r.v(7).i());
            run.server.world_edit_in_at(-1, t, |w| make_mob(w, kind, x, y, z, yaw, init, size));
        }
        // a fishing bobber of the player's the probe made in the Nether (`nent i:tick d:x d:y d:z i:extra`)
        for r in run.records.at_tick(t).filter(|r| r.op == "nent" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (x, y, z, extra) = (r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).i());
            let p = player_of(&mut run);
            run.server.world_edit_in_at(-1, t, |w| add_player_bobber(w, &p, x, y, z, extra));
        }
        // an item and a mob the probe made in the overworld
        for r in run.records.at_tick(t).filter(|r| r.op == "oitem" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (x, y, z, id, count, dmg) = (r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).i(), r.v(5).i(), r.v(6).i());
            run.server.world_edit_at(t, |w| {
                let it = mc_core::entity::ItemEntity::new(x, y, z, mc_core::item::ItemStack::new(id, count, dmg));
                assert!(w.add_entity(Entity::Item(it)));
            });
        }
        // an item at rest and falling sand the probe made in the Nether (`nitem i:tick d:x d:y d:z i:id i:count i:damage`, `nsand i:tick d:x d:y d:z i:block
        // i:meta`: ScenarioPortalidle)
        for r in run.records.at_tick(t).filter(|r| r.op == "nitem" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (x, y, z, id, count, dmg) = (r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).i(), r.v(5).i(), r.v(6).i());
            run.server.world_edit_in_at(-1, t, |w| {
                let it = mc_core::entity::ItemEntity::new(x, y, z, mc_core::item::ItemStack::new(id, count, dmg));
                assert!(w.add_entity(Entity::Item(it)));
            });
        }
        for r in run.records.at_tick(t).filter(|r| r.op == "nsand" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (x, y, z, block, meta) = (r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).i(), r.v(5).i());
            run.server.world_edit_in_at(-1, t, |w| {
                assert!(w.add_entity(Entity::FallingBlock(mc_core::entity::FallingBlockEntity::new(x, y, z, block, meta))));
            });
        }
        // an entity of another kind the probe made in the overworld (`oent i:tick i:kind d:x d:y d:z d:vx d:vy d:vz i:extra`)
        for r in run.records.at_tick(t).filter(|r| r.op == "oent" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (kind, x, y, z, v, extra) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), (r.v(5).d(), r.v(6).d(), r.v(7).d()), r.v(8).i());
            if kind == 190 {
                // a fishing bobber of the player's (`new FishingBobberEntity(world, player)`)
                let p = player_of(&mut run);
                run.server.world_edit_at(t, |w| add_player_bobber(w, &p, x, y, z, extra));
            } else {
                run.server.world_edit_at(t, |w| add_probe_entity(w, kind, x, y, z, v, extra));
            }
        }
        // (the piston scenarios of the moved entities' `Entity.move` tail: `pse`)
        apply_pse(&mut run, t);
        for r in run.records.at_tick(t).filter(|r| r.op == "omob" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (kind, x, y, z, yaw, init) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f(), r.v(6).i() != 0);
            run.server.world_edit_at(t, |w| make_mob(w, kind, x, y, z, yaw, init, -1));
        }
        // boxes of blocks the probe set in the Nether (flags 2)
        for r in run.records.at_tick(t).filter(|r| r.op == "nfill" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (x0, y0, z0, x1, y1, z1, id) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i(), r.v(6).i(), r.v(7).i());
            run.server.world_edit_in_at(-1, t, |w| {
                for x in x0..=x1 {
                    for y in y0..=y1 {
                        for z in z0..=z1 {
                            w.set_block_with_metadata(x, y, z, id, 0, 2);
                        }
                    }
                }
            });
        }
        for r in run.records.at_tick(t).filter(|r| r.op == "nsetb" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (x, y, z, id, meta, flags) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i(), r.v(6).i());
            run.server.world_edit_in_at(-1, t, |w| {
                w.set_block_with_metadata(x, y, z, id, meta, flags);
            });
        }
        for r in run.records.at_tick(t).filter(|r| r.op == "setb" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            set_block_at(&mut run, t, r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i(), r.v(6).i());
        }
        // the gamerule doMobSpawning, as the probe set it (it is shared by the worlds)
        for r in run.records.at_tick(t).filter(|r| r.op == "ngamerule" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let on = r.v(1).z();
            run.server.world.do_mob_spawning = on;
            run.server.with_nether(|w| w.do_mob_spawning = on);
        }
        set_identities(&mut run, k);
        // the identity hashes of the Nether's ticking chunks, as the original had them, and of its spawner's chunk map
        let order = run.records.at_tick(t).find(|r| r.op == "ntickorder" && r.v(0).i() == t).cloned();
        let spawn_order = run.records.at_tick(t).find(|r| r.op == "nspawnorder" && r.v(0).i() == t).cloned();
        run.server.with_nether(|w| {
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
        pre(&mut run, t);
        // the entities added to the Nether this tick, in order (the original's `entadd` of the Nether's listener: not the player)
        {
            let want: Vec<i32> = run.records.at_tick(t).filter(|r| r.op == "nadd" && r.v(0).i() == t).map(|r| r.v(1).i()).collect();
            let have: Vec<i32> = run.server.with_nether(|w| w.entity_add_log.iter().map(|(n, _)| *n).collect());
            if have != want {
                let log: Vec<String> = run.server.with_nether(|w| {
                    w.entity_add_log
                        .iter()
                        .map(|(n, k)| {
                            let e = w.entity_map.values().find(|e| e.base().network_id == *n);
                            match e {
                                Some(mc_core::entity::Entity::PathMob(m)) => format!("{n} {k} {:?} at {:.2} {:.2} {:.2}", m.kind, m.base.x, m.base.y, m.base.z),
                                Some(e) => format!("{n} {k} at {:.2} {:.2} {:.2}", e.base().x, e.base().y, e.base().z),
                                None => format!("{n} {k} (gone)"),
                            }
                        })
                        .collect()
                });
                eprintln!("the port added: {log:#?}");
            }
            assert_eq!(have, want, "tick {t}: the entities added to the Nether");
        }
        // the JVM-wide randoms, where the scenario records them (`mrand i:tick l:Math.random seed l:Randoms made`, when they changed)
        if let Some(r) = run.records.at_tick(t).find(|r| r.op == "mrand" && r.v(0).i() == t).cloned() {
            exp_rand = Some((r.v(1).l(), r.v(2).l()));
        }
        if let Some(e) = exp_rand {
            assert_eq!((run.server.world.math_random.internal_seed(), run.server.world.entity_randoms), e, "tick {t}: Math.random's seed, Randoms made");
        }
        check_world(&mut run, k);
        compare_estates(&run.records, &mut run.server.world, t);
        // a debugging record: the Nether around the player, block for block (blocks, metadata, block light)
        let mut bad: Vec<(i32, i32, usize, usize, usize)> = Vec::new();
        for r in run.records.at_tick(t).filter(|r| r.op == "ndump" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (cx, cz) = (r.v(1).i(), r.v(2).i());
            let (blocks, meta, light) = (r.bytes(3).to_vec(), r.bytes(4).to_vec(), r.bytes(5).to_vec());
            run.server.with_nether(|w| {
                let (mut nb, mut nm, mut nl) = (0, 0, 0);
                for x in 0..16 {
                    for z in 0..16 {
                        for y in 0..128 {
                            let i = (x * 16 + z) * 128 + y;
                            let (wx, wz) = (cx * 16 + x as i32, cz * 16 + z as i32);
                            let nib = |a: &Vec<u8>| if i % 2 == 0 { a[i / 2] >> 4 } else { a[i / 2] & 15 } as i32;
                            let got = (w.get_block(wx, y as i32, wz), w.get_block_metadata(wx, y as i32, wz), w.get_light(mc_core::world::LightType::Block, wx, y as i32, wz));
                            let want = (blocks[i] as i32, nib(&meta), nib(&light));
                            if got != want {
                                if nb + nm + nl < 4 {
                                    eprintln!("nether chunk {cx},{cz} at {wx},{y},{wz}: vanilla (block, meta, light) {want:?}, port {got:?}");
                                }
                                nb += (got.0 != want.0) as usize;
                                nm += (got.1 != want.1) as usize;
                                nl += (got.2 != want.2) as usize;
                            }
                        }
                    }
                }
                if nb + nm + nl > 0 {
                    bad.push((cx, cz, nb, nm, nl));
                }
            });
        }
        assert!(bad.is_empty(), "tick {t}: Nether chunks differ (chunk x, z, blocks, metadata, light): {bad:?}");
        // a debugging record: the Nether's pending scheduled ticks, in order
        if let Some(r) = run.records.at_tick(t).find(|r| r.op == "npending" && r.v(0).i() == t).cloned() {
            run.server.with_nether(|w| {
                let want: Vec<(i32, i32, i32, i32, i64, i32)> = (0..(r.tokens.len() - 1) / 6).map(|j| (r.v(1 + 6 * j).i(), r.v(2 + 6 * j).i(), r.v(3 + 6 * j).i(), r.v(4 + 6 * j).i(), r.v(5 + 6 * j).l(), r.v(6 + 6 * j).i())).collect();
                let have: Vec<(i32, i32, i32, i32, i64, i32)> = w.scheduled_ticks().map(|e| (e.x, e.y, e.z, e.block, e.time, e.priority)).collect();
                if want != have {
                    let first = (0..want.len().max(have.len())).find(|&i| want.get(i) != have.get(i)).unwrap();
                    let mut by_block = std::collections::BTreeMap::<i32, (i32, i32)>::new();
                    for e in &want {
                        by_block.entry(e.3).or_default().0 += 1;
                    }
                    for e in &have {
                        by_block.entry(e.3).or_default().1 += 1;
                    }
                    let diff: Vec<_> = by_block.iter().filter(|(_, (a, b))| a != b).collect();
                    panic!(
                        "tick {t}: pending ticks differ: {} vs {}; first difference at #{first}: want {:?}, have {:?}; per block (want, have) where they differ: {diff:?}",
                        want.len(),
                        have.len(),
                        want.get(first),
                        have.get(first)
                    );
                }
            });
        }
        // the Nether: Random, scheduled ticks, randomTickLCG, entities
        if let Some(s) = run.records.at_tick(t).find(|r| r.op == "ntickstate" && r.v(0).i() == t).cloned() {
            run.server.with_nether(|w| {
                assert_eq!(w.scheduled_ticks().count() as i32, s.v(2).i(), "tick {t}: the Nether's pending scheduled ticks");
                assert_eq!(w.random.internal_seed(), s.v(1).l(), "tick {t}: the Nether's World.random");
                assert_eq!(w.random_tick_lcg, s.v(3).i(), "tick {t}: the Nether's randomTickLCG");
                compare_estates_op(&run.records, w, t, "nestate");
            });
        }
        compare(&mut run, t, &[]);
        assert!(!run.server.net().players.is_empty(), "tick {t}: the player is gone");
        let p = player_of(&mut run);
        if p.base.dimension == -1 {
            in_nether += 1;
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
        hook(&mut run, t);
        total += want_for(&run.records, t).len();
    }
    let log = run.server.with_nether(|w| w.portal_log.clone());
    eprintln!("portal forcer: the Nether {:?}, the overworld {:?}", log, run.server.world.portal_log);
    // (`["*"]`: the scenario checks the forcers itself)
    if expect_log != ["*"] {
        assert_eq!(log, expect_log, "the PortalForcer's paths in the Nether");
    }
    assert!(!needs_nether || in_nether > 40, "the player spent {in_nether} ticks in the Nether");
    (total, in_nether)
}
