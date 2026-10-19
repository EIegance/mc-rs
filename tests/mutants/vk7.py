"""Mutants of the VK7 slice (the emulator completed: display lists, lighting, texgen, polygon offset, lines, flat shading, logic op, copy to texture): render-vk;
tests: `-p render-vk --features render-vk/gl-stub` (unit tests of the pure parts, `tests/emu.rs` on lavapipe with validation). Picked by hand from the product code
(mutgen's first 30 hit mostly assertions of the tests themselves)."""
L = 'crates/render-vk/src/emu/lighting.rs'
N = 'crates/render-vk/src/emu/lines.rs'
F = 'crates/render-vk/src/emu/flat.rs'
LI = 'crates/render-vk/src/emu/list.rs'
C = 'crates/render-vk/src/emu/calls.rs'
R = 'crates/render-vk/src/emu/rec.rs'
S = 'crates/render-vk/src/emu/state.rs'
D = 'crates/render-vk/src/emu/draw.rs'
P = 'crates/render-vk/src/emu/pipeline.rs'
G = 'crates/render-vk/src/emu/gpu.rs'
A = 'crates/render-vk/src/emu/api.rs'
MUTS = [
    # lighting.rs
    (L, 'g::DIFFUSE => l.diffuse = v,', 'g::DIFFUSE => l.ambient = v,'),
    (L, 'g::POSITION => l.position = mv.transform(v),', 'g::POSITION => l.position = v,'),
    (L, 'ambient: matches!(self.cm_mode, g::AMBIENT | g::AMBIENT_AND_DIFFUSE),', 'ambient: matches!(self.cm_mode, g::AMBIENT),'),
    (L, 'if self.cm_face == g::BACK {', 'if self.cm_face == g::FRONT {'),
    (L, 'let scale = if len > 0.0 { (1.0 / len) as f32 } else { 1.0 };', 'let scale = if len > 0.0 { len as f32 } else { 1.0 };'),
    (L, 'let nl = (ne[0] * v[0] + ne[1] * v[1] + ne[2] * v[2]).max(0.0);', 'let nl = (ne[0] * v[0] + ne[1] * v[1] + ne[2] * v[2]).max(-1.0);'),
    (L, 'if p[3] != 0.0 {', 'if p[3] == 0.0 {'),
    (L, '} else if flags & FLAG_RESCALE != 0 {', '} else if flags & FLAG_NORMALIZE != 0 {'),
    (L, 'c[i] = emis[i] + u.lit_amb[i] * amb[i];', 'c[i] = emis[i] + u.lit_amb[i] * dif[i];'),
    (L, 'plane[k] * inv.0[j * 4 + k]', 'plane[k] * inv.0[k * 4 + j]'),
    (L, 'if self.mode[i] == g::EYE_LINEAR {', 'if self.mode[i] != g::EYE_LINEAR {'),
    (L, 'if mode != g::EYE_LINEAR && mode != g::OBJECT_LINEAR {', 'if mode != g::EYE_LINEAR || mode != g::OBJECT_LINEAR {'),
    (L, 'if enabled & (1 << i) != 0 {\n                *out = [self.lights[i].position, self.lights[i].diffuse];', 'if enabled & (1 << i) == 0 {\n                *out = [self.lights[i].position, self.lights[i].diffuse];'),
    # lines.rs
    (N, 'g::LINE_LOOP if count >= 2 =>', 'g::LINE_LOOP if count >= 3 =>'),
    (N, 'if da < 0.0 && db < 0.0 {', 'if da < 0.0 || db < 0.0 {'),
    (N, 'let (ox, oy) = (-dy / len * (p.width / 2.0) / hx, dx / len * (p.width / 2.0) / hy);', 'let (ox, oy) = (-dy / len * p.width / hx, dx / len * p.width / hy);'),
    (N, 'if len < 1e-6 || !len.is_finite() {', 'if len > 1e-6 || !len.is_finite() {'),
    # flat.rs
    (F, 'g::QUADS => Some(4),', 'g::QUADS => Some(3),'),
    (F, 'let last = p * n + n - 1;\n        for i in p * n..last {\n            if color {', 'let last = p * n;\n        for i in p * n..last {\n            if color {'),
    (F, '            if color {\n                let src: [u8; 4]', '            if !color {\n                let src: [u8; 4]'),
    # list.rs
    (LI, 'Some(f) if f != col => self.color_varies = true,', 'Some(f) if f == col => self.color_varies = true,'),
    (LI, 'let mixed = (0..4).any(|k| self.set[k] != 0 && self.set[k] != n);', 'let mixed = (0..4).any(|k| self.set[k] != 0 || self.set[k] != n);'),
    (LI, 'normal: self.set[1] > 0 },', 'normal: self.set[1] == 0 },'),
    (LI, 'g::UNSIGNED_BYTE => ids!(u8),', 'g::UNSIGNED_BYTE => ids!(i8),'),
    (LI, 'if n <= 0 || lists.is_null() {', 'if n < 0 || lists.is_null() {'),
    # calls.rs
    (C, 'if depth >= 64 {', 'if depth > 64 {'),
    (C, 'if self.comp.is_some() || list == 0 || !matches!', 'if self.comp.is_some() || !matches!'),
    (C, '        if execute {\n            self.call_list(id, 0);', '        if !execute {\n            self.call_list(id, 0);'),
    (C, 'Op::Translate(t) => self.c_translate(t[0], t[1], t[2]),', 'Op::Translate(t) => self.c_translate(t[0], t[0], t[2]),'),
    (C, 'self.st.shade_flat = mode == g::FLAT;', 'self.st.shade_flat = mode != g::FLAT;'),
    (C, 'if width > 0.0 {', 'if width < 0.0 {'),
    (C, '        self.st.color = c;\n        // (the material follows the colour while `GL_COLOR_MATERIAL` is on, and keeps the last value after it is turned off)\n        if self.st.cap(g::COLOR_MATERIAL) {', '        self.st.color = c;\n        // (the material follows the colour while `GL_COLOR_MATERIAL` is on, and keeps the last value after it is turned off)\n        if !self.st.cap(g::COLOR_MATERIAL) {'),
    (C, 'if cap == g::COLOR_MATERIAL {', 'if cap != g::COLOR_MATERIAL {'),
    (C, 'for id in first..first.saturating_add(range.max(0) as u32) {', 'for id in first..first.saturating_add(1) {'),
    (C, 'if matches!(cap, g::TEXTURE_GEN_S..=g::TEXTURE_GEN_Q) && self.st.active_unit != 0 {', 'if matches!(cap, g::TEXTURE_GEN_S..=g::TEXTURE_GEN_Q) && self.st.active_unit == 0 {'),
    # rec.rs / gpu.rs
    (R, 'let skip = (-*s).max(-*d).max(0);', 'let skip = (-*s).max(0);'),
    (R, '*c = (*c).min(fb_size - *s).min(tex_size - *d);', '*c = (*c).min(fb_size - *s);'),
    (R, 'u8::from(on(c[1])) << 1 | u8::from(on(c[2])) << 2', 'u8::from(on(c[1])) << 2 | u8::from(on(c[2])) << 2'),
    (R, '(invert, !set & mask & 0xF), (plain, set & mask)', '(invert, set & mask & 0xF), (plain, set & mask)'),
    (R, 'if self.st.shade_flat {\n            // `GL_FLAT`', 'if !self.st.shade_flat {\n            // `GL_FLAT`'),
    (G, 'y: fb_height - r.src.1 - h, z: 1', 'y: fb_height - r.src.1 + h, z: 1'),
    # state.rs / draw.rs / pipeline.rs
    (S, 'pub const FLAG_RESCALE: u32 = 1 << 15;', 'pub const FLAG_RESCALE: u32 = 1 << 14;'),
    (S, 'f |= self.texgen.flags(self.texgen_on());', ''),
    (S, 'if self.cap(g::LIGHT0 + i) { m | 1 << i } else { m }', 'if self.cap(g::LIGHT0 + i) { m | 1 } else { m }'),
    (D, 'put_f32s(&mut out, UB_OFF_LIGHTS + i * 32 + 16, &l[1]);', 'put_f32s(&mut out, UB_OFF_LIGHTS + i * 16 + 16, &l[1]);'),
    (D, 'if st.cap(g::LIGHTING) {\n        let u = st.light.uniform', 'if !st.cap(g::LIGHTING) {\n        let u = st.light.uniform'),
    (D, 'put_f32s(&mut out, 32, &self.normal);', 'put_f32s(&mut out, 36, &self.normal);'),
    (P, '[-units, -factor]', '[units, factor]'),
    (P, 'depth_bias_enable(true)', 'depth_bias_enable(false)'),
    # api.rs
    (A, 'if name == g::EXTENSIONS {', 'if name != g::EXTENSIONS {'),
]
