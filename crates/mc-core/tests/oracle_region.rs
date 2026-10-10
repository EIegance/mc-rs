//! Differential test: RegionFile sessions vs. the original (oracle/golden/region.golden).

use mc_core::region::{MemFile, RegionFile};
use mc_golden::{load, Record, Token};

fn word(t: &Token) -> &str {
    match t {
        Token::Word(w) => w,
        other => panic!("expected word, got {other:?}"),
    }
}

/// Zero the save-time table (wall-clock dependent in the original) and list the stamped slots.
fn mask(mut f: Vec<u8>) -> (Vec<u8>, Vec<i32>) {
    let mut stamped = Vec::new();
    if f.len() >= 8192 {
        for k in 0..1024 {
            let at = 4096 + k * 4;
            if f[at..at + 4] != [0, 0, 0, 0] {
                stamped.push(k as i32);
            }
            f[at..at + 4].fill(0);
        }
    }
    (f, stamped)
}

#[test]
fn region_files_match_oracle() {
    let records = load("region.golden");
    let mut it = records.iter().peekable();
    let (mut sessions, mut writes, mut reads) = (0, 0, 0);
    while let Some(r) = it.next() {
        assert_eq!(r.op, "session", "line {}", r.line);
        sessions += 1;
        let initial = match &r.tokens[0] {
            Token::Bytes(b) => b.clone(),
            _ => Vec::new(),
        };
        let ctor: &Record = it.next().unwrap();
        let rf = RegionFile::open(MemFile::new(initial), Box::new(|| 1));
        let mut rf = match (rf, word(&ctor.tokens[0])) {
            (Ok(rf), "ok") => rf,
            (Err(e), want) => {
                assert_eq!(format!("err:{}", e.java_class()), want, "line {}: constructor", ctor.line);
                continue;
            }
            (Ok(_), want) => panic!("line {}: constructor succeeded, Java: {want}", ctor.line),
        };
        while let Some(r) = it.peek() {
            if r.op == "session" {
                break;
            }
            let r = it.next().unwrap();
            match r.op.as_str() {
                "w" => {
                    let got = match rf.write_chunk(r.v(0).i(), r.v(1).i(), r.bytes(2)) {
                        Ok(()) => "ok".to_string(),
                        Err(e) => format!("err:{}", e.java_class()),
                    };
                    assert_eq!(got, word(&r.tokens[3]), "line {}: write", r.line);
                    writes += 1;
                }
                "r" => {
                    let got = match rf.chunk_stream(r.v(0).i(), r.v(1).i()) {
                        None => Token::Word("null".into()),
                        Some(s) => match s.read_all() {
                            Ok(b) => Token::Bytes(b),
                            Err(e) => Token::Word(format!("err:{}", e.java_class())),
                        },
                    };
                    assert_eq!(got, r.tokens[2], "line {}: read ({}, {})", r.line, r.v(0).i(), r.v(1).i());
                    reads += 1;
                }
                "file" => {
                    let (bytes, _) = mask(rf.file().data.clone());
                    assert!(bytes == r.bytes(0), "line {}: final file differs ({} vs {} bytes)", r.line, bytes.len(), r.bytes(0).len());
                }
                "stamped" => {
                    let (_, stamped) = mask(rf.file().data.clone());
                    let want: Vec<i32> = r.tokens.iter().map(|t| match t {
                        Token::Val(v) => v.i(),
                        other => panic!("{other:?}"),
                    }).collect();
                    assert_eq!(stamped, want, "line {}: stamped slots", r.line);
                }
                other => panic!("line {}: unknown op {other}", r.line),
            }
        }
    }
    assert!(sessions >= 13 && reads > 300, "coverage: {sessions} sessions, {reads} reads");
    println!("{sessions} region sessions, {writes} writes, {reads} reads identical (final files byte-identical)");
}
