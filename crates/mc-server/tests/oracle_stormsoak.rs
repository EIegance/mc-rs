//! Differential test (D200): a natural-world soak in which a thunderstorm comes by itself (seed 3, dusk, animals and
//! monsters spawning, a survival player standing still in a stone box). The weather timers are set at tick 1 so that rain
//! and thunder start together at tick 100; `World.tickWeather`'s own draws then decide how long, and every ticking
//! chunk rolls `nextInt(100000)` each tick for a strike at its LCG position (13 bolts in the 4000 ticks, the first at
//! 680, hitting whatever stands there). The bolts (stage, fire attempts, seeds, their own Random) are compared after each
//! tick, with both players' packets (a second player watches, joined at 40) and every entity's state with the
//! original's (oracle/golden/worldstormsoak.golden.gz, ScenarioStormsoak). Read lazily like the soak's
//! (`mc_golden::TickStream`).

mod common;
use common::*;
use mc_golden::{Record, TickStream};

/// The records bucketed by their tick (the first value).
const TICK_OPS: &[&str] = &["sent", "sentx", "sent2", "sent2x", "estate", "wfill", "tickstate", "tickorder", "spawnorder", "gbolt", "wstormtimes", "enbt"];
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
fn stormsoak_matches_oracle() {
    let mut golden = TickStream::new("worldstormsoak.golden", TICK_OPS, GLOBAL_OPS, 2);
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
    let suite = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../oracle/suites/worldstormsoak.json")).unwrap_or_default();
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
    let mut bolt_ticks = 0usize;
    let mut seen_bolts: Vec<i32> = Vec::new();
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
        // the weather timers the probe set before the first tick: not raining, not thundering, both change at tick 100
        for r in bucket.iter().filter(|r| r.op == "wstormtimes") {
            let w = &mut run.server.world.weather;
            w.raining = false;
            w.rain_time = r.v(1).i();
            w.thundering = false;
            w.thunder_time = r.v(2).i();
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
            let s = bucket.iter().find(|r| r.op == "tickstate").expect("tickstate");
            eprintln!("dump: World.random {} want {} time {}", run.server.world.random.internal_seed(), s.v(2).l(), run.server.world.time);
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
        // the bolts alive after this tick (the probe records them at the start of the next iteration)
        let want: Vec<_> = bucket
            .iter()
            .filter(|r| r.op == "gbolt")
            .map(|r| (r.v(1).i(), r.v(2).d().to_bits() as i64, r.v(3).d().to_bits() as i64, r.v(4).d().to_bits() as i64, r.v(5).i(), r.v(6).i(), r.v(7).l(), r.v(8).l()))
            .collect();
        let have: Vec<_> = run
            .server
            .world
            .global_entities
            .iter()
            .map(|b| (b.base.network_id, b.base.x.to_bits() as i64, b.base.y.to_bits() as i64, b.base.z.to_bits() as i64, b.stage, b.fire_attempts, b.seed, b.random.internal_seed()))
            .collect();
        assert_eq!(have, want, "tick {t}: the lightning bolts (network id, position, stage, fire attempts, seed, Random)");
        bolt_ticks += have.len();
        for b in &have {
            if !seen_bolts.contains(&b.0) {
                seen_bolts.push(b.0);
            }
        }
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
        "stormsoak: {total} packets in {ran} ticks identical, {entities} entities at the end, {} bolts ({bolt_ticks} bolt-ticks) (raining {} for {} more ticks, thundering {} for {})",
        seen_bolts.len(), w.raining, w.rain_time, w.thundering, w.thunder_time
    );
}
