//! A stored version is identified by the hash it was written with (worldgen-version-hash decision): schema additions after it was written
//! never make a world refuse to open.
use mc_worldgen_config::*;
use std::path::Path;

fn paths(v: &serde_json::Value, prefix: String, out: &mut Vec<String>) {
    match v {
        serde_json::Value::Object(m) => {
            for (k, x) in m {
                paths(x, format!("{prefix}/{k}"), out);
            }
        }
        serde_json::Value::Array(a) => {
            for x in a {
                paths(x, format!("{prefix}[]"), out);
            }
        }
        _ => out.push(prefix),
    }
}

#[test]
fn probe_drift() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/old_world_nov5/versions");
    let mut all = String::new();
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        let text = std::fs::read_to_string(&p).unwrap();
        let stored: serde_json::Value = serde_json::from_str(&text).unwrap();
        let cfg = WorldgenConfig::from_json_str(&text).unwrap();
        let hi: serde_json::Value = serde_json::from_str(&cfg.hash_input()).unwrap();
        let (mut a, mut b) = (vec![], vec![]);
        paths(&stored, String::new(), &mut a);
        paths(&hi, String::new(), &mut b);
        a.sort();
        a.dedup();
        b.sort();
        b.dedup();
        let added: Vec<_> = b.iter().filter(|x| !a.contains(x)).collect();
        let gone: Vec<_> = a.iter().filter(|x| !b.contains(x)).collect();
        all += &format!("PROBE {} hash {} added {:?} gone {:?}
", p.file_name().unwrap().to_string_lossy(), cfg.content_hash(), added, gone);
    }
    panic!("{all}");
}
