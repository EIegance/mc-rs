// HDR output (not vanilla; docs/extensions/hdr/PLAN.md): the frame (RGBA16F, gamma encoded, 0..1 = the SDR picture, above 1 = highlights) to the
// swapchain image. `src/hdr.rs` (`to_nits`, `encode`, `pq_oetf`) is this shader line by line, with the unit tests.
// mode (bits 0-7) 0: SDR swapchain, the frame clamped to 0..1; 1: HDR10, BT.2020 PQ; 2: scRGB, linear BT.709 in units of 80 nits. Bit 8: the SDR
// picture is decoded with the pure 2.2 power (an SDR monitor) instead of the piecewise sRGB curve. calib > 0: the calibration screen's max-brightness
// pattern (a disc at `calib` nits in a 10000-nit field) is drawn inside the rect (x0, y0, x1, y1) over the frame.

struct Pc {
    mode: u32,
    paper_white: f32,
    max_nits: f32,
    knee: f32,
    rx0: f32,
    ry0: f32,
    rx1: f32,
    ry1: f32,
    calib: f32,
}

var<immediate> pc: Pc;

@group(0) @binding(0) var frame: texture_2d<f32>;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
}

// One triangle that covers the target.
@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    var o: VsOut;
    o.pos = vec4<f32>(p[i], 0.0, 1.0);
    return o;
}

fn srgb_eotf(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

fn sdr_eotf(c: vec3<f32>) -> vec3<f32> {
    if (pc.mode & 256u) != 0u {
        return pow(c, vec3<f32>(2.2));
    }
    return srgb_eotf(c);
}

fn pq_oetf(nits: vec3<f32>) -> vec3<f32> {
    let m1 = 2610.0 / 16384.0;
    let m2 = 2523.0 / 4096.0 * 128.0;
    let c1 = 3424.0 / 4096.0;
    let c2 = 2413.0 / 4096.0 * 32.0;
    let c3 = 2392.0 / 4096.0 * 32.0;
    let y = pow(clamp(nits / 10000.0, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(m1));
    return pow((vec3<f32>(c1) + c2 * y) / (vec3<f32>(1.0) + c3 * y), vec3<f32>(m2));
}

fn rolloff(x: f32, peak: f32) -> f32 {
    let k = pc.knee * peak;
    if x <= k {
        return x;
    }
    let room = peak - k;
    return k + room * (1.0 - exp(-(x - k) / room));
}

fn to_nits(c_in: vec3<f32>) -> vec3<f32> {
    let c = max(c_in, vec3<f32>(0.0));
    let m = max(c.r, max(c.g, c.b));
    if m <= 1.0 {
        // the SDR picture: never rolled off
        return sdr_eotf(c) * pc.paper_white;
    }
    let ratio = max(pc.max_nits / pc.paper_white, 1.0);
    let boost = 1.0 + (m - 1.0) * (ratio - 1.0);
    var n = sdr_eotf(c / m) * (pc.paper_white * boost);
    let mx = max(n.r, max(n.g, n.b));
    if mx > pc.knee * pc.max_nits {
        n = n * (rolloff(mx, pc.max_nits) / mx);
    }
    return n;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    var c = textureLoad(frame, vec2<i32>(in.pos.xy), 0).rgb;
    // (a NaN or an infinity from a blend never reaches the display)
    c = select(c, vec3<f32>(0.0), (c != c) | (abs(c) > vec3<f32>(60000.0)));
    let mode = pc.mode & 255u;
    if mode == 0u {
        return vec4<f32>(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
    }
    var n = to_nits(c);
    if pc.calib > 0.0 && in.pos.x >= pc.rx0 && in.pos.x < pc.rx1 && in.pos.y >= pc.ry0 && in.pos.y < pc.ry1 {
        // (the calibration pattern: `calibration_nits` in src/hdr.rs)
        let d = in.pos.xy - vec2<f32>(pc.rx0 + pc.rx1, pc.ry0 + pc.ry1) * 0.5;
        let r = 0.34 * min(pc.rx1 - pc.rx0, pc.ry1 - pc.ry0);
        n = vec3<f32>(select(10000.0, pc.calib, dot(d, d) <= r * r));
    }
    if mode == 2u {
        return vec4<f32>(n / 80.0, 1.0);
    }
    let m = mat3x3<f32>(
        vec3<f32>(0.627404, 0.069097, 0.016392),
        vec3<f32>(0.329282, 0.919540, 0.088013),
        vec3<f32>(0.043314, 0.011361, 0.895595),
    );
    return vec4<f32>(pq_oetf(max(m * n, vec3<f32>(0.0))), 1.0);
}
