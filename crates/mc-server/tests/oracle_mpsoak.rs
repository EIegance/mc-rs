//! Differential test (B2 soak 2): many players. The "portal2p" scenario (the first player travels to the Nether and back, the second
//! stands at the spawn) with two more players in the overworld who join, fight zombies and skeletons at night, pick up the items
//! dropped between them, die and respawn, ride a boat and leave while riding, and join again (a boat made from the player file)
//! (oracle/golden/worldmpsoak.golden, ScenarioMpsoak): every packet of every connection, the entities of both worlds and the players'
//! state match the original's.

mod common;
use common::*;
use mc_core::entity::Entity;
#[path = "common/mp.rs"]
mod mp;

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

fn run_mpsoak(golden: &str, expect_ticks: usize, expect_log: &[&str], checks: &[(i32, u8, usize)]) {
    let second_player = true;
    let mut run = start(golden);
    run.server.world.spawn_animals = true;
    // the probe turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    // (the first attribute hashes of an entity id count from the start; a respawned player's later ones from the tick it is added)
    let mut later_hashes: Vec<(i32, i32, (i32, i32))> = Vec::new();
    {
        let mut seen = std::collections::HashSet::new();
        let mut added: Option<(i32, i32)> = None;
        run.server.net().attr_hashes.clear();
        for r in run.records.iter() {
            if r.op == "entadd" {
                added = Some((r.v(0).i(), r.v(1).i()));
            } else if r.op == "attrhash" {
                let nid = r.v(0).i();
                let hashes = (r.v(1).i(), r.v(2).i());
                if seen.insert(nid) {
                    run.server.net().attr_hashes.insert(nid, hashes);
                } else if let Some((tick, n)) = added.filter(|a| a.1 == nid) {
                    later_hashes.push((tick, n, hashes));
                }
            }
        }
    }
    let dir = std::env::temp_dir().join(format!("mc-mpsoak-players-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the players directory");
    run.server.net().player_dir = Some(dir.clone());
    let mut mp = mp::Mp::new();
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
        for &(_, nid, hashes) in later_hashes.iter().filter(|h| h.0 == t) {
            run.server.net().attr_hashes.insert(nid, hashes);
        }
        mp.apply(&mut run, t);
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
        mp.compare(&mut run, t);
    }
    let _ = std::fs::remove_dir_all(&dir);
    eprintln!("mpsoak: {} packets of the extra players identical", mp.packets);
    // coverage: what the extra players went through (packet ids: 1 login, 9 respawn, 22 pickup, 24 mob spawn, 39 attach / mount, 255 kick)
    let seen = |run: &mut Run, n: i32, id: u8| mp.count(run, n, id);
    let summary: Vec<String> = checks.iter().map(|&(n, id, _)| format!("{n}/{id}:{}", seen(&mut run, n, id))).collect();
    eprintln!("mpsoak: packets by session/id {}", summary.join(" "));
    for &(n, id, min) in checks {
        assert!(seen(&mut run, n, id) >= min, "session {n} was sent {id} at least {min} times: {summary:?}");
    }
    let log = run.server.with_nether(|w| w.portal_log.clone());
    eprintln!("portal forcer: the Nether {:?}, the overworld {:?}", log, run.server.world.portal_log);
    assert_eq!(&log[..expect_log.len()], expect_log, "the PortalForcer's first paths in the Nether");
    assert!(in_nether > 40, "the player spent {in_nether} ticks in the Nether");
    eprintln!("mpsoak: {total} packets in {ticks} ticks identical ({in_nether} ticks in the Nether)");
}

/// probe3 respawned (9), probe4 rode the boat (39) and again after joining; probe7 went to the Nether through the portal and came
/// back to the overworld when it died there (two Respawn packets).
#[test]
fn mpsoak_matches_oracle() {
    run_mpsoak("worldmpsoak.golden", 500, &["built", "found", "cached"], &[(3, 9, 1), (4, 39, 1), (5, 39, 1), (7, 9, 2), (6, 24, 5)]);
}

/// Hard: two players follow through the portal one after the other; one dies in the Nether (respawns at home), one leaves in the
/// Nether and joins again there (the player file says Nether) and dies (probe8: 9 twice; probe7's first session 9 once, its second
/// session (n = 9) logs in to the Nether: 9 once for the login... and once for the respawn).
#[test]
fn mpsoak2_matches_oracle() {
    run_mpsoak("worldmpsoak2.golden", 500, &["built"], &[(7, 9, 1), (8, 9, 2), (9, 1, 1), (9, 9, 1), (3, 24, 5), (4, 39, 1)]);
}
