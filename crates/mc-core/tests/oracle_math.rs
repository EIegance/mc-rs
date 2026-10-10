//! Differential tests: MathHelper and its sine table vs. the original game (oracle/golden/{math,sine}.golden).

use mc_core::math_helper as mh;
use mc_golden::{load, Value};
use mc_jvm::JavaRandom;

#[test]
fn sine_table_matches_oracle() {
    let records = load("sine.golden");
    assert_eq!(records.len(), 65536);
    let mut mismatches = Vec::new();
    for r in &records {
        let k = r.v(0).i() as usize;
        let want = r.v(1).f_bits();
        let got = mh::sine_table_entry(k).to_bits();
        if got != want {
            mismatches.push((k, want, got));
        }
    }
    assert!(
        mismatches.is_empty(),
        "{} of 65536 sine table entries differ; first: {:?}",
        mismatches.len(),
        &mismatches[..mismatches.len().min(5)]
    );
}

#[test]
fn math_helper_matches_oracle() {
    let mut checked = 0usize;
    for r in load("math.golden") {
        let (got, want): (Value, Value) = match r.op.as_str() {
            "sin" => (Value::F(mh::sin(r.v(0).f()).to_bits()), r.v(1)),
            "cos" => (Value::F(mh::cos(r.v(0).f()).to_bits()), r.v(1)),
            "sqrtF" => (Value::F(mh::sqrt_f(r.v(0).f()).to_bits()), r.v(1)),
            "floorF" => (Value::I(mh::floor_f(r.v(0).f())), r.v(1)),
            "absF" => (Value::F(mh::abs_f(r.v(0).f()).to_bits()), r.v(1)),
            "ceilF" => (Value::I(mh::ceil_f(r.v(0).f())), r.v(1)),
            "wrapDegreesF" => (Value::F(mh::wrap_degrees_f(r.v(0).f()).to_bits()), r.v(1)),
            "clampF" => (Value::F(mh::clamp_f(r.v(0).f(), r.v(1).f(), r.v(2).f()).to_bits()), r.v(3)),
            "sqrtD" => (Value::F(mh::sqrt_d(r.v(0).d()).to_bits()), r.v(1)),
            "fastFloor" => (Value::I(mh::fast_floor(r.v(0).d())), r.v(1)),
            "floorD" => (Value::I(mh::floor_d(r.v(0).d())), r.v(1)),
            "lfloor" => (Value::L(mh::lfloor(r.v(0).d())), r.v(1)),
            "ceilD" => (Value::I(mh::ceil_d(r.v(0).d())), r.v(1)),
            "wrapDegreesD" => (Value::D(mh::wrap_degrees_d(r.v(0).d()).to_bits()), r.v(1)),
            "absMax" => (Value::D(mh::abs_max(r.v(0).d(), r.v(1).d()).to_bits()), r.v(2)),
            "absI" => (Value::I(mh::abs_i(r.v(0).i())), r.v(1)),
            "clampI" => (Value::I(mh::clamp_i(r.v(0).i(), r.v(1).i(), r.v(2).i())), r.v(3)),
            "floorDiv" => (Value::I(mh::floor_div(r.v(0).i(), r.v(1).i())), r.v(2)),
            "nextIntRange" => {
                let mut g = JavaRandom::new(r.v(0).l());
                (Value::I(mh::next_int(&mut g, r.v(1).i(), r.v(2).i())), r.v(3))
            }
            "nextDoubleRange" => {
                let mut g = JavaRandom::new(r.v(0).l());
                (Value::D(mh::next_double(&mut g, r.v(1).d(), r.v(2).d()).to_bits()), r.v(3))
            }
            other => panic!("line {}: unknown op {other}", r.line),
        };
        assert_eq!(got, want, "line {}: {} {:?}", r.line, r.op, r.tokens);
        checked += 1;
    }
    assert!(checked > 50_000, "suspiciously few checks: {checked}");
    println!("{checked} MathHelper results identical to the original");
}
