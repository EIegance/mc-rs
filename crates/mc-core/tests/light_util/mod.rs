//! Shared by the lighting tests (D211): which cells of a world are darker than `findLight` says.

/// A cell: x, y, z, its sky light, what `findLight` gives.
pub type Cell = (i32, i32, i32, i32, i32);

/// The cells whose sky light is below what `findLight` would give (the shadows no update has filled in), counted in
/// the chunks of the 15 x 15 area round the camera, with the cells themselves (the first 200 000).
pub fn under_lit(w: &mut mc_core::world::World, cx: i32, cz: i32) -> (usize, Vec<Cell>) {
    use mc_core::block;
    use mc_core::world::LightType;
    let (mut n, mut out) = (0usize, Vec::new());
    for ccx in cx - 7..=cx + 7 {
        for ccz in cz - 7..=cz + 7 {
            for ly in 1..255 {
                for lz in 0..16 {
                    for lx in 0..16 {
                        let (x, y, z) = (ccx * 16 + lx, ly, ccz * 16 + lz);
                        let id = w.get_block(x, y, z);
                        let op = block::opacity(id);
                        if op >= 15 {
                            continue;
                        }
                        let h = w.get_height(x, z);
                        let expect = if y >= h {
                            15
                        } else {
                            let op = op.max(1);
                            let mut best = 0;
                            for (dx, dy, dz) in [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)] {
                                best = best.max(w.get_light(LightType::Sky, x + dx, y + dy, z + dz) - op);
                            }
                            best
                        };
                        let have = w.get_light(LightType::Sky, x, y, z);
                        if have < expect {
                            n += 1;
                            if out.len() < 200000 {
                                out.push((x, y, z, have, expect));
                            }
                        }
                    }
                }
            }
        }
    }
    (n, out)
}
