//! Differential test: StrictMath.log vs. the JVM (oracle/golden/strictlog.golden), raw bits including NaNs.

use mc_golden::load;
use mc_jvm::strict_math;

#[test]
fn strict_log_matches_oracle() {
    let records = load("strictlog.golden");
    for r in &records {
        let x = r.v(0).d();
        let got = strict_math::log(x).to_bits();
        assert_eq!(got, r.v(1).d_bits(), "line {}: log({:016x}) got {got:016x}", r.line, x.to_bits());
    }
    assert!(records.len() > 100_000);
    println!("{} StrictMath.log results identical", records.len());
}
