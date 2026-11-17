//! Sculpted cave stamps (WG-T3, `ExtraKind::Stamps`): volumes and tube paths from the stamp library, scattered on a lattice. Like the noise
//! fields this is a function of the block position alone: a chunk lists the placements near it (a pure hash of the lattice cell, see
//! `mc_worldgen_config::stamps`) and carves every block of the chunk whose signed distance to a stamp is negative. Two chunks agree on a stamp
//! that crosses their border, and the Studio's preview calls the same function.

use super::{Rule, Sink};
use crate::gen_config::ExtraCarver;
use mc_worldgen_config::stamps::{ScatterSet, Want};

/// The owner id of the placements of carver `idx` (kept apart from biome ids and graph nodes).
pub(super) fn owner(idx: usize) -> u64 {
    0x1_0000 + idx as u64
}

pub(super) fn carve(seed: u64, idx: usize, e: &ExtraCarver, sink: &mut Sink) {
    let Some(set) = ScatterSet::new(seed, owner(idx), 0, &e.stamps, Want::Cave) else { return };
    let (lo, hi) = (e.min_y.max(1), e.max_y.min(sink.col_h - 2));
    if lo > hi {
        return;
    }
    let (bx, bz) = (sink.base_x as f64, sink.base_z as f64);
    let list = set.cave_placements(e.min_y, e.max_y, [bx, bz, bx + 15.0, bz + 15.0]);
    let rule = Rule::of(e, idx);
    for cp in &list {
        if !cp.reaches(bx, bz, bx + 15.0, bz + 15.0, lo as f64, hi as f64) {
            continue;
        }
        let r0 = ((cp.y - cp.reach_y).floor() as i32).max(lo);
        let r1 = ((cp.y + cp.reach_y).ceil() as i32).min(hi);
        for x in 0..16 {
            let wx = bx + x as f64 + 0.5;
            if (wx - cp.p.x).abs() > cp.reach_xz {
                continue;
            }
            for z in 0..16 {
                let wz = bz + z as f64 + 0.5;
                if (wz - cp.p.z).abs() > cp.reach_xz {
                    continue;
                }
                for row in r0..=r1 {
                    if cp.sd(wx, row as f64 + 0.5, wz) < 0.0 {
                        sink.carve(&rule, x, z, row);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::biome::block;
    use crate::gen_config::{CarverConfig, ExtraKind, Graph, GraphNode, NodeKind};
    use mc_worldgen_config::stamps::{register, PathPoint, Shape, Stamp, StampRef, StampScatter};

    fn sphere_ref() -> StampRef {
        let n = 24usize;
        let m = (n - 1) as f64 / 2.0;
        let mut sd = vec![0i8; n * n * n];
        for y in 0..n {
            for z in 0..n {
                for x in 0..n {
                    let d = ((x as f64 - m).powi(2) + (y as f64 - m).powi(2) + (z as f64 - m).powi(2)).sqrt() - 7.0;
                    sd[(y * n + z) * n + x] = (d * 4.0).round().clamp(-127.0, 127.0) as i8;
                }
            }
        }
        let bytes = Stamp::new(Shape::Volume { n, cell: 1, unit: 4, sd }).encode();
        StampRef { name: "ball".into(), sha: register(&bytes).unwrap() }
    }

    fn tunnel_ref() -> StampRef {
        let pts = vec![PathPoint { x: -30.0, y: 0.0, z: 0.0, radius: 2.5 }, PathPoint { x: 0.0, y: 4.0, z: 6.0, radius: 3.0 }, PathPoint { x: 30.0, y: 0.0, z: -4.0, radius: 2.5 }];
        let bytes = Stamp::new(Shape::Path { points: pts }).encode();
        StampRef { name: "tunnel".into(), sha: register(&bytes).unwrap() }
    }

    fn carver(stamps: Vec<StampScatter>) -> ExtraCarver {
        ExtraCarver { stamps, ..ExtraCarver::new(ExtraKind::Stamps, false) }
    }

    fn entry(r: StampRef) -> StampScatter {
        StampScatter { spacing: 64, chance: 1.0, ..StampScatter::new(r) }
    }

    fn run(e: &ExtraCarver, chunk: (i32, i32)) -> Vec<u8> {
        let mut blocks = vec![block::STONE; 256 * 128];
        let k = CarverConfig { extra: vec![e.clone()], ..CarverConfig::default() };
        super::super::carve_extras(777, &k, chunk, &mut blocks, None, &|_, _| block::GRASS);
        blocks
    }

    fn carved(b: &[u8]) -> usize {
        b.iter().filter(|&&v| v == block::AIR).count()
    }

    #[test]
    fn a_stamps_carver_hollows_rooms_and_tunnels_and_is_pure() {
        for r in [sphere_ref(), tunnel_ref()] {
            let e = carver(vec![entry(r.clone())]);
            let total: usize = (0..4).flat_map(|x| (0..4).map(move |z| (x, z))).map(|c| carved(&run(&e, c))).sum();
            assert!(total > 300, "{}: carved {total}", r.name);
            assert_eq!(run(&e, (1, 2)), run(&e, (1, 2)));
            // rows outside min_y..max_y are left alone
            let b = run(&e, (1, 2));
            for col in 0..256 {
                for row in (0..e.min_y).chain(e.max_y + 1..128) {
                    assert_eq!(b[col * 128 + row as usize], block::STONE, "row {row}");
                }
            }
        }
        // an entry whose stamp is not in the library does nothing; so does an empty list
        let ghost = StampScatter::new(StampRef { name: "ghost".into(), sha: "0".repeat(64) });
        assert_eq!(carved(&run(&carver(vec![ghost]), (0, 0))), 0);
        assert_eq!(carved(&run(&carver(Vec::new()), (0, 0))), 0);
    }

    #[test]
    fn a_scatter_node_in_a_cave_graph_carves_inside_the_stamps_and_its_bounds_are_sound() {
        let mut node = GraphNode::new(1, NodeKind::Scatter);
        node.stamps = vec![entry(sphere_ref())];
        let mut out = GraphNode::new(2, NodeKind::OutAir);
        out.inputs.insert("field".into(), 1);
        let g = Graph::new(vec![node, out]);
        let e = ExtraCarver { graph: Some(g), ..ExtraCarver::new(ExtraKind::Recipe, false) };
        let mut any = 0;
        for chunk in [(0, 0), (1, 0), (-1, 3)] {
            let (a, b) = (graph_run(&e, chunk, true), graph_run(&e, chunk, false));
            assert_eq!(a, b, "skipping cells by their bounds must not change what is carved");
            any += carved(&a);
        }
        assert!(any > 100, "the scatter node carved {any}");
    }

    fn graph_run(e: &ExtraCarver, chunk: (i32, i32), skip: bool) -> Vec<u8> {
        use super::super::graph::{run_graph_grid, CaveGraph};
        use super::super::Sink;
        let mut blocks = vec![block::STONE; 256 * 128];
        let mut sink = Sink { blocks: &mut blocks, col_h: 128, base_x: chunk.0 * 16, base_z: chunk.1 * 16, biomes: None, surface_at: &|_, _| block::GRASS, carved: vec![Vec::new(); 1], tags: None, foreign: false, masks: Vec::new(), anchors: &[], hold: Vec::new() };
        let rule = Rule::of(e, 0);
        let prog = CaveGraph::new(e.graph.as_ref().unwrap(), None).unwrap();
        run_graph_grid(777, 0, e, &prog, &mut sink, &mut |s, x, z, row| s.carve(&rule, x, z, row), skip);
        blocks
    }
}
