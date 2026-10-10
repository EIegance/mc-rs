//! Differential test: replay every call recorded from the JDK 8 `java.util.Random` (oracle/golden/random.golden).

use mc_golden::{load, Value};
use mc_jvm::JavaRandom;

#[test]
fn java_random_matches_oracle() {
    let records = load("random.golden");
    let mut rng: Option<JavaRandom> = None;
    let mut checked = 0usize;
    for r in &records {
        if r.op == "seed" {
            rng = Some(JavaRandom::new(r.v(0).l()));
            continue;
        }
        let g = rng.as_mut().expect("record before first seed");
        let (got, want): (Value, Value) = match r.op.as_str() {
            "nextInt" => (Value::I(g.next_int()), r.v(0)),
            "nextIntN" => (Value::I(g.next_int_bounded(r.v(0).i())), r.v(1)),
            "nextLong" => (Value::L(g.next_long()), r.v(0)),
            "nextFloat" => (Value::F(g.next_float().to_bits()), r.v(0)),
            "nextDouble" => (Value::D(g.next_double().to_bits()), r.v(0)),
            "nextBoolean" => (Value::Z(g.next_boolean()), r.v(0)),
            "nextGaussian" => (Value::D(g.next_gaussian().to_bits()), r.v(0)),
            "setSeed" => {
                g.set_seed(r.v(0).l());
                continue;
            }
            "nextBytes" => {
                let mut buf = vec![0u8; r.v(0).i() as usize];
                g.next_bytes(&mut buf);
                assert_eq!(buf, r.bytes(1), "line {}: nextBytes", r.line);
                checked += 1;
                continue;
            }
            other => panic!("line {}: unknown op {other}", r.line),
        };
        assert_eq!(got, want, "line {}: {}", r.line, r.op);
        checked += 1;
    }
    assert!(checked > 20_000, "suspiciously few checks: {checked}");
    println!("{checked} Random calls identical to JDK 8");
}
