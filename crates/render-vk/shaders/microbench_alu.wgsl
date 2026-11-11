// The GPU micro-bench's compute test (plan 2.2): eight independent chains of fused multiply-adds per invocation, `iters` rounds of 4 x 8 fused multiply-adds, the sum
// written once. 64 flops per round. The factors come from the push constants so that the compiler cannot fold the loop away.

struct Pc {
    iters: u32,
    mul: f32,
    add: f32,
    _pad: f32,
}

var<immediate> pc: Pc;

@group(0) @binding(0) var<storage, read_write> out: array<f32>;

@compute @workgroup_size(64)
fn cs_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let s = f32(gid.x) * 1.0e-6;
    var a0 = s;
    var a1 = s + 0.1;
    var a2 = s + 0.2;
    var a3 = s + 0.3;
    var a4 = s + 0.4;
    var a5 = s + 0.5;
    var a6 = s + 0.6;
    var a7 = s + 0.7;
    for (var i = 0u; i < pc.iters; i = i + 1u) {
        // (four times the eight chains per round: the loop's own counter and branch are a small part of the work)
        for (var k = 0u; k < 4u; k = k + 1u) {
            a0 = fma(a0, pc.mul, pc.add);
            a1 = fma(a1, pc.mul, pc.add);
            a2 = fma(a2, pc.mul, pc.add);
            a3 = fma(a3, pc.mul, pc.add);
            a4 = fma(a4, pc.mul, pc.add);
            a5 = fma(a5, pc.mul, pc.add);
            a6 = fma(a6, pc.mul, pc.add);
            a7 = fma(a7, pc.mul, pc.add);
        }
    }
    out[gid.x] = (a0 + a1) + (a2 + a3) + (a4 + a5) + (a6 + a7);
}
