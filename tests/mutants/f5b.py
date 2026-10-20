"""The F5 mutants that survived the first run (tests/mutants/f5.py), run again after the tests were added."""
MUTS = [
    ('crates/client/src/atlas_mip.rs', '        let s = if coverage > 0.0 && coverage < 1.0 {', '        let s = if coverage > 0.0 {'),
    ('crates/client/src/atlas_mip.rs', '    1f32.clamp(reach, lo)\n}', '    reach\n}'),
    ('crates/client/src/atlas_mip.rs', '    let texel = |x: isize, y: isize| (alphas[y.clamp(0, h as isize - 1) as usize * w + x.clamp(0, w as isize - 1) as usize] * s).round().min(255.0);', '    let texel = |x: isize, y: isize| (alphas[y.clamp(0, h as isize - 1) as usize * w + x.clamp(0, w as isize - 1) as usize] * s).round();'),
    ('crates/client/src/atlas_mip.rs', 'if self.sprites.iter().all(|s| s.x % m == 0 && s.y % m == 0 && s.width % m == 0 && s.height % m == 0) {', 'if self.sprites.iter().all(|s| s.x % m == 0 && s.width % m == 0 && s.height % m == 0) {'),
    ('crates/client/src/render_world.rs', '        let levels = atlas.mip_level_cap(self.sink.mip_levels());', '        let levels = 0 * atlas.mip_level_cap(self.sink.mip_levels());'),
    ('crates/client/src/render_world.rs', "            if self.mip_levels > 0 {\n                // (the sprite's base and every level, the chain made again from the new frame)", "            if self.mip_levels > 1 {\n                // (the sprite's base and every level, the chain made again from the new frame)"),
    ('crates/render-vk/src/terrain/renderer.rs', '        .mag_filter(vk::Filter::NEAREST)\n        .min_filter(vk::Filter::LINEAR)', '        .mag_filter(vk::Filter::LINEAR)\n        .min_filter(vk::Filter::LINEAR)'),
    ('crates/render-vk/src/terrain/renderer.rs', '        .anisotropy_enable(anisotropy > 1.0)', '        .anisotropy_enable(false)'),
    ('crates/render-vk/src/terrain/renderer.rs', '    (requested as f32).clamp(1.0, device_limit.max(1.0))', '    (requested as f32).max(1.0)'),
    ('crates/render-vk/src/terrain/renderer.rs', '            if a.extent == (width, height) && a.mips == count {', '            if a.extent == (width, height) {'),
    ('crates/render-vk/src/terrain/renderer.rs', '        let whole = if level == 0 { a.full.as_mut() } else { a.full_mips[level as usize - 1].as_mut() };', '        let whole = if level == 0 { a.full.as_mut() } else { None };'),
]
