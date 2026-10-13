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
pub fn make_mob(w: &mut mc_core::world::World, kind: i32, x: f64, y: f64, z: f64, yaw: f32, init: bool, size: i32) {
    let k = match kind {
        57 => MobKind::ZombiePigman,
        62 => MobKind::MagmaCube,
        56 => MobKind::Ghast,
        61 => MobKind::Blaze,
        51 => MobKind::Skeleton,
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
    assert!(w.add_entity(Entity::PathMob(m)));
}

/// What a scenario's test can look at after each tick: the run and the tick (1-based).
pub type TickHook<'a> = &'a mut dyn FnMut(&mut Run, i32);

/// Runs a Nether golden: `ticks` is the number of ticks the probe ran, `expect_log` the Nether's `PortalForcer` paths.
/// Returns (packets compared, ticks the player spent in the Nether).
pub fn run_nether(golden: &str, ticks_expected: usize, expect_log: &[&str], hook: TickHook) -> (usize, usize) {
    let mut run = start(golden);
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
    assert_eq!(ticks, ticks_expected);
    let states: Vec<_> = run.records.iter().filter(|r| r.op == "pstate").cloned().collect();
    assert_eq!(states.len(), ticks_expected);
    let mut total = 0usize;
    let mut in_nether = 0;
    // (the last tick is not run: the probe records the Nether's ticking chunks - with their identity hashes - at the start of the
    // next iteration, which does not exist for it)
    for k in 0..ticks - 1 {
        let t = k as i32 + 1;
        if t == 2 {
            // the iron-free part of the probe's tick 2: flint and steel in the first slot, a diamond sword in the second
            let eid = run.server.net().players[run.idx].eid;
            if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                p.inventory.items[0] = Some(mc_core::item::ItemStack::new(259, 1, 0));
                p.inventory.items[1] = Some(mc_core::item::ItemStack::new(276, 1, 0));
            }
        }
        // stacks given to the player (in whichever dimension he is)
        for r in run.records.iter().filter(|r| r.op == "nheld" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let eid = run.server.net().players[run.idx].eid;
            let (slot, id, count, dmg) = (r.v(1).i() as usize, r.v(2).i(), r.v(3).i(), r.v(4).i());
            let stack = mc_core::item::ItemStack::new(id, count, dmg);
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
        // the mobs the probe makes in the Nether
        for r in run.records.iter().filter(|r| r.op == "nmob" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (kind, x, y, z, yaw, init, size) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f(), r.v(6).i() != 0, r.v(7).i());
            run.server.world_edit_in_at(-1, t, |w| make_mob(w, kind, x, y, z, yaw, init, size));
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
        for r in run.records.iter().filter(|r| r.op == "nsetb" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (x, y, z, id, meta, flags) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i(), r.v(6).i());
            run.server.world_edit_in_at(-1, t, |w| {
                w.set_block_with_metadata(x, y, z, id, meta, flags);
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
        check_world(&mut run, k);
        compare_estates(&run.records, &run.server.world, t);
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
        hook(&mut run, t);
        total += want_for(&run.records, t).len();
    }
    let log = run.server.with_nether(|w| w.portal_log.clone());
    eprintln!("portal forcer: the Nether {:?}, the overworld {:?}", log, run.server.world.portal_log);
    assert_eq!(log, expect_log, "the PortalForcer's paths in the Nether");
    assert!(in_nether > 40, "the player spent {in_nether} ticks in the Nether");
    (total, in_nether)
}
