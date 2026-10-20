//! Differential test (COV3e; oracle/golden/structtemple.golden, `oracle.StructtempleProbe`, no world): the three scattered temple pieces
//! (desert pyramid, jungle temple, witch hut) made from a seeded Random write the same NBT as `StructurePiece.toNbt` (what a saved
//! structure start keeps), with every combination of their "placed" flags and a height read back, and leave the Random in the same
//! state. The other structure suites hold no desert pyramid.

use mc_core::nbt;
use mc_core::structure::temple::{Kind, TemplePiece};
use mc_golden::{load, Token};
use mc_jvm::{JString, JavaRandom};

#[test]
fn temple_pieces_match_oracle() {
    let recs = load("structtemple.golden");
    let mut n = [0usize; 3];
    for r in recs.iter().filter(|r| r.op == "tpiece") {
        let Token::Word(word) = &r.tokens[0] else { panic!("line {}: no kind", r.line) };
        let (kind, idx) = match word.as_str() {
            "Desert" => (Kind::DesertPyramid, 0),
            "Jungle" => (Kind::JungleTemple, 1),
            "Witch" => (Kind::WitchHut, 2),
            other => panic!("line {}: kind {other}", r.line),
        };
        let (seed, x, z, flags, hpos) = (r.v(1).l(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i());
        let random = JavaRandom::new(seed);
        let mut p = TemplePiece::new(kind, &random, x, z);
        for b in 0..4 {
            p.placed[b] = flags >> b & 1 != 0;
        }
        p.h_pos = hpos;
        let have = nbt::write_ref(&JString::from(""), &p.to_nbt()).expect("encodes");
        assert!(have == r.bytes(6), "line {}: {word} piece seed {seed} at {x},{z} flags {flags} hpos {hpos}: the NBT differs\n ours:   {:?}\n golden: {:?}", r.line, p.to_nbt(), nbt::read(r.bytes(6)).map(|c| c.compound));
        assert_eq!(random.next_long(), r.v(7).l(), "line {}: the Random after the {word} piece", r.line);
        n[idx] += 1;
    }
    assert_eq!(n, [40, 40, 40]);
    eprintln!("structtemple: {} desert, {} jungle, {} witch pieces identical (NBT with flags and height, Random after)", n[0], n[1], n[2]);
}
