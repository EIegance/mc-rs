//! Differential test (D156): the Nether. A player lights a portal, walks in, changes dimension after 80 ticks (the Respawn
//! packet, the chunk maps, the portal the PortalForcer builds in the Nether, the teleport), walks out and back in (the portal
//! cooldown) and goes home. Every packet the player is sent, the player's state each tick, the overworld's state and the
//! Nether's (World.random, scheduled ticks, randomTickLCG, entities) match the original's
//! (oracle/golden/worldportal.golden, ScenarioPortal).

mod common;
use common::*;
use mc_core::entity::Entity;

/// The first player's entity, in whichever dimension it is in.
fn player_of(run: &mut Run) -> mc_core::entity::PlayerEntity {
    let eid = run.server.net().players[run.idx].eid;
    if let Some(Entity::Player(p)) = run.server.world.entity_map.get(&eid) {
        return (**p).clone();
    }
    run.server.with_nether(|w| match w.entity_map.get(&eid) {
        Some(Entity::Player(p)) => (**p).clone(),
        _ => panic!("the player is in neither world"),
    })
}

/// What the transport saw at a mid-tick flush (`Net::eager_flush`): the tick, the id of the packet sent last, how many packets the
/// player had been sent that tick by then.
type Flushes = std::rc::Rc<std::cell::RefCell<Vec<(i32, u8, usize)>>>;

fn run_portal(golden: &str, expect_ticks: usize, expect_log: &[&str], second_player: bool) {
    run_portal_with(golden, expect_ticks, expect_log, second_player, None);
}

fn run_portal_with(golden: &str, expect_ticks: usize, expect_log: &[&str], second_player: bool, flushes: Option<Flushes>) {
    run_portal_full(golden, expect_ticks, expect_log, second_player, flushes, i32::MAX);
}

/// [`run_portal_with`]; the first player's own state is compared up to tick `state_until` (a dead player's object stays out of the
/// comparison after his respawn).
fn run_portal_full(golden: &str, expect_ticks: usize, expect_log: &[&str], second_player: bool, flushes: Option<Flushes>, state_until: i32) {
    let mut run = start(golden);
    if let Some(f) = flushes {
        run.server.net().eager_flush = Some(std::rc::Rc::new(move |net, i| {
            let p = &net.players[i];
            let tick = net.ticks;
            let this_tick = p.sent.iter().filter(|s| s.tick == tick).count();
            f.borrow_mut().push((tick, p.sent.last().expect("a packet was sent").id, this_tick));
        }));
    }
    run.server.world.spawn_animals = true;
    // the probe turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    let seed = run.records.iter().find(|r| r.op == "itemrandom").expect("the pinned seed").v(0).l();
    run.server.world.item_random = Some(mc_jvm::JavaRandom::new(seed));
    let nether_random = run.records.iter().find(|r| r.op == "netherrandom").expect("netherrandom").v(0).l();
    run.server.enable_nether(3, nether_random, TICK_LCG, TICK_SOUND_COOLDOWN);
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, expect_ticks);
    let states: Vec<_> = run.records.iter().filter(|r| r.op == "pstate").cloned().collect();
    assert_eq!(states.len(), expect_ticks);
    let mut total = 0usize;
    let mut in_nether = 0;
    let mut second: Option<u64> = None;
    // NP7: the seeds of /spreadplayers' own Random
    {
        let seeds: Vec<i64> = run.records.iter().filter(|r| r.op == "spreadseed").map(|r| r.v(1).l()).collect();
        run.server.net().spread_seeds.extend(seeds);
    }
    #[allow(clippy::needless_range_loop)]
    // (the last tick is not run: the probe records the Nether's ticking chunks - with their identity hashes - at the start of the
    // next iteration, which does not exist for it)
    for k in 0..ticks - 1 {
        let t = k as i32 + 1;
        if second_player && t == 50 {
            // fire resistance for 3600 ticks, given between ticks 49 and 50
            let eid = run.server.net().players[run.idx].eid;
            run.server.world_edit_at(t, |w| {
                let Some(Entity::Player(mut p)) = w.entity_map.remove(&eid) else { panic!("the player") };
                w.player_add_effect(&mut p, mc_core::entity::EffectInstance::new(12, 3600, 0));
                w.entity_map.insert(eid, Entity::Player(p));
            });
        }
        if second_player && t == 40 {
            let i = run.server.login_at("probe2", t);
            let eid = run.server.net().players[i].eid;
            for r in run.records.iter().filter(|r| r.op == "clientpkt2").cloned().collect::<Vec<_>>() {
                run.server.queue_incoming(i, r.v(0).i(), r.bytes(1).to_vec());
            }
            second = Some(eid);
        }
        // the game mode of the first player (`gamemode i:tick i:mode`, between ticks)
        for r in run.records.iter().filter(|r| r.op == "gamemode" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let idx = run.idx;
            run.server.set_game_mode_at(idx, t, r.v(1).i());
        }
        // NP7: the time of day (`settime i:tick l:value`), a stack given to the player (`nheld i:tick i:slot i:id i:count i:damage`),
        // the void damage that kills him (`pdmg i:tick z:took`)
        for r in run.records.iter().filter(|r| r.op == "settime" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            run.server.world.day_time = r.v(1).l();
        }
        for r in run.records.iter().filter(|r| r.op == "nheld" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let eid = run.server.net().players[run.idx].eid;
            let stack = mc_core::item::ItemStack::new(r.v(2).i(), r.v(3).i(), r.v(4).i());
            let slot = r.v(1).i() as usize;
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
        for r in run.records.iter().filter(|r| r.op == "pdmg" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let idx = run.idx;
            let took = run.server.damage_player_at(idx, t, mc_core::world::mining::PlayerDamage::OutOfWorld, 100.0);
            assert_eq!(took, r.v(1).z(), "tick {t}: the void damage taken");
        }
        // a console line the scenario queues (D208: console i:tick u:<UTF-16>; it runs at the end of the tick's worlds)
        for r in run.records.iter().filter(|r| r.op == "console" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let line = String::from_utf16(r.units(1)).expect("a console line");
            run.server.net().pending_console.push(line);
        }
        if t == 2 {
            // the iron-free part of the probe's tick 2: flint and steel in the first slot
            let eid = run.server.net().players[run.idx].eid;
            if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                p.inventory.items[0] = Some(mc_core::item::ItemStack::new(259, 1, 0));
                p.inventory.items[1] = Some(mc_core::item::ItemStack::new(276, 1, 0));
            }
        }
        // the zombie pigman the probe makes in the Nether (not initialized)
        for r in run.records.iter().filter(|r| r.op == "nmob" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            assert_eq!(r.v(1).i(), 57);
            let (x, y, z, yaw) = (r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f());
            run.server.world_edit_in_at(-1, t, |w| {
                let mut m = w.new_animal(mc_core::entity::MobKind::ZombiePigman, x, y, z);
                mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
                assert!(w.add_entity(Entity::PathMob(Box::new(m))));
            });
        }
        // boxes of blocks the probe set in the Nether (flags 2)
        for r in run.records.iter().filter(|r| r.op == "nfill" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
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
        for r in run.records.iter().filter(|r| r.op == "setb" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            set_block_at(&mut run, t, r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i(), r.v(6).i());
        }
        set_identities(&mut run, k);
        // the identity hashes of the Nether's ticking chunks, as the original had them
        let order = run.records.iter().find(|r| r.op == "ntickorder" && r.v(0).i() == t).cloned();
        run.server.with_nether(|w| {
            w.identity_override = Some(match &order {
                Some(o) => (0..(o.tokens.len() - 1) / 3).map(|j| ((o.v(1 + 3 * j).i(), o.v(2 + 3 * j).i()), o.v(3 + 3 * j).i())).collect(),
                None => Default::default(),
            })
        });
        run.server.tick();
        // the Nether around the arrival, block for block (a debugging record of ticks 97 and 98)
        let mut bad: Vec<(i32, i32, usize, usize, usize)> = Vec::new();
        for r in run.records.iter().filter(|r| r.op == "ndump" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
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
        check_world(&mut run, k);
        compare_estates(&run.records, &mut run.server.world, t);
        // the Nether: Random, scheduled ticks, randomTickLCG, entities
        if let Some(s) = run.records.iter().find(|r| r.op == "ntickstate" && r.v(0).i() == t).cloned() {
            run.server.with_nether(|w| {
                assert_eq!(w.scheduled_ticks().count() as i32, s.v(2).i(), "tick {t}: the Nether's pending scheduled ticks");
                assert_eq!(w.random.internal_seed(), s.v(1).l(), "tick {t}: the Nether's World.random");
                assert_eq!(w.random_tick_lcg, s.v(3).i(), "tick {t}: the Nether's randomTickLCG");
                compare_estates_op(&run.records, w, t, "nestate");
            });
        }
        compare(&mut run, t, &[]);
        let p = player_of(&mut run);
        if p.base.dimension == -1 {
            in_nether += 1;
        }
        let s = &states[k];
        if t > state_until {
            total += want_for(&run.records, t).len();
            continue;
        }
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
        if let Some(eid) = second {
            let net = run.server.net();
            let sent2 = net.players.iter().chain(net.departed.iter()).find(|p| p.conn != 1 && p.name == "probe2").map(|p| p.sent.clone()).unwrap_or_else(|| panic!("the second player {eid}"));
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
            total += want_for_tag(&run.records, t, "sent2").len();
        }
        total += want_for(&run.records, t).len();
    }
    let log = run.server.with_nether(|w| w.portal_log.clone());
    eprintln!("portal forcer: the Nether {:?}, the overworld {:?}", log, run.server.world.portal_log);
    assert_eq!(log, expect_log, "the PortalForcer's paths in the Nether");
    assert!(in_nether > 40, "the player spent {in_nether} ticks in the Nether");
    eprintln!("portal: {total} packets in {ticks} ticks identical ({in_nether} ticks in the Nether)");
}

#[test]
fn portal_matches_oracle() {
    run_portal("worldportal.golden", 400, &["built", "found", "cached"], false);
}

/// The Nether around the arrival is solid rock: no site for a portal, a platform is made.
#[test]
fn portal_platform_matches_oracle() {
    run_portal("worldportalplatform.golden", 140, &["built-platform", "found"], false);
}

/// The Nether around the arrival is solid rock but for a corridor 1 wide and 4 long: the second search's site.
#[test]
fn portal_narrow_matches_oracle() {
    run_portal("worldportalnarrow.golden", 140, &["built-narrow", "found"], false);
}

/// A second player in the overworld sees the first one leave, stay away and come back twice.
#[test]
fn portal_with_a_second_player_matches_oracle() {
    run_portal("worldportal2p.golden", 400, &["built", "found", "cached"], true);
}

/// D208: the second player (an operator) runs target selectors while the first is in the Nether: `@a` reaches every dimension, a
/// position or radius argument restricts the search to the sender's dimension.
#[test]
fn portal_selectors_across_dimensions_match_oracle() {
    run_portal("worldportal2pcmd.golden", 400, &["built", "found", "cached"], true);
}

/// P6-9: a creative player (`getMaxNetherPortalTime` 0) changes dimension on the first tick in the portal block, not after 80.
#[test]
fn creative_nether_portal_matches_oracle() {
    run_portal("worldcreativenether.golden", 70, &["built", "found"], false);
}

/// P7-1: the Respawn packet of a dimension change reaches the transport in the middle of the tick (vanilla's connection queue has it the
/// moment it is sent; the client switches to the Nether while the server still searches for the portal and generates chunks), once, and
/// the packets that follow it (the teleport, the world info, ...) are sent after the flush.
#[test]
fn the_respawn_packet_is_flushed_before_the_rest_of_the_dimension_change() {
    let flushes: Flushes = Default::default();
    run_portal_with("worldcreativenether.golden", 70, &["built", "found"], false, Some(flushes.clone()));
    let seen = flushes.borrow().clone();
    assert_eq!(seen.len(), 1, "one dimension change, one mid-tick flush: {seen:?}");
    let (tick, last, so_far) = seen[0];
    assert_eq!(last, 9, "the last packet sent when the transport was handed the stream is the Respawn (id 9)");
    assert!(tick > 8 && so_far >= 1, "the flush came in the tick of the change ({tick}), with the Respawn among the packets of the tick ({so_far})");
}

/// NP7: an ender pearl lands in the overworld after its thrower went through the nether portal (`thrower.world == world` is false:
/// no teleport, no fall damage).
#[test]
fn np7_pearl_after_the_thrower_changed_dimension_matches_oracle() {
    run_portal("worldnp7pearl.golden", 150, &["built", "found", "cached"], false);
}

/// NP7: `/spreadplayers` over two dimensions: the first player's world is read for everybody, each one is teleported in his own.
#[test]
fn np7_spreadplayers_over_two_dimensions_matches_oracle() {
    run_portal("worldnp7spread.golden", 200, &["built", "found"], true);
}

/// NP7: a dead player stands in a nether portal and changes dimension (not added to the Nether, not placed), then respawns.
#[test]
fn np7_dead_player_in_a_nether_portal_matches_oracle() {
    run_portal_full("worldnp7pdead.golden", 170, &["built", "found", "cached"], false, None, 137);
}

/// NP7: a creative player lies down in a bed beside the portal in the tick he changes dimension.
#[test]
fn np7_sleeping_player_in_a_nether_portal_matches_oracle() {
    run_portal("worldnp7psleep.golden", 70, &["built", "found"], false);
}
