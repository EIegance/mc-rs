"""Mutants for the D221 block-item placements (placeall); hand-written."""
M = 'crates/mc-core/src/world/mining.rs'
W = 'crates/mc-core/src/world.rs'
MUTS = [
    (M, '            34 | 36 => false,', '            34 | 36 => true,'),
    (M, '            95 => true,', '            95 => false,'),
    (M, '            51 => self.has_solid_top(x, y - 1, z) || self.fire_has_flammable_neighbor(x, y, z),', '            51 => self.has_solid_top(x, y - 1, z) && self.fire_has_flammable_neighbor(x, y, z),'),
    (M, '                if y >= 255 {\n                    false\n                } else {\n                    let top', '                if y >= 254 {\n                    false\n                } else {\n                    let top'),
    (M, '                    self.has_solid_top(x, y - 1, z) && free && top_free', '                    self.has_solid_top(x, y - 1, z) && free'),
    (M, '            59 | 141 | 142 | 104 | 105 => free && below == 60,', '            59 | 141 | 142 | 104 | 105 => free,'),
    (M, '            115 => free && below == 88,', '            115 => free,'),
    (M, '            115 => free && below == 88,', '            115 => free && below == 87,'),
    (M, '            61 | 62 => {', '            61 => {'),
    (M, '            127 => {\n                self.set_block_metadata(x, y, z, quarter & 3, 2);', '            127 => {\n                self.set_block_metadata(x, y, z, (quarter + 1) & 3, 2);'),
    (M, '                let m = floor_d((yaw * 4.0f32 / 360.0f32) as f64 + 2.5) & 3;\n                self.set_block_metadata(x, y, z, m, 2);\n            }\n            // CommandBlock', '                let m = floor_d((yaw * 4.0f32 / 360.0f32) as f64 + 0.5) & 3;\n                self.set_block_metadata(x, y, z, m, 2);\n            }\n            // CommandBlock'),
    (M, '    26, 34, 36, 51, 55, 59, 62, 63, 64, 68, 71, 83, 90, 92, 93, 94, 95, 104, 105, 115, 117, 118, 119, 127, 137, 140, 141,', '    26, 34, 36, 51, 55, 59, 62, 63, 64, 68, 71, 83, 90, 92, 93, 94, 95, 104, 105, 115, 117, 118, 119, 127, 137, 140, 150,'),
]
