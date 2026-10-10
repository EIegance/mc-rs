//! Differential tests: NBT read/write and compression vs. the original (oracle/golden/{nbt,compress}.golden).

use mc_core::{compression, nbt};
use mc_golden::{load, Token};

/// Java's outcome for one input: the bytes written back, or the exception.
fn outcome(input: &[u8]) -> String {
    match nbt::read(input) {
        Err(e) => format!("err:{}", e.java_name()),
        Ok(root) => match nbt::write(&root) {
            Ok(bytes) => hex(&bytes),
            Err(e) => format!("werr:{}", e.java_class()),
        },
    }
}

fn hex(b: &[u8]) -> String {
    let mut s = String::from("x:");
    for v in b {
        s.push_str(&format!("{v:02x}"));
    }
    s
}

fn want(t: &Token) -> String {
    match t {
        Token::Bytes(b) => hex(b),
        Token::Word(w) => w.clone(),
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn nbt_round_trips_match_oracle() {
    let (mut rt, mut errors, mut copies) = (0, 0, 0);
    for r in load("nbt.golden") {
        match r.op.as_str() {
            "rt" => {
                let expected = want(&r.tokens[1]);
                assert_eq!(outcome(r.bytes(0)), expected, "line {}: round trip of {}", r.line, hex(r.bytes(0)));
                if expected.contains("err") {
                    errors += 1;
                }
                rt += 1;
            }
            // Java recorded `c.copy()` of the API-built compound: children re-inserted, in iteration order, into
            // fresh maps. Reading those bytes and copying again must give the same bytes.
            "copy" => {
                let root = nbt::read(r.bytes(0)).expect("readable");
                let copy = nbt::NamedCompound { name: root.name.clone(), compound: root.compound.copy() };
                assert_eq!(hex(&nbt::write(&copy).unwrap()), hex(r.bytes(1)), "line {}: copy order", r.line);
                copies += 1;
            }
            other => panic!("unknown op {other}"),
        }
    }
    assert!(rt > 600 && errors > 20 && copies > 500, "coverage: {rt} round trips, {errors} errors, {copies} copies");
    println!("{rt} NBT round trips identical ({errors} with Java's exact exception), {copies} copies identical");
}

#[test]
fn compression_matches_jvm_byte_for_byte() {
    let (mut gz, mut z) = (0, 0);
    for r in load("compress.golden") {
        let raw = r.bytes(0);
        let expected = r.bytes(1);
        match r.op.as_str() {
            "gzip" => {
                assert_eq!(compression::gzip_compress(raw), expected, "line {}: gzip", r.line);
                assert_eq!(nbt_bytes(nbt::read_compressed(expected)), nbt_bytes(nbt::read(raw)), "line {}: gunzip", r.line);
                gz += 1;
            }
            "zlib" => {
                assert_eq!(compression::zlib_compress(raw), expected, "line {}: zlib", r.line);
                assert_eq!(nbt_bytes(nbt::read_zlib(expected)), nbt_bytes(nbt::read(raw)), "line {}: inflate", r.line);
                z += 1;
            }
            other => panic!("unknown op {other}"),
        }
    }
    println!("{gz} gzip and {z} zlib streams identical to the JVM's");
}

fn nbt_bytes(r: Result<nbt::NamedCompound, nbt::NbtError>) -> Option<Vec<u8>> {
    r.ok().map(|c| nbt::write(&c).unwrap())
}

/// The game's read paths on damaged data (oracle/golden/streamread.golden):
/// zread = chunk (InflaterInputStream stack), gread = level.dat (NbtIo.readCompressed).
#[test]
fn lazy_stream_reads_match_the_game() {
    let (mut z, mut g, mut loaded) = (0, 0, 0);
    for r in load("streamread.golden") {
        let result = match r.op.as_str() {
            "zread" => {
                z += 1;
                nbt::read_zlib(r.bytes(0))
            }
            "gread" => {
                g += 1;
                nbt::read_compressed(r.bytes(0))
            }
            other => panic!("unknown op {other}"),
        };
        let got = match result {
            Ok(root) => {
                loaded += 1;
                hex(&nbt::write(&root).unwrap())
            }
            Err(e) => format!("err:{}", e.java_name()),
        };
        assert_eq!(got, want(&r.tokens[1]), "line {}: {} of {}", r.line, r.op, hex(r.bytes(0)));
    }
    assert!(z > 250 && g > 250 && loaded > 200, "coverage: {z} zlib, {g} gzip, {loaded} loaded");
    println!("{z} chunk-stream and {g} level.dat reads identical to the game ({loaded} load, the rest fail identically)");
}
