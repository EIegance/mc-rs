//! Differential test (D211): the light of terrain that streams in while the player moves. The probe
//! (ScenarioLightstream, seed 3, which has cliffs and overhangs) answers the teleport, flies east at 3 blocks a tick
//! for 150 ticks and hovers until tick 300. Every tick's packets (the chunk packets carry the light at the moment they
//! are sent) and the CRC32 of every section's sky and block light array of the loaded chunks near the player, at ticks
//! 40, 100, 160 and 299, are compared with the original (oracle/golden/worldlightstream.golden). All of the packets of both
//! kinds are compared, the mobs the chunk population makes included (their identity hashes are recorded), and every entity's
//! state and saved NBT (estate, enbt) each tick.

mod common;
use common::*;

const DUMPS: [i32; 4] = [40, 100, 160, 299];

fn num(v: mc_golden::Value) -> i64 {
    match v {
        mc_golden::Value::I(i) => i as i64,
        mc_golden::Value::L(l) => l,
        other => panic!("{other:?}"),
    }
}

fn crc32(d: &[u8]) -> i64 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in d {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    (!crc) as i64 + 1
}

/// `lightchunk` records of tick `t` against the world: the set of chunks and each section's light CRCs.
fn check_light(run: &Run, t: i32) -> usize {
    let (px, pz) = match &run.server.world.entity_map[&run.eid] {
        mc_core::entity::Entity::Player(p) => (p.base.x, p.base.z),
        _ => unreachable!(),
    };
    let (pcx, pcz) = ((px.floor() as i32) >> 4, (pz.floor() as i32) >> 4);
    let mut have = Vec::new();
    for cx in pcx - 13..=pcx + 13 {
        for cz in pcz - 13..=pcz + 13 {
            let Some(c) = run.server.world.chunk(cx, cz) else { continue };
            let mut row = vec![cx as i64, cz as i64];
            let mut n = 0;
            let mut body = Vec::new();
            for (sy, s) in c.sections.iter().enumerate() {
                let Some(s) = s else { continue };
                n += 1;
                body.push(sy as i64);
                body.push(s.sky_light.as_ref().map_or(0, |d| crc32(d)));
                body.push(crc32(&s.block_light));
            }
            row.push(n);
            row.extend(body);
            have.push(row);
        }
    }
    let want: Vec<Vec<i64>> = run
        .records
        .iter()
        .filter(|r| r.op == "lightchunk" && r.v(0).i() == t)
        .map(|r| (1..r.tokens.len()).map(|j| num(r.v(j))).collect())
        .collect();
    let chunks: Vec<(i64, i64)> = have.iter().map(|r| (r[0], r[1])).collect();
    let wchunks: Vec<(i64, i64)> = want.iter().map(|r| (r[0], r[1])).collect();
    assert_eq!(chunks, wchunks, "tick {t}: the loaded chunks near the player");
    let mut bad = Vec::new();
    let (mut sky_bad, mut blk_bad) = (0, 0);
    for (h, w) in have.iter().zip(&want) {
        if h != w {
            let mut which = Vec::new();
            for k in 0..(h.len().saturating_sub(3)) / 3 {
                let (hs, ws) = (&h[3 + 3 * k..6 + 3 * k], w.get(3 + 3 * k..6 + 3 * k));
                if Some(hs) != ws {
                    if ws.is_none_or(|w| w[1] != hs[1]) {
                        sky_bad += 1;
                    }
                    if ws.is_none_or(|w| w[2] != hs[2]) {
                        blk_bad += 1;
                    }
                    which.push(format!("s{}{}{}", hs[0], if ws.is_none_or(|w| w[1] != hs[1]) { "S" } else { "" }, if ws.is_none_or(|w| w[2] != hs[2]) { "B" } else { "" }));
                }
            }
            bad.push(format!("chunk {},{}: {}", h[0], h[1], which.join(" ")));
        }
    }
    if !bad.is_empty() {
        panic!("tick {t}: {} of {} chunks differ ({sky_bad} sky sections, {blk_bad} block sections):\n{}", bad.len(), have.len(), bad.iter().take(25).cloned().collect::<Vec<_>>().join("\n"));
    }
    have.len()
}

#[test]
fn lightstream_matches_oracle() {
    let file = "worldlightstream.golden";
    let mut run = start(file);
    run.server.world.do_mob_spawning = false;
    // the identity hashes of the jump strength attributes of the horses the chunk population makes
    for r in run.records.iter().filter(|r| r.op == "horsehash") {
        run.server.net().jump_hashes.insert(r.v(0).i(), r.v(1).i());
    }
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 300);
    let (mut total, mut chunks) = (0usize, 0usize);
    #[allow(clippy::needless_range_loop)]
    for k in 0..ticks {
        let t = k as i32 + 1;
        if DUMPS.contains(&t) {
            chunks += check_light(&run, t);
        }
        for r in run.records.iter().filter(|r| r.op == "gamemode" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            run.server.set_game_mode_at(run.idx, t, r.v(1).i());
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
        total += want_for(&run.records, t).len();
    }
    eprintln!("{file}: {total} packets in {ticks} ticks identical; light of {chunks} chunk dumps identical");
}
