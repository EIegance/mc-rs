//! The differential run of the dimension soaks of B4 (`ScenarioDims` and its subclasses): the player travels between all three
//! dimensions, all three worlds are compared every tick. The probe's records replayed here: `clientpkt` (every client packet),
//! `dset` (a block set in any dimension), `dent` (an entity made in any dimension), `held` / `invul` (the player's stacks and
//! abilities), `netherrandom` / `endrandom` / `itemrandom` (the pinned Randoms). Compared every tick: the player's packets and
//! state, the overworld's state, the Nether's and the End's (World.random, scheduled ticks, randomTickLCG, entities, the entities
//! each took).

use super::*;
use mc_core::entity::Entity;

/// The first player's entity, in whichever dimension it is in (or the one a player leaving the End left behind).
pub fn player_of(run: &mut Run) -> mc_core::entity::PlayerEntity {
    let eid = run.server.net().players[run.idx].eid;
    let dim = run.server.net().players[run.idx].dim;
    let stash = run.server.net().players[run.idx].leaving_stash.clone();
    run.server.with_net_in(dim, |_net, w| match w.entity_map.get(&eid) {
        Some(Entity::Player(p)) => (**p).clone(),
        _ if stash.is_some() => *stash.unwrap(),
        _ => panic!("the player is not in its dimension {dim}"),
    })
}

/// The last ticks of all three worlds, the port's and the golden's, printed when the test panics: per tick the entities whose line
/// differs between the two (or that only one has), and the player. A failing run names its first difference; this shows what led to it.
struct Trail {
    ticks: std::collections::VecDeque<TrailTick>,
}

/// One tick of the trail: the tick, the port's and the golden's entity lines that differ, the player line.
type TrailTick = (i32, std::collections::BTreeMap<String, String>, std::collections::BTreeMap<String, String>, String);

impl Drop for Trail {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("--- the last ticks: entities (world n/o/x, network id) that differ, port P / golden G: x y z vx vy vz ---");
            for (t, port, gold, player) in &self.ticks {
                eprintln!("tick {t} {player}");
                for k in port.keys().chain(gold.keys()).collect::<std::collections::BTreeSet<_>>() {
                    let (p, g) = (port.get(k), gold.get(k));
                    if p != g {
                        eprintln!("    {k}: P {} / G {}", p.map_or("-", |s| s.as_str()), g.map_or("-", |s| s.as_str()));
                    }
                }
            }
        }
    }
}

fn describe_port(w: &mc_core::world::World, label: &str, out: &mut std::collections::BTreeMap<String, String>) {
    for id in &w.entity_order {
        let e = &w.entity_map[id];
        if matches!(e, Entity::Player(_)) {
            continue;
        }
        let b = e.base();
        out.insert(format!("{label}{}", b.network_id), format!("{:.5},{:.5},{:.5},{:.6},{:.6},{:.6}", b.x, b.y, b.z, b.velocity_x, b.velocity_y, b.velocity_z));
    }
}

fn describe_golden(records: &[mc_golden::Record], t: i32) -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    for (op, label) in [("estate", "o"), ("nestate", "n"), ("xestate", "x")] {
        for r in records.at_tick(t).filter(|r| r.op == op && r.v(0).i() == t) {
            out.insert(format!("{label}{}", r.v(1).i()), format!("{:.5},{:.5},{:.5},{:.6},{:.6},{:.6}", r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).d(), r.v(6).d(), r.v(7).d()));
        }
    }
    out
}

/// What a scenario's test can look at after each tick: the run and the tick (1-based).
pub type TickHook<'a> = &'a mut dyn FnMut(&mut Run, i32);

/// What the replay saw, for the tests' coverage assertions.
#[derive(Default, Debug)]
pub struct Seen {
    /// The ticks the player spent in each dimension (index dim + 1).
    pub ticks_in: [usize; 3],
    /// The number of times the player's dimension changed.
    pub hops: usize,
    /// The `PortalForcer` paths of the Nether and the End (`portal_log`) and the overworld's.
    pub nether_log: Vec<&'static str>,
    pub end_log: Vec<&'static str>,
    pub overworld_log: Vec<&'static str>,
    pub packets: usize,
    /// The tick the player's connection was closed (kicked), if it was.
    pub kicked_at: Option<i32>,
    /// Every change of dimension of the first player (`(tick, 0)`) and of the extra sessions (`(tick, n)`): `(tick, session, new dimension)`.
    pub hop_log: Vec<(i32, i32, i32)>,
}

/// Runs a three-dimension golden. `ticks_expected` is the number of ticks the probe ran. `before` runs before each tick (after the
/// probe's edits are replayed), `after` after each. Returns what was seen.
pub fn run_dims(golden: &str, ticks_expected: usize, before: TickHook, after: TickHook) -> Seen {
    let mut run = start_seeded(golden, 3);
    run.server.world.spawn_animals = true;
    run.server.world.spawn_monsters = false;
    // the probe turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    let item_seed = run.records.iter().find(|r| r.op == "itemrandom").expect("the pinned seed").v(0).l();
    run.server.world.item_random = Some(mc_jvm::JavaRandom::new(item_seed));
    let nether_random = run.records.iter().find(|r| r.op == "netherrandom").expect("netherrandom").v(0).l();
    let end_random = run.records.iter().find(|r| r.op == "endrandom").expect("endrandom").v(0).l();
    run.server.enable_nether(3, nether_random, TICK_LCG, TICK_SOUND_COOLDOWN);
    run.server.enable_end(3, end_random, TICK_LCG, TICK_SOUND_COOLDOWN);
    // the identity hashes of horses' jump strength attributes (`horsehash i:nid i:hash`)
    for r in run.records.iter().filter(|r| r.op == "horsehash") {
        run.server.net().jump_hashes.insert(r.v(0).i(), r.v(1).i());
    }
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    // A respawned player keeps its network id and has new attribute instances (`entadd i:tick i:nid ...` and an `attrhash` for it): the
    // first hashes of an id are the ones from the start, each later pair takes effect in the tick it was recorded for.
    let mut attr_timeline: Vec<(i32, i32, (i32, i32))> = Vec::new();
    {
        let all: &[mc_golden::Record] = &run.records;
        run.server.net().attr_hashes.clear();
        let mut seen_ids = std::collections::HashSet::new();
        for (j, r) in all.iter().enumerate() {
            if r.op != "attrhash" {
                continue;
            }
            let (nid, h) = (r.v(0).i(), (r.v(1).i(), r.v(2).i()));
            if seen_ids.insert(nid) {
                run.server.net().attr_hashes.insert(nid, h);
            } else if let Some(e) = all[..j].iter().rev().find(|e| e.op == "entadd" && e.v(1).i() == nid) {
                attr_timeline.push((e.v(0).i(), nid, h));
            }
        }
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, ticks_expected);
    let states: Vec<_> = run.records.iter().filter(|r| r.op == "pstate").cloned().collect();
    assert_eq!(states.len(), ticks_expected);
    let mut seen = Seen::default();
    let mut last_dim = 0;
    // the extra players (`mplogin i:tick i:n i:k`): session n -> connection id
    let mut sessions: Vec<(i32, u32)> = Vec::new();
    let player_dir = std::env::temp_dir().join(format!("mc-dims-players-{}-{}", std::process::id(), golden));
    let _ = std::fs::remove_dir_all(&player_dir);
    std::fs::create_dir_all(&player_dir).expect("the players directory");
    run.server.net().player_dir = Some(player_dir.clone());
    let mut trail = Trail { ticks: Default::default() };
    // (the last tick is not run: the probe records the Nether's and the End's state at the start of the next iteration, which
    // does not exist for it)
    #[allow(clippy::needless_range_loop)]
    for k in 0..ticks - 1 {
        let t = k as i32 + 1;
        run.server.with_nether(|w| w.entity_add_log.clear());
        run.server.with_end(|w| w.entity_add_log.clear());
        // stacks given to the player (in whichever dimension he is)
        for r in run.records.at_tick(t).filter(|r| r.op == "held" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let eid = run.server.net().players[run.idx].eid;
            let dim = run.server.net().players[run.idx].dim;
            let (slot, id, count, dmg) = (r.v(1).i() as usize, r.v(2).i(), r.v(3).i(), r.v(4).i());
            run.server.with_net_in(dim, |_net, w| match w.entity_map.get_mut(&eid) {
                Some(Entity::Player(p)) => p.inventory.items[slot] = Some(mc_core::item::ItemStack::new(id, count, dmg)),
                _ => panic!("the player is not in its dimension"),
            });
        }
        for _ in run.records.at_tick(t).filter(|r| r.op == "invul" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let eid = run.server.net().players[run.idx].eid;
            let dim = run.server.net().players[run.idx].dim;
            run.server.with_net_in(dim, |_net, w| match w.entity_map.get_mut(&eid) {
                Some(Entity::Player(p)) => p.abilities.invulnerable = true,
                _ => panic!("the player is not in its dimension"),
            });
        }
        // the extra players: joins, packets, leaves, put somewhere, made invulnerable (`MpPlayers`, `mpinvul i:tick i:n`)
        for r in run.records.at_tick(t).filter(|r| matches!(r.op.as_str(), "mplogin" | "mpquit" | "mpat" | "mpinvul" | "mpgive") && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let conn_of = |sessions: &Vec<(i32, u32)>, n: i32| sessions.iter().rev().find(|s| s.0 == n).map(|s| s.1).expect("the session joined");
            match r.op.as_str() {
                "mplogin" => {
                    let (n, k) = (r.v(1).i(), r.v(2).i());
                    let i = run.server.login_at(&format!("probe{k}"), t);
                    let conn = run.server.net().players[i].conn;
                    sessions.push((n, conn));
                    for p in run.records.iter().filter(|p| p.op == "mpkt" && p.v(0).i() == n).cloned().collect::<Vec<_>>() {
                        run.server.queue_incoming(i, p.v(1).i(), p.bytes(2).to_vec());
                    }
                }
                "mpquit" => {
                    let conn = conn_of(&sessions, r.v(1).i());
                    let idx = run.server.net().players.iter().position(|p| p.conn == conn).expect("the session is in the game");
                    run.server.lost_connection(idx, t);
                }
                _ => {
                    let conn = conn_of(&sessions, r.v(1).i());
                    let (eid, dim) = {
                        let p = run.server.net().players.iter().find(|p| p.conn == conn).expect("the session is in the game");
                        (p.eid, p.dim)
                    };
                    run.server.with_net_in(dim, |_n, w| {
                        if let Some(Entity::Player(p)) = w.entity_map.get_mut(&eid) {
                            if r.op == "mpat" {
                                mc_core::world::World::set_position_and_angles(&mut p.base, &mut p.living, r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f(), r.v(6).f());
                            } else if r.op == "mpgive" {
                                // `mpgive i:tick i:n i:slot i:id i:count i:damage`: a stack in a hotbar slot of the session's player
                                p.inventory.items[r.v(2).i() as usize] = Some(mc_core::item::ItemStack::new(r.v(3).i(), r.v(4).i(), r.v(5).i()));
                            } else {
                                p.abilities.invulnerable = true;
                            }
                        }
                        if r.op == "mpat" {
                            w.sync_player_pos_from_map(eid);
                        }
                    });
                }
            }
        }
        // the overworld's weather the probe set (`wweather i:tick i:raining i:rainTime`)
        for r in run.records.at_tick(t).filter(|r| r.op == "wweather" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            run.server.world.weather.raining = r.v(1).i() != 0;
            run.server.world.weather.rain_time = r.v(2).i();
        }
        // the difficulty the probe set in all three worlds (`ddiff i:tick i:value`)
        for r in run.records.at_tick(t).filter(|r| r.op == "ddiff" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let d = r.v(1).i();
            run.server.world.difficulty = d;
            run.server.with_nether(|w| w.difficulty = d);
            run.server.with_end(|w| w.difficulty = d);
        }
        // the probe hurts the player (`takeDamage(OUT_OF_WORLD, 100)`): `dkill i:tick i:took`
        for r in run.records.at_tick(t).filter(|r| r.op == "dkill" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let idx = run.idx;
            let took = run.server.damage_player_at(idx, t, mc_core::world::mining::PlayerDamage::OutOfWorld, 100.0);
            assert_eq!(took as i32, r.v(1).i(), "tick {t}: the damage to the player");
        }
        // blocks and entities the probe made, in the order it made them
        for r in run.records.at_tick(t).filter(|r| matches!(r.op.as_str(), "dset" | "dent" | "ptp" | "dnbt" | "dmount") && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            if r.op == "ptp" {
                // the client is moved by the server (`networkHandler.teleport`): `ptp i:tick d:x d:y d:z f:yaw f:pitch`
                let idx = run.idx;
                run.server.teleport_player_at(idx, t, r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f(), r.v(5).f());
                continue;
            }
            let dim = r.v(1).i();
            if r.op == "dnbt" {
                // an entity read from its NBT (`ScenarioDims.entNbt`): the constructor of the probe's prepared entity took a Random (its network id is not taken before it joins the world)
                let nbt = mc_core::nbt::read(r.bytes(2)).expect("the entity's NBT").compound;
                run.server.world_edit_in_at(dim, t, |w| {
                    w.entity_randoms += 1;
                    // (a `LivingEntity` constructor draws `Math.random()` three times: the yaw, the head yaw it starts with, two floats)
                    for _ in 0..3 {
                        w.math_random.next_double();
                    }
                    let e = w.read_entity(&nbt).expect("the entity reads back");
                    assert!(w.add_entity(e));
                });
                continue;
            }
            if r.op == "dmount" {
                // `rider.startRiding(vehicle)`: `dmount i:tick i:dim i:riderNid i:vehicleNid`
                let (rider, vehicle) = (r.v(2).i(), r.v(3).i());
                run.server.world_edit_in_at(dim, t, |w| w.mount_by_network_ids(rider, vehicle));
                continue;
            }
            if r.op == "dset" {
                let (x, y, z, id, meta, flags, force) = (r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i(), r.v(6).i(), r.v(7).i(), r.v(8).i() != 0);
                run.server.world_edit_in_at(dim, t, |w| {
                    w.end_portal_force_place = force;
                    w.set_block_with_metadata(x, y, z, id, meta, flags);
                    w.end_portal_force_place = false;
                });
            } else {
                let (kind, x, y, z, v, extra) = (r.v(2).i(), r.v(3).d(), r.v(4).d(), r.v(5).d(), (r.v(6).d(), r.v(7).d(), r.v(8).d()), r.v(9).i());
                run.server.world_edit_in_at(dim, t, |w| {
                    if kind == 190 {
                        // a fishing bobber of the (first) player of that world, at rest
                        let p = w.entity_map.values().find_map(|e| if let mc_core::entity::Entity::Player(p) = e { Some((**p).clone()) } else { None }).expect("a player in that world");
                        add_player_bobber(w, &p, x, y, z, extra);
                    } else {
                        add_probe_entity(w, kind, x, y, z, v, extra);
                    }
                });
            }
        }
        // (the piston scenarios of the moved entities' `Entity.move` tail: `pse`, entities of the overworld)
        apply_pse(&mut run, t);
        before(&mut run, t);
        set_identities(&mut run, k);
        // the identity hashes of the Nether's and the End's ticking chunks, as the original had them
        for (dim, op) in [(-1, "ntickorder"), (1, "xtickorder")] {
            let order = run.records.at_tick(t).find(|r| r.op == op && r.v(0).i() == t).cloned();
            let set = |w: &mut mc_core::world::World| {
                w.identity_override = Some(match &order {
                    Some(o) => (0..(o.tokens.len() - 1) / 3).map(|j| ((o.v(1 + 3 * j).i(), o.v(2 + 3 * j).i()), o.v(3 + 3 * j).i())).collect(),
                    None => Default::default(),
                });
            };
            if dim == -1 {
                run.server.with_nether(set);
            } else {
                run.server.with_end(set);
            }
        }
        for &(_, nid, h) in attr_timeline.iter().filter(|e| e.0 == t) {
            run.server.net().attr_hashes.insert(nid, h);
        }
        // (an entity the original never made has no recorded attribute hashes: let the run reach the comparison of what was added)
        for nid in 2400..5000 {
            run.server.net().attr_hashes.entry(nid).or_insert((1, 2));
        }
        run.server.tick();
        {
            let mut port = std::collections::BTreeMap::new();
            describe_port(&run.server.world, "o", &mut port);
            run.server.with_nether(|w| describe_port(w, "n", &mut port));
            run.server.with_end(|w| describe_port(w, "x", &mut port));
            let s = &states[k];
            let gone = {
                let c = run.conn;
                !run.server.net().players.iter().any(|p| p.conn == c)
            };
            let player = if gone {
                // (a panic in the port's handler is contained and the connection closed: the first message above names it)
                "the player is gone (kicked after a panic?)".to_string()
            } else {
                let pdim = run.server.net().players[run.idx].dim;
                let pl = player_of(&mut run);
                format!("player dim {pdim}: P {:.5},{:.5},{:.5} v {:.6},{:.6},{:.6} / G {:.5},{:.5},{:.5} v {:.6},{:.6},{:.6}", pl.base.x, pl.base.y, pl.base.z, pl.base.velocity_x, pl.base.velocity_y, pl.base.velocity_z, s.v(1).d(), s.v(2).d(), s.v(3).d(), s.v(7).d(), s.v(8).d(), s.v(9).d())
            };
            let mut player = player;
            for &(n, conn) in &sessions {
                let d = run.server.net().players.iter().find(|p| p.conn == conn).map(|p| p.dim);
                player.push_str(&format!(" | session {n}: dim {d:?}"));
            }
            trail.ticks.push_back((t, port, describe_golden(&run.records, t), player));
            while trail.ticks.len() > 4 {
                trail.ticks.pop_front();
            }
        }
        // the entities added to the Nether and the End this tick, in order (not the player)
        {
            let want: Vec<i32> = run.records.at_tick(t).filter(|r| r.op == "nadd" && r.v(0).i() == t).map(|r| r.v(1).i()).collect();
            let have: Vec<i32> = run.server.with_nether(|w| w.entity_add_log.iter().map(|(n, _)| *n).collect());
            assert_eq!(have, want, "tick {t}: the entities added to the Nether");
            let want: Vec<i32> = run.records.at_tick(t).filter(|r| r.op == "xadd" && r.v(0).i() == t).map(|r| r.v(1).i()).collect();
            let have: Vec<i32> = run.server.with_end(|w| w.entity_add_log.iter().map(|(n, _)| *n).collect());
            assert_eq!(have, want, "tick {t}: the entities added to the End");
        }
        check_world(&mut run, k);
        // the cells the probe watched (`wblock i:tick i:dim i:x i:y i:z i:id i:meta`, id -1: the chunk is not loaded)
        for r in run.records.at_tick(t).filter(|r| r.op == "wblock" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (dim, x, y, z) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i());
            let have = run.server.with_net_in(dim, |_n, w| // (`World.isChunkLoaded(x, y, z)`: false for a y outside 0..256)
                if (0..256).contains(&y) && w.is_chunk_loaded_at(x >> 4, z >> 4) { (w.get_block(x, y, z), w.get_block_metadata(x, y, z)) } else { (-1, -1) });
            assert_eq!(have, (r.v(5).i(), r.v(6).i()), "tick {t}: the block at {x} {y} {z} of dimension {dim} (id, metadata)");
        }
        compare_estates(&run.records, &mut run.server.world, t);
        for (op, nest) in [("ntickstate", true), ("xtickstate", false)] {
            if let Some(s) = run.records.at_tick(t).find(|r| r.op == op && r.v(0).i() == t).cloned() {
                let f = |w: &mut mc_core::world::World| {
                    assert_eq!(w.scheduled_ticks().count() as i32, s.v(2).i(), "tick {t}: the {op} pending scheduled ticks");
                    assert_eq!(w.random.internal_seed(), s.v(1).l(), "tick {t}: the {op} World.random");
                    assert_eq!(w.random_tick_lcg, s.v(3).i(), "tick {t}: the {op} randomTickLCG");
                    compare_estates_op(&run.records, w, t, if nest { "nestate" } else { "xestate" });
                };
                if nest {
                    run.server.with_nether(f);
                } else {
                    run.server.with_end(f);
                }
            }
        }
        compare(&mut run, t, &[]);
        // the extra players' connections
        for &(n, conn) in &sessions {
            let net = run.server.net();
            if let Some(p) = net.players.iter().find(|p| p.conn == conn) {
                let d = p.dim;
                let last = seen.hop_log.iter().rev().find(|h| h.1 == n).map_or(0, |h| h.2);
                if d != last {
                    seen.hop_log.push((t, n, d));
                }
            }
            let sent = net.players.iter().chain(net.departed.iter()).find(|p| p.conn == conn).expect("the session's player").sent.clone();
            let tag = format!("sent{n}");
            compare_sent(&run.records, &sent, t, &tag, &[]);
            seen.packets += want_for_tag(&run.records, t, &tag).len();
        }
        let gone = {
            let c = run.conn;
            !run.server.net().players.iter().any(|p| p.conn == c)
        };
        if gone {
            // the connection was closed (the original's kick for floating, a disconnect): the packets it was sent up to there matched; the
            // other worlds go on
            if seen.kicked_at.is_none() {
                seen.kicked_at = Some(t);
            }
            after(&mut run, t);
            seen.packets += want_for(&run.records, t).len();
            continue;
        }
        let dim = run.server.net().players[run.idx].dim;
        seen.ticks_in[(dim + 1) as usize] += 1;
        if dim != last_dim {
            seen.hops += 1;
            seen.hop_log.push((t, 0, dim));
            last_dim = dim;
        }
        let p = player_of(&mut run);
        // (the probe's own player object is the old one after a respawn: its state is not the new player's)
        if run.records.iter().any(|r| r.op == "respawned" && r.v(0).i() <= t) {
            after(&mut run, t);
            seen.packets += want_for(&run.records, t).len();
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
        seen.packets += want_for(&run.records, t).len();
    }
    seen.nether_log = run.server.with_nether(|w| w.portal_log.clone());
    seen.end_log = run.server.with_end(|w| w.portal_log.clone());
    seen.overworld_log = run.server.world.portal_log.clone();
    seen
}
