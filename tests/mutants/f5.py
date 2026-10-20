"""Mutants of the F5 slice (mipmapped atlas and anisotropic filtering), picked by hand from the production lines (mutgen.py HEAD gave mostly test lines).
Run: remote.py mutate tests/mutants/f5.py --testpar "-p client -p render-vk -p launcher --no-doc -k atlas_mip -k mip_options -k gfx_ -k mipmap -k terrain_mip -k pass::" -n 1 --vm oracle
(the render-vk tests need lavapipe, which the VMs have). Survivors are explained in docs/decisions/pending/f5-mipmaps.md."""
MUTS = [
    # the base level of the first sprite pixel is premultiplied by alpha: the weighting of colours by alpha
    ('crates/client/src/atlas_mip.rs', '        Texel { pr: r * a, pg: g * a, pb: b * a, a, r, g, b }', '        Texel { pr: r, pg: g, pb: b, a, r, g, b }'),
    # a footprint with nothing opaque keeps the plain mean colour
    ('crates/client/src/atlas_mip.rs', '        if self.a > 0.0 { [self.pr / self.a, self.pg / self.a, self.pb / self.a] } else { [self.r, self.g, self.b] }', '        if self.a > 0.0 { [self.pr / self.a, self.pg / self.a, self.pb / self.a] } else { [0.0, 0.0, 0.0] }'),
    # the box filter's divisor
    ('crates/client/src/atlas_mip.rs', '        Texel { pr: m.pr / 4.0, pg: m.pg / 4.0, pb: m.pb / 4.0, a: m.a / 4.0, r: m.r / 4.0, g: m.g / 4.0, b: m.b / 4.0 }', '        Texel { pr: m.pr / 4.0, pg: m.pg / 4.0, pb: m.pb / 4.0, a: m.a / 3.0, r: m.r / 4.0, g: m.g / 4.0, b: m.b / 4.0 }'),
    # the alpha test threshold the coverage is judged by
    ('crates/client/src/atlas_mip.rs', 'const ALPHA_TEST: f32 = 25.5;', 'const ALPHA_TEST: f32 = 127.5;'),
    ('crates/client/src/atlas_mip.rs', 'pub const ALPHA_PASS_MIN: u32 = 26;', 'pub const ALPHA_PASS_MIN: u32 = 128;'),
    # the coverage target of a level comes from the full-size sprite
    ('crates/client/src/atlas_mip.rs', '        let s = if coverage > 0.0 && coverage < 1.0 { coverage_scale(&alphas, nw, nh, coverage) } else { 1.0 };', '        let s = 1.0;'),
    # water and ice (coverage 1) are left alone
    ('crates/client/src/atlas_mip.rs', '        let s = if coverage > 0.0 && coverage < 1.0 {', '        let s = if coverage > 0.0 {'),
    # the search for the smallest factor that reaches the target
    ('crates/client/src/atlas_mip.rs', '        if cov(mid) >= target { hi = mid } else { lo = mid }', '        if cov(mid) > target { hi = mid } else { lo = mid }'),
    # the jump rule: take the factor below the jump only when it is much nearer
    ('crates/client/src/atlas_mip.rs', '        return if cov(lo) > 0.0 && below * 2.0 < above { lo } else { reach };', '        return reach;'),
    ('crates/client/src/atlas_mip.rs', '        return if cov(lo) > 0.0 && below * 2.0 < above { lo } else { reach };', '        return if below * 2.0 < above { lo } else { reach };'),
    # the plateau: the factor nearest to 1
    ('crates/client/src/atlas_mip.rs', '    1f32.clamp(reach, lo)\n}', '    reach\n}'),
    # bilinear sampling of the field: the clamp to the tile's edge texels
    ('crates/client/src/atlas_mip.rs', '    let texel = |x: isize, y: isize| (alphas[y.clamp(0, h as isize - 1) as usize * w + x.clamp(0, w as isize - 1) as usize] * s).round().min(255.0);', '    let texel = |x: isize, y: isize| (alphas[y.clamp(0, h as isize - 1) as usize * w + x.clamp(0, w as isize - 1) as usize] * s).round();'),
    # holes get their colour from the neighbours
    ('crates/client/src/atlas_mip.rs', '                        if (dx, dy) == (0, 0) || nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {', '                        if (dx, dy) == (0, 0) || nx < 0 || ny < 0 || nx > w as i32 || ny >= h as i32 {'),
    # every level's place in the atlas: x >> level
    ('crates/client/src/atlas_mip.rs', '                blit(&mut out[i], (w >> k).max(1), s.x as usize >> k, s.y as usize >> k, (sw >> k).max(1), (sh >> k).max(1), &rgba_of(mip));', '                blit(&mut out[i], (w >> k).max(1), s.x as usize, s.y as usize, (sw >> k).max(1), (sh >> k).max(1), &rgba_of(mip));'),
    # the level cap: sprites on the 2^k grid
    ('crates/client/src/atlas_mip.rs', 'if self.sprites.iter().all(|s| s.x % m == 0 && s.y % m == 0 && s.width % m == 0 && s.height % m == 0) {', 'if self.sprites.iter().all(|s| s.x % m == 0 && s.width % m == 0 && s.height % m == 0) {'),
    # the tile grid: every sprite of the smallest size on a multiple of it
    ('crates/client/src/atlas_mip.rs', 'if t <= 0 || !self.sprites.iter().all(|s| s.width == s.height && (s.width > t || (s.x % t == 0 && s.y % t == 0))) {', 'if t <= 0 || !self.sprites.iter().all(|s| s.width == s.height) {'),
    # the sprites bigger than the tile are the shader's exceptions
    ('crates/client/src/atlas_mip.rs', '        let big: Vec<[u32; 3]> = self.sprites.iter().filter(|s| s.width > t).map(|s| [s.x as u32, s.y as u32, s.width as u32]).collect();', '        let big: Vec<[u32; 3]> = self.sprites.iter().filter(|s| s.width > t).map(|s| [s.y as u32, s.x as u32, s.width as u32]).collect();'),
    # the update of an animated sprite: the base level and the levels
    ('crates/client/src/atlas_mip.rs', '                x: sprite.x as u32 >> k,', '                x: sprite.x as u32,'),
    # option parsing
    ('crates/client/src/mip_options.rs', '        n => n.parse::<u8>().ok().filter(|n| *n <= MAX_LEVELS),', '        n => n.parse::<u8>().ok().filter(|n| *n < MAX_LEVELS),'),
    ('crates/client/src/mip_options.rs', '        if self.on() { self.anisotropic } else { 0 }', '        self.anisotropic'),
    ('crates/client/src/mip_options.rs', '    v.parse::<u8>().ok().filter(|n| *n != 0 && ANISOTROPY_VALUES.contains(n))', '    v.parse::<u8>().ok().filter(|n| ANISOTROPY_VALUES.contains(n))'),
    # the options reach the file and the restart list
    ('crates/client/src/gfx_options.rs', '    note(start.mip.anisotropic != now.mip.anisotropic, "anisotropic");', '    note(false, "anisotropic");'),
    ('crates/client/src/gfx_options.rs', '    v.push(("anisotropic".into(), crate::mip_options::anisotropic_text(o.mip.anisotropic)));', '    v.push(("anisotropic".into(), crate::mip_options::anisotropic_text(o.mip.levels)));'),
    # the world renderer hands the mip chain over, and animated sprites update every level
    ('crates/client/src/render_world.rs', '        let levels = atlas.mip_level_cap(self.sink.mip_levels());', '        let levels = 0 * atlas.mip_level_cap(self.sink.mip_levels());'),
    ('crates/client/src/render_world.rs', '            if self.mip_levels > 0 {\n                // (the sprite\'s base and every level, the chain made again from the new frame)', '            if self.mip_levels > 1 {\n                // (the sprite\'s base and every level, the chain made again from the new frame)'),
    # the Vulkan side: the sampler
    ('crates/render-vk/src/terrain/renderer.rs', '        .min_filter(vk::Filter::LINEAR)\n        .mipmap_mode(vk::SamplerMipmapMode::LINEAR)', '        .min_filter(vk::Filter::NEAREST)\n        .mipmap_mode(vk::SamplerMipmapMode::LINEAR)'),
    ('crates/render-vk/src/terrain/renderer.rs', '        .mag_filter(vk::Filter::NEAREST)\n        .min_filter(vk::Filter::LINEAR)', '        .mag_filter(vk::Filter::LINEAR)\n        .min_filter(vk::Filter::LINEAR)'),
    ('crates/render-vk/src/terrain/renderer.rs', '        .max_lod(vk::LOD_CLAMP_NONE)\n}', '        .max_lod(0.0)\n}'),
    ('crates/render-vk/src/terrain/renderer.rs', '        .anisotropy_enable(anisotropy > 1.0)', '        .anisotropy_enable(false)'),
    ('crates/render-vk/src/terrain/renderer.rs', '    (requested as f32).clamp(1.0, device_limit.max(1.0))', '    (requested as f32).max(1.0)'),
    # the upload: levels, regions, barriers
    ('crates/render-vk/src/terrain/renderer.rs', '                            .image_subresource(layers(r.level))', '                            .image_subresource(layers(0))'),
    ('crates/render-vk/src/terrain/renderer.rs', '                    image_copies.push((a.target.image, regs, a.ready, a.mips + 1));', '                    image_copies.push((a.target.image, regs, a.ready, 1));'),
    ('crates/render-vk/src/terrain/renderer.rs', '            let (mip_tiles, mip_levels) = self.atlas.as_ref().filter(|a| a.mips > 0).map_or((&no_tiles, 0), |a| (&a.tiles, a.mips + 1));', '            let (mip_tiles, mip_levels) = self.atlas.as_ref().filter(|a| a.mips > 0).map_or((&no_tiles, 0), |a| (&a.tiles, a.mips));'),
    ('crates/render-vk/src/terrain/renderer.rs', '            if a.extent == (width, height) && a.mips == count {', '            if a.extent == (width, height) {'),
    ('crates/render-vk/src/terrain/renderer.rs', '        let whole = if level == 0 { a.full.as_mut() } else { a.full_mips[level as usize - 1].as_mut() };', '        let whole = if level == 0 { a.full.as_mut() } else { None };'),
    # the shader's lanes
    ('crates/render-vk/src/terrain/pass.rs', '    block[UNIFORM_OFF_MIP + 4..UNIFORM_OFF_MIP + 8].copy_from_slice(&(levels as f32).to_le_bytes());', '    block[UNIFORM_OFF_MIP + 4..UNIFORM_OFF_MIP + 8].copy_from_slice(&((levels + 1) as f32).to_le_bytes());'),
    # the shader: the clamp margin and the exceptions
    ('crates/render-vk/shaders/terrain.wgsl', '        let m = 0.5 * exp2(l);', '        let m = 0.25 * exp2(l);'),
    ('crates/render-vk/shaders/terrain.wgsl', '        let l = clamp(ceil(log2(max(rho, 1.0))), 0.0, levels - 1.0);', '        let l = clamp(floor(log2(max(rho, 1.0))), 0.0, levels - 1.0);'),
    ('crates/render-vk/shaders/terrain.wgsl', '        at = clamp(px, origin + vec2<f32>(m), origin + vec2<f32>(edge - m)) / size;', '        at = clamp(px, origin + vec2<f32>(m), origin + vec2<f32>(tile - m)) / size;'),
    ('crates/render-vk/shaders/terrain.wgsl', '    return textureSampleGrad(atlas, atlas_sampler, at, gx, gy);', '    return textureSampleGrad(atlas, atlas_sampler, at, vec2<f32>(0.0), vec2<f32>(0.0));'),
    # the launcher
    ('crates/launcher/src/game.rs', '        vec![("mipmap_levels", levels.to_string()), ("anisotropic", aniso.to_string())]', '        vec![("mipmap_levels", aniso.to_string()), ("anisotropic", levels.to_string())]'),
    ('crates/launcher/src/game.rs', '            g.mip.anisotropic = a.0.to_string();', '            g.mip.levels = a.0.to_string();'),
    # the in-game rows
    ('crates/client/src/gfx_rows.rs', '    row("mipmap_levels", "Mipmaps", Control::Choice(MIPMAP_LEVELS), true, true,', '    row("mipmap_levels", "Mipmaps", Control::Choice(MIPMAP_LEVELS), false, true,'),
]
