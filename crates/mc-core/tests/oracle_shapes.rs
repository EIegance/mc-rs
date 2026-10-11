//! Block shapes against the original, directly (worldshapes.golden, ShapeProbe): the recorded set-ups (stairs alone and
//! beside every other stair, cake, walls, slabs, fences, panes, snow layers, torches) are replayed on the Rust world,
//! then every recorded ray (`World.rayTrace`: block, face, hit point), every collision box query
//! (`World.getBlockCollisions`) and the bounds vanilla leaves on the shared block object (`getCollisionShape` of the
//! origin block, after the rays and after the boxes) are compared bit for bit.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::Aabb;
use mc_core::server;
use mc_golden::load;

#[test]
fn block_shapes_match_oracle() {
    let records = load("worldshapes.golden");
    let started = server::start_with(42, WorldGeneratorType::Default, true);
    let mut world = started.world;
    let (mut cfg, mut origin) = (-1, (0, 0, 0, 0));
    let (mut rays, mut hits, mut boxes, mut lefts) = (0, 0, 0, 0);
    for r in &records {
        match r.op.as_str() {
            "shapeplat" => {
                for x in r.v(0).i()..=r.v(2).i() {
                    for z in r.v(1).i()..=r.v(3).i() {
                        world.set_block_with_metadata(x, 199, z, 1, 0, 3);
                    }
                }
            }
            "shapecfg" => {
                cfg = r.v(0).i();
                let n = r.v(1).i() as usize;
                for k in 0..n {
                    let (x, y, z, id, m) = (r.v(2 + 5 * k).i(), r.v(3 + 5 * k).i(), r.v(4 + 5 * k).i(), r.v(5 + 5 * k).i(), r.v(6 + 5 * k).i());
                    if k == 0 {
                        origin = (x, y, z, id);
                    }
                    world.set_block_with_metadata(x, y, z, id, m, 3);
                }
            }
            "shaperay" => {
                let from = (r.v(0).d(), r.v(1).d(), r.v(2).d());
                let to = (r.v(3).d(), r.v(4).d(), r.v(5).d());
                let got = world.ray_trace(from, to);
                let ctx = format!("config {cfg} line {}: ray {from:?} -> {to:?}", r.line);
                rays += 1;
                if r.tokens.len() == 7 {
                    assert!(got.is_none(), "{ctx}: vanilla misses, port hits {got:?}");
                } else {
                    hits += 1;
                    let h = got.unwrap_or_else(|| panic!("{ctx}: vanilla hits, port misses"));
                    let want = ((r.v(7).i(), r.v(8).i(), r.v(9).i()), r.v(10).i(), (r.v(11).d(), r.v(12).d(), r.v(13).d()));
                    let ours = ((h.x, h.y, h.z), h.face, h.point);
                    assert!(
                        want.0 == ours.0 && want.1 == ours.1 && want.2 .0.to_bits() == ours.2 .0.to_bits() && want.2 .1.to_bits() == ours.2 .1.to_bits() && want.2 .2.to_bits() == ours.2 .2.to_bits(),
                        "{ctx}: vanilla {want:?}, port {ours:?}"
                    );
                }
            }
            "shapeleft" => {
                lefts += 1;
                let got = world.collision_shape(origin.3, origin.0, origin.1, origin.2);
                let ctx = format!("config {cfg} line {}: leftover bounds of block {}", r.line, origin.3);
                if r.tokens.len() == 1 {
                    assert!(got.is_none(), "{ctx}: vanilla null, port {got:?}");
                } else {
                    let w = [r.v(0).d(), r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).d()];
                    let g = got.unwrap_or_else(|| panic!("{ctx}: vanilla {w:?}, port null"));
                    let o = [g.min_x, g.min_y, g.min_z, g.max_x, g.max_y, g.max_z];
                    assert!(w.iter().zip(o.iter()).all(|(a, b)| a.to_bits() == b.to_bits()), "{ctx}: vanilla {w:?}, port {o:?}");
                }
            }
            "shapebox" => {
                boxes += 1;
                let b = Aabb::new(r.v(0).d(), r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).d());
                let got = world.get_block_collisions(&b);
                let n = r.v(6).i() as usize;
                let ctx = format!("config {cfg} line {}: boxes meeting {b:?}", r.line);
                let want: Vec<[f64; 6]> = (0..n).map(|k| std::array::from_fn(|j| r.v(7 + 6 * k + j).d())).collect();
                let ours: Vec<[f64; 6]> = got.iter().map(|c| [c.min_x, c.min_y, c.min_z, c.max_x, c.max_y, c.max_z]).collect();
                assert!(
                    want.len() == ours.len() && want.iter().zip(ours.iter()).all(|(a, b)| a.iter().zip(b.iter()).all(|(x, y)| x.to_bits() == y.to_bits())),
                    "{ctx}: vanilla {want:?}, port {ours:?}"
                );
            }
            other => panic!("unknown record {other}"),
        }
    }
    eprintln!("shapes: {} set-ups, {rays} rays ({hits} hits), {boxes} collision queries, {lefts} leftover-bounds checks identical", cfg + 1);
    assert!(hits > 1000 && boxes > 1000);
}
