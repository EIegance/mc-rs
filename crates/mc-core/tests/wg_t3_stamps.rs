//! WG-T3: sculpted stamps scattered over a custom biome's ground. A biome without stamps is untouched, the stamps raise the ground, and the result
//! is a pure function of the position (the same chunks in any generation order); a graph `scatter` node adds the same heights.

use mc_core::overworld::{OverworldGenerator, RawChunk};
use mc_worldgen_config::stamps::{self, Shape, Stamp, StampRef, StampScatter};
use mc_worldgen_config::{BandBiome, BiomeColors, BiomeKind, BiomePlacement, Climate, GenConfig, Graph, GraphNode, NodeKind};
use std::sync::Arc;

const SEED: i64 = 20261031;
const ID: i32 = 41;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

fn cone() -> StampRef {
    let side = 32usize;
    let m = (side - 1) as f64 / 2.0;
    let mut samples = vec![0i16; side * side];
    for z in 0..side {
        for x in 0..side {
            let d = (((x as f64 - m).powi(2) + (z as f64 - m).powi(2)).sqrt() / m).min(1.0);
            samples[z * side + x] = (((1.0 - d) * (1.0 - d)) * 400.0) as i16;
        }
    }
    let bytes = Stamp::new(Shape::Height { w: side, h: side, cell: 4, unit: 8, samples }).encode();
    StampRef { name: "cone".into(), sha: stamps::register(&bytes).unwrap() }
}

fn scatter() -> StampScatter {
    StampScatter { spacing: 64, chance: 1.0, ..StampScatter::new(cone()) }
}

fn biome(stamps: Vec<StampScatter>, graph: Option<Graph>) -> BandBiome {
    let mut b = BandBiome::frozen_peaks();
    b.name = "hills_t3".into();
    b.id = ID;
    b.title = "hills t3".into();
    b.kind = BiomeKind::ExtremeHills;
    b.temperature = 0.4;
    b.rainfall = 0.5;
    b.snowy = false;
    b.rainy = true;
    b.top_block = 2;
    b.filler_block = 3;
    b.colors = BiomeColors::new(0x66AA66, 0x449944, 0x3F76E4, 0x78A7FF);
    b.decorator.biome = ID;
    b.decorator.kind = BiomeKind::ExtremeHills;
    b.base_height = Some(0.2);
    b.height_variation = Some(0.2);
    b.stamps = stamps;
    b.graph = graph;
    b
}

fn config(b: BandBiome) -> GenConfig {
    let mut c = GenConfig::default();
    c.terrain.max_height = 256;
    c.band_biomes.push(b);
    c.layers.placements.push(BiomePlacement { biome: ID, climate: Climate::Any, weight: 8.0 });
    let issues = mc_worldgen_config::validate(&c);
    assert!(issues.is_empty(), "{issues:?}");
    c
}

fn blocks(cfg: &GenConfig, from: (i32, i32), side: i32, reverse: bool) -> Vec<Vec<u8>> {
    let cfg = cfg.clone();
    big(move || {
        let mut g = OverworldGenerator::with_config(SEED, Arc::new(cfg));
        g.set_top(256);
        let mut coords: Vec<(i32, i32)> = (from.0..from.0 + side).flat_map(|x| (from.1..from.1 + side).map(move |z| (x, z))).collect();
        if reverse {
            coords.reverse();
        }
        let mut out: Vec<(i32, i32, RawChunk)> = coords.into_iter().map(|(x, z)| (x, z, g.generate(x, z))).collect();
        out.sort_by_key(|(x, z, _)| (*x, *z));
        out.into_iter().map(|(_, _, c)| c.blocks.to_vec()).collect()
    })
}

fn area(side: i32) -> (i32, i32) {
    big(move || {
        let cfg = config(biome(Vec::new(), None));
        let mut src = mc_core::biome_source::BiomeSource::with_gen_config(SEED, &cfg);
        let (w, x0, z0) = (600, -300, -300);
        let ids = src.get_noise_biomes(x0, z0, w, w);
        let n = 4 * (side + 2);
        for cz in (0..w - n).step_by(4) {
            for cx in (0..w - n).step_by(4) {
                let mut hit = 0;
                for j in (0..n).step_by(2) {
                    for i in (0..n).step_by(2) {
                        hit += i32::from(ids[((cz + j) * w + cx + i) as usize] == ID);
                    }
                }
                if hit * 100 >= (n / 2) * (n / 2) * 90 {
                    return ((x0 + cx) / 4 + 1, (z0 + cz) / 4 + 1);
                }
            }
        }
        panic!("no area of the custom biome found")
    })
}

fn solid(chunks: &[Vec<u8>]) -> usize {
    chunks.iter().map(|c| c.iter().filter(|&&b| b != 0).count()).sum()
}

#[test]
fn stamps_raise_the_ground_in_any_generation_order() {
    let at = area(3);
    let plain = config(biome(Vec::new(), None));
    let stamped = config(biome(vec![scatter()], None));
    let a = blocks(&plain, at, 3, false);
    let b = blocks(&stamped, at, 3, false);
    assert_ne!(a, b, "the stamps changed the ground");
    assert!(solid(&b) > solid(&a), "cones raise the ground: {} vs {}", solid(&b), solid(&a));
    // pure: another order, the same bytes
    assert_eq!(b, blocks(&stamped, at, 3, true));
    // a biome without stamps generates as it did
    assert_eq!(a, blocks(&config(biome(Vec::new(), None)), at, 3, true));
}

#[test]
fn a_graph_scatter_node_adds_the_stamp_heights() {
    let at = area(3);
    // height (blocks, offset) = biome height + stamps: the node adds the heights to a zero offset
    let mut scatter_node = GraphNode::new(2, NodeKind::Scatter);
    scatter_node.stamps = vec![scatter()];
    let mut out = GraphNode::new(3, NodeKind::OutGround);
    out.inputs.insert("height".into(), 2);
    out.p.insert("mode".into(), 0.0);
    let g = Graph::new(vec![scatter_node, out]);
    let graphed = config(biome(Vec::new(), Some(g)));
    let plain = config(biome(Vec::new(), None));
    let a = blocks(&plain, at, 3, false);
    let b = blocks(&graphed, at, 3, false);
    assert!(solid(&b) > solid(&a), "the scatter node raised the ground: {} vs {}", solid(&b), solid(&a));
    assert_eq!(b, blocks(&graphed, at, 3, true));
}
