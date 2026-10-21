//! Differential test (COV3e; oracle/golden/statsfile.golden, `oracle.StatsfileProbe`, client jar): the statistics file the client keeps
//! (`stats_<user>_unsent.dat`). `PlayerStats.deserialize` over a table of file texts (escapes in strings, numbers of every shape, keys,
//! duplicate fields, missing or mistyped members, unknown statistics, trailing garbage, comments ...) returns the same map, `null`
//! (a checksum mismatch or an exception the loader catches) or the empty map of an `InvalidSyntaxException`; the statistics it did not
//! know are registered (`UnknownStat.register`); `PlayerStats.serialize` writes the same text.

use mc_core::stats::{self, Deserialized, UuidMap};
use mc_golden::load;
use std::collections::HashMap;

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).expect("a UTF-8 text")
}

#[test]
fn stats_file_matches_oracle() {
    let recs = load("statsfile.golden");
    let uuids = UuidMap::parse(&text(recs.iter().find(|r| r.op == "sfuuid").expect("the uuid map").bytes(0)));
    let (mut cases, mut maps, mut nulls, mut sers) = (0, 0, 0, 0);
    let mut bad: Vec<String> = Vec::new();
    let mut k = 0;
    while k < recs.len() {
        let r = &recs[k];
        match r.op.as_str() {
            "sfcase" => {
                let n = r.v(0).i();
                let input = text(r.bytes(1));
                let got = stats::deserialize(&input, &uuids);
                let res = &recs[k + 1];
                assert_eq!(res.v(0).i(), n, "the result of case {n}");
                match res.op.as_str() {
                    "sfmap" => {
                        let count = res.v(1).i() as usize;
                        let want: HashMap<i32, i32> = (0..count).map(|j| (res.v(2 + 2 * j).i(), res.v(3 + 2 * j).i())).collect();
                        if got != Deserialized::Stats(want.clone()) {
                            bad.push(format!("case {n}: {input:?}\n    want Stats({want:?})\n    have {got:?}"));
                        }
                        maps += 1;
                    }
                    "sfnull" | "sfthrow" => {
                        if got != Deserialized::Null {
                            bad.push(format!("case {n} ({}): {input:?}\n    have {got:?}", res.op));
                        }
                        nulls += 1;
                    }
                    other => panic!("case {n}: the record {other}"),
                }
                let reg = &recs[k + 2];
                assert_eq!(reg.op, "sfreg");
                let mut j = 1;
                while j + 1 < reg.tokens.len() {
                    let (id, want) = (reg.v(j).i(), reg.v(j + 1).z());
                    if stats::is_known(id) != want {
                        bad.push(format!("case {n}: statistic {id} registered afterwards: want {want} ({input:?})"));
                    }
                    j += 2;
                }
                cases += 1;
                k += 3;
            }
            "sfser" => {
                let n = r.v(0).i();
                let name = (r.v(1).i() == 1).then(|| text(r.bytes(2)));
                let session = text(r.bytes(3));
                let count = r.v(4).i() as usize;
                let map: HashMap<i32, i32> = (0..count).map(|j| (r.v(5 + 2 * j).i(), r.v(6 + 2 * j).i())).collect();
                let want = text(r.bytes(5 + 2 * count));
                let have = stats::serialize(name.as_deref(), &session, &map, &uuids);
                if have != want {
                    bad.push(format!("serialize case {n}:\n    want {want:?}\n    have {have:?}"));
                }
                sers += 1;
                k += 1;
            }
            _ => k += 1,
        }
    }
    assert!(bad.is_empty(), "{} differences:\n{}", bad.len(), bad.join("\n"));
    assert!(cases > 100 && maps > 10 && nulls > 30 && sers == 9, "{cases} {maps} {nulls} {sers}");
    eprintln!("statsfile: {cases} file texts ({maps} maps, {nulls} null / exception) and {sers} serialized maps identical");
}
