// The GPU micro-bench's bandwidth test (plan 2.2): a copy of one storage buffer into another, 16 bytes per invocation. The host counts the bytes
// read and the bytes written. `cs_fill` (run once, before the timed copies) fills both buffers with hashed noise: constant data may be compressed by
// the memory system and would read as bandwidth that is not there.

@group(0) @binding(0) var<storage, read_write> src: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read_write> dst: array<vec4<f32>>;

@compute @workgroup_size(256)
fn cs_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    dst[gid.x] = src[gid.x];
}

fn hash(v: u32) -> u32 {
    let x = v * 747796405u + 2891336453u;
    let h = ((x >> ((x >> 28u) + 4u)) ^ x) * 277803737u;
    return (h >> 22u) ^ h;
}

@compute @workgroup_size(256)
fn cs_fill(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x * 4u;
    let v = vec4<f32>(f32(hash(i) & 65535u), f32(hash(i + 1u) & 65535u), f32(hash(i + 2u) & 65535u), f32(hash(i + 3u) & 65535u));
    src[gid.x] = v;
    dst[gid.x] = v.wzyx;
}
