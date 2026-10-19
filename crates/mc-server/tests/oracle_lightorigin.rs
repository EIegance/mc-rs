//! Differential test (VK-L, step 1): where do the dark patches after world generation come from? The probe
//! (ScenarioLightorigin, seed 3) stands at spawn until tick 200, flies east for 80 ticks and hovers. At ticks 50, 100, 200, 280 and
//! 320 it compares, for every loaded chunk within 6 of the player whose 8 neighbours are loaded, the light the server STORES (what a
//! chunk save or a new chunk packet carries) and the light the client RECEIVED (the last chunk packets, original only) with a full
//! correct relight of the same blocks (`mc_core::relight`: vanilla's `findLight` rule to a fixed point, sky sources from the
//! recomputed heights). The records say how many cells are wrong, where (distance to the chunk side, depth below the sky), in which
//! blocks, and a sample. At tick 320 a vanilla `updateLight` is then run on every wrong cell and the analysis is repeated.
//!
//! This test runs the same analysis on the port's world and requires the stored-light records (set 0) to be identical to the
//! original's: the port has the same dark patches, bug included. The packets of all 320 ticks are compared as in `oracle_lightstream`.

mod common;
use common::*;
use mc_core::relight::{BlockGrid, Dense, Kind};
use mc_core::world::{LightType, World};
use std::collections::BTreeMap;

const DUMPS: [i32; 5] = [50, 100, 200, 280, 320];
const LAST: i32 = 320;
const R: i32 = 6;
const SAMPLES: usize = 8;
const DX: [i32; 6] = [-1, 1, 0, 0, 0, 0];
const DY: [i32; 6] = [0, 0, -1, 1, 0, 0];
const DZ: [i32; 6] = [0, 0, 0, 0, -1, 1];

fn num(v: mc_golden::Value) -> i64 {
    match v {
        mc_golden::Value::I(i) => i as i64,
        mc_golden::Value::L(l) => l,
        other => panic!("{other:?}"),
    }
}

#[derive(Default)]
struct Stat {
    count: i64,
    sum_abs: i64,
    max_abs: i64,
    open: i64,
    d1: i64,
    d5: i64,
    d16: i64,
    tree: i64,
    edge: [i64; 8],
    samples: usize,
    ids: BTreeMap<i32, i64>,
}

/// What the analysis finds at one dump (stored light only).
struct Found {
    /// lohead: loaded, interior, cells
    head: [i64; 3],
    /// lochunk: cx, cz, hmWrong, skyDark, skyBright, blkDark, blkBright
    chunks: Vec<[i64; 7]>,
    /// lohist: kind, dir, count, sumAbs, maxAbs, edge 0..8, open, d1_4, d5_15, d16up, tree
    hist: Vec<Vec<i64>>,
    /// loid: kind, dir, (id, count)...
    ids: Vec<Vec<i64>>,
    /// losample: kind, x, y, z, value, ref, id, hmRecomputed, hmStored
    samples: Vec<Vec<i64>>,
    wrong: Vec<[i32; 4]>,
}

fn tree_near(d: &Dense, x: i32, y: i32, z: i32) -> bool {
    for k in -1..6i32 {
        let (nx, ny, nz) = if k < 0 { (x, y, z) } else { (x + DX[k as usize], y + DY[k as usize], z + DZ[k as usize]) };
        let id = d.block(nx, ny, nz);
        if id == 17 || id == 18 {
            return true;
        }
    }
    false
}

fn analyze(world: &World, pcx: i32, pcz: i32) -> Found {
    let (ox, oz, w) = (pcx - R, pcz - R, 2 * R + 1);
    let mut dense = Dense::new(ox << 4, oz << 4, w * 16, w * 16);
    let mut loaded = vec![false; (w * w) as usize];
    let mut n_loaded = 0;
    for a in 0..w {
        for b in 0..w {
            let (cx, cz) = (ox + a, oz + b);
            match world.chunk(cx, cz) {
                Some(c) => {
                    loaded[(a * w + b) as usize] = true;
                    n_loaded += 1;
                    for lz in 0..16 {
                        for lx in 0..16 {
                            dense.fill_column((cx << 4) + lx, (cz << 4) + lz, |y| c.get_block(lx, y, lz));
                        }
                    }
                }
                None => {
                    for lz in 0..16 {
                        for lx in 0..16 {
                            dense.unload_column((cx << 4) + lx, (cz << 4) + lz);
                        }
                    }
                }
            }
        }
    }
    dense.relight_all();
    let is_loaded = |a: i32, b: i32| a >= 0 && b >= 0 && a < w && b < w && loaded[(a * w + b) as usize];
    let interior = |a: i32, b: i32| (-1..=1).all(|da| (-1..=1).all(|db| is_loaded(a + da, b + db)));
    let mut f = Found { head: [n_loaded, 0, 0], chunks: vec![], hist: vec![], ids: vec![], samples: vec![], wrong: vec![] };
    let mut st: Vec<Stat> = (0..4).map(|_| Stat::default()).collect(); // [kind][dir]
    let mut cells = 0i64;
    for a in 0..w {
        for b in 0..w {
            if !interior(a, b) {
                continue;
            }
            f.head[1] += 1;
            let (cx, cz) = (ox + a, oz + b);
            let ch = world.chunk(cx, cz).expect("loaded");
            let mut hm_wrong = 0;
            let mut cnt = [0i64; 4];
            for lz in 0..16 {
                for lx in 0..16 {
                    let (x, z) = ((cx << 4) + lx, (cz << 4) + lz);
                    let hr = dense.height(x, z);
                    if ch.height_map[(lz << 4 | lx) as usize] != hr {
                        hm_wrong += 1;
                    }
                    let edge = lx.min(15 - lx).min(lz.min(15 - lz));
                    for y in 0..256 {
                        cells += 1;
                        for kind in [Kind::Sky, Kind::Block] {
                            let r = dense.get(kind, x, y, z);
                            let v = world.get_light(if kind == Kind::Sky { LightType::Sky } else { LightType::Block }, x, y, z);
                            if v == r {
                                continue;
                            }
                            let dir = if v < r { 0 } else { 1 };
                            let ki = kind as usize;
                            let s = &mut st[ki * 2 + dir];
                            let ab = (v - r).abs() as i64;
                            s.count += 1;
                            s.sum_abs += ab;
                            s.max_abs = s.max_abs.max(ab);
                            s.edge[edge.min(7) as usize] += 1;
                            match hr - y {
                                d if d <= 0 => s.open += 1,
                                d if d <= 4 => s.d1 += 1,
                                d if d <= 15 => s.d5 += 1,
                                _ => s.d16 += 1,
                            }
                            if tree_near(&dense, x, y, z) {
                                s.tree += 1;
                            }
                            let id = dense.block(x, y, z);
                            *s.ids.entry(id).or_insert(0) += 1;
                            cnt[ki * 2 + dir] += 1;
                            if s.samples < SAMPLES {
                                s.samples += 1;
                                f.samples.push(vec![ki as i64, x as i64, y as i64, z as i64, v as i64, r as i64, id as i64, hr as i64, ch.height_map[(lz << 4 | lx) as usize] as i64]);
                            }
                            f.wrong.push([x, y, z, ki as i32]);
                        }
                    }
                }
            }
            f.chunks.push([cx as i64, cz as i64, hm_wrong, cnt[0], cnt[1], cnt[2], cnt[3]]);
        }
    }
    f.head[2] = cells;
    for k in 0..2 {
        for d in 0..2 {
            let x = &st[k * 2 + d];
            let mut h = vec![k as i64, d as i64, x.count, x.sum_abs, x.max_abs];
            h.extend(x.edge);
            h.extend([x.open, x.d1, x.d5, x.d16, x.tree]);
            f.hist.push(h);
            let mut ids = vec![k as i64, d as i64];
            if x.count > 0 {
                for (id, n) in &x.ids {
                    ids.push(*id as i64);
                    ids.push(*n);
                }
            }
            f.ids.push(ids);
        }
    }
    f
}

/// The golden's records of one dump (`tag`) for the stored set, as value lists (without the tag).
fn golden(run: &Run, tag: i64, op: &str, set_at: Option<usize>) -> Vec<Vec<i64>> {
    run.records
        .iter()
        .filter(|r| r.op == op && num(r.v(0)) == tag)
        .map(|r| (1..r.tokens.len()).map(|j| num(r.v(j))).collect::<Vec<i64>>())
        .filter(|v| set_at.is_none_or(|s| v[s] == 0))
        .collect()
}

/// The analysis of the port against the original's records of the dump `tag` (stored light).
fn check(run: &Run, f: &Found, tag: i64) {
    let head = golden(run, tag, "lohead", None);
    assert_eq!(head.len(), 1, "lohead {tag}");
    assert_eq!(&head[0][..3], &f.head[..], "tick {tag}: loaded / interior chunks / cells");
    let chunks: Vec<Vec<i64>> = golden(run, tag, "lochunk", None).into_iter().map(|v| v[..7].to_vec()).collect();
    let mine: Vec<Vec<i64>> = f.chunks.iter().map(|c| c.to_vec()).collect();
    assert_eq!(mine, chunks, "tick {tag}: per-chunk wrong cells");
    // lohist / loid rows of set 0, each: set, kind, dir, ...
    let hist: Vec<Vec<i64>> = golden(run, tag, "lohist", Some(0)).into_iter().map(|v| v[1..].to_vec()).collect();
    assert_eq!(f.hist, hist, "tick {tag}: histograms of the stored light");
    let ids: Vec<Vec<i64>> = golden(run, tag, "loid", Some(0)).into_iter().map(|v| v[1..].to_vec()).filter(|v| v.len() > 2).collect();
    let mine_ids: Vec<Vec<i64>> = f.ids.iter().filter(|v| v.len() > 2).cloned().collect();
    assert_eq!(mine_ids, ids, "tick {tag}: blocks at the wrong cells");
    let samples: Vec<Vec<i64>> = golden(run, tag, "losample", Some(0)).into_iter().map(|v| v[1..].to_vec()).collect();
    // (the original lists the samples of both sets in cell order; the stored set alone is compared)
    assert_eq!(f.samples, samples, "tick {tag}: samples of wrong cells");
}

#[test]
fn lightorigin_matches_oracle() {
    let file = "worldlightorigin.golden";
    let mut run = start(file);
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "horsehash") {
        run.server.net().jump_hashes.insert(r.v(0).i(), r.v(1).i());
    }
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 320);
    let (mut total, mut dumps, mut wrong_cells) = (0usize, 0usize, 0usize);
    #[allow(clippy::needless_range_loop)]
    for k in 0..ticks {
        let t = k as i32 + 1;
        if DUMPS.contains(&t) {
            let (px, pz) = match &run.server.world.entity_map[&run.eid] {
                mc_core::entity::Entity::Player(p) => (p.base.x, p.base.z),
                _ => unreachable!(),
            };
            let (pcx, pcz) = ((px.floor() as i32) >> 4, (pz.floor() as i32) >> 4);
            let f = analyze(&run.server.world, pcx, pcz);
            check(&run, &f, t as i64);
            dumps += 1;
            wrong_cells += f.wrong.len();
            if t == LAST {
                // a vanilla block update at every wrong cell, then the same analysis
                let before = f.wrong.len();
                for w in &f.wrong {
                    run.server.world.update_light(if w[3] == 0 { LightType::Sky } else { LightType::Block }, w[0], w[1], w[2]);
                }
                let g = analyze(&run.server.world, pcx, pcz);
                check(&run, &g, 1000 + t as i64);
                let fix = golden(&run, t as i64, "lofix", None);
                assert_eq!(fix, vec![vec![before as i64, before as i64, g.wrong.len() as i64]], "lofix: cells forced / remaining");
                eprintln!("lightorigin: {before} wrong cells at tick {t}, {} left after a vanilla update on each", g.wrong.len());
            }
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
    eprintln!("{file}: {total} packets in {ticks} ticks identical; light analysis of {dumps} dumps ({wrong_cells} wrong cells in all) identical");
}
