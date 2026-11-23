//! The data of the native particle pass (slice VK12) and the pure functions the shader mirrors: the per-particle [`Instance`] record,
//! the per-frame [`FrameState`] (matrices, billboard vectors, fog, lightmap), the draw runs, and CPU references for the billboard
//! corners, the reverse-Z mapping, the fog and the lightmap lookup (the unit tests check the shader's formulas against these, and the
//! lavapipe tests check the shader against the pictures).

/// The textures a particle draw samples. The client maps its layers to these (`Surface`): layer 0 the particle sheet, 1 the block
/// atlas, 2 the items atlas, 3 the lit particles' own textures.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum TextureSlot {
    /// `textures/particle/particles.png`.
    Sheet = 0,
    /// The blocks atlas.
    Blocks = 1,
    /// The items atlas.
    Items = 2,
    /// `textures/entity/explosion.png`.
    Explosion = 3,
    /// `textures/particle/footprint.png`.
    Footprint = 4,
    /// ATM-2 (not vanilla): the biome atmosphere's content atlas (the pack particles' strips, shelf-packed).
    Content = 5,
}

impl TextureSlot {
    pub const COUNT: usize = 6;
    pub const ALL: [TextureSlot; 6] = [TextureSlot::Sheet, TextureSlot::Blocks, TextureSlot::Items, TextureSlot::Explosion, TextureSlot::Footprint, TextureSlot::Content];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn from_index(i: u8) -> Option<TextureSlot> {
        Self::ALL.get(i as usize).copied()
    }
}

/// How an [`Instance`] is laid out in space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Shape {
    /// A camera-facing quad: corners `pos +- (dx, dy, dz) * size +- (forwards, 0, sideways) * size` (vanilla's `Particle.render`).
    Billboard = 0,
    /// A flat quad on the ground, `pos.x +- size`, `pos.z +- size` (the footprint).
    Ground = 1,
}

/// The `flags` bits of an [`Instance`]: bit 0 the shape, bit 1 "has its own lightmap coordinate" (else the frame's current one).
pub const FLAG_SHAPE_MASK: u32 = 1;
pub const FLAG_HAS_LIGHT: u32 = 2;
/// ATM-2 (not vanilla): the billboard is turned in its plane by the angle in bits 16..31 of the flags (`ROT_STEPS` steps of a full turn).
/// Vanilla particles never set it, so their corners are the old ones.
pub const FLAG_ROTATED: u32 = 4;
/// ATM-2: the instance is drawn with the additive pipeline; its fog fades it out (towards black) instead of mixing in the fog colour.
pub const FLAG_ADDITIVE: u32 = 8;
/// The angle's resolution: 65536 steps of a full turn.
pub const ROT_STEPS: f32 = 65536.0;

/// One particle as the GPU gets it: 44 bytes (the GL path builds 4 vertices of 32 bytes = 128 bytes per particle on the CPU every frame).
/// The vertex shader builds the quad's corners from it.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct Instance {
    /// The interpolated position relative to the camera (`last + (pos - last) * tickDelta - camera`, as `Particle.render` takes it).
    pub pos: [f32; 3],
    /// The quad's half size in blocks (`0.1 * size` for a billboard, 0.125 for the footprint).
    pub half: f32,
    /// `[uA, uB, vA, vB]`: corner 0 has `(uA, vB)`, 1 `(uA, vA)`, 2 `(uB, vA)`, 3 `(uB, vB)` for a billboard (the vertex order of vanilla's
    /// `render`); the ground quad takes `(uA, vB), (uB, vB), (uB, vA), (uA, vA)`.
    pub uv: [f32; 4],
    /// The vertex colour as vanilla's `Tesselator.color` leaves it (RGBA bytes).
    pub color: [u8; 4],
    /// The lightmap coordinate (`skyLight << 20 | blockLight << 4`): the low 16 bits are x (block), the high 16 bits y (sky). Only read with
    /// [`FLAG_HAS_LIGHT`].
    pub light: u32,
    pub flags: u32,
}

impl Instance {
    pub const SIZE: usize = 44;

    pub fn new(pos: [f32; 3], half: f32, uv: [f32; 4], color: [u8; 4], light: Option<i32>, shape: Shape) -> Instance {
        Instance {
            pos,
            half,
            uv,
            color,
            light: light.unwrap_or(0) as u32,
            flags: shape as u32 | if light.is_some() { FLAG_HAS_LIGHT } else { 0 },
        }
    }

    pub fn shape(&self) -> Shape {
        if self.flags & FLAG_SHAPE_MASK == 0 {
            Shape::Billboard
        } else {
            Shape::Ground
        }
    }

    /// The same instance turned by `radians` in the billboard plane (ATM-2).
    pub fn with_rotation(mut self, radians: f32) -> Instance {
        let turns = (radians / std::f32::consts::TAU).rem_euclid(1.0);
        let step = ((turns * ROT_STEPS) as u32).min(65535);
        self.flags = (self.flags & 0xFFFF) | FLAG_ROTATED | (step << 16);
        self
    }

    /// The angle of [`with_rotation`](Self::with_rotation) in radians (0 without the flag).
    pub fn rotation(&self) -> f32 {
        if self.flags & FLAG_ROTATED == 0 {
            0.0
        } else {
            (self.flags >> 16) as f32 * (std::f32::consts::TAU / ROT_STEPS)
        }
    }

    /// The lightmap coordinate, or None when the particle takes the frame's current one.
    pub fn own_light(&self) -> Option<i32> {
        (self.flags & FLAG_HAS_LIGHT != 0).then_some(self.light as i32)
    }

    /// The bytes the vertex buffer holds (little endian, the field order of the struct).
    pub fn write_to(&self, out: &mut [u8]) {
        let out = &mut out[..Self::SIZE];
        let mut at = 0;
        let mut put = |b: &[u8]| {
            out[at..at + b.len()].copy_from_slice(b);
            at += b.len();
        };
        for v in self.pos {
            put(&v.to_le_bytes());
        }
        put(&self.half.to_le_bytes());
        for v in self.uv {
            put(&v.to_le_bytes());
        }
        put(&self.color);
        put(&self.light.to_le_bytes());
        put(&self.flags.to_le_bytes());
    }

    /// The inverse of [`write_to`](Self::write_to).
    pub fn read_from(b: &[u8]) -> Instance {
        let f = |i: usize| f32::from_le_bytes(b[i..i + 4].try_into().unwrap_or([0; 4]));
        let u = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap_or([0; 4]));
        Instance {
            pos: [f(0), f(4), f(8)],
            half: f(12),
            uv: [f(16), f(20), f(24), f(28)],
            color: [b[32], b[33], b[34], b[35]],
            light: u(36),
            flags: u(40),
        }
    }
}

/// How a run blends (ATM-2): vanilla's `SRC_ALPHA, ONE_MINUS_SRC_ALPHA`, or additive (`SRC_ALPHA, ONE`) for glows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RunBlend {
    #[default]
    Alpha,
    Additive,
}

/// A run of consecutive instances drawn with one texture and one blend (one draw call).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    pub texture: TextureSlot,
    pub first: u32,
    pub count: u32,
    pub blend: RunBlend,
}

/// The particles of one frame in draw order: one instance array and the runs over it. The client's `ParticleSink` fills it; consecutive
/// pushes with the same texture extend the run, so layers 0 to 2 are one draw each and the lit layer (explosions, footprints) keeps its
/// particle order (blending depends on it).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Batch {
    pub instances: Vec<Instance>,
    pub runs: Vec<Run>,
}

impl Batch {
    pub fn clear(&mut self) {
        self.instances.clear();
        self.runs.clear();
    }

    pub fn push(&mut self, texture: TextureSlot, inst: Instance) {
        self.push_blend(texture, RunBlend::Alpha, inst);
    }

    /// [`push`](Self::push) with a blend: a change of texture or blend starts a new run. An additive instance gets [`FLAG_ADDITIVE`].
    pub fn push_blend(&mut self, texture: TextureSlot, blend: RunBlend, mut inst: Instance) {
        if blend == RunBlend::Additive {
            inst.flags |= FLAG_ADDITIVE;
        }
        let at = self.instances.len() as u32;
        self.instances.push(inst);
        match self.runs.last_mut() {
            Some(r) if r.texture == texture && r.blend == blend && r.first + r.count == at => r.count += 1,
            _ => self.runs.push(Run { texture, first: at, count: 1, blend }),
        }
    }

    pub fn len(&self) -> usize {
        self.instances.len()
    }

    pub fn is_empty(&self) -> bool {
        self.instances.is_empty()
    }
}

/// The fog mode (`GL_FOG_MODE`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum FogMode {
    Off = 0,
    Linear = 1,
    Exp = 2,
    Exp2 = 3,
    /// VK-FOG (not vanilla): the amount from the custom curve (`fog_curve`) at coordinate / `end`.
    Curve = 4,
}

/// The fixed-function fog of the frame when the particles are drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fog {
    pub mode: FogMode,
    pub start: f32,
    pub end: f32,
    pub density: f32,
    pub color: [f32; 4],
    /// `GL_FOG_DISTANCE_MODE_NV = GL_EYE_RADIAL_NV`: the distance is the eye-space length, not the depth.
    pub radial: bool,
}

impl Fog {
    pub const OFF: Fog = Fog { mode: FogMode::Off, start: 0.0, end: 1.0, density: 1.0, color: [0.0; 4], radial: false };

    /// The fog factor (1 = no fog) at the fog coordinate `c` (GL: `(end - c) / (end - start)`, `e^-(d c)`, `e^-(d c)^2`, clamped).
    pub fn factor(&self, c: f32) -> f32 {
        match self.mode {
            FogMode::Off => 1.0,
            FogMode::Linear => ((self.end - c) / (self.end - self.start)).clamp(0.0, 1.0),
            FogMode::Exp => (-self.density * c).exp().clamp(0.0, 1.0),
            FogMode::Exp2 => (-(self.density * c) * (self.density * c)).exp().clamp(0.0, 1.0),
            FogMode::Curve => crate::fog_curve::current().factor(c / self.end).clamp(0.0, 1.0),
        }
    }
}

/// The billboard vectors of the camera (`ActiveRenderInfo`: `dx dy dz forwards sideways`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub dx: f32,
    pub dy: f32,
    pub dz: f32,
    pub forwards: f32,
    pub sideways: f32,
}

/// Everything about the frame the particle shader reads that is not per particle.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameState {
    /// OpenGL's `GL_MODELVIEW_MATRIX` and `GL_PROJECTION_MATRIX` at the particle pass (column major). The vertices are relative to the
    /// camera, so the modelview holds the rotation (and the view bobbing).
    pub modelview: [f32; 16],
    pub projection: [f32; 16],
    pub view: View,
    pub fog: Fog,
    /// The 16 x 16 lightmap as the client uploads it (ARGB, x = block light, y = sky light).
    pub lightmap: [u32; 256],
    /// The lightmap coordinate a particle without its own takes (the unit's current texture coordinate: the footprint).
    pub current_light: u32,
}

impl FrameState {
    /// The bytes of the uniform block: the layout of `Frame` in `particle.wgsl`.
    pub fn uniform_bytes(&self) -> [u8; UNIFORM_SIZE] {
        let mut out = [0u8; UNIFORM_SIZE];
        let mut at = 0usize;
        let mut put_f = |v: f32| {
            out[at..at + 4].copy_from_slice(&v.to_le_bytes());
            at += 4;
        };
        for v in self.modelview {
            put_f(v);
        }
        for v in self.projection {
            put_f(v);
        }
        for v in self.fog.color {
            put_f(v);
        }
        put_f(self.fog.mode as u32 as f32);
        put_f(self.fog.start);
        put_f(self.fog.end);
        put_f(self.fog.density);
        for v in [self.view.dx, self.view.dy, self.view.dz, self.view.forwards] {
            put_f(v);
        }
        for v in [self.view.sideways, 0.0, 0.0, 0.0] {
            put_f(v);
        }
        let mut put_u = |v: u32| {
            out[at..at + 4].copy_from_slice(&v.to_le_bytes());
            at += 4;
        };
        put_u(u32::from(self.fog.radial));
        put_u(self.current_light);
        put_u(0);
        put_u(0);
        for px in self.lightmap {
            put_u(px);
        }
        debug_assert_eq!(at, UNIFORM_OFF_CURVE);
        if self.fog.mode == FogMode::Curve {
            out[UNIFORM_OFF_CURVE..UNIFORM_OFF_ATMOS].copy_from_slice(&crate::fog_curve::current().pack_bytes());
        }
        out
    }
}

/// The size of the uniform block: 2 matrices, the fog colour, the fog parameters, two view vectors, the flags, 256 lightmap texels and the fog
/// curve's 16 points (VK-FOG; zero unless the fog mode is the curve).
pub const UNIFORM_SIZE: usize = UNIFORM_OFF_ATMOS + crate::atmos::BYTES;
/// Where the atmosphere block is (`Frame.atm`, ATM-4; zeros = off). `uniform_bytes` leaves it zero: the pass writes the frame's block when it records (`crate::atmos::put_current`).
pub const UNIFORM_OFF_ATMOS: usize = UNIFORM_OFF_CURVE + crate::fog_curve::PACKED_BYTES;
/// The byte offset of `misc.z` in the uniform block: nonzero makes the vertex shader write forward depth (the World Studio's buffer: near 0, far 1,
/// tested `LESS_OR_EQUAL`) instead of the game's reverse-Z.
pub const UNIFORM_OFF_FORWARD: usize = 64 * 2 + 16 * 4 + 8;
/// Where the fog curve's points start in the block.
pub const UNIFORM_OFF_CURVE: usize = 64 * 2 + 16 * 4 + 16 + 256 * 4;

// ------------------------------------------------------------------------------------------------------------- references

/// The four corners of an [`Instance`] relative to the camera, in vertex order (what the vertex shader computes), f32 as the shader.
pub fn corners(inst: &Instance, view: &View) -> [[f32; 3]; 4] {
    let h = inst.half;
    let [px, py, pz] = inst.pos;
    match inst.shape() {
        Shape::Billboard => {
            const S: [f32; 4] = [-1.0, -1.0, 1.0, 1.0];
            const T: [f32; 4] = [-1.0, 1.0, 1.0, -1.0];
            let rotated = inst.flags & FLAG_ROTATED != 0;
            let (sn, cs) = inst.rotation().sin_cos();
            std::array::from_fn(|i| {
                let (mut s, mut t) = (S[i], T[i]);
                if rotated {
                    (s, t) = (s * cs - t * sn, s * sn + t * cs);
                }
                [
                    px + s * view.dx * h + t * view.forwards * h,
                    py + t * view.dy * h,
                    pz + s * view.dz * h + t * view.sideways * h,
                ]
            })
        }
        Shape::Ground => {
            const GX: [f32; 4] = [-1.0, 1.0, 1.0, -1.0];
            const GZ: [f32; 4] = [1.0, 1.0, -1.0, -1.0];
            std::array::from_fn(|i| [px + GX[i] * h, py, pz + GZ[i] * h])
        }
    }
}

/// The texture coordinates of corner `i` of an [`Instance`] (the order of [`corners`]).
pub fn corner_uv(inst: &Instance, i: usize) -> [f32; 2] {
    let [ua, ub, va, vb] = inst.uv;
    match inst.shape() {
        Shape::Billboard => [[ua, vb], [ua, va], [ub, va], [ub, vb]][i],
        Shape::Ground => [[ua, vb], [ub, vb], [ub, va], [ua, va]][i],
    }
}

/// `m * (v, 1)` for a column-major matrix (OpenGL's layout).
pub fn mul_point(m: &[f32; 16], v: [f32; 3]) -> [f32; 4] {
    std::array::from_fn(|r| m[r] * v[0] + m[4 + r] * v[1] + m[8 + r] * v[2] + m[12 + r])
}

/// OpenGL clip space to the pass' reverse-Z clip space: `z' = (w - z) / 2` so that the depth `z' / w = (1 - ndc_z) / 2` is 1 at the near
/// plane and 0 at the far plane, exactly one minus the depth OpenGL would store (`docs/CLIENT_PERF_VULKAN.md` D3, depth cleared to 0,
/// tested GREATER). x and y stay: the viewport's negative height flips y.
pub fn reverse_z(clip: [f32; 4]) -> [f32; 4] {
    [clip[0], clip[1], (clip[3] - clip[2]) * 0.5, clip[3]]
}

/// The fog coordinate of an eye-space position: `|z|`, or the length with the radial mode.
pub fn fog_coordinate(eye: [f32; 3], radial: bool) -> f32 {
    if radial {
        (eye[0] * eye[0] + eye[1] * eye[1] + eye[2] * eye[2]).sqrt()
    } else {
        eye[2].abs()
    }
}

/// The lightmap colour for a coordinate (`GameRenderer.enableLightMap`: texture matrix scale 1/256 and translate 8, linear filtering): a
/// bilinear lookup at `(block / 16, sky / 16)` in texel units, clamped to the texture. RGB in 0..1.
pub fn lightmap_color(lightmap: &[u32; 256], light: u32) -> [f32; 3] {
    let bl = (light & 0xFFFF) as f32;
    let sk = (light >> 16) as f32;
    let fx = (bl / 16.0).clamp(0.0, 15.0);
    let fy = (sk / 16.0).clamp(0.0, 15.0);
    let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(15), (y0 + 1).min(15));
    let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
    let texel = |x: usize, y: usize| {
        let px = lightmap[y * 16 + x];
        [((px >> 16) & 255) as f32 / 255.0, ((px >> 8) & 255) as f32 / 255.0, (px & 255) as f32 / 255.0]
    };
    let (a, b, c, d) = (texel(x0, y0), texel(x1, y0), texel(x0, y1), texel(x1, y1));
    std::array::from_fn(|i| {
        let top = a[i] + (b[i] - a[i]) * tx;
        let bottom = c[i] + (d[i] - c[i]) * tx;
        top + (bottom - top) * ty
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> View {
        View { dx: 0.6, dy: 0.8, dz: -0.3, forwards: 0.2, sideways: -0.1 }
    }

    fn billboard(pos: [f32; 3], half: f32) -> Instance {
        Instance::new(pos, half, [0.25, 0.5, 0.125, 0.375], [200, 100, 50, 255], Some(0x00F0_00F0), Shape::Billboard)
    }

    #[test]
    fn an_instance_is_44_bytes_and_round_trips() {
        assert_eq!(std::mem::size_of::<Instance>(), Instance::SIZE);
        let i = billboard([1.5, -2.25, 3.0], 0.1);
        let mut b = [0u8; 44];
        i.write_to(&mut b);
        assert_eq!(Instance::read_from(&b), i);
        // the field offsets the vertex layout relies on
        assert_eq!(f32::from_le_bytes(b[12..16].try_into().unwrap()), 0.1);
        assert_eq!(&b[32..36], &[200, 100, 50, 255]);
        assert_eq!(u32::from_le_bytes(b[36..40].try_into().unwrap()), 0x00F0_00F0);
    }

    #[test]
    fn the_light_and_the_shape_live_in_the_flags() {
        let a = billboard([0.0; 3], 1.0);
        assert_eq!((a.shape(), a.own_light()), (Shape::Billboard, Some(0x00F0_00F0)));
        let g = Instance::new([0.0; 3], 0.125, [0.0, 1.0, 0.0, 1.0], [1, 2, 3, 4], None, Shape::Ground);
        assert_eq!((g.shape(), g.own_light()), (Shape::Ground, None));
        // a lightmap coordinate of 0 is a light, not "none"
        assert_eq!(Instance::new([0.0; 3], 1.0, [0.0; 4], [0; 4], Some(0), Shape::Billboard).own_light(), Some(0));
    }

    #[test]
    fn billboard_corners_follow_vanillas_quad() {
        // Particle.render: c0 (-dx-fw, -dy, -dz-sw), c1 (-dx+fw, +dy, -dz+sw), c2 (+dx+fw, +dy, +dz+sw), c3 (+dx-fw, -dy, +dz-sw), all * h
        let (p, h, v) = ([1.0f32, 2.0, 3.0], 0.2f32, view());
        let c = corners(&billboard(p, h), &v);
        let vanilla = |sx: f32, st: f32| [p[0] + sx * v.dx * h + st * v.forwards * h, p[1] + st * v.dy * h, p[2] + sx * v.dz * h + st * v.sideways * h];
        assert_eq!(c[0], vanilla(-1.0, -1.0));
        assert_eq!(c[1], vanilla(-1.0, 1.0));
        assert_eq!(c[2], vanilla(1.0, 1.0));
        assert_eq!(c[3], vanilla(1.0, -1.0));
        // the written-out form of the first corner: var13 - dx * var12 - forwards * var12
        let h = 0.2f32;
        assert_eq!(c[0][0], 1.0 - 0.6 * h - 0.2 * h);
        assert_eq!(c[0][1], 2.0 - 0.8 * h);
        assert_eq!(c[0][2], 3.0 - (-0.3) * h - (-0.1) * h);
    }

    #[test]
    fn the_ground_quad_is_the_footprints() {
        // FootstepParticle.render: (x-h, z+h) (x+h, z+h) (x+h, z-h) (x-h, z-h) at y, uv (0,1) (1,1) (1,0) (0,0)
        let g = Instance::new([10.0, 5.0, -3.0], 0.125, [0.0, 1.0, 0.0, 1.0], [0; 4], None, Shape::Ground);
        let c = corners(&g, &view());
        assert_eq!(c, [[9.875, 5.0, -2.875], [10.125, 5.0, -2.875], [10.125, 5.0, -3.125], [9.875, 5.0, -3.125]]);
        assert_eq!([0, 1, 2, 3].map(|i| corner_uv(&g, i)), [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]]);
    }

    #[test]
    fn billboard_uvs_follow_the_vertex_order() {
        let b = billboard([0.0; 3], 1.0);
        // Particle.render: (u1, v1) (u1, v0) (u0, v0) (u0, v1) = uA = u1, uB = u0, vA = v0, vB = v1
        assert_eq!([0, 1, 2, 3].map(|i| corner_uv(&b, i)), [[0.25, 0.375], [0.25, 0.125], [0.5, 0.125], [0.5, 0.375]]);
    }

    #[test]
    fn reverse_z_maps_near_to_one_and_far_to_zero() {
        // gluPerspective(70, 1, 0.05, 256): z_clip = -(f+n)/(f-n) z_eye - 2fn/(f-n), w = -z_eye
        let (n, f) = (0.05f32, 256.0f32);
        let clip = |ze: f32| [0.0, 0.0, -(f + n) / (f - n) * ze - 2.0 * f * n / (f - n), -ze];
        let depth = |ze: f32| {
            let c = reverse_z(clip(ze));
            c[2] / c[3]
        };
        assert!((depth(-n) - 1.0).abs() < 1e-5, "near {}", depth(-n));
        assert!(depth(-f).abs() < 1e-5, "far {}", depth(-f));
        // monotonic: nearer is larger (the pass tests GREATER_OR_EQUAL)
        assert!(depth(-1.0) > depth(-2.0) && depth(-2.0) > depth(-100.0));
        // one minus what OpenGL stores: (ndc_z + 1) / 2
        let c = clip(-7.5);
        let gl = (c[2] / c[3] + 1.0) / 2.0;
        assert!((depth(-7.5) - (1.0 - gl)).abs() < 1e-6);
        // x, y, w are kept
        assert_eq!(reverse_z([1.0, 2.0, 3.0, 4.0]), [1.0, 2.0, 0.5, 4.0]);
    }

    #[test]
    fn fog_follows_the_fixed_function_formulas() {
        let lin = Fog { mode: FogMode::Linear, start: 10.0, end: 30.0, density: 0.0, color: [0.0; 4], radial: false };
        assert_eq!(lin.factor(5.0), 1.0);
        assert_eq!(lin.factor(10.0), 1.0);
        assert_eq!(lin.factor(20.0), 0.5);
        assert_eq!(lin.factor(30.0), 0.0);
        assert_eq!(lin.factor(99.0), 0.0);
        let exp = Fog { mode: FogMode::Exp, density: 0.1, ..lin };
        assert!((exp.factor(10.0) - (-1.0f32).exp()).abs() < 1e-6);
        let exp2 = Fog { mode: FogMode::Exp2, density: 0.1, ..lin };
        assert!((exp2.factor(10.0) - (-1.0f32).exp()).abs() < 1e-6);
        assert!((exp2.factor(20.0) - (-4.0f32).exp()).abs() < 1e-6);
        assert_eq!(Fog::OFF.factor(1e9), 1.0);
        assert_eq!(fog_coordinate([3.0, 4.0, -12.0], false), 12.0);
        assert_eq!(fog_coordinate([3.0, 4.0, -12.0], true), 13.0);
    }

    #[test]
    fn the_lightmap_lookup_is_exact_on_texel_centres_and_blends_between() {
        let mut lm = [0u32; 256];
        for y in 0..16 {
            for x in 0..16 {
                lm[y * 16 + x] = 0xFF00_0000 | ((x as u32 * 16) << 16) | ((y as u32 * 16) << 8) | 7;
            }
        }
        // light level (block 3, sky 5): coordinate 16 * level = 48, 80 (+ 8 of the texture matrix puts it on the texel centre)
        let c = lightmap_color(&lm, 80 << 16 | 48);
        assert!((c[0] - 48.0 / 255.0).abs() < 1e-6 && (c[1] - 80.0 / 255.0).abs() < 1e-6 && (c[2] - 7.0 / 255.0).abs() < 1e-6, "{c:?}");
        // half way between block 3 and 4
        let c = lightmap_color(&lm, 56);
        assert!((c[0] - 56.0 / 255.0).abs() < 1e-6, "{c:?}");
        // beyond the last texel it clamps
        assert_eq!(lightmap_color(&lm, 257), lightmap_color(&lm, 240));
        assert_eq!(lightmap_color(&lm, 240 << 16 | 240)[0], 240.0 / 255.0);
    }

    #[test]
    fn a_batch_extends_a_run_with_the_same_texture_only() {
        let mut b = Batch::default();
        let i = billboard([0.0; 3], 1.0);
        b.push(TextureSlot::Sheet, i);
        b.push(TextureSlot::Sheet, i);
        b.push(TextureSlot::Explosion, i);
        b.push(TextureSlot::Footprint, i);
        b.push(TextureSlot::Explosion, i);
        b.push(TextureSlot::Explosion, i);
        assert_eq!(b.len(), 6);
        assert_eq!(
            b.runs,
            vec![
                Run { texture: TextureSlot::Sheet, first: 0, count: 2, blend: RunBlend::Alpha },
                Run { texture: TextureSlot::Explosion, first: 2, count: 1, blend: RunBlend::Alpha },
                Run { texture: TextureSlot::Footprint, first: 3, count: 1, blend: RunBlend::Alpha },
                Run { texture: TextureSlot::Explosion, first: 4, count: 2, blend: RunBlend::Alpha },
            ]
        );
        b.clear();
        assert!(b.is_empty() && b.runs.is_empty());
    }

    #[test]
    fn the_uniform_block_has_the_layout_of_the_shader() {
        let mut lm = [0u32; 256];
        lm[0] = 0x1122_3344;
        lm[255] = 0xAABB_CCDD;
        let s = FrameState {
            modelview: std::array::from_fn(|i| i as f32),
            projection: std::array::from_fn(|i| 100.0 + i as f32),
            view: view(),
            fog: Fog { mode: FogMode::Exp2, start: 1.0, end: 2.0, density: 3.0, color: [0.1, 0.2, 0.3, 0.4], radial: true },
            lightmap: lm,
            current_light: 0xAB,
        };
        let b = s.uniform_bytes();
        let f = |i: usize| f32::from_le_bytes(b[i..i + 4].try_into().unwrap());
        let u = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
        assert_eq!((UNIFORM_OFF_CURVE, UNIFORM_OFF_ATMOS, UNIFORM_SIZE), (1232, 1360, 1360 + 128));
        assert_eq!((f(0), f(60), f(64), f(124)), (0.0, 15.0, 100.0, 115.0));
        assert_eq!((f(128), f(140)), (0.1, 0.4));
        assert_eq!((f(144), f(148), f(152), f(156)), (3.0, 1.0, 2.0, 3.0));
        assert_eq!((f(160), f(172), f(176)), (0.6, 0.2, -0.1));
        assert_eq!((u(192), u(196)), (1, 0xAB));
        assert_eq!((u(208), u(208 + 255 * 4)), (0x1122_3344, 0xAABB_CCDD));
    }

    #[test]
    fn a_rotated_instance_turns_in_the_billboard_plane_and_a_vanilla_one_does_not() {
        let v = view();
        let plain = billboard([1.0, 2.0, 3.0], 0.5);
        assert_eq!(plain.flags & FLAG_ROTATED, 0, "vanilla particles never set the rotation bit");
        assert_eq!(plain.rotation(), 0.0);
        // a quarter turn: corner i takes the place of corner i + 3 (the (s, t) -> (-t, s) rotation of the corner signs)
        let quarter = plain.with_rotation(std::f32::consts::FRAC_PI_2);
        assert_eq!(quarter.flags & FLAG_ROTATED, FLAG_ROTATED);
        assert!((quarter.rotation() - std::f32::consts::FRAC_PI_2).abs() < 1e-4);
        let (a, b) = (corners(&plain, &v), corners(&quarter, &v));
        for (i, turned) in b.iter().enumerate() {
            let old = a[(i + 3) % 4];
            assert!(turned.iter().zip(old).all(|(t, o)| (t - o).abs() < 1e-4), "corner {i}: {turned:?} vs {old:?}");
        }
        // any angle keeps the centre and (with a real camera's orthonormal vectors) the corners' distance from it, and the light / shape bits
        let (yaw, pitch) = (30.0f32.to_radians(), 20.0f32.to_radians());
        let v = View { dx: yaw.cos(), dy: pitch.cos(), dz: yaw.sin(), forwards: -yaw.sin() * pitch.sin(), sideways: yaw.cos() * pitch.sin() };
        let turned = plain.with_rotation(0.7);
        let c = corners(&turned, &v);
        let centre = [0, 1, 2].map(|k| c.iter().map(|p| p[k]).sum::<f32>() / 4.0);
        assert!(centre.iter().zip(plain.pos).all(|(c, p)| (c - p).abs() < 1e-5), "{centre:?}");
        let dist = |p: &[f32; 3]| ((p[0] - 1.0).powi(2) + (p[1] - 2.0).powi(2) + (p[2] - 3.0).powi(2)).sqrt();
        let d0 = corners(&plain, &v).map(|p| dist(&p));
        let d1 = c.map(|p| dist(&p));
        assert!((0..4).all(|i| (d0[i] - d1[i]).abs() < 1e-3), "{d0:?} {d1:?}");
        assert_eq!((turned.shape(), turned.own_light()), (Shape::Billboard, Some(0x00F0_00F0)));
        // a negative angle wraps, 2 pi is none
        assert!((plain.with_rotation(-0.5).rotation() - (std::f32::consts::TAU - 0.5)).abs() < 1e-3);
        assert!(plain.with_rotation(std::f32::consts::TAU).rotation().abs() < 1e-3);
    }

    #[test]
    fn a_blend_change_starts_a_run_and_additive_instances_are_flagged() {
        let mut b = Batch::default();
        let i = billboard([0.0; 3], 1.0);
        b.push(TextureSlot::Content, i);
        b.push_blend(TextureSlot::Content, RunBlend::Alpha, i);
        b.push_blend(TextureSlot::Content, RunBlend::Additive, i);
        b.push_blend(TextureSlot::Content, RunBlend::Additive, i);
        b.push_blend(TextureSlot::Sheet, RunBlend::Additive, i);
        b.push(TextureSlot::Sheet, i);
        assert_eq!(
            b.runs,
            vec![
                Run { texture: TextureSlot::Content, first: 0, count: 2, blend: RunBlend::Alpha },
                Run { texture: TextureSlot::Content, first: 2, count: 2, blend: RunBlend::Additive },
                Run { texture: TextureSlot::Sheet, first: 4, count: 1, blend: RunBlend::Additive },
                Run { texture: TextureSlot::Sheet, first: 5, count: 1, blend: RunBlend::Alpha },
            ]
        );
        let flags: Vec<bool> = b.instances.iter().map(|x| x.flags & FLAG_ADDITIVE != 0).collect();
        assert_eq!(flags, [false, false, true, true, true, false]);
        // the new slot is the sixth and is known by its index
        assert_eq!((TextureSlot::COUNT, TextureSlot::from_index(5)), (6, Some(TextureSlot::Content)));
    }
}
