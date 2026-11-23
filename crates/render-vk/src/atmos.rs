//! The Full tier of the biome atmosphere's fog (slice ATM-4, **not vanilla**, Vulkan only): the uniform block every fogged pass reads and the one place
//! that holds the frame's value. The shaders' side is `shaders/parts/atmos.wgsl` (the terrain, particle, LOD and emulator shaders include it); the CPU
//! mirror of its maths is `mc_content::atmos::fog` (`optical_depth`, `noise`, `transmittance`).
//!
//! The client sets the block once a frame ([`set_current`], through the emulator's command stream so that the worker sees it at the point where the game
//! made it, EMU-RT2); the passes copy it into their own uniform blocks when they record ([`put_current`]). With nothing set (the default, any world
//! without a haze, the setting off, the OpenGL renderer) the block is zeros: `haze.w` (the density) is 0 and every shader skips the part, so the pictures
//! are the ones the shaders made before this slice.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::RwLock;

/// Floats in the block: eight vec4 (`struct Atmos` of `parts/atmos.wgsl`, std140, 128 bytes).
pub const LANES: usize = 32;
/// Bytes of the block.
pub const BYTES: usize = LANES * 4;

/// Lane of `haze` (rgb colour, density per block at `base_y`; the density is the on / off switch).
pub const L_HAZE: usize = 0;
/// Lane of `shape` (`base_y`, `falloff`, `start`, `t_min`).
pub const L_SHAPE: usize = 4;
/// Lane of `noise` (amount, noise units per block, unused, flags: bit 0 = dither).
pub const L_NOISE: usize = 8;
/// Lane of `cam` (the camera in noise units, wrapped to `2 pi`; w: the camera's height in blocks).
pub const L_CAM: usize = 12;
/// Lanes of `e2w0`, `e2w1`, `e2w2` (the rows of the eye -> world rotation; w unused).
pub const L_E2W: usize = 16;
/// Lane of `reserved` (the sun / moon lobe of the research plan, a later slice; zeros).
pub const L_RESERVED: usize = 28;

/// The flag bit of `noise.w`: add the interleaved-gradient dither (+-0.5 / 255) to the fogged colour.
pub const FLAG_DITHER: f32 = 1.0;

/// The haze's numbers (the client's blended `FogParams`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Haze {
    pub color: [f32; 3],
    /// Optical density per block at `base_y`. 0 or less: off.
    pub density: f32,
    pub base_y: f32,
    pub falloff: f32,
    /// Clear blocks before the haze.
    pub start: f32,
    /// The haze never gets more opaque than this (0 to 1).
    pub max_opacity: f32,
    pub noise_amount: f32,
    /// Blocks per noise feature.
    pub noise_scale: f32,
}

/// Where the camera is and which way it looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// The camera's world position (blocks, f64: the wrap to the noise period happens here, so far from the origin the noise keeps its precision).
    pub cam: [f64; 3],
    /// How far the noise has drifted since the world began, blocks (the client integrates speed and wind per tick).
    pub drift: [f64; 3],
    /// The world model-view matrix (column major, the game's own): its 3x3 is the view rotation, and the eye -> world rotation is its transpose.
    pub modelview: [f32; 16],
    pub dither: bool,
}

/// One frame's block, in the order of `struct Atmos`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AtmosUniform(pub [f32; LANES]);

/// `2 pi`, the period of the shader's noise in every axis.
const TAU: f64 = std::f64::consts::TAU;

/// A position in noise units, wrapped to one period (f64 until the last step).
fn wrapped(v: f64) -> f32 {
    v.rem_euclid(TAU) as f32
}

impl AtmosUniform {
    /// The off block: the shaders skip the whole part.
    pub const OFF: AtmosUniform = AtmosUniform([0.0; LANES]);

    /// The block for `haze` seen from `view`. A haze with no density, or with any number that is not finite, is [`OFF`](Self::OFF).
    pub fn build(h: &Haze, v: &View) -> AtmosUniform {
        let finite = h.color.iter().chain([&h.density, &h.base_y, &h.falloff, &h.start, &h.max_opacity, &h.noise_amount, &h.noise_scale]).all(|x| x.is_finite())
            && v.cam.iter().chain(v.drift.iter()).all(|x| x.is_finite())
            && v.modelview.iter().all(|x| x.is_finite());
        if !finite || h.density <= 0.0 {
            return AtmosUniform::OFF;
        }
        let mut l = [0.0f32; LANES];
        l[L_HAZE..L_HAZE + 3].copy_from_slice(&h.color);
        l[L_HAZE + 3] = h.density;
        l[L_SHAPE] = h.base_y;
        l[L_SHAPE + 1] = h.falloff.max(0.0);
        l[L_SHAPE + 2] = h.start.max(0.0);
        l[L_SHAPE + 3] = (1.0 - h.max_opacity).clamp(0.0, 1.0);
        // the noise: its fastest sine runs 2 radians per unit, so half its period is `pi / 2` units; `freq` units per block makes that half period `noise_scale`
        // blocks (and the whole field repeats every `2 pi / freq` = 4 x `noise_scale` blocks, far enough that haze never shows a pattern)
        let freq = std::f64::consts::FRAC_PI_2 / f64::from(h.noise_scale.max(1.0));
        l[L_NOISE] = h.noise_amount.clamp(0.0, 1.0);
        l[L_NOISE + 1] = freq as f32;
        l[L_NOISE + 3] = if v.dither { FLAG_DITHER } else { 0.0 };
        // the noise moves with `drift`: it is sampled at (position - drift) x freq
        for i in 0..3 {
            l[L_CAM + i] = wrapped((v.cam[i] - v.drift[i]) * freq);
        }
        l[L_CAM + 3] = v.cam[1] as f32;
        // eye -> world: row j of the rotation is the first three entries of column j of the model-view (column major: m[4 j .. 4 j + 3])
        let m = &v.modelview;
        for j in 0..3 {
            l[L_E2W + 4 * j] = m[4 * j];
            l[L_E2W + 4 * j + 1] = m[4 * j + 1];
            l[L_E2W + 4 * j + 2] = m[4 * j + 2];
        }
        AtmosUniform(l)
    }

    /// Whether the shaders do anything with this block.
    pub fn is_on(&self) -> bool {
        self.0[L_HAZE + 3] > 0.0
    }

    /// The block as the uniform buffers take it.
    pub fn to_bytes(&self) -> [u8; BYTES] {
        let mut out = [0u8; BYTES];
        for (i, v) in self.0.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        out
    }
}

static CURRENT: RwLock<AtmosUniform> = RwLock::new(AtmosUniform::OFF);
static ON: AtomicBool = AtomicBool::new(false);

/// Sets the frame's block (`None`, or a block that is off: no atmosphere). Called in the emulator's command stream, so every pass that follows it in the
/// stream sees it and no pass before it does.
pub fn set_current(u: Option<AtmosUniform>) {
    let u = u.filter(AtmosUniform::is_on).unwrap_or(AtmosUniform::OFF);
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = u;
    ON.store(u.is_on(), Ordering::Relaxed);
}

/// Whether a block is set and on (one relaxed load: the passes ask before they touch anything).
pub fn active() -> bool {
    ON.load(Ordering::Relaxed)
}

/// The frame's block: zeros while none is set.
pub fn current() -> AtmosUniform {
    if !active() {
        return AtmosUniform::OFF;
    }
    *CURRENT.read().unwrap_or_else(|e| e.into_inner())
}

/// Writes the frame's block into a uniform block at byte offset `at` when one is set; with none set it leaves the bytes alone (the blocks are zero-filled
/// first, so "off" stays the zeros the shaders skip on).
pub fn put_current(block: &mut [u8], at: usize) {
    if !active() {
        return;
    }
    block[at..at + BYTES].copy_from_slice(&current().to_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn haze() -> Haze {
        Haze { color: [0.4, 0.5, 0.3], density: 0.05, base_y: 70.0, falloff: 0.25, start: 8.0, max_opacity: 0.9, noise_amount: 0.4, noise_scale: 16.0 }
    }

    fn view() -> View {
        let mut modelview = [0.0f32; 16];
        // a rotation of 90 degrees about y with a translation in the last column (which the block must not read): eye = (-z, y, x) of the world vector
        modelview[0] = 0.0;
        modelview[2] = -1.0; // column 0: world x -> eye z = -1
        modelview[5] = 1.0; // column 1: world y -> eye y
        modelview[8] = 1.0; // column 2: world z -> eye x
        modelview[12] = 5.0;
        modelview[13] = 6.0;
        modelview[14] = 7.0;
        modelview[15] = 1.0;
        View { cam: [100.5, 70.0, -20.25], drift: [0.0; 3], modelview, dither: true }
    }

    #[test]
    fn the_block_is_eight_vec4_and_the_shader_struct_agrees() {
        assert_eq!((LANES, BYTES), (32, 128));
        assert_eq!((L_HAZE, L_SHAPE, L_NOISE, L_CAM, L_E2W, L_RESERVED), (0, 4, 8, 12, 16, 28));
        // `struct Atmos` of the shader: eight vec4<f32> members, in the order of the lanes
        let src = include_str!("../shaders/parts/atmos.wgsl");
        let body = src.split("struct Atmos {").nth(1).expect("struct Atmos").split('}').next().expect("its end");
        let names: Vec<&str> = body.lines().filter_map(|l| l.trim().split(':').next().filter(|_| l.contains("vec4<f32>"))).map(str::trim).collect();
        assert_eq!(names, ["haze", "shape", "noise", "cam", "e2w0", "e2w1", "e2w2", "reserved"]);
    }

    #[test]
    fn a_haze_with_no_density_or_a_bad_number_is_off() {
        let v = view();
        let mut h = haze();
        h.density = 0.0;
        assert_eq!(AtmosUniform::build(&h, &v), AtmosUniform::OFF);
        assert!(!AtmosUniform::OFF.is_on());
        h.density = f32::NAN;
        assert_eq!(AtmosUniform::build(&h, &v), AtmosUniform::OFF);
        let mut h2 = haze();
        h2.falloff = f32::INFINITY;
        assert_eq!(AtmosUniform::build(&h2, &v), AtmosUniform::OFF);
        let mut v2 = view();
        v2.cam[1] = f64::NAN;
        assert_eq!(AtmosUniform::build(&haze(), &v2), AtmosUniform::OFF);
        v2 = view();
        v2.modelview[3] = f32::NAN;
        assert_eq!(AtmosUniform::build(&haze(), &v2), AtmosUniform::OFF);
        assert!(AtmosUniform::build(&haze(), &view()).is_on());
    }

    #[test]
    fn the_lanes_hold_the_haze_the_shape_and_the_view() {
        let u = AtmosUniform::build(&haze(), &view()).0;
        assert_eq!(&u[L_HAZE..L_HAZE + 4], &[0.4, 0.5, 0.3, 0.05]);
        assert_eq!(u[L_SHAPE], 70.0);
        assert_eq!(u[L_SHAPE + 1], 0.25);
        assert_eq!(u[L_SHAPE + 2], 8.0);
        assert!((u[L_SHAPE + 3] - 0.1).abs() < 1e-6, "t_min = 1 - max_opacity");
        assert_eq!(u[L_NOISE], 0.4);
        assert!((u[L_NOISE + 1] - std::f32::consts::FRAC_PI_2 / 16.0).abs() < 1e-6);
        assert_eq!((u[L_NOISE + 2], u[L_NOISE + 3]), (0.0, FLAG_DITHER));
        assert_eq!(u[L_CAM + 3], 70.0, "the camera's height, plain");
        // the eye -> world rows are the columns of the model-view's 3x3: eye (1, 0, 0) is world (0, 0, 1)... and the translation is not read
        assert_eq!(&u[L_E2W..L_E2W + 3], &[0.0, 0.0, -1.0]);
        assert_eq!(&u[L_E2W + 4..L_E2W + 7], &[0.0, 1.0, 0.0]);
        assert_eq!(&u[L_E2W + 8..L_E2W + 11], &[1.0, 0.0, 0.0]);
        assert_eq!((u[L_E2W + 3], u[L_E2W + 7], u[L_E2W + 11]), (0.0, 0.0, 0.0));
        assert_eq!(&u[L_RESERVED..], &[0.0; 4]);
        // no dither: the flag is 0
        let mut v = view();
        v.dither = false;
        assert_eq!(AtmosUniform::build(&haze(), &v).0[L_NOISE + 3], 0.0);
    }

    #[test]
    fn the_rotation_turns_an_eye_vector_into_the_world_vector() {
        // the shader's `atmos_rel`: rel_j = dot(e2w_j, eye). With eye = M x for a world x, rel must be x again.
        let v = view();
        let m = &v.modelview;
        let world = [3.0f32, -2.0, 5.0];
        let eye: [f32; 3] = std::array::from_fn(|i| m[i] * world[0] + m[4 + i] * world[1] + m[8 + i] * world[2]);
        let u = AtmosUniform::build(&haze(), &v).0;
        let rel: [f32; 3] = std::array::from_fn(|j| u[L_E2W + 4 * j] * eye[0] + u[L_E2W + 4 * j + 1] * eye[1] + u[L_E2W + 4 * j + 2] * eye[2]);
        assert_eq!(rel, world);
    }

    #[test]
    fn the_noise_position_is_wrapped_and_keeps_its_precision_far_from_the_origin() {
        let mut h = haze();
        h.noise_scale = 16.0;
        let freq = std::f64::consts::FRAC_PI_2 / 16.0;
        let mut v = view();
        v.cam = [29_999_999.5, 70.0, -29_999_999.25];
        v.drift = [123_456.789, 0.0, -98_765.4];
        let u = AtmosUniform::build(&h, &v).0;
        for i in 0..3 {
            let want = ((v.cam[i] - v.drift[i]) * freq).rem_euclid(std::f64::consts::TAU);
            assert!((f64::from(u[L_CAM + i]) - want).abs() < 1e-6, "axis {i}: {} {want}", u[L_CAM + i]);
            assert!((0.0..=std::f32::consts::TAU).contains(&u[L_CAM + i]));
        }
        // the shift by one full period of the noise (2 pi / freq = 64 blocks at scale 16) changes nothing
        let mut w = v;
        w.cam[0] += 64.0 * 1000.0;
        let a = AtmosUniform::build(&h, &v).0[L_CAM];
        let b = AtmosUniform::build(&h, &w).0[L_CAM];
        assert!((a - b).abs() < 1e-3 || (a - b).abs() > std::f32::consts::TAU - 1e-3, "{a} {b}");
    }

    #[test]
    fn the_bytes_are_the_lanes_in_little_endian() {
        let u = AtmosUniform::build(&haze(), &view());
        let b = u.to_bytes();
        for (i, v) in u.0.iter().enumerate() {
            assert_eq!(f32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap()), *v);
        }
    }
}
