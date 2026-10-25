"""Mutants of the F2 slice (MSAA with alpha-to-coverage and FXAA), picked by hand from the production lines (mutgen.py HEAD gave mostly test lines).
Run: remote.py mutate tests/mutants/f2.py --testpar "-p client -p render-vk -p launcher --features client/vulkan --no-doc -k render-vk/aa:: -k post:: -k aa_options -k gfx_options -k gfx_rows -k launcher/mc-launcher::game::tests::the_antialiasing -k pass::" -n 1 --vm oracle
(the render-vk tests need lavapipe, which the VMs have). Survivors are explained in docs/decisions/pending/f2-aa.md."""
MUTS = [
    # the sample count: the largest supported count at most the request
    ('crates/render-vk/src/post/mod.rs', 'find(|&&n| n <= requested && has(n))', 'find(|&&n| n < requested && has(n))'),
    # ... else the smallest supported above it
    ('crates/render-vk/src/post/mod.rs', 'find(|&n| n > requested && has(n)).unwrap_or(1)', 'find(|&n| n > requested && has(n)).unwrap_or(2)'),
    # a device with no multisampling gets no MSAA
    ('crates/render-vk/src/post/mod.rs', '            0 | 1 => AaMode::Off,', '            0 => AaMode::Off,'),
    # the sample count of a draw is the world's only
    ('crates/render-vk/src/emu/rec.rs', 'if self.phase == Phase::World && self.ctx.aa.kind == AaKind::Msaa { self.ctx.aa.samples } else { 1 }', 'if self.phase != Phase::World && self.ctx.aa.kind == AaKind::Msaa { self.ctx.aa.samples } else { 1 }'),
    ('crates/render-vk/src/emu/rec.rs', 'if self.phase == Phase::World && self.ctx.aa.kind == AaKind::Msaa { self.ctx.aa.samples } else { 1 }', 'if self.ctx.aa.kind == AaKind::Msaa { self.ctx.aa.samples } else { 1 }'),
    # the first scope of a world clears, the later ones keep
    ('crates/render-vk/src/emu/rec.rs', '        let load = if world { load && self.world_started } else { load };', '        let load = load;'),
    ('crates/render-vk/src/emu/rec.rs', '        let load = if world { load && self.world_started } else { load };', '        let load = if world { false } else { load };'),
    # an FXAA world is drawn into the intermediate image
    ('crates/render-vk/src/emu/rec.rs', '            (true, AaKind::Fxaa) => (aa.scene.1, self.ctx.depth_view, false),', '            (true, AaKind::Fxaa) => (self.ctx.color_view, self.ctx.depth_view, false),'),
    # the resolve averages the samples
    ('crates/render-vk/src/emu/rec.rs', '.resolve_mode(vk::ResolveModeFlags::AVERAGE)', '.resolve_mode(vk::ResolveModeFlags::SAMPLE_ZERO)'),
    # a world that began already is not begun again
    ('crates/render-vk/src/emu/mod.rs', '        if frame.ctx.aa.kind == AaKind::Off || frame.phase == Phase::World {', '        if frame.ctx.aa.kind == AaKind::Off {'),
    # the FXAA pass runs only for a world that drew
    ('crates/render-vk/src/emu/mod.rs', '        if aa.kind == AaKind::Fxaa && frame.world_started {', '        if aa.kind == AaKind::Fxaa {'),
    # the end of the frame closes an open world
    ('crates/render-vk/src/emu/mod.rs', '        self.world_done();\n        self.flush_entities();', '        self.flush_entities();'),
    # the terrain's cut-out variant only gets alpha-to-coverage
    ('crates/render-vk/src/terrain/renderer.rs', '        let a2c = variant == 0 && target.a2c;', '        let a2c = target.a2c;'),
    ('crates/render-vk/src/terrain/renderer.rs', '        let a2c = variant == 0 && target.a2c;', '        let a2c = false;'),
    ('crates/render-vk/src/terrain/renderer.rs', '                if target.a2c && variant(p.params.layer, p.params.depth_only) == 0 {', '                if variant(p.params.layer, p.params.depth_only) == 0 {'),
    ('crates/render-vk/src/terrain/renderer.rs', '.rasterization_samples(target.samples).alpha_to_coverage_enable(a2c);', '.rasterization_samples(vk::SampleCountFlags::TYPE_1).alpha_to_coverage_enable(a2c);'),
    # the coverage of four taps
    ('crates/render-vk/shaders/terrain.wgsl', '            cov = count * 0.25;', '            cov = count * 0.5;'),
    ('crates/render-vk/shaders/terrain.wgsl', 'vec2<f32>(0.375, 0.125), vec2<f32>(-0.125, 0.375));', 'vec2<f32>(0.375, 0.125), vec2<f32>(-0.125, 0.0));'),
    ('crates/render-vk/shaders/terrain.wgsl', '        if cov <= 0.0 {\n            discard;', '        if cov < 0.0 {\n            discard;'),
    # the colour of an edge pixel is a passing tap's
    ('crates/render-vk/shaders/terrain.wgsl', '                    if !passed {\n                        pick = ti;', '                    if passed {\n                        pick = ti;'),
    # the uniform lane
    ('crates/render-vk/src/terrain/pass.rs', '    block[UNIFORM_OFF_AA..UNIFORM_OFF_AA + 4].copy_from_slice(&1.0f32.to_le_bytes());', '    block[UNIFORM_OFF_AA..UNIFORM_OFF_AA + 4].copy_from_slice(&0.0f32.to_le_bytes());'),
    # FXAA's block: the texel size and the tuning
    ('crates/render-vk/src/post/fxaa.rs', 'let vals = [1.0 / extent.width.max(1) as f32, 1.0 / extent.height.max(1) as f32, SUBPIX, EDGE_THRESHOLD, EDGE_THRESHOLD_MIN, 0.0];', 'let vals = [1.0 / extent.height.max(1) as f32, 1.0 / extent.width.max(1) as f32, SUBPIX, EDGE_THRESHOLD, EDGE_THRESHOLD_MIN, 0.0];'),
    ('crates/render-vk/src/post/fxaa.rs', 'pub const SUBPIX: f32 = 0.75;', 'pub const SUBPIX: f32 = 0.0;'),
    # the targets follow the size
    ('crates/render-vk/src/frame.rs', '        self.rebuild_depth()?;\n        self.rebuild_aa()?;\n        self.dirty = false;\n        Ok(())\n    }\n\n    /// Starts a frame.', '        self.rebuild_depth()?;\n        self.dirty = false;\n        Ok(())\n    }\n\n    /// Starts a frame.'),
    ('crates/render-vk/src/frame.rs', '            self.rebuild_depth()?;\n            self.rebuild_aa()?;\n            self.dirty = false;', '            self.rebuild_depth()?;\n            self.dirty = false;'),
    # the options
    ('crates/client/src/aa_options.rs', '            "msaa8" => Some(AaOption::Msaa8),', '            "msaa8" => Some(AaOption::Msaa4),'),
    ('crates/client/src/aa_options.rs', '            AaOption::Msaa4 => AaMode::Msaa(4),', '            AaOption::Msaa4 => AaMode::Msaa(8),'),
    ('crates/client/src/gfx_options.rs', '    note(start.aa != now.aa, crate::aa_options::KEY);', ''),
    ('crates/client/src/gfx_options.rs', '    o.aa = crate::aa_options::resolve(&value, warnings);', ''),
    ('crates/launcher/src/game.rs', '        let mode = ANTIALIASING_CHOICES.iter().find(|(k, _)| *k == self.mode).unwrap_or(&ANTIALIASING_CHOICES[0]).0;', '        let mode = self.mode.as_str();'),
]
