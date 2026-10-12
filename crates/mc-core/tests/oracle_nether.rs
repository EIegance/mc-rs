//! Nether raw generation against the original (worldnether.golden, NetherProbe): `NetherChunkGenerator.getChunk` -
//! terrain, surfaces and nether caves - for 169 chunks around (0, 0) and 5 far ones, block for block.

use mc_core::nether::NetherGenerator;
use mc_golden::load;

#[test]
fn nether_raw_chunks_match_oracle() {
    let records = load("worldnether.golden");
    let mut gen = NetherGenerator::new(42);
    let mut n = 0;
    for r in records.iter().filter(|r| r.op == "netherraw") {
        let (cx, cz) = (r.v(0).i(), r.v(1).i());
        let want = r.bytes(2);
        let got = gen.generate(cx, cz);
        if let Some(i) = (0..32768).find(|&i| got[i] != want[i]) {
            panic!("chunk ({cx}, {cz}): first difference at x {} z {} y {}: vanilla {}, port {}", i >> 11, (i >> 7) & 15, i & 127, want[i], got[i]);
        }
        n += 1;
    }
    eprintln!("nether: {n} raw chunks identical");
    assert_eq!(n, 174);
}
