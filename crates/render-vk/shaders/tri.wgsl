// VK3 headless test shader: one triangle from the vertex index, placed and coloured by a push constant (naga 30 calls the address space `immediate`).
// Positions are Vulkan clip space (y down); build.rs writes the SPIR-V without naga's y flip. Depth is reverse-Z:
// the larger z is nearer (the pipeline clears depth to 0 and tests GREATER).

struct Pc {
    color: vec4<f32>,
    offset: vec2<f32>,
    z: f32,
}

var<immediate> pc: Pc;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    var base = array<vec2<f32>, 3>(vec2<f32>(-0.5, -0.5), vec2<f32>(0.5, -0.5), vec2<f32>(0.0, 0.5));
    let p = base[i] + pc.offset;
    return vec4<f32>(p, pc.z, 1.0);
}

@fragment
fn fs_main() -> @location(0) vec4<f32> {
    return pc.color;
}
