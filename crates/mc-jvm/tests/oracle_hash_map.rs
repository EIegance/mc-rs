//! Differential test: java.util.HashMap iteration order for NbtCompound keys (oracle/golden/nbtorder.golden).

use mc_golden::{load, Token};
use mc_jvm::{JString, JavaHashMap};

fn replay(ops: &[Token]) -> JavaHashMap<()> {
    let mut m = JavaHashMap::new();
    let mut it = ops.iter();
    while let Some(op) = it.next() {
        let Some(Token::Units(key)) = it.next() else { panic!("op without key") };
        let key = JString(key.clone());
        match op {
            Token::Word(w) if w == "p" => {
                m.insert(key, ());
            }
            Token::Word(w) if w == "r" => {
                m.remove(&key);
            }
            other => panic!("bad op {other:?}"),
        }
    }
    m
}

fn expected(keys: &[Token]) -> Vec<JString> {
    keys.iter()
        .map(|t| match t {
            Token::Units(u) => JString(u.clone()),
            other => panic!("bad key {other:?}"),
        })
        .collect()
}

#[test]
fn hash_map_order_matches_java() {
    let (mut checked, mut tree_cases) = (0, 0);
    for r in load("nbtorder.golden") {
        let m = replay(r.tokens_between("ops", Some("keys")));
        let want = expected(r.tokens_between("keys", None));
        match r.op.as_str() {
            "order" => {
                if m.has_tree_bins() {
                    tree_cases += 1;
                }
                let got: Vec<JString> = m.keys().cloned().collect();
                assert_eq!(got, want, "line {}: key order", r.line);
            }
            "copyorder" => {
                // NbtCompound.copy(): re-put every key, in iteration order, into a fresh map.
                let mut copy = JavaHashMap::new();
                for k in m.keys() {
                    copy.insert(k.clone(), ());
                }
                let got: Vec<JString> = copy.keys().cloned().collect();
                assert_eq!(got, want, "line {}: copy order", r.line);
            }
            "treeorder" => continue,
            other => panic!("unknown op {other}"),
        }
        checked += 1;
    }
    assert!(checked > 400, "too few checks: {checked}");
    assert!(tree_cases > 0, "no case ends with a tree bin: coverage lost");
    println!("{checked} HashMap orders identical to Java ({tree_cases} end with red-black tree bins)");
}

/// A bin forced into a red-black tree (8+ colliding keys in a 64+ table), then grown further.
#[test]
fn tree_bin_order_matches_java() {
    for r in load("nbtorder.golden").into_iter().filter(|r| r.op == "treeorder") {
        let m = replay(r.tokens_between("ops", Some("keys")));
        assert!(m.has_tree_bins());
        let got: Vec<JString> = m.keys().cloned().collect();
        assert_eq!(got, expected(r.tokens_between("keys", None)), "line {}", r.line);
    }
}

/// 200 seeds x 4000 random put/remove/clear ops over colliding keys (oracle/golden/hmfuzz.golden). The op
/// sequence is regenerated from java.util.Random(seed) with the bit-exact JavaRandom.
#[test]
fn hash_map_fuzz_matches_java() {
    use mc_jvm::JavaRandom;
    let mut pool: Vec<JString> = Vec::new();
    for i in 0..64 {
        let s: String = (0..6).map(|k| if (i >> k) & 1 == 0 { "Aa" } else { "BB" }).collect();
        pool.push(JString::from(s.as_str()));
    }
    let mut j = 0;
    while pool.len() < 64 + 80 {
        let key = JString::from(format!("s{j}").as_str());
        if mc_jvm::hash_map::spread(&key) & 63 == 5 {
            pool.push(key);
        }
        j += 1;
    }
    for i in 0..40 {
        pool.push(JString::from(format!("k{i}").as_str()));
    }
    let order_hash = |m: &JavaHashMap<i32>| -> i64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for k in m.keys() {
            for u in k.units().iter().copied().chain(std::iter::once(0xFFFF)) {
                for b in [u & 0xff, u >> 8] {
                    h ^= b as u64;
                    h = h.wrapping_mul(0x100_0000_01b3);
                }
            }
        }
        h as i64
    };
    let records = load("hmfuzz.golden");
    assert_eq!(records.len(), 200);
    let mut trees = 0;
    for r in &records {
        let mut rng = JavaRandom::new(r.v(0).l());
        let want: Vec<i64> = r.section("hashes").iter().map(|v| v.l()).collect();
        let mut m: JavaHashMap<i32> = JavaHashMap::new();
        let mut got = Vec::new();
        for step in 1..=4000 {
            let op = rng.next_int_bounded(20);
            let key = pool[rng.next_int_bounded(pool.len() as i32) as usize].clone();
            if op < 12 {
                m.insert(key, step);
            } else if op < 19 {
                m.remove(&key);
            } else if rng.next_int_bounded(40) == 0 {
                m.clear();
            } else {
                m.insert(key, step);
            }
            if m.has_tree_bins() {
                trees += 1;
            }
            if step % 25 == 0 {
                got.push(order_hash(&m));
            }
        }
        let first = got.iter().zip(&want).position(|(a, b)| a != b);
        assert!(first.is_none(), "line {} (seed {}): order differs after op {}", r.line, r.v(0).l(), (first.unwrap() + 1) * 25);
    }
    assert!(trees > 100_000, "tree bins rarely present: {trees}");
    println!("200 x 4000 HashMap ops identical to Java ({trees} op states with tree bins)");
}
