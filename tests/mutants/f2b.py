"""Survivors of tests/mutants/f2.py rechecked after the extra tests (11, 18 and 23 are expected to survive: see docs/decisions/pending/f2-aa.md)."""
MUTS = [
    ('crates/render-vk/src/emu/rec.rs', '        let load = if world { load && self.world_started } else { load };', '        let load = load;'),
    ('crates/render-vk/src/emu/mod.rs', '        if frame.ctx.aa.kind == AaKind::Off || frame.phase == Phase::World {', '        if frame.ctx.aa.kind == AaKind::Off {'),
    ('crates/render-vk/src/emu/mod.rs', '        if aa.kind == AaKind::Fxaa && frame.world_started {', '        if aa.kind == AaKind::Fxaa {'),
    ('crates/render-vk/src/terrain/renderer.rs', '                if target.a2c && variant(p.params.layer, p.params.depth_only) == 0 {', '                if variant(p.params.layer, p.params.depth_only) == 0 {'),
    ('crates/render-vk/shaders/terrain.wgsl', 'vec2<f32>(0.375, 0.125), vec2<f32>(-0.125, 0.375));', 'vec2<f32>(0.375, 0.125), vec2<f32>(-0.125, 0.0));'),
    ('crates/render-vk/src/emu/mod.rs', '        self.world_done();\n        self.flush_entities();', '        self.flush_entities();'),
    ('crates/render-vk/shaders/terrain.wgsl', '        if cov <= 0.0 {\n            discard;', '        if cov < 0.0 {\n            discard;'),
    ('crates/render-vk/src/frame.rs', '        self.rebuild_depth()?;\n        self.rebuild_aa()?;\n        self.dirty = false;\n        Ok(())\n    }\n\n    /// Starts a frame.', '        self.rebuild_depth()?;\n        self.dirty = false;\n        Ok(())\n    }\n\n    /// Starts a frame.'),
]
