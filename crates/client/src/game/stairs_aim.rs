//! Aiming at a stair: `StairsBlock.rayTrace` tests the eight corner octants one by one and drops the two the stair does
//! not fill, so the ray goes through the empty step (the outline is still the base block's full cube, which is why vanilla
//! highlights what is behind). One implementation, the ported server world's (`mc_core::world::stairs_ray_shape`,
//! checked against the original by `oracle_shapes`).

use super::Hit;

/// The blocks of class `StairsBlock` (oak, cobblestone, brick, stone brick, nether brick, sandstone, spruce, birch, jungle,
/// quartz).
pub(super) fn is_stairs(id: i32) -> bool {
    matches!(id, 53 | 67 | 108 | 109 | 114 | 128 | 134 | 135 | 136 | 156)
}

/// The hit of the ray `o -> o + d * reach` on the stair at (x, y, z) with metadata `meta`, None when it goes through.
pub(super) fn stairs_aim(meta: i32, x: i32, y: i32, z: i32, o: (f64, f64, f64), d: (f64, f64, f64), reach: f64) -> Option<Hit> {
    let to = (o.0 + d.0 * reach, o.1 + d.1 * reach, o.2 + d.2 * reach);
    let h = mc_core::world::stairs_ray_shape(meta, x, y, z, o, to)?;
    Some(Hit {
        x,
        y,
        z,
        face: h.face as usize,
        fx: (h.point.0 - x as f64) as f32,
        fy: (h.point.1 - y as f64) as f32,
        fz: (h.point.2 - z as f64) as f32,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::biome_layer::WorldGeneratorType;
    use mc_core::server;

    /// The aim at a lone stair equals `World.rayTrace` of the ported world (which `oracle_shapes` compares with the
    /// original), for every metadata, from rays on a grid through the cell: hit or miss, face and point.
    #[test]
    fn stair_aim_matches_world_ray_trace() {
        let mut world = server::start_with(42, WorldGeneratorType::Default, true).world;
        let (cx, cy, cz) = (world.spawn_point.0, 200, world.spawn_point.2);
        let (mut hits, mut misses) = (0, 0);
        for id in [53, 67, 108, 109, 114, 128, 134, 135, 136, 156] {
            assert!(is_stairs(id));
            for meta in 0..8 {
                world.set_block_with_metadata(cx, cy, cz, id, meta, 3);
                for dir in 0..6 {
                    let rays = (0..7).flat_map(|a| (0..7).map(move |b| (a, b)));
                    for (a, b) in rays {
                        let (u, v) = (0.07 + 0.14 * a as f64, 0.07 + 0.14 * b as f64);
                        let (c, t) = (cx as f64, cz as f64);
                        let ycell = cy as f64;
                        // start 3 blocks away on the side `dir`, aim at the cell's point (u, v) of the facing plane, and a little askew
                        let (o, to) = match dir {
                            0 => ((c + u, ycell - 3.0, t + v), (c + u * 0.9, ycell + 1.0, t + v * 1.1)),
                            1 => ((c + u, ycell + 4.0, t + v), (c + u * 1.1, ycell, t + v * 0.9)),
                            2 => ((c + u, ycell + v, t - 3.0), (c + u * 0.9, ycell + v * 1.1, t + 1.0)),
                            3 => ((c + u, ycell + v, t + 4.0), (c + u * 1.1, ycell + v * 0.9, t)),
                            4 => ((c - 3.0, ycell + u, t + v), (c + 1.0, ycell + u * 1.1, t + v * 0.9)),
                            _ => ((c + 4.0, ycell + u, t + v), (c, ycell + u * 0.9, t + v * 1.1)),
                        };
                        let len = ((to.0 - o.0).powi(2) + (to.1 - o.1).powi(2) + (to.2 - o.2).powi(2)).sqrt();
                        let d = ((to.0 - o.0) / len, (to.1 - o.1) / len, (to.2 - o.2) / len);
                        let reach = 5.0;
                        let end = (o.0 + d.0 * reach, o.1 + d.1 * reach, o.2 + d.2 * reach);
                        let want = world.ray_trace(o, end);
                        let got = stairs_aim(meta, cx, cy, cz, o, d, reach);
                        let ctx = format!("stair {id} meta {meta} dir {dir} ray {o:?} -> {end:?}");
                        match (want, got) {
                            (None, None) => misses += 1,
                            (Some(w), Some(g)) => {
                                hits += 1;
                                assert_eq!((w.x, w.y, w.z, w.face as usize), (g.x, g.y, g.z, g.face), "{ctx}");
                                assert_eq!(((w.point.0 - cx as f64) as f32).to_bits(), g.fx.to_bits(), "{ctx}");
                                assert_eq!(((w.point.1 - cy as f64) as f32).to_bits(), g.fy.to_bits(), "{ctx}");
                                assert_eq!(((w.point.2 - cz as f64) as f32).to_bits(), g.fz.to_bits(), "{ctx}");
                            }
                            (w, g) => panic!("{ctx}: world {w:?}, aim {:?}", g.map(|g| (g.x, g.y, g.z, g.face))),
                        }
                    }
                }
            }
        }
        println!("stairs aim: {hits} hits, {misses} through, identical to World.rayTrace");
        assert_eq!(hits + misses, 10 * 8 * 6 * 49);
        assert!(hits > 1000 && misses > 1000);
    }

    /// The report (outer corner of two stairs): the missing quarter of a stair lets the ray through. Metadata 0 is a lower
    /// half block with the upper half on its east side (x 0.5..1), so a ray along z at x 0.25, height 0.75 misses it.
    #[test]
    fn missing_step_lets_the_ray_through() {
        let (x, y, z) = (0, 64, 0);
        // west to east at height 0.75 it hits the step's west face at x = 0.5
        let h = stairs_aim(0, x, y, z, (-2.0, 64.75, 0.5), (1.0, 0.0, 0.0), 5.0).expect("the step is hit");
        assert_eq!((h.face, h.fx), (4, 0.5));
        // from the east it hits the step's east face at x = 1
        let h = stairs_aim(0, x, y, z, (3.0, 64.75, 0.5), (-1.0, 0.0, 0.0), 5.0).expect("the back is hit");
        assert_eq!((h.face, h.fx), (5, 1.0));
        // from above at x 0.25 it falls to the lower half's top, y = 0.5
        let h = stairs_aim(0, x, y, z, (0.25, 67.0, 0.5), (0.0, -1.0, 0.0), 5.0).expect("the lower half is hit");
        assert_eq!((h.face, h.fy), (1, 0.5));
        // the missing quarter: a ray along z at x 0.25, height 0.75 goes through the whole cell
        assert!(stairs_aim(0, x, y, z, (0.25, 64.75, -2.0), (0.0, 0.0, 1.0), 5.0).is_none());
    }
}
