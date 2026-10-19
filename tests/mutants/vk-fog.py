"""Mutants of the fog presets and the fog curve (VK-FOG); hand-picked product lines (mutgen's picks were test assertions and a UI label).
Test: testpar -p render-vk -p client -p launcher --features vulkan -k fog -k curve (unit tests, the GPU tests of tests/terrain.rs, particles.rs and emu.rs
on lavapipe, validation on). The game.rs lines are covered by the GL scenes / trace, not by a cargo test (see the note)."""
MUTS = [
    # --- the client's options (fog_options.rs, gfx_options.rs)
    ('crates/client/src/fog_options.rs', '            FogStart::P08 => Some(0.8),', '            FogStart::P08 => Some(0.9),'),
    ('crates/client/src/fog_options.rs', '        if points.len() > MAX_CURVE_POINTS {', '        if points.len() >= MAX_CURVE_POINTS {'),
    ('crates/client/src/fog_options.rs', '            if i > 0 && x <= points[i - 1].0 {', '            if i > 0 && x < points[i - 1].0 {'),
    ('crates/client/src/fog_options.rs', '            FogMode::Curve if curve_supported => FogPlan::Curve,', '            FogMode::Curve => FogPlan::Curve,'),
    ('crates/client/src/fog_options.rs', '                Some(f) => FogPlan::Linear { start: far * f, end: far },', '                Some(f) => FogPlan::Linear { start: far * f, end: far * 0.99 },'),
    ('crates/client/src/fog_options.rs', '                let t = ((x - a.0) / (b.0 - a.0)).clamp(0.0, 1.0);', '                let t = (x - a.0) / (b.0 - a.0);'),
    ('crates/client/src/fog_options.rs', '    matches!(key, "fog_mode" | "fog_start" | "fog_curve")', '    matches!(key, "fog_mode" | "fog_start")'),
    ('crates/client/src/gfx_options.rs', '    o.fog = crate::fog_options::resolve(&value, warnings);', '    // (mutant: deleted)'),
    # --- the launcher's file
    ('crates/launcher/src/game.rs', '        if prev.is_some_and(|p| x <= p) {', '        if prev.is_some_and(|p| x < p) {'),
    ('crates/launcher/src/game.rs', '    if n > FOG_CURVE_MAX_POINTS {', '    if n >= FOG_CURVE_MAX_POINTS {'),
    ('crates/launcher/src/game.rs', '        let curve = if fog_curve_error(&self.curve).is_none() {', '        let curve = if fog_curve_error(&self.curve).is_some() {'),
    # --- the renderer: the curve, the emulator's flag and block, the terrain and particle blocks
    ('crates/render-vk/src/fog_curve.rs', '                y = a[1] * (1.0 - t) + b[1] * t;', '                y = a[1] * (1.1 - t) + b[1] * t;'),
    ('crates/render-vk/src/fog_curve.rs', '            if x >= a[0] && b[0] > a[0] {', '            if x >= a[0] && b[0] >= a[0] {'),
    ('crates/render-vk/src/fog_curve.rs', '        1.0 - self.amount(x)', '        self.amount(x)'),
    ('crates/render-vk/src/fog_curve.rs', '            out[i * 2 + 1] = p[1];', '            out[i * 2 + 1] = p[0];'),
    ('crates/render-vk/src/fog_curve.rs', '            *p = [last.0, last.1];', '            *p = [1.0, 0.0];'),
    ('crates/render-vk/src/emu/state.rs', '            g::LINEAR | g::FOG_CURVE => 1,', '            g::LINEAR => 1,'),
    ('crates/render-vk/src/emu/state.rs', '        if self.fog_enabled() && self.fog.mode == g::FOG_CURVE {', '        if self.fog.mode == g::FOG_CURVE {'),
    ('crates/render-vk/src/emu/state.rs', '    | FLAG_FOG_CURVE\n    | FLAG_RADIAL', '    | FLAG_RADIAL'),
    ('crates/render-vk/src/emu/draw.rs', '    if let Some(c) = curve.filter(|_| st.fog_enabled() && st.fog.mode == g::FOG_CURVE) {', '    if let Some(c) = curve.filter(|_| st.fog.mode == g::FOG_CURVE) {'),
    ('crates/render-vk/src/emu/draw.rs', 'pub const UB_OFF_FOG_CURVE: usize = 592;', 'pub const UB_OFF_FOG_CURVE: usize = 608;'),
    ('crates/render-vk/src/terrain/pass.rs', '            FogMode::Curve => 4.0,', '            FogMode::Curve => 3.0,'),
    ('crates/render-vk/src/terrain/pass.rs', '    if p.fog.mode == FogMode::Curve {\n        out[UNIFORM_OFF_CURVE..]', '    if p.fog.mode != FogMode::Curve {\n        out[UNIFORM_OFF_CURVE..]'),
    ('crates/render-vk/src/particles/data.rs', '    Curve = 4,', '    Curve = 5,'),
    ('crates/render-vk/src/particles/data.rs', '        if self.fog.mode == FogMode::Curve {\n            out[UNIFORM_OFF_CURVE..]', '        if self.fog.mode != FogMode::Curve {\n            out[UNIFORM_OFF_CURVE..]'),
    # --- the three shaders (compiled by build.rs, drawn by the GPU tests)
    ('crates/render-vk/shaders/terrain.wgsl', '        k = 1.0 - fog_curve_amount(dist / pass_u.fog.y);', '        k = fog_curve_amount(dist / pass_u.fog.y);'),
    ('crates/render-vk/shaders/terrain.wgsl', '            y = a.y * (1.0 - t) + b.y * t;', '            y = a.y * (1.0 - t) + b.y * t * 0.9;'),
    ('crates/render-vk/shaders/particle.wgsl', '        f = clamp(1.0 - fog_curve_amount(in.fog_coord / frame.fog.z), 0.0, 1.0);', '        f = clamp(1.0 - fog_curve_amount(in.fog_coord / frame.fog.y), 0.0, 1.0);'),
    ('crates/render-vk/shaders/emu.wgsl', 'const FLAG_FOG_CURVE: u32 = 33554432u;', 'const FLAG_FOG_CURVE: u32 = 16777216u;'),
]
