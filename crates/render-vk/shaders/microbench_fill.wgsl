// The GPU micro-bench's fill test (docs/extensions/perf/GPU-MICROBENCH-PLAN.md 2.2): one triangle that covers the target, a flat colour from the
// push constants. Drawn many times over with blending off (`fill`) or on (`blend`); the host divides the pixels by the time.

struct Pc {
    color: vec4<f32>,
}

var<immediate> pc: Pc;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    return vec4<f32>(p[i], 0.0, 1.0);
}

@fragment
fn fs_main() -> @location(0) vec4<f32> {
    return pc.color;
}
