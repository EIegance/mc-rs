"""T8: VeinFeature::place mutants against main's feature.rs (the SP8 perf rewrite was dropped; its entries are kept
verbatim where the text still occurs on main, the rest are the same bounds and terms written against main's loops)."""
F = 'crates/mc-core/src/feature.rs'
MUTS = [
    # SP8 entries that still occur verbatim on main
    (F, '        let y0 = (y + random.next_int_bounded(3) - 2) as f64;\n        let y1 = (y + random.next_int_bounded(3) - 2) as f64;\n        for i in 0..=size {', '        let y0 = (y + random.next_int_bounded(4) - 2) as f64;\n        let y1 = (y + random.next_int_bounded(3) - 2) as f64;\n        for i in 0..=size {'),
    (F, '            let max_y = floor_d(cy + h / 2.0);\n            let max_z = floor_d(cz + w / 2.0);\n            // (the same double operations as `(bx + 0.5 - cx) / (w / 2.0)` and the sums `dx * dx + dy * dy + dz * dz`,', '            let max_y = floor_d(cy + h / 2.1);\n            let max_z = floor_d(cz + w / 2.0);\n            // (the same double operations as `(bx + 0.5 - cx) / (w / 2.0)` and the sums `dx * dx + dy * dy + dz * dz`,'),
    (F, '                    while by <= max_y {', '                    while by < max_y {'),
    (F, '                        if dxy < 1.0 {\n                            let mut bz = min_z;', '                        if dxy <= 1.0 {\n                            let mut bz = min_z;'),
    (F, '                                let dz = (bz as f64 + 0.5 - cz) / half_w;', '                                let dz = (bz as f64 + 0.6 - cz) / half_w;'),
    (F, '                                if dxy + dz * dz < 1.0 && world.get_block(bx, by, bz) == self.replaceable {\n                                    world.set_block_with_metadata(bx, by, bz, self.block, 0, 2);', '                                if dxy + dz * dz < 1.0 && world.get_block(bx, by, bz) == self.replaceable {\n                                    world.set_block_with_metadata(bx, by, bz, self.block, 1, 2);'),
    (F, '                        by += 1;', '                        by += 2;'),
    # the rest of VeinFeature::place, one term at a time
    (F, '        let angle = random.next_float() * PI_F;', '        let angle = random.next_float() * PI_F * 0.99f32;'),
    (F, '        let x1 = ((x + 8) as f32 - sin(angle) * size as f32 / 8.0f32) as f64;', '        let x1 = ((x + 8) as f32 + sin(angle) * size as f32 / 8.0f32) as f64;'),
    (F, '        let z0 = ((z + 8) as f32 + crate::math_helper::cos(angle) * size as f32 / 8.0f32) as f64;', '        let z0 = ((z + 8) as f32 + crate::math_helper::cos(angle) * size as f32 / 7.0f32) as f64;'),
    (F, '        let y1 = (y + random.next_int_bounded(3) - 2) as f64;', '        let y1 = (y + random.next_int_bounded(3) - 1) as f64;'),
    (F, '            let cx = x0 + (x1 - x0) * i as f64 / size as f64;', '            let cx = x0 + (x1 - x0) * i as f64 / (size as f64 + 1.0);'),
    (F, '            let cz = z0 + (z1 - z0) * i as f64 / size as f64;', '            let cz = z0 + (z0 - z1) * i as f64 / size as f64;'),
    (F, '            let r = random.next_double() * size as f64 / 16.0;', '            let r = random.next_double() * size as f64 / 15.0;'),
    (F, '            let s = sin(i as f32 * PI_F / size as f32) + 1.0f32;', '            let s = sin(i as f32 * PI_F / size as f32) + 0.5f32;'),
    (F, '            let w = s as f64 * r + 1.0;', '            let w = s as f64 * r + 1.5;'),
    (F, '            let h = s as f64 * r + 1.0;', '            let h = s as f64 * r + 1.5;'),
    (F, '            let min_x = floor_d(cx - w / 2.0);', '            let min_x = floor_d(cx - w / 2.5);'),
    (F, '            let min_y = floor_d(cy - h / 2.0);', '            let min_y = floor_d(cy - h / 1.9);'),
    (F, '            let max_x = floor_d(cx + w / 2.0);', '            let max_x = floor_d(cx + w / 2.5);'),
    (F, '            let max_z = floor_d(cz + w / 2.0);', '            let max_z = floor_d(cz + w / 2.5);'),
    (F, '            while bx <= max_x {', '            while bx < max_x {'),
    (F, '                let dx = (bx as f64 + 0.5 - cx) / half_w;', '                let dx = (bx as f64 + 0.4 - cx) / half_w;'),
    (F, '                if dx2 < 1.0 {', '                if dx2 <= 1.0 {'),
    (F, '                        let dy = (by as f64 + 0.5 - cy) / half_h;', '                        let dy = (by as f64 + 0.6 - cy) / half_h;'),
    (F, '                        let dxy = dx2 + dy * dy;', '                        let dxy = dx2 + dy;'),
    (F, '                            while bz <= max_z {', '                            while bz < max_z {'),
    (F, '                                if dxy + dz * dz < 1.0 && world.get_block(bx, by, bz) == self.replaceable {', '                                if dxy + dz * dz <= 1.0 && world.get_block(bx, by, bz) == self.replaceable {'),
    (F, '                                if dxy + dz * dz < 1.0 && world.get_block(bx, by, bz) == self.replaceable {', '                                if dxy + dz * dz < 1.0 && world.get_block(bx, by, bz) != self.replaceable {'),
    (F, '                                bz += 1;', '                                bz += 2;'),
    (F, '                bx += 1;\n            }\n        }\n        true', '                bx += 2;\n            }\n        }\n        true'),
    (F, '        for i in 0..=size {', '        for i in 0..size {'),
]
