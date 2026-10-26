//! FSR 1 (LOWEND-4; **not vanilla**, Rust-only, off by default): the constants of the two passes, kept free of Vulkan so they can be tested.
//!
//! The passes are AMD FidelityFX Super Resolution 1 (`ffx_fsr1.h`, MIT licence; the notice is in the shaders): EASU upsamples the world target
//! into an image of the window's size (`shaders/fsr_easu.wgsl`), RCAS sharpens that image into the frame (`shaders/upscale.wgsl`, mode 3).
//! "Sharp Bilinear" is RCAS over five bilinear samples of the world target (mode 2). The constants are made here the way the header's
//! `FsrEasuCon` and `FsrRcasCon` make them, once per frame from the sizes (they are 64 and 4 bytes of push constants).

/// The four vectors of `FsrEasuCon` for the pass that reads an image of `input` pixels (all of it is the viewport) and writes `output` pixels.
/// `con0`: the scale from an output pixel to the input and the offset that puts the pixel's centre on the input's texel centres; `con1`: the
/// input's texel size and the offset of the first gather; `con2`, `con3`: the offsets of the other three gathers.
pub fn easu_constants(input: (f32, f32), output: (f32, f32)) -> [[f32; 4]; 4] {
    let (rx, ry) = (1.0 / input.0, 1.0 / input.1);
    let (sx, sy) = (input.0 * (1.0 / output.0), input.1 * (1.0 / output.1));
    [
        [sx, sy, 0.5 * input.0 * (1.0 / output.0) - 0.5, 0.5 * input.1 * (1.0 / output.1) - 0.5],
        [rx, ry, rx, -ry],
        [-rx, 2.0 * ry, rx, 2.0 * ry],
        [0.0, 4.0 * ry, 0.0, 0.0],
    ]
}

/// The bytes of the EASU push constants (the four vectors, little endian).
pub fn easu_push(con: &[[f32; 4]; 4]) -> [u8; 64] {
    let mut b = [0u8; 64];
    for (i, v) in con.iter().flatten().enumerate() {
        b[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    b
}

/// RCAS' `con` (`FsrRcasCon`: `exp2(-sharpness)`, the sharpness in stops, 0 = the sharpest) for a strength in per cent: the stops run from 2
/// (the weakest, 1 %) to 0 (100 %), and 0 % turns the pass off (`con` 0: the shader copies).
pub fn rcas_con(percent: u8) -> f32 {
    crate::emu::taau::sharpen_con(f32::from(percent.min(100)) / 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 960 x 540 -> 1920 x 1080 worked out from the header's `FsrEasuCon`: the input is read at half the output's step, a pixel's centre
    /// (x + 0.5) / 2 - 0.5 = x / 2 - 0.25 lies between the texels, and the gathers sit one texel right / up of 'f' and two / four rows down.
    #[test]
    fn the_easu_constants_of_a_2x_upscale_are_the_headers() {
        let con = easu_constants((960.0, 540.0), (1920.0, 1080.0));
        assert_eq!(con[0], [0.5, 0.5, -0.25, -0.25]);
        let (rx, ry) = (1.0 / 960.0, 1.0 / 540.0);
        assert_eq!(con[1], [rx, ry, rx, -ry]);
        assert_eq!(con[2], [-rx, 2.0 * ry, rx, 2.0 * ry]);
        assert_eq!(con[3], [0.0, 4.0 * ry, 0.0, 0.0]);
    }

    /// 75 %: 1440 x 810 -> 1920 x 1080 (3/4 of a texel per pixel); a size that does not divide (round(1366 * 0.5) = 683).
    #[test]
    fn the_easu_scale_is_the_ratio_of_the_sizes() {
        let con = easu_constants((1440.0, 810.0), (1920.0, 1080.0));
        // (the header multiplies by a float reciprocal: not exactly 3/4)
        for (got, want) in [(con[0][0], 0.75), (con[0][1], 0.75), (con[0][2], 0.375 - 0.5), (con[0][3], 0.375 - 0.5)] {
            assert!((got - want).abs() < 1e-6, "{got} {want}");
        }
        let con = easu_constants((683.0, 384.0), (1366.0, 768.0));
        assert!((con[0][0] - 683.0 / 1366.0).abs() < 1e-7 && con[0][1] == 0.5);
        assert!((con[0][2] - (0.5 * 683.0 / 1366.0 - 0.5)).abs() < 1e-6);
    }

    /// The first output pixel lands a quarter texel left of the input's first centre (so 'f' is texel -1 and the clamp supplies the row), the
    /// last one a quarter texel right of texel 959's.
    #[test]
    fn the_first_pixel_maps_to_the_input_s_first_texels() {
        let con = easu_constants((960.0, 540.0), (1920.0, 1080.0));
        let pp = [0.0 * con[0][0] + con[0][2], 0.0 * con[0][1] + con[0][3]];
        assert_eq!(pp, [-0.25, -0.25]);
        let fp = [pp[0].floor(), pp[1].floor()];
        assert_eq!(fp, [-1.0, -1.0]);
        assert_eq!([pp[0] - fp[0], pp[1] - fp[1]], [0.75, 0.75]);
        // the last pixel of the row (1919) reads 'f' at texel 959 with a quarter to go
        let last = 1919.0 * con[0][0] + con[0][2];
        assert_eq!(last, 959.25);
    }

    #[test]
    fn the_push_bytes_are_the_sixteen_floats() {
        let con = easu_constants((960.0, 540.0), (1920.0, 1080.0));
        let b = easu_push(&con);
        assert_eq!(f32::from_le_bytes(b[0..4].try_into().unwrap()), 0.5);
        assert_eq!(f32::from_le_bytes(b[8..12].try_into().unwrap()), -0.25);
        assert_eq!(f32::from_le_bytes(b[28..32].try_into().unwrap()), -1.0 / 540.0);
        assert_eq!(f32::from_le_bytes(b[52..56].try_into().unwrap()), 4.0 / 540.0);
        assert_eq!(&b[56..], &[0u8; 8]);
    }

    /// `FsrRcasCon`: `exp2(-stops)`; 100 % is 0 stops (con 1), 50 % one stop (0.5), 0 % is off, and the weakest step is two stops (0.25).
    #[test]
    fn the_rcas_constant_is_two_to_the_minus_the_stops() {
        assert_eq!(rcas_con(100), 1.0);
        assert_eq!(rcas_con(50), 0.5);
        assert_eq!(rcas_con(0), 0.0);
        assert!((rcas_con(1) - 0.25).abs() < 0.01);
        assert_eq!(rcas_con(200), 1.0);
        let mut last = 0.0;
        for p in (5..=100).step_by(5) {
            let c = rcas_con(p);
            assert!(c > last, "{p}: {c} after {last}");
            last = c;
        }
    }
}
