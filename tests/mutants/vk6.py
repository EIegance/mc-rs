"""Mutants of the VK6 slice (the fixed-function emulator): render-vk; tests: `-p render-vk --features render-vk/gl-stub` (unit tests of the state
machine, `tests/emu.rs` on lavapipe with validation). Picked by hand from the product code (mutgen's first 30 hit mostly assertions of the tests themselves).
Not covered by a mutant: the `frame_log::span` tag hook (no test can see a tag in the client), `Device` EDS3 enabling (the emu tests run both blend paths but cannot tell which
the device took)."""
MUTS = [
    # matrix.rs
    ('crates/render-vk/src/emu/matrix.rs', 's += a[k * 4 + r] * b[c * 4 + k];', 's += a[k * 4 + r] * b[k * 4 + c];'),
    ('crates/render-vk/src/emu/matrix.rs', '(z * x * n - y * s) as f32,', '(z * x * n + y * s) as f32,'),
    ('crates/render-vk/src/emu/matrix.rs', 'm.0[14] = z;', 'm.0[13] = z;'),
    # state.rs
    ('crates/render-vk/src/emu/state.rs', 'g::EXP => 2,', 'g::EXP => 3,'),
    ('crates/render-vk/src/emu/state.rs', 'g::LINEAR => (self.end - dist) / (self.end - self.start),', 'g::LINEAR => (self.end - dist) / (self.end + self.start),'),
    ('crates/render-vk/src/emu/state.rs', '(-(x * x)).exp()', '(-x).exp()'),
    ('crates/render-vk/src/emu/state.rs', 'g::GREATER => 5,', 'g::GREATER => 4,'),
    ('crates/render-vk/src/emu/state.rs', 'pub const FLAG_VERTEX_UV1: u32 = 1 << 8;', 'pub const FLAG_VERTEX_UV1: u32 = 1 << 7;'),
    ('crates/render-vk/src/emu/state.rs', 'a.stride as usize != VERTEX_STRIDE || a.ptr != base.wrapping_add(off)', 'a.stride as usize != VERTEX_STRIDE || a.ptr == base.wrapping_add(off)'),
    ('crates/render-vk/src/emu/state.rs', 'if !self.vertex.enabled {', 'if self.vertex.enabled {'),
    # pipeline.rs
    ('crates/render-vk/src/emu/pipeline.rs', 'g::LESS => vk::CompareOp::GREATER,', 'g::LESS => vk::CompareOp::LESS,'),
    ('crates/render-vk/src/emu/pipeline.rs', 'u8::from(m[2]) << 2 | u8::from(m[3]) << 3', 'u8::from(m[2]) << 2 | u8::from(m[3]) << 2'),
    ('crates/render-vk/src/emu/pipeline.rs', 'g::TRIANGLE_FAN | g::POLYGON => Prim::Fan,', 'g::TRIANGLE_FAN | g::POLYGON => Prim::Strip,'),
    ('crates/render-vk/src/emu/pipeline.rs', 'pub fn cull_mode(enabled: bool, gl: u32) -> vk::CullModeFlags {\n    if !enabled {', 'pub fn cull_mode(enabled: bool, gl: u32) -> vk::CullModeFlags {\n    if enabled {'),
    ('crates/render-vk/src/emu/pipeline.rs', 'blend: BlendKey { enabled: false, src: 0, dst: 0 }, write_mask: 0xF };', 'blend: BlendKey { enabled: false, src: 0, dst: 0 }, write_mask: 0 };'),
    ('crates/render-vk/src/emu/pipeline.rs', 'if k == key {', 'if k != key {'),
    # draw.rs
    ('crates/render-vk/src/emu/draw.rs', 'out.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);', 'out.extend_from_slice(&[b, b + 1, b + 2, b, b + 1, b + 3]);'),
    ('crates/render-vk/src/emu/draw.rs', 'Prim::Quads => n / 4 * 4,', 'Prim::Quads => n / 3 * 3,'),
    ('crates/render-vk/src/emu/draw.rs', '&[st.fog.start, st.fog.end, st.fog.density, st.fog.inv_range()]', '&[st.fog.end, st.fog.start, st.fog.density, st.fog.inv_range()]'),
    ('crates/render-vk/src/emu/draw.rs', 'out[32..36].copy_from_slice(&self.flags.to_le_bytes());', 'out[36..40].copy_from_slice(&self.flags.to_le_bytes());'),
    ('crates/render-vk/src/emu/draw.rs', 'if st.color != self.first_color {', 'if st.color == self.first_color {'),
    ('crates/render-vk/src/emu/draw.rs', '(v.clamp(0.0, 1.0) * 255.0).round() as u8', '(v.clamp(0.0, 1.0) * 255.0).floor() as u8'),
    ('crates/render-vk/src/emu/draw.rs', 'v[20 + i] = unorm8(*c);', 'v[21 + i] = unorm8(*c);'),
    # texture.rs
    ('crates/render-vk/src/emu/texture.rs', '*dp = [sp[2], sp[1], sp[0], sp[3]];', '*dp = [sp[0], sp[1], sp[2], sp[3]];'),
    ('crates/render-vk/src/emu/texture.rs', '(texels * bpp).div_ceil(align) * align', '(texels * bpp)'),
    ('crates/render-vk/src/emu/texture.rs', 'g::CLAMP | g::CLAMP_TO_EDGE | g::CLAMP_TO_BORDER => Wrap::ClampToEdge,', 'g::CLAMP_TO_EDGE | g::CLAMP_TO_BORDER => Wrap::ClampToEdge,'),
    # ring.rs
    ('crates/render-vk/src/emu/ring.rs', 'let at = align_up(self.off, align);', 'let at = self.off;'),
    ('crates/render-vk/src/emu/ring.rs', 'if end > self.cap {', 'if end >= self.cap {'),
    # calls.rs
    ('crates/render-vk/src/emu/calls.rs', '((2.0 * f32::from(v) + 1.0) / 255.0).clamp(-1.0, 1.0)', '((2.0 * f32::from(v) + 0.0) / 255.0).clamp(-1.0, 1.0)'),
    ('crates/render-vk/src/emu/calls.rs', 'g::FOG_DISTANCE_MODE_NV => self.st.fog.radial = v as u32 == g::EYE_RADIAL_NV,', 'g::FOG_DISTANCE_MODE_NV => self.st.fog.radial = v as u32 != g::EYE_RADIAL_NV,'),
    ('crates/render-vk/src/emu/calls.rs', 'self.st.bound[unit] = name;', 'self.st.bound[0] = name;'),
    # profile.rs
    ('crates/render-vk/src/emu/profile.rs', 'if self.frames < self.every {', 'if self.frames <= self.every {'),
    ('crates/render-vk/src/emu/profile.rs', 'c.ns += ns;', 'c.ns = ns;'),
    # rec.rs (tests/emu.rs on a device)
    ('crates/render-vk/src/emu/rec.rs', 'let v = [x as f32, ext.height as f32 - y as f32, w as f32, -(h as f32)];', 'let v = [x as f32, ext.height as f32 - y as f32, w as f32, h as f32];'),
    ('crates/render-vk/src/emu/rec.rs', 'let z = (1.0 - st.clear_depth).clamp(0.0, 1.0) as f32;', 'let z = st.clear_depth.clamp(0.0, 1.0) as f32;'),
    ('crates/render-vk/src/emu/rec.rs', 'let used = tex.last_used == frame.ctx.serial;', 'let used = false;'),
    ('crates/render-vk/src/emu/rec.rs', 'let depth = mask & g::DEPTH_BUFFER_BIT != 0 && self.st.depth_mask;', 'let depth = mask & g::DEPTH_BUFFER_BIT != 0;'),
    ('crates/render-vk/src/emu/rec.rs', 'let first_vertex = (vs.offset / VERTEX_STRIDE as u64) as u32;', 'let first_vertex = 0u32;'),
    ('crates/render-vk/src/emu/rec.rs', 'if old.is_none_or(|o| o.cull != d.cull) {', 'if old.is_none() {'),
    ('crates/render-vk/src/emu/rec.rs', 'pending.push(PendingUpload { name, generation, x, y, w, h, rgba });', '// (mutant: deleted)'),
    # emu.wgsl
    ('crates/render-vk/shaders/emu.wgsl', 'clip.z = (clip.w - clip.z) * 0.5;', 'clip.z = (clip.z + clip.w) * 0.5;'),
    ('crates/render-vk/shaders/emu.wgsl', 'f = (ub.fog.y - d) * ub.fog.w;', 'f = (ub.fog.x - d) * ub.fog.w;'),
    ('crates/render-vk/shaders/emu.wgsl', 'keep = c.a > pc.alpha_ref;', 'keep = c.a < pc.alpha_ref;'),
    ('crates/render-vk/shaders/emu.wgsl', 'select(pc.color, color, (pc.flags & FLAG_VERTEX_COLOR) != 0u)', 'select(color, pc.color, (pc.flags & FLAG_VERTEX_COLOR) != 0u)'),
]
