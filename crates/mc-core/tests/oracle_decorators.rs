//! The generated biome decorator table (decorator_table.rs) against decorators.golden (DecoratorProbe): every
//! biome's class and FeatureDecorator settings.

use mc_core::decorator_table::DECORATORS;
use mc_golden::load;

#[test]
fn decorators_match_oracle() {
    let records = load("decorators.golden");
    assert_eq!(records.len(), DECORATORS.len());
    for (r, d) in records.iter().zip(DECORATORS.iter()) {
        let class: String = match &r.tokens[1] {
            mc_golden::Token::Units(u) => String::from_utf16(u).unwrap(),
            other => panic!("{other:?}"),
        };
        assert_eq!(r.v(0).i(), d.biome);
        assert_eq!(class, format!("{:?}Biome", d.kind), "biome {}", d.biome);
        let want: Vec<i32> = (2..14).map(|k| r.v(k).i()).collect();
        let got = vec![
            d.lily_pad_attempts, d.tree_attempts, d.flower_attempts, d.grass_attempts, d.dead_bush_attempts,
            d.mushroom_attempts, d.sugarcane_attempts, d.cactus_attempts, d.gravel_patch_attempts,
            d.sand_patch_attempts, d.clay_patch_attempts, d.huge_mushroom_attempts,
        ];
        assert_eq!(got, want, "biome {}", d.biome);
        assert_eq!(d.place_lakes, r.v(14).z(), "biome {}", d.biome);
    }
    eprintln!("decorators: {} biomes identical", DECORATORS.len());
}
