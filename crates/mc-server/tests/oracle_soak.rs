//! Differential test: a long natural-world soak (seed 3, 13000 ticks from dusk through the night into the next
//! morning, animals and monsters spawning naturally, nothing pinned or shifted). A survival player standing still in a stone box; the spawner's chunk map uses the
//! original's identity hashes (`spawnorder`, recorded after each tick, so the last tick is not run); a second player
//! watches (joined at 40); both connections and every entity's state are compared with the original's
//! (oracle/golden/worldsoak.golden, ScenarioSoak).
//!
//! The golden is long (hundreds of thousands of packets), so the records are bucketed per tick once and the packet
//! histories are read behind a cursor; the shared helpers would rescan everything every tick.

mod common;
use common::*;
use mc_golden::Record;

/// The records of one tick: the ones whose first value is the tick they belong to.
fn by_tick(records: Vec<Record>, ticks: usize) -> Vec<Vec<Record>> {
    let mut out: Vec<Vec<Record>> = (0..=ticks).map(|_| Vec::new()).collect();
    for r in records {
        if matches!(r.op.as_str(), "sent" | "sentx" | "sent2" | "sent2x" | "estate" | "wfill" | "tickstate" | "tickorder" | "spawnorder") {
            let t = r.v(0).i();
            if t >= 0 && (t as usize) < out.len() {
                out[t as usize].push(r);
            }
        }
    }
    out
}

fn order_of(bucket: &[Record], op: &str) -> std::collections::HashMap<(i32, i32), i32> {
    let o = bucket.iter().find(|r| r.op == op).unwrap_or_else(|| panic!("{op} record"));
    (0..(o.tokens.len() - 1) / 3).map(|j| ((o.v(1 + 3 * j).i(), o.v(2 + 3 * j).i()), o.v(3 + 3 * j).i())).collect()
}

/// Diagnosis (`SOAK_DUMP=<tick>`): runs only the world's part of that tick (a panic is caught) and prints every
/// entity by network id, kind and position bits, to set against the golden's `entadd` / `estate` records.
fn dump_world_tick(run: &mut Run) {
    use mc_core::entity::Entity;
    let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run.server.world.tick_server();
        run.server.world.tick_entities();
    }))
    .is_ok();
    let mut v: Vec<_> = run
        .server
        .world
        .entities()
        .map(|e| {
            let kind = match e {
                Entity::PathMob(m) => format!("{:?}", m.kind),
                Entity::Item(i) => format!("Item {}", i.stack.id),
                Entity::Minecart(m) => format!("Minecart {}", m.variant),
                Entity::Player(_) => "Player".to_string(),
                _ => "other".to_string(),
            };
            let b = e.base();
            (b.network_id, kind, b.x.to_bits(), b.y.to_bits(), b.z.to_bits())
        })
        .collect();
    v.sort_by_key(|x| x.0);
    for (nid, kind, x, y, z) in v {
        eprintln!("dump {nid} {kind} {x:x} {y:x} {z:x}");
    }
    eprintln!("dump: the world's tick {}", if ok { "ran" } else { "panicked" });
}

#[test]
fn soak_matches_oracle() {
    let mut run = start("worldsoak.golden");
    run.server.world.spawn_animals = true;
    run.server.world.spawn_monsters = true;
    let cal = run.records.iter().find(|r| r.op == "calendar").expect("calendar").clone();
    run.server.world.calendar = (cal.v(0).i(), cal.v(1).i());
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(run.records.iter().filter(|r| r.op == "spawnorder").count(), ticks - 1);
    let clientpkt2: Vec<Record> = run.records.iter().filter(|r| r.op == "clientpkt2").cloned().collect();
    // the leader zombies' modifier UUIDs (the suite's counter-based UUID.randomUUID)
    for r in run.records.iter().filter(|r| r.op == "leaderuuid") {
        run.server.world.leader_uuids.insert(r.v(1).i(), (r.v(2).l(), r.v(3).l()));
    }
    let buckets = by_tick(std::mem::take(&mut run.records), ticks);
    // the suite's own length ("players N soak"): the shared golden may be longer while a soak extension is in flight
    let suite_ticks = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../oracle/suites/worldsoak.json"))
        .ok()
        .and_then(|s| s.split("\"players ").nth(1).and_then(|r| r.split_whitespace().next()).and_then(|n| n.parse::<usize>().ok()));
    let limit = std::env::var("SOAK_TICKS").ok().and_then(|v| v.parse::<usize>().ok())
        .or(suite_ticks)
        .unwrap_or(ticks - 1)
        .min(ticks - 1);
    let mut second: Option<(usize, u64)> = None;
    let mut total = 0usize;
    let mut entities = 0usize;
    // the packets compared so far on each connection (the histories only grow)
    let (mut pos1, mut pos2) = (0usize, 0usize);
    for k in 0..limit {
        let t = k as i32 + 1;
        let bucket = &buckets[t as usize];
        if t == 1 {
            // setTimeOfDay(12000) and difficulty 2 before the first tick
            run.server.world.day_time = 12000;
            run.server.world.difficulty = 2;
        }
        if t == 40 {
            let i = run.server.login_at("probe2", t);
            let eid = run.server.net().players[i].eid;
            for r in &clientpkt2 {
                run.server.queue_incoming(i, r.v(0).i(), r.bytes(1).to_vec());
            }
            second = Some((i, eid));
        }
        // the probe's box, set (flags 2) before the tick it is recorded at
        for r in bucket.iter().filter(|r| r.op == "wfill") {
            for x in r.v(1).i()..=r.v(4).i() {
                for y in r.v(2).i()..=r.v(5).i() {
                    for z in r.v(3).i()..=r.v(6).i() {
                        set_block_at(&mut run, t, x, y, z, r.v(7).i(), 0, 2);
                    }
                }
            }
        }
        run.server.world.spawn_identity_override = Some(order_of(bucket, "spawnorder"));
        run.server.world.identity_override = Some(order_of(bucket, "tickorder"));
        if std::env::var("SOAK_DUMP").ok().and_then(|v| v.parse::<i32>().ok()) == Some(t) {
            dump_world_tick(&mut run);
            return;
        }
        run.server.tick();
        // MinecraftServer.tick: every 900 ticks the worlds are saved (after the tick)
        if t % 900 == 0 {
            run.server.world.touch_saved_tags();
        }
        let s = bucket.iter().find(|r| r.op == "tickstate").expect("tickstate");
        assert_eq!(run.server.world.random.internal_seed(), s.v(2).l(), "tick {t}: World.random");
        assert_eq!(run.server.world.scheduled_ticks().count() as i32, s.v(3).i(), "tick {t}: pending scheduled ticks");
        assert_eq!(run.server.world.random_tick_lcg, s.v(4).i(), "tick {t}: randomTickLCG");
        entities = compare_estates(bucket, &run.server.world, t);
        let conn = run.conn;
        let net = run.server.net();
        let sent = &net.players.iter().chain(net.departed.iter()).find(|p| p.conn == conn).expect("the first player").sent;
        compare_sent(bucket, &sent[pos1..], t, "sent", &[]);
        pos1 = sent.len();
        if let Some((_, eid)) = second {
            let sent2 = &net.players.iter().chain(net.departed.iter()).find(|p| p.eid == eid).expect("the second player").sent;
            compare_sent(bucket, &sent2[pos2..], t, "sent2", &[]);
            pos2 = sent2.len();
        }
        total += want_for(bucket, t).len() + want_for_tag(bucket, t, "sent2").len();
    }
    eprintln!("soak: {total} packets in {limit} ticks identical, {entities} entities at the end");
}
