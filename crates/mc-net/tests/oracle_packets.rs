//! Differential test: every packet's read / write / getSize / field dump vs. the original (oracle/golden/packets.golden).

use mc_net::{create, In, NetError, Out};

fn unhex(s: &str) -> Vec<u8> {
    if s == "-" {
        return Vec::new();
    }
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect()
}

fn hex(b: &[u8]) -> String {
    mc_net::hex(b)
}

fn read_all(id: u8, bytes: &[u8]) -> (Box<dyn mc_net::Packet>, Result<(), NetError>) {
    let mut p = create(id).unwrap_or_else(|| panic!("no packet {id}"));
    let mut r = In::new(bytes);
    let res = p.read(&mut r);
    (p, res)
}

fn rewrite(p: &dyn mc_net::Packet) -> String {
    let mut o = Out::new();
    match p.write(&mut o) {
        Ok(()) => hex(&o.buf),
        Err(e) => format!("!{}", e.java_class()),
    }
}

#[test]
fn packets_match_oracle() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../oracle/golden/packets.golden");
    let text = std::fs::read_to_string(&path).expect("packets.golden");
    let mut fails: Vec<String> = Vec::new();
    let mut checked = 0;
    for line in text.lines() {
        let mut it = line.splitn(2, ' ');
        let op = it.next().unwrap();
        let rest = it.next().unwrap_or("");
        match op {
            "pkt" => {
                // pkt i:<id> <bytes> <out> <size> <dump>
                let f: Vec<&str> = rest.splitn(5, ' ').collect();
                let id: u8 = f[0][2..].parse().unwrap();
                let bytes = unhex(f[1]);
                let (p, res) = read_all(id, &bytes);
                let got = match res {
                    Err(e) => format!("read failed: {}", e.java_class()),
                    Ok(()) => {
                        let size = match p.size() {
                            Ok(n) => format!("i:{n}"),
                            Err(e) => format!("!{}", e.java_class()),
                        };
                        format!("{} {} {} {}", f[1], rewrite(p.as_ref()), size, p.dump())
                    }
                };
                let want = format!("{} {} {} {}", f[1], f[2], f[3], f[4]);
                checked += 1;
                if got != want {
                    fails.push(format!("pkt {id}\n  want {want}\n  got  {got}"));
                }
            }
            "pkterr" => {
                let f: Vec<&str> = rest.splitn(3, ' ').collect();
                let id: u8 = f[0][2..].parse().unwrap();
                let (_p, res) = read_all(id, &unhex(f[1]));
                let got = match res {
                    Err(e) => e.java_class().to_string(),
                    Ok(()) => "OK".into(),
                };
                checked += 1;
                if got != f[2] {
                    fails.push(format!("pkterr {id} {}\n  want {} got {got}", f[1], f[2]));
                }
            }
            "pktcut" => {
                // pktcut i:<id> <cut> i:<n> <kind>   |   pktcut i:<id> <cut> i:<n> ok <write> <dump>
                let f: Vec<&str> = rest.splitn(5, ' ').collect();
                let id: u8 = f[0][2..].parse().unwrap();
                let (p, res) = read_all(id, &unhex(f[1]));
                let got = match res {
                    Err(e) => e.java_class().to_string(),
                    Ok(()) => format!("ok {} {}", rewrite(p.as_ref()), p.dump()),
                };
                let want = if f[3] == "ok" { format!("ok {}", f[4]) } else { f[3].to_string() };
                checked += 1;
                if got != want {
                    fails.push(format!("pktcut {id} {}\n  want {want}\n  got  {got}", f[1]));
                }
            }
            _ => {}
        }
    }
    eprintln!("{checked} packet records checked, {} differ", fails.len());
    for f in fails.iter().take(0) {
        eprintln!("{f}");
    }
    let mut by: std::collections::BTreeMap<String, (usize, String)> = Default::default();
    for f in &fails {
        let key = f.lines().next().unwrap().to_string();
        let e = by.entry(key).or_insert((0, f.clone()));
        e.0 += 1;
    }
    for (k, (n, first)) in &by {
        eprintln!("{k}: {n} differ; first:
{first}");
    }
    assert!(fails.is_empty(), "{} packet records differ", fails.len());
}
