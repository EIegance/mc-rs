//! The GL state the emulator keeps on the CPU: what a driver's fixed-function pipeline would hold. Pure data and decisions (no Vulkan
//! objects), so the state machine is unit-tested without a device. `pipeline.rs` turns it into a pipeline key and dynamic state,
//! `draw.rs` into the uniform block and push constants.

use super::glenum as g;
use super::lighting::{light_flags, Lighting, TexGen, SHADER_LIGHTS};
use super::matrix::{Mat4, MatrixStack};

/// The index of a capability in the bit set (`None`: not tracked, `glIsEnabled` says off). `GL_TEXTURE_2D` is per texture unit and not here.
pub fn cap_bit(cap: u32) -> Option<u32> {
    Some(match cap {
        g::BLEND => 1,
        g::ALPHA_TEST => 2,
        g::DEPTH_TEST => 3,
        g::CULL_FACE => 4,
        g::LIGHTING => 5,
        g::FOG => 6,
        g::COLOR_MATERIAL => 7,
        g::NORMALIZE => 8,
        g::RESCALE_NORMAL => 9,
        g::POLYGON_OFFSET_FILL => 10,
        g::SCISSOR_TEST => 11,
        g::STENCIL_TEST => 12,
        g::COLOR_LOGIC_OP => 13,
        g::TEXTURE_GEN_S => 14,
        g::TEXTURE_GEN_T => 15,
        g::TEXTURE_GEN_R => 16,
        g::TEXTURE_GEN_Q => 17,
        c @ g::LIGHT0..=g::LIGHT7 => 18 + (c - g::LIGHT0),
        _ => return None,
    })
}

/// What turning a capability on cannot do in the emulator, for the capabilities that are tracked but not drawn: the stencil test (the game
/// never uses one) and the lights the shader does not evaluate (`GL_LIGHT2` .. `GL_LIGHT7`; the game uses two).
pub fn cap_not_drawn(cap: u32) -> Option<&'static str> {
    match cap {
        g::STENCIL_TEST => Some("glEnable(GL_STENCIL_TEST)"),
        c if (g::LIGHT0 + SHADER_LIGHTS as u32..=g::LIGHT7).contains(&c) => Some("glEnable(GL_LIGHT2 .. GL_LIGHT7)"),
        _ => None,
    }
}

/// The fog state (`glFog*`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fog {
    /// `GL_LINEAR`, `GL_EXP`, `GL_EXP2` or [`g::FOG_CURVE`].
    pub mode: u32,
    pub density: f32,
    pub start: f32,
    pub end: f32,
    pub color: [f32; 4],
    /// `GL_FOG_DISTANCE_MODE_NV` is `GL_EYE_RADIAL_NV`: the distance is measured from the eye, not along the view axis.
    pub radial: bool,
}

impl Default for Fog {
    fn default() -> Fog {
        Fog { mode: g::EXP, density: 1.0, start: 0.0, end: 1.0, color: [0.0; 4], radial: false }
    }
}

impl Fog {
    /// The shader's fog mode: 0 off, 1 linear, 2 exp, 3 exp2 (the curve is linear with `FLAG_FOG_CURVE`, see [`GlState::flags`]).
    pub fn shader_mode(&self, enabled: bool) -> u32 {
        if !enabled {
            return 0;
        }
        match self.mode {
            g::LINEAR | g::FOG_CURVE => 1,
            g::EXP => 2,
            g::EXP2 => 3,
            _ => 0,
        }
    }

    /// The fog factor (1 = no fog, 0 = all fog) at distance `dist`, as GL defines it. The fragment shader computes the same.
    pub fn factor(&self, dist: f32) -> f32 {
        let f = match self.mode {
            g::LINEAR => (self.end - dist) / (self.end - self.start),
            g::EXP => (-self.density * dist).exp(),
            g::EXP2 => {
                let x = self.density * dist;
                (-(x * x)).exp()
            }
            g::FOG_CURVE => crate::fog_curve::current().factor(dist / self.end),
            _ => 1.0,
        };
        f.clamp(0.0, 1.0)
    }

    /// `1 / (end - start)` for the linear mode (0 when the range is empty: GL leaves that undefined, and a division by zero must not reach the GPU).
    pub fn inv_range(&self) -> f32 {
        let r = self.end - self.start;
        if r == 0.0 {
            0.0
        } else {
            1.0 / r
        }
    }
}

/// Draws that carried `FLAG_EARLY_ALPHA` since the start (`MC_GFX_DIFF=vk_early_alpha` proves the option did something).
static EARLY_ALPHA_DRAWS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static EARLY_ALPHA: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// PERF-RAIN: whether draws with the alpha test GREATER / GEQUAL carry `FLAG_EARLY_ALPHA`.
pub fn early_alpha_draws() -> u64 {
    EARLY_ALPHA_DRAWS.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_early_alpha(on: bool) {
    EARLY_ALPHA.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Whether draws carry `FLAG_EARLY_ALPHA`: the option, unless `MC_EMU_EARLY_ALPHA=0|1` (the bench tools' variable) says otherwise.
pub fn early_alpha() -> bool {
    static ENV: std::sync::OnceLock<Option<bool>> = std::sync::OnceLock::new();
    let env = ENV.get_or_init(|| match std::env::var("MC_EMU_EARLY_ALPHA").ok().as_deref().map(str::trim) {
        Some("0") => Some(false),
        Some("1") => Some(true),
        _ => None,
    });
    env.unwrap_or_else(|| EARLY_ALPHA.load(std::sync::atomic::Ordering::Relaxed))
}

/// The shader's alpha-test code: 0 passes everything (test off, `GL_ALWAYS`), 1 never, 2 less, 3 equal, 4 lequal, 5 greater, 6 notequal, 7 gequal.
pub fn alpha_code(enabled: bool, func: u32) -> u32 {
    if !enabled {
        return 0;
    }
    match func {
        g::NEVER => 1,
        g::LESS => 2,
        g::EQUAL => 3,
        g::LEQUAL => 4,
        g::GREATER => 5,
        g::NOTEQUAL => 6,
        g::GEQUAL => 7,
        _ => 0,
    }
}

/// One client array (`glVertexPointer` and friends): where it points and how, and whether it is enabled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClientArray {
    pub enabled: bool,
    pub size: i32,
    pub ty: u32,
    pub stride: i32,
    pub ptr: usize,
}

/// The five client arrays the game uses: vertex, colour, normal and the texture coordinates of units 0 and 1.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Arrays {
    pub vertex: ClientArray,
    pub color: ClientArray,
    pub normal: ClientArray,
    pub tex: [ClientArray; 2],
}

/// The vertex layout the tesselator uses (render-gl `Tesselator`): 32 bytes per vertex, the offsets of its arrays.
pub const VERTEX_STRIDE: usize = 32;
pub const OFF_UV0: usize = 12;
pub const OFF_COLOR: usize = 20;
pub const OFF_NORMAL: usize = 24;
pub const OFF_UV1: usize = 28;

/// Which arrays a `glDrawArrays` reads, once they are known to be the tesselator's interleaved layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArrayLayout {
    /// Address of the first vertex (`glVertexPointer`).
    pub base: usize,
    pub color: bool,
    pub uv0: bool,
    pub uv1: bool,
    pub normal: bool,
}

impl Arrays {
    /// `Ok(None)`: no vertex array is enabled (nothing is drawn). `Err`: an array points anywhere but into the tesselator's interleaved
    /// vertices (the emulator reads only that layout).
    pub fn classify(&self) -> Result<Option<ArrayLayout>, &'static str> {
        if !self.vertex.enabled {
            return Ok(None);
        }
        let v = &self.vertex;
        if v.size != 3 || v.ty != g::FLOAT || v.stride as usize != VERTEX_STRIDE {
            return Err("a vertex array that is not 3 floats at stride 32");
        }
        let base = v.ptr;
        let check = |a: &ClientArray, size: i32, ty: u32, off: usize, what: &'static str| -> Result<bool, &'static str> {
            if !a.enabled {
                return Ok(false);
            }
            if a.size != size || a.ty != ty || a.stride as usize != VERTEX_STRIDE || a.ptr != base.wrapping_add(off) {
                return Err(what);
            }
            Ok(true)
        };
        let uv0 = check(&self.tex[0], 2, g::FLOAT, OFF_UV0, "a texture-coordinate array that is not 2 floats at offset 12 of the vertex")?;
        let uv1 = check(&self.tex[1], 2, g::SHORT, OFF_UV1, "a unit-1 texture-coordinate array that is not 2 shorts at offset 28 of the vertex")?;
        let color = check(&self.color, 4, g::UNSIGNED_BYTE, OFF_COLOR, "a colour array that is not 4 bytes at offset 20 of the vertex")?;
        // (the normal array has no size argument)
        let normal = if self.normal.enabled {
            let n = &self.normal;
            if n.ty != g::BYTE || n.stride as usize != VERTEX_STRIDE || n.ptr != base.wrapping_add(OFF_NORMAL) {
                return Err("a normal array that is not 3 bytes at offset 24 of the vertex");
            }
            true
        } else {
            false
        };
        Ok(Some(ArrayLayout { base, color, uv0, uv1, normal }))
    }
}

/// The state of the GL context.
#[derive(Clone, Debug)]
pub struct GlState {
    caps: u64,
    /// `glEnable(GL_TEXTURE_2D)` per texture unit.
    pub tex2d: [bool; 2],
    pub blend_src: u32,
    pub blend_dst: u32,
    pub depth_func: u32,
    pub depth_mask: bool,
    pub clear_depth: f64,
    pub clear_color: [f32; 4],
    pub cull_mode: u32,
    pub alpha_func: u32,
    pub alpha_ref: f32,
    pub color: [f32; 4],
    pub normal: [f32; 3],
    /// The current texture coordinates of units 0 and 1.
    pub texcoord: [[f32; 2]; 2],
    pub color_mask: [bool; 4],
    pub fog: Fog,
    pub matrix_mode: u32,
    pub modelview: MatrixStack,
    pub projection: MatrixStack,
    pub texture: [MatrixStack; 2],
    pub active_unit: usize,
    pub client_unit: usize,
    /// The texture bound to `GL_TEXTURE_2D` on each unit (0: none).
    pub bound: [u32; 2],
    /// `glViewport` (x, y, width, height); `None` until the game sets it (then the frame's full size is used).
    pub viewport: Option<[i32; 4]>,
    /// SOD-22 (not GL state): draws are made with the viewport's depth range `[0, 0]` (reverse-Z: the far plane, the depth buffer's cleared value).
    pub depth_flat: bool,
    pub arrays: Arrays,
    pub unpack_alignment: i32,
    pub unpack_row_length: i32,
    pub pack_alignment: i32,
    pub shade_flat: bool,
    /// `glLight*`, `glLightModel*`, `glMaterial` (with `glColorMaterial`).
    pub light: Lighting,
    /// `glTexGen*` of texture unit 0.
    pub texgen: TexGen,
    /// `glPolygonOffset(factor, units)`.
    pub polygon_offset: [f32; 2],
    pub line_width: f32,
    /// `glLogicOp` (`GL_COPY` until set).
    pub logic_op: u32,
    /// HDR (`crate::hdr`, not GL state): the draws are a light source (the sun, lightning, the end portal) and go above paper white in the HDR frame,
    /// [`FLAG_HDR_EMISSIVE`]. The client sets it only while the frame is the HDR frame ([`super::Emu::hdr_emissive`]).
    pub hdr_emissive: bool,
}

impl Default for GlState {
    fn default() -> GlState {
        GlState {
            caps: 0,
            tex2d: [false; 2],
            blend_src: g::ONE,
            blend_dst: g::ZERO,
            depth_func: g::LESS,
            depth_mask: true,
            clear_depth: 1.0,
            clear_color: [0.0; 4],
            cull_mode: g::BACK,
            alpha_func: g::ALWAYS,
            alpha_ref: 0.0,
            color: [1.0; 4],
            normal: [0.0, 0.0, 1.0],
            texcoord: [[0.0; 2]; 2],
            color_mask: [true; 4],
            fog: Fog::default(),
            matrix_mode: g::MODELVIEW,
            modelview: MatrixStack::new(32),
            projection: MatrixStack::new(4),
            texture: [MatrixStack::new(4), MatrixStack::new(4)],
            active_unit: 0,
            client_unit: 0,
            bound: [0; 2],
            viewport: None,
            depth_flat: false,
            arrays: Arrays::default(),
            unpack_alignment: 4,
            unpack_row_length: 0,
            pack_alignment: 4,
            shade_flat: false,
            light: Lighting::default(),
            texgen: TexGen::default(),
            polygon_offset: [0.0, 0.0],
            line_width: 1.0,
            logic_op: g::COPY,
            hdr_emissive: false,
        }
    }
}

impl GlState {
    /// `glEnable` / `glDisable`. A texture unit above 1 is not tracked.
    pub fn set_cap(&mut self, cap: u32, on: bool) {
        if cap == g::TEXTURE_2D {
            if let Some(t) = self.tex2d.get_mut(self.active_unit) {
                *t = on;
            }
            return;
        }
        if let Some(b) = cap_bit(cap) {
            if on {
                self.caps |= 1 << b;
            } else {
                self.caps &= !(1 << b);
            }
        }
    }

    /// `glIsEnabled`.
    pub fn cap(&self, cap: u32) -> bool {
        if cap == g::TEXTURE_2D {
            return self.tex2d.get(self.active_unit).copied().unwrap_or(false);
        }
        cap_bit(cap).is_some_and(|b| self.caps & (1 << b) != 0)
    }

    pub fn blend(&self) -> bool {
        self.cap(g::BLEND)
    }

    pub fn depth_test(&self) -> bool {
        self.cap(g::DEPTH_TEST)
    }

    pub fn cull(&self) -> bool {
        self.cap(g::CULL_FACE)
    }

    pub fn alpha_test(&self) -> bool {
        self.cap(g::ALPHA_TEST)
    }

    pub fn fog_enabled(&self) -> bool {
        self.cap(g::FOG) && !crate::debug_no_fog()
    }

    /// `glActiveTexture`: a unit the emulator does not have (above 1) is `false`, and the commands that follow are ignored until a known unit.
    pub fn set_active_unit(&mut self, texture: u32) -> bool {
        let unit = texture.wrapping_sub(g::TEXTURE0) as usize;
        self.active_unit = unit;
        unit < 2
    }

    pub fn set_client_unit(&mut self, texture: u32) -> bool {
        let unit = texture.wrapping_sub(g::TEXTURE0) as usize;
        self.client_unit = unit;
        unit < 2
    }

    /// The stack `glMatrixMode` selected (`None`: a texture unit above 1, or an unknown mode).
    pub fn stack_mut(&mut self) -> Option<&mut MatrixStack> {
        match self.matrix_mode {
            g::MODELVIEW => Some(&mut self.modelview),
            g::PROJECTION => Some(&mut self.projection),
            g::TEXTURE => self.texture.get_mut(self.active_unit),
            _ => None,
        }
    }

    pub fn stack(&self) -> Option<&MatrixStack> {
        match self.matrix_mode {
            g::MODELVIEW => Some(&self.modelview),
            g::PROJECTION => Some(&self.projection),
            g::TEXTURE => self.texture.get(self.active_unit),
            _ => None,
        }
    }

    /// Bit `i` set when `GL_LIGHTi` is on.
    pub fn lights_on(&self) -> u8 {
        (0..8).fold(0u8, |m, i| if self.cap(g::LIGHT0 + i) { m | 1 << i } else { m })
    }

    pub fn texgen_on(&self) -> [bool; 4] {
        [self.cap(g::TEXTURE_GEN_S), self.cap(g::TEXTURE_GEN_T), self.cap(g::TEXTURE_GEN_R), self.cap(g::TEXTURE_GEN_Q)]
    }

    /// The shader flag word of a draw (see `emu.wgsl`): fog mode, radial fog, alpha-test code, which attributes come from the vertices,
    /// lighting and texture-coordinate generation.
    pub fn flags(&self, from_vertex: VertexInputs) -> u32 {
        let mut f = self.fog.shader_mode(self.fog_enabled());
        if self.fog.radial {
            f |= FLAG_RADIAL;
        }
        if self.fog_enabled() && self.fog.mode == g::FOG_CURVE {
            f |= FLAG_FOG_CURVE;
        }
        let alpha = alpha_code(self.alpha_test(), self.alpha_func);
        f |= alpha << FLAG_ALPHA_SHIFT;
        // (PERF-RAIN: the fragment stage may discard on the colour x texture 0 alpha before it samples the lightmap; only a test that keeps
        // larger alphas (GREATER, GEQUAL) can use it)
        if (alpha == 5 || alpha == 7) && early_alpha() {
            f |= FLAG_EARLY_ALPHA;
            EARLY_ALPHA_DRAWS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        if from_vertex.color {
            f |= FLAG_VERTEX_COLOR;
        }
        if from_vertex.uv0 {
            f |= FLAG_VERTEX_UV0;
        }
        if from_vertex.uv1 {
            f |= FLAG_VERTEX_UV1;
        }
        if from_vertex.normal {
            f |= FLAG_VERTEX_NORMAL;
        }
        f |= light_flags(self.cap(g::LIGHTING), self.light.tracks(), self.cap(g::COLOR_MATERIAL), self.cap(g::NORMALIZE), self.cap(g::RESCALE_NORMAL));
        f |= self.texgen.flags(self.texgen_on());
        if self.hdr_emissive {
            f |= FLAG_HDR_EMISSIVE;
        }
        f
    }

    /// The matrices a draw uses: `(projection, modelview, texture 0, texture 1)`.
    pub fn matrices(&self) -> [Mat4; 4] {
        [*self.projection.top(), *self.modelview.top(), *self.texture[0].top(), *self.texture[1].top()]
    }
}

pub const FLAG_RADIAL: u32 = 1 << 2;
pub const FLAG_ALPHA_SHIFT: u32 = 3;
pub const FLAG_VERTEX_COLOR: u32 = 1 << 6;
pub const FLAG_VERTEX_UV0: u32 = 1 << 7;
pub const FLAG_VERTEX_UV1: u32 = 1 << 8;
/// The normal comes from the vertices (else the current normal, in the push constants).
pub const FLAG_VERTEX_NORMAL: u32 = 1 << 9;
pub const FLAG_LIGHTING: u32 = 1 << 10;
/// `GL_COLOR_MATERIAL` ties the ambient / diffuse / emission material to the colour.
pub const FLAG_CM_AMBIENT: u32 = 1 << 11;
pub const FLAG_CM_DIFFUSE: u32 = 1 << 12;
pub const FLAG_CM_EMISSION: u32 = 1 << 13;
pub const FLAG_NORMALIZE: u32 = 1 << 14;
pub const FLAG_RESCALE: u32 = 1 << 15;
/// `GL_TEXTURE_GEN_S` .. `_Q` are on: bits 16..19; the coordinate is eye-linear (else object-linear): bits 20..23.
pub const FLAG_TEXGEN_S: u32 = 1 << 16;
pub const FLAG_TEXGEN_EYE_S: u32 = 1 << 20;
/// The fragment is plain white (the logic-op passes): no texture, no fog, no alpha test.
pub const FLAG_SOLID: u32 = 1 << 24;
/// The fragment stage tests the alpha of colour x texture 0 first (see [`early_alpha`]); set only with the alpha test GREATER / GEQUAL.
pub const FLAG_EARLY_ALPHA: u32 = 1 << 26;
/// Bits 27..30 of the flag word: the sample count of the target the draw goes into (0 = single-sample); set when the push constants are bound (F2b).
pub const FLAG_SAMPLES_SHIFT: u32 = 27;
/// With the linear fog mode: the fog amount is the custom curve's at distance / end (VK-FOG).
pub const FLAG_FOG_CURVE: u32 = 1 << 25;
/// HDR: the fragment's colour, clamped to 0..1, is scaled by `HDR_EMISSIVE` of `emu.wgsl` (above paper white in the RGBA16F frame). Never set while
/// the frame is the 8-bit one.
pub const FLAG_HDR_EMISSIVE: u32 = 1 << 31;
/// What a draw whose vertices are already in clip space (the expanded lines) leaves out: fog, lighting, texture-coordinate generation.
pub const FLAGS_NOT_IN_CLIP_SPACE: u32 = 3
    | FLAG_FOG_CURVE
    | FLAG_RADIAL
    | FLAG_LIGHTING
    | FLAG_CM_AMBIENT
    | FLAG_CM_DIFFUSE
    | FLAG_CM_EMISSION
    | FLAG_NORMALIZE
    | FLAG_RESCALE
    | (15 * FLAG_TEXGEN_S)
    | (15 * FLAG_TEXGEN_EYE_S);

/// Which attributes a draw takes from its vertices (the rest come from the current values in the push constants).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VertexInputs {
    pub color: bool,
    pub uv0: bool,
    pub uv1: bool,
    pub normal: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_are_the_gl_defaults() {
        let s = GlState::default();
        assert_eq!((s.blend_src, s.blend_dst), (g::ONE, g::ZERO));
        assert_eq!(s.depth_func, g::LESS);
        assert!(s.depth_mask && !s.depth_test() && !s.blend() && !s.cull());
        assert_eq!(s.cull_mode, g::BACK);
        assert_eq!(s.color, [1.0; 4]);
        assert_eq!(s.normal, [0.0, 0.0, 1.0]);
        assert_eq!(s.fog.mode, g::EXP);
        assert_eq!(s.fog.density, 1.0);
        assert_eq!(s.matrix_mode, g::MODELVIEW);
    }

    #[test]
    fn every_tracked_capability_has_its_own_bit() {
        let caps = [
            g::BLEND,
            g::ALPHA_TEST,
            g::DEPTH_TEST,
            g::CULL_FACE,
            g::LIGHTING,
            g::FOG,
            g::COLOR_MATERIAL,
            g::NORMALIZE,
            g::RESCALE_NORMAL,
            g::POLYGON_OFFSET_FILL,
            g::SCISSOR_TEST,
            g::STENCIL_TEST,
            g::COLOR_LOGIC_OP,
            g::TEXTURE_GEN_S,
            g::TEXTURE_GEN_T,
            g::TEXTURE_GEN_R,
            g::TEXTURE_GEN_Q,
            0x4000,
            0x4001,
            0x4002,
            0x4003,
            0x4004,
            0x4005,
            0x4006,
            0x4007,
        ];
        for (i, &on) in caps.iter().enumerate() {
            let mut s = GlState::default();
            s.set_cap(on, true);
            for (j, &c) in caps.iter().enumerate() {
                assert_eq!(s.cap(c), i == j, "enabling {on:#x} changed {c:#x}");
            }
            s.set_cap(on, false);
            assert!(caps.iter().all(|&c| !s.cap(c)), "disabling {on:#x} left a bit");
        }
        // an untracked one stays off
        let mut s = GlState::default();
        s.set_cap(0xFFFF, true);
        assert!(!s.cap(0xFFFF));
    }

    #[test]
    fn texture_2d_is_per_unit() {
        let mut s = GlState::default();
        s.set_cap(g::TEXTURE_2D, true);
        assert!(s.cap(g::TEXTURE_2D) && s.tex2d == [true, false]);
        assert!(s.set_active_unit(g::TEXTURE1));
        assert!(!s.cap(g::TEXTURE_2D));
        s.set_cap(g::TEXTURE_2D, true);
        assert_eq!(s.tex2d, [true, true]);
        s.set_active_unit(g::TEXTURE0);
        s.set_cap(g::TEXTURE_2D, false);
        assert_eq!(s.tex2d, [false, true]);
        // a unit the emulator does not have is refused, and its enables are not recorded on another unit
        assert!(!s.set_active_unit(g::TEXTURE0 + 2));
        s.set_cap(g::TEXTURE_2D, true);
        assert_eq!(s.tex2d, [false, true]);
        assert!(!s.cap(g::TEXTURE_2D));
        assert!(s.stack_mut().is_some(), "the modelview stack is still the mode");
        s.matrix_mode = g::TEXTURE;
        assert!(s.stack_mut().is_none(), "no texture matrix on a unit that does not exist");
    }

    #[test]
    fn the_matrix_mode_picks_the_stack_and_the_texture_unit() {
        let mut s = GlState { matrix_mode: g::PROJECTION, ..GlState::default() };
        s.stack_mut().unwrap().mult(&Mat4::translate(1.0, 0.0, 0.0));
        s.matrix_mode = g::TEXTURE;
        s.set_active_unit(g::TEXTURE1);
        s.stack_mut().unwrap().mult(&Mat4::scale(0.5, 0.5, 0.5));
        let [p, mv, t0, t1] = s.matrices();
        assert_eq!(p.0[12], 1.0);
        assert_eq!(mv, Mat4::IDENTITY);
        assert_eq!(t0, Mat4::IDENTITY);
        assert_eq!(t1.0[0], 0.5);
    }

    #[test]
    fn fog_factors_follow_the_gl_formulas() {
        let lin = Fog { mode: g::LINEAR, start: 10.0, end: 20.0, ..Fog::default() };
        assert_eq!(lin.factor(5.0), 1.0);
        assert_eq!(lin.factor(10.0), 1.0);
        assert_eq!(lin.factor(15.0), 0.5);
        assert_eq!(lin.factor(20.0), 0.0);
        assert_eq!(lin.factor(99.0), 0.0);
        assert_eq!(lin.inv_range(), 0.1);
        let exp = Fog { mode: g::EXP, density: 0.5, ..Fog::default() };
        assert!((exp.factor(2.0) - (-1.0f32).exp()).abs() < 1e-6);
        let exp2 = Fog { mode: g::EXP2, density: 0.5, ..Fog::default() };
        assert!((exp2.factor(2.0) - (-1.0f32).exp()).abs() < 1e-6);
        assert!((exp2.factor(4.0) - (-4.0f32).exp()).abs() < 1e-6);
        assert_eq!(exp.factor(0.0), 1.0);
        // an empty linear range must not divide by zero on the GPU
        assert_eq!(Fog { mode: g::LINEAR, start: 3.0, end: 3.0, ..Fog::default() }.inv_range(), 0.0);
    }

    #[test]
    fn the_fog_mode_for_the_shader_is_zero_when_fog_is_off() {
        let f = Fog { mode: g::LINEAR, ..Fog::default() };
        assert_eq!(f.shader_mode(false), 0);
        assert_eq!(f.shader_mode(true), 1);
        assert_eq!(Fog { mode: g::EXP, ..f }.shader_mode(true), 2);
        assert_eq!(Fog { mode: g::EXP2, ..f }.shader_mode(true), 3);
        assert_eq!(Fog { mode: 0x1234, ..f }.shader_mode(true), 0);
        // the curve is the linear mode with a flag of its own
        assert_eq!(Fog { mode: g::FOG_CURVE, ..f }.shader_mode(true), 1);
        assert_eq!(Fog { mode: g::FOG_CURVE, ..f }.shader_mode(false), 0);
    }

    #[test]
    fn the_fog_curve_flag_is_set_only_for_the_curve_mode_with_fog_on() {
        let mut s = GlState::default();
        s.fog.mode = g::FOG_CURVE;
        assert_eq!(s.flags(VertexInputs::default()) & FLAG_FOG_CURVE, 0, "fog is off");
        s.set_cap(g::FOG, true);
        let f = s.flags(VertexInputs::default());
        assert_eq!((f & 3, f & FLAG_FOG_CURVE), (1, FLAG_FOG_CURVE));
        s.fog.mode = g::LINEAR;
        assert_eq!(s.flags(VertexInputs::default()) & FLAG_FOG_CURVE, 0);
        // the expanded lines leave it out with the rest of the fog
        assert_eq!(FLAGS_NOT_IN_CLIP_SPACE & FLAG_FOG_CURVE, FLAG_FOG_CURVE);
    }

    #[test]
    fn the_early_alpha_flag_is_set_only_for_the_tests_that_keep_the_larger_alphas() {
        // (the global switch is not toggled here: other tests read it; the flag must follow it for GREATER / GEQUAL and never appear for the rest)
        let mut s = GlState::default();
        s.set_cap(g::ALPHA_TEST, true);
        for (func, code) in [(g::NEVER, 1), (g::LESS, 2), (g::EQUAL, 3), (g::LEQUAL, 4), (g::GREATER, 5), (g::NOTEQUAL, 6), (g::GEQUAL, 7)] {
            s.alpha_func = func;
            let f = s.flags(VertexInputs::default());
            assert_eq!((f >> FLAG_ALPHA_SHIFT) & 7, code);
            assert_eq!(f & FLAG_EARLY_ALPHA != 0, early_alpha() && (code == 5 || code == 7), "func {func:#x}");
        }
        s.set_cap(g::ALPHA_TEST, false);
        assert_eq!(s.flags(VertexInputs::default()) & FLAG_EARLY_ALPHA, 0, "no alpha test");
    }

    /// The rule of `early_alpha` in `emu.wgsl`, in `f32`: the fragment is discarded before the lightmap lookup.
    fn early_discard(a0: f32, alpha_ref: f32) -> bool {
        a0 >= 0.0 && a0 < alpha_ref - alpha_ref.abs() * 0.001
    }

    #[test]
    fn the_early_alpha_rule_only_discards_what_the_test_would_discard_for_any_lightmap_alpha() {
        // the final alpha is `a0 * l` with the lightmap's `l` in [0, 1]: when the rule discards, neither GREATER nor GEQUAL keeps it, for any `l`
        let mut x = 0x2545F491u32;
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as f32 / u32::MAX as f32
        };
        let mut discarded = 0;
        for i in 0..2_000_000 {
            // (references round the game's 0.1 / 0.01 and 0 and negatives, alphas round the reference and over the whole range)
            let r = match i % 5 {
                0 => 0.1,
                1 => 0.01,
                2 => 0.0,
                3 => next() * 2.0 - 1.0,
                _ => next(),
            };
            let a0 = match i % 3 {
                0 => r * (0.99 + next() * 0.02),
                1 => next() * 1.2 - 0.1,
                _ => f32::from_bits(r.to_bits().wrapping_add(i as u32 % 9).wrapping_sub(4)),
            };
            if !early_discard(a0, r) {
                continue;
            }
            discarded += 1;
            for l in [0.0, 1.0, next(), next(), 1.0 - f32::EPSILON, f32::from_bits(1.0f32.to_bits() + 1)] {
                // (the last `l` is one ulp over 1: filtering that rounds up must not matter either)
                let a = a0 * l;
                // (a < r fails GREATER (keeps a > r) and GEQUAL (keeps a >= r))
                assert!(a < r, "a0 {a0} ref {r} l {l}");
            }
        }
        assert!(discarded > 100_000, "the rule must discard something: {discarded}");
        // what it keeps: an alpha at or over the reference, a negative one, a reference of 0
        assert!(!early_discard(0.1, 0.1) && !early_discard(0.5, 0.1) && !early_discard(-0.2, 0.1) && !early_discard(0.0, 0.0));
        assert!(early_discard(0.0, 0.1) && early_discard(0.05, 0.1));
    }

    #[test]
    fn the_alpha_test_codes() {
        assert_eq!(alpha_code(false, g::GREATER), 0);
        assert_eq!(alpha_code(true, g::ALWAYS), 0);
        assert_eq!(alpha_code(true, g::NEVER), 1);
        assert_eq!(alpha_code(true, g::LESS), 2);
        assert_eq!(alpha_code(true, g::EQUAL), 3);
        assert_eq!(alpha_code(true, g::LEQUAL), 4);
        assert_eq!(alpha_code(true, g::GREATER), 5);
        assert_eq!(alpha_code(true, g::NOTEQUAL), 6);
        assert_eq!(alpha_code(true, g::GEQUAL), 7);
    }

    #[test]
    fn the_flag_word_packs_fog_alpha_and_the_attribute_sources() {
        let mut s = GlState::default();
        assert_eq!(s.flags(VertexInputs::default()), 0);
        s.set_cap(g::FOG, true);
        s.fog.mode = g::LINEAR;
        s.fog.radial = true;
        s.set_cap(g::ALPHA_TEST, true);
        s.alpha_func = g::GREATER;
        let f = s.flags(VertexInputs { color: true, uv0: false, uv1: true, normal: false });
        assert_eq!(f & 3, 1);
        assert_ne!(f & FLAG_RADIAL, 0);
        assert_eq!((f >> FLAG_ALPHA_SHIFT) & 7, 5);
        assert_ne!(f & FLAG_VERTEX_COLOR, 0);
        assert_eq!(f & FLAG_VERTEX_UV0, 0);
        assert_ne!(f & FLAG_VERTEX_UV1, 0);
        // the fields do not overlap
        // (GREATER: the early alpha test's bit comes with the option)
        let early = if early_alpha() { FLAG_EARLY_ALPHA } else { 0 };
        assert_eq!(f, 1 | FLAG_RADIAL | (5 << FLAG_ALPHA_SHIFT) | FLAG_VERTEX_COLOR | FLAG_VERTEX_UV1 | early);
    }

    fn tess_arrays(base: usize) -> Arrays {
        let a = |size, ty, off| ClientArray { enabled: true, size, ty, stride: 32, ptr: base + off };
        Arrays {
            vertex: a(3, g::FLOAT, 0),
            tex: [a(2, g::FLOAT, OFF_UV0), a(2, g::SHORT, OFF_UV1)],
            color: a(4, g::UNSIGNED_BYTE, OFF_COLOR),
            normal: a(0, g::BYTE, OFF_NORMAL),
        }
    }

    #[test]
    fn the_tesselators_arrays_are_recognised() {
        let a = tess_arrays(0x1000);
        assert_eq!(
            a.classify(),
            Ok(Some(ArrayLayout { base: 0x1000, color: true, uv0: true, uv1: true, normal: true }))
        );
        // without the optional ones
        let mut b = tess_arrays(0x2000);
        b.color.enabled = false;
        b.tex[1].enabled = false;
        b.normal.enabled = false;
        assert_eq!(b.classify(), Ok(Some(ArrayLayout { base: 0x2000, color: false, uv0: true, uv1: false, normal: false })));
        // no vertex array: nothing to draw
        b.vertex.enabled = false;
        assert_eq!(b.classify(), Ok(None));
    }

    #[test]
    fn arrays_that_are_not_the_tesselators_are_refused() {
        let ok = tess_arrays(0x1000);
        let mut a = ok;
        a.vertex.stride = 12;
        assert!(a.classify().is_err());
        let mut a = ok;
        a.vertex.size = 2;
        assert!(a.classify().is_err());
        let mut a = ok;
        a.tex[0].ptr += 4;
        assert!(a.classify().is_err());
        let mut a = ok;
        a.tex[1].ty = g::FLOAT;
        assert!(a.classify().is_err());
        let mut a = ok;
        a.color.stride = 16;
        assert!(a.classify().is_err());
        let mut a = ok;
        a.normal.ptr += 1;
        assert!(a.classify().is_err());
        let mut a = ok;
        a.color.size = 3;
        assert!(a.classify().is_err());
    }

    #[test]
    fn only_the_stencil_and_the_lights_beyond_two_are_not_drawn() {
        for c in [g::STENCIL_TEST, 0x4002, 0x4007] {
            assert!(cap_not_drawn(c).is_some(), "{c:#x}");
        }
        for c in [g::LIGHTING, g::COLOR_MATERIAL, g::POLYGON_OFFSET_FILL, g::COLOR_LOGIC_OP, g::TEXTURE_GEN_S, g::TEXTURE_GEN_Q, 0x4000, 0x4001] {
            assert!(cap_not_drawn(c).is_none(), "{c:#x}");
        }
        for c in [g::BLEND, g::ALPHA_TEST, g::DEPTH_TEST, g::CULL_FACE, g::FOG, g::TEXTURE_2D, g::NORMALIZE, g::RESCALE_NORMAL, g::SCISSOR_TEST] {
            assert!(cap_not_drawn(c).is_none(), "{c:#x}");
        }
    }

    #[test]
    fn lighting_and_texgen_set_their_flag_bits() {
        let mut s = GlState::default();
        s.set_cap(g::LIGHTING, true);
        s.set_cap(g::COLOR_MATERIAL, true);
        s.set_cap(g::RESCALE_NORMAL, true);
        s.set_cap(g::TEXTURE_GEN_T, true);
        s.set_cap(g::TEXTURE_GEN_Q, true);
        let f = s.flags(VertexInputs { normal: true, ..VertexInputs::default() });
        assert_eq!(f, FLAG_VERTEX_NORMAL | FLAG_LIGHTING | FLAG_CM_AMBIENT | FLAG_CM_DIFFUSE | FLAG_RESCALE | (FLAG_TEXGEN_S << 1) | (FLAG_TEXGEN_EYE_S << 1) | (FLAG_TEXGEN_S << 3) | (FLAG_TEXGEN_EYE_S << 3));
        s.set_cap(g::LIGHT0, true);
        s.set_cap(g::LIGHT0 + 1, true);
        assert_eq!(s.lights_on(), 0b11);
        assert_eq!(s.texgen_on(), [false, true, false, true]);
    }

    #[test]
    fn the_flag_bits_do_not_overlap() {
        let all = [
            3,
            FLAG_RADIAL,
            7 << FLAG_ALPHA_SHIFT,
            FLAG_VERTEX_COLOR,
            FLAG_VERTEX_UV0,
            FLAG_VERTEX_UV1,
            FLAG_VERTEX_NORMAL,
            FLAG_LIGHTING,
            FLAG_CM_AMBIENT,
            FLAG_CM_DIFFUSE,
            FLAG_CM_EMISSION,
            FLAG_NORMALIZE,
            FLAG_RESCALE,
            15 * FLAG_TEXGEN_S,
            15 * FLAG_TEXGEN_EYE_S,
            FLAG_SOLID,
        ];
        let mut seen = 0u32;
        for f in all {
            assert_eq!(seen & f, 0, "{f:#x} overlaps");
            seen |= f;
        }
    }
}
