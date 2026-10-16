//! Differential test: a long natural-world soak (seed 3, from dusk through the night and the next day, animals and
//! monsters spawning naturally, nothing pinned or shifted). A survival player standing still in a stone box; the
//! spawner's chunk map uses the original's identity hashes (`spawnorder`, recorded after each tick, so the last tick is
//! not run); a second player watches (joined at 40); both connections and every entity's state are compared with the
//! original's (oracle/golden/worldsoak.golden[.gz], ScenarioSoak). The capture is 300000 ticks (thirteen nights, rain
//! from 151057 to 164149 and from 294048); the everyday run compares the suite's "test-ticks" (two nights),
//! `SOAK_TICKS=300000` all of it (about 7-9 minutes).
//!
//! The golden is gigabytes, so it is read lazily tick by tick (`mc_golden::TickStream`): only the records the test
//! uses are parsed, a tick's records are dropped once compared, and so are the packets already compared.

mod common;
use common::*;
use mc_golden::{Record, TickStream};

/// The records bucketed by their tick (the first value).
const TICK_OPS: &[&str] = &["sent", "sentx", "sent2", "sent2x", "estate", "wfill", "tickstate", "tickorder", "spawnorder", "enbt"];
/// The records applied as soon as they are read (the client packets are queued for their tick; the others are keyed by
/// network id).
const GLOBAL_OPS: &[&str] = &["clientpkt", "clientpkt2", "attrhash", "leaderuuid", "calendar"];

/// A record of [`GLOBAL_OPS`] (or of the header): queues a client packet, or sets what the original's run recorded.
fn apply_global(run: &mut Run, second: Option<usize>, clientpkt2: &mut Vec<Record>, r: Record) {
    match r.op.as_str() {
        "clientpkt" => run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec()),
        "clientpkt2" => match second {
            Some(i) => run.server.queue_incoming(i, r.v(0).i(), r.bytes(1).to_vec()),
            None => clientpkt2.push(r),
        },
        // the identity hashes of a living entity's attribute instances
        "attrhash" => {
            run.server.net().attr_hashes.insert(r.v(0).i(), (r.v(1).i(), r.v(2).i()));
        }
        // the leader zombies' modifier UUIDs (the suite's counter-based UUID.randomUUID)
        "leaderuuid" => {
            run.server.world.leader_uuids.insert(r.v(1).i(), (r.v(2).l(), r.v(3).l()));
        }
        "calendar" => run.server.world.calendar = (r.v(0).i(), r.v(1).i()),
        _ => {}
    }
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
    let mut golden = TickStream::new("worldsoak.golden", TICK_OPS, GLOBAL_OPS, 2);
    let header = golden.header(1);
    let mut run = start_records(header, 3);
    run.server.world.spawn_animals = true;
    run.server.world.spawn_monsters = true;
    let mut clientpkt2: Vec<Record> = Vec::new();
    // (start has set the header's attribute hashes; setting them again changes nothing)
    let globals: Vec<Record> = run.records.iter().filter(|r| GLOBAL_OPS.contains(&r.op.as_str())).cloned().collect();
    for r in globals {
        apply_global(&mut run, None, &mut clientpkt2, r);
    }
    compare(&mut run, 0, &[]);
    run.records.clear();
    // the ticks compared: SOAK_TICKS, else the suite's "test-ticks" (the everyday run), else its own length ("players N
    // soak"); the shared golden may be longer while a soak extension is in flight
    let suite = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../oracle/suites/worldsoak.json")).unwrap_or_default();
    let number_after = |key: &str| {
        suite.split(key).nth(1).and_then(|r| r.trim_start_matches([':', ' ']).split(|c: char| !c.is_ascii_digit()).next()).and_then(|n| n.parse::<usize>().ok())
    };
    let suite_ticks = number_after("\"test-ticks\"").or_else(|| number_after("\"players "));
    let limit = std::env::var("SOAK_TICKS").ok().and_then(|v| v.parse::<usize>().ok()).or(suite_ticks).unwrap_or(usize::MAX);
    let dump = std::env::var("SOAK_DUMP").ok().and_then(|v| v.parse::<i32>().ok());
    let mut second: Option<(usize, u64)> = None;
    let mut total = 0usize;
    let mut entities = 0usize;
    let mut ran = 0usize;
    for k in 0..limit {
        let t = k as i32 + 1;
        let bucket = golden.take(t);
        // the file's last tick has no spawnorder (it is recorded before the next tick), so it is not run
        if golden.seen() <= t {
            break;
        }
        for r in golden.globals() {
            apply_global(&mut run, second.map(|s| s.0), &mut clientpkt2, r);
        }
        if t == 1 {
            // setTimeOfDay(12000) and difficulty 2 before the first tick
            run.server.world.day_time = 12000;
            run.server.world.difficulty = 2;
        }
        if t == 40 {
            let i = run.server.login_at("probe2", t);
            let eid = run.server.net().players[i].eid;
            for r in std::mem::take(&mut clientpkt2) {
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
        run.server.world.spawn_identity_override = Some(order_of(&bucket, "spawnorder"));
        run.server.world.identity_override = Some(order_of(&bucket, "tickorder"));
        if dump == Some(t) {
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
        entities = compare_estates(&bucket, &mut run.server.world, t);
        let conn = run.conn;
        let net = run.server.net();
        // the packets of this tick are compared and dropped (the histories would otherwise hold the whole soak)
        let p1 = net.players.iter_mut().chain(net.departed.iter_mut()).find(|p| p.conn == conn).expect("the first player");
        compare_sent(&bucket, &p1.sent, t, "sent", &[]);
        p1.sent.clear();
        if let Some((_, eid)) = second {
            let p2 = net.players.iter_mut().chain(net.departed.iter_mut()).find(|p| p.eid == eid).expect("the second player");
            compare_sent(&bucket, &p2.sent, t, "sent2", &[]);
            p2.sent.clear();
        }
        total += want_for(&bucket, t).len() + want_for_tag(&bucket, t, "sent2").len();
        ran = k + 1;
    }
    assert!(ran > 0, "no tick of the soak was compared");
    let w = run.server.world.weather;
    eprintln!(
        "soak: {total} packets in {ran} ticks identical, {entities} entities at the end (raining {} for {} more ticks, thundering {} for {})",
        w.raining, w.rain_time, w.thundering, w.thunder_time
    );
}
