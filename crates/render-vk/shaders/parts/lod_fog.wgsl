// The fog of the distant terrain (LK-7 d): the terrain pass' fog function on the same values, for every fog mode of the game: 0 off, 1 linear, 2 exp,
// 3 exp2 and 4 the custom curve. Included by `lod.wgsl` (`//#include`, build.rs). The host defines `fn curve_pt(i: u32) -> vec2<f32>` (the 16 packed points of
// the curve, `frame.curve`). `fog_curve_amount` is the terrain's function text for text (a test of `lod/mod.rs` keeps the two the same, and
// `fog_curve.rs` `Curve::amount` is the reference of both). Returns the share of the surface colour that is left (1 = no fog).

fn fog_curve_amount(x: f32) -> f32 {
    // binary search over the 16 points (4 steps instead of a walk over 15 segments): the last point whose x is <= `x`, the same segment the
    // old loop ended on (the points after the real ones repeat the last, so the search may stop on a padding point: then both ends are the last point)
    var lo = 0u;
    if curve_pt(8u).x <= x { lo = 8u; }
    if curve_pt(lo + 4u).x <= x { lo = lo + 4u; }
    if curve_pt(lo + 2u).x <= x { lo = lo + 2u; }
    if curve_pt(lo + 1u).x <= x { lo = lo + 1u; }
    let a = curve_pt(lo);
    if x < a.x || lo == 15u {
        return a.y;
    }
    let b = curve_pt(lo + 1u);
    if b.x > a.x {
        let t = clamp((x - a.x) / (b.x - a.x), 0.0, 1.0);
        return a.y * (1.0 - t) + b.y * t;
    }
    return a.y;
}

fn fog_keep(mode: u32, start: f32, end: f32, density: f32, d: f32) -> f32 {
    var f = 1.0;
    if (mode == 1u) {
        f = clamp((end - d) / (end - start), 0.0, 1.0);
    } else if (mode == 2u) {
        f = clamp(exp(-density * d), 0.0, 1.0);
    } else if (mode == 3u) {
        let x = density * d;
        f = clamp(exp(-(x * x)), 0.0, 1.0);
    } else if (mode == 4u) {
        f = clamp(1.0 - fog_curve_amount(d / end), 0.0, 1.0);
    }
    return f;
}
