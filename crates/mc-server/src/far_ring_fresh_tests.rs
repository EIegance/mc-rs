//! The freshness of the far ring (SRV-RD): a save changed by another player reaches the ring within a few region looks, a demoted chunk is looked at
//! too, a chunk stored at another position is not read, and a reader that panics is counted once and skipped. (A child module of `far_ring`.)

use super::*;
use std::time::Duration;
use crate::far_ring_tests::{cells, far_keys, got, save_world, sent_len, stage, tick, tick_until, Stage, Temp};

fn run(s: &mut Stage, ticks: usize) {
    for _ in 0..ticks {
        tick(s);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

fn region_path(dir: &std::path::Path, key: (i32, i32)) -> PathBuf {
    dir.join("region").join(format!("r.{}.{}.mca", key.0 >> 5, key.1 >> 5))
}

/// The save time the region header holds for `key`, and a way to change it.
fn header_time(dir: &std::path::Path, key: (i32, i32)) -> i32 {
    let bytes = std::fs::read(region_path(dir, key)).unwrap();
    let slot = ((key.0 & 31) + (key.1 & 31) * 32) as usize;
    i32::from_be_bytes(bytes[4096 + slot * 4..4100 + slot * 4].try_into().unwrap())
}

fn set_header_time(dir: &std::path::Path, key: (i32, i32), t: i32) {
    let path = region_path(dir, key);
    let mut bytes = std::fs::read(&path).unwrap();
    let slot = ((key.0 & 31) + (key.1 & 31) * 32) as usize;
    bytes[4096 + slot * 4..4100 + slot * 4].copy_from_slice(&t.to_be_bytes());
    std::fs::write(&path, &bytes).unwrap();
}

#[test]
fn a_changed_save_reaches_the_ring_within_a_few_region_looks() {
    let tmp = Temp::new("freshregion");
    save_world(&tmp.0, 12);
    let mut s = stage(&tmp.0, 10, 10, true);
    let want = cells(s.center, 10);
    assert!(tick_until(&mut s, 120, |s| s.server.net().far_stats.sent as usize >= want.len()));
    let regions: HashSet<(i32, i32)> = want.iter().map(|k| (k.0 >> 5, k.1 >> 5)).collect();
    let key = (s.center.0 + 5, s.center.1);
    set_header_time(&tmp.0, key, header_time(&tmp.0, key) + 100);
    let (mark, before, t0) = (sent_len(&mut s), s.server.net().far_stats.sent, s.server.net().ticks);
    assert!(tick_until(&mut s, 60, |s| s.server.net().far_stats.sent > before));
    let waited = s.server.net().ticks - t0;
    // (the old look covered 32 chunks per 100 ticks: this ring of about 390 chunks took over a thousand ticks)
    let bound = REGION_EVERY * (regions.len() as i32 + 2);
    assert!(waited <= bound, "took {waited} ticks, the {} regions of the ring take {bound} at most", regions.len());
    assert_eq!(far_keys(&got(&mut s, mark)), HashSet::from([key]), "only the changed chunk is sent again");
    // the pass goes on without more sends: nothing else changed
    run(&mut s, REGION_EVERY as usize * (regions.len() + 2));
    assert_eq!(s.server.net().far_stats.sent, before + 1);
}

#[test]
fn a_demoted_chunk_is_read_again_once_it_was_saved_after_the_demotion() {
    let tmp = Temp::new("freshdemoted");
    save_world(&tmp.0, 12);
    let mut s = stage(&tmp.0, 10, 10, true);
    let want = cells(s.center, 10);
    assert!(tick_until(&mut s, 120, |s| s.server.net().far_stats.sent as usize >= want.len()));
    let regions: HashSet<(i32, i32)> = want.iter().map(|k| (k.0 >> 5, k.1 >> 5)).collect();
    let (a, b) = ((s.center.0 + 5, s.center.1), (s.center.0, s.center.1 + 6));
    {
        let st = &mut s.server.net().players[0].far.st;
        // `a` was demoted long before its save; `b` after it (the client's copy is newer than the save)
        st.sent.insert(a, DEMOTED);
        st.demoted_at.insert(a, wall_secs() - 100);
        st.sent.insert(b, DEMOTED);
        st.demoted_at.insert(b, wall_secs() + 1000);
    }
    let (mark, before) = (sent_len(&mut s), s.server.net().far_stats.sent);
    run(&mut s, REGION_EVERY as usize * (regions.len() + 3));
    assert_eq!(far_keys(&got(&mut s, mark)), HashSet::from([a]), "the chunk saved after its demotion comes again, the other stays");
    assert_eq!(s.server.net().far_stats.sent, before + 1);
    let st = &s.server.net().players[0].far.st;
    assert_ne!(st.sent.get(&a), Some(&DEMOTED), "it is an ordinary far chunk again");
    assert!(!st.demoted_at.contains_key(&a));
    assert_eq!(st.sent.get(&b), Some(&DEMOTED));
}

#[test]
fn a_chunk_stored_at_another_position_is_not_read() {
    let tmp = Temp::new("freshpos");
    let (sx, sz) = save_world(&tmp.0, 3);
    let a = (sx, sz);
    let b = if (sx & 31) < 31 { (sx + 1, sz) } else { (sx - 1, sz) };
    let mut r = mc_core::far_read::FarReader::new(tmp.0.join("region"));
    assert!(matches!(r.read(b.0, b.1, true), FarRead::Chunk { .. }), "b is saved");
    // the header entry of b points at the sectors of a (a save moved b and reused its old sectors)
    let path = region_path(&tmp.0, a);
    let mut bytes = std::fs::read(&path).unwrap();
    let (sa, sb) = (((a.0 & 31) + (a.1 & 31) * 32) as usize, ((b.0 & 31) + (b.1 & 31) * 32) as usize);
    let loc: [u8; 4] = bytes[sa * 4..sa * 4 + 4].try_into().unwrap();
    bytes[sb * 4..sb * 4 + 4].copy_from_slice(&loc);
    std::fs::write(&path, &bytes).unwrap();
    assert!(matches!(r.read(b.0, b.1, true), FarRead::Absent), "the chunk found there is a's");
    assert!(matches!(r.read(a.0, a.1, true), FarRead::Chunk { .. }), "a itself is fine");
}

#[test]
fn a_reader_panic_is_counted_once_and_the_chunk_is_skipped_afterwards() {
    let tmp = Temp::new("freshpanic");
    let dir = tmp.0.join("region");
    lock(&TEST_PANIC).push((dir.clone(), 1, 2));
    let pool = FarPool::new(1);
    let job = |cx: i32, cz: i32| Job { ticket: 9, dir: dir.clone(), cx, cz, has_sky: true, zstd: false, known: None, region: false };
    pool.submit(job(1, 2));
    pool.submit(job(1, 2));
    pool.submit(job(3, 4));
    let mut results = Vec::new();
    let end = std::time::Instant::now() + Duration::from_secs(20);
    while results.len() < 3 && std::time::Instant::now() < end {
        results.extend(pool.take(9));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(results.len(), 3, "every read is answered, the panicking one as absent");
    assert!(results.iter().all(|d| matches!(d.outcome, Outcome::Absent)));
    assert_eq!(pool.panics(), 1, "reported once: the second read of the chunk never ran");
    // the worker lives on
    pool.submit(job(5, 6));
    let mut more = Vec::new();
    while more.is_empty() && std::time::Instant::now() < end {
        more = pool.take(9);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(more.len(), 1);
    lock(&TEST_PANIC).retain(|(d, _, _)| *d != dir);
}
