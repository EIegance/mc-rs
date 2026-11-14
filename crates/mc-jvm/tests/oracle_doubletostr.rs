//! Differential test (parity gaps): `Double.toString` / `Float.toString` of JDK 8 vs `mc_jvm::jdouble` (oracle/golden/doubletostr.golden,
//! `oracle.DoubletostrProbe`, no world): the specials, powers of two and ten with their neighbours, the 1e-3 / 1e7 format switches,
//! integers, halves and decimal ties, subnormals, random bit patterns and random decimals, for doubles and floats; the strings are
//! compared exactly.

use mc_golden::load;
use mc_jvm::jdouble::{double_to_string, float_to_string};

#[test]
fn double_and_float_to_string_match_oracle() {
    let (mut nd, mut nf) = (0usize, 0usize);
    let mut bad = Vec::new();
    for r in load("doubletostr.golden") {
        match r.op.as_str() {
            "dts" => {
                let bits = r.v(0).d_bits();
                let want = String::from_utf8(r.bytes(1).to_vec()).expect("ascii");
                let got = double_to_string(f64::from_bits(bits));
                if got != want && bad.len() < 20 {
                    bad.push(format!("line {}: Double.toString({bits:016x}) = {want}, port {got}", r.line));
                }
                nd += 1;
            }
            "fts" => {
                let bits = r.v(0).f_bits();
                let want = String::from_utf8(r.bytes(1).to_vec()).expect("ascii");
                let got = float_to_string(f32::from_bits(bits));
                if got != want && bad.len() < 20 {
                    bad.push(format!("line {}: Float.toString({bits:08x}) = {want}, port {got}", r.line));
                }
                nf += 1;
            }
            other => panic!("unknown record {other}"),
        }
    }
    assert!(bad.is_empty(), "mismatches (first 20):\n{}", bad.join("\n"));
    assert!(nd > 50_000 && nf > 15_000, "too few records: {nd} doubles, {nf} floats");
    eprintln!("doubletostr: {nd} doubles and {nf} floats identical");
}
