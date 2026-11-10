// E2: the part matrices of the native entity path, made on the GPU (docs/extensions/perf/E2-GPU-POSE-PLAN.md).
//
// The render thread keeps a "pose tape" per frame (entities/tape.rs): the model code's translate / scale / rotate ops as a linked list, each node
// pointing at the node it continues. An instance record of a part posed this way holds the tape index of its matrix (word 0), the flags (word 1, bit 0:
// lighting on) and the tag (word 23) instead of the rows and the normal matrix. This pass runs once before the frame's draws (recorded into the frame's
// upload command buffer): one invocation per record of a range, it walks the chain back to its start (a literal matrix), applies the ops forward - in the
// CPU's order, with the CPU's `+ 0.0` terms (entities/mstack.rs `translate_affine` / `scale_affine` / `mul_affine`), every product and sum a separate
// rounding step (build.rs decorates them NoContraction) - and writes the 3 rows of the modelview and the normal matrix (the rows of the inverse of the 3x3,
// the GL_RESCALE_NORMAL factor in n0.w) into the record's first 24 words; the colour, the lightmap coordinate and the texture indices (words 24-31) are the
// CPU's. `vs_inst` reads the record as it always did.
//
// A Rust twin of the arithmetic below is tape.rs `twin_expand` (a test compares it with the CPU evaluator); keep the two in step.
//
// Tape nodes (u32 words, `idx` = the node's first word):
//   LITERAL   [0, !0, c0.xyz, c1.xyz, c2.xyz, c3.xyz]   a modelview's columns without the last row (14 words)
//   TRANSLATE [1, prev, x, y, z]                         (5 words)
//   SCALE     [2, prev, x, y, z]                         (5 words)
//   ROTATE    [3, prev, b0.xyz, b1.xyz, b2.xyz]          the 3x3 of Mat4::rotate, columns; its translation is 0 and its w is 1 (11 words)

struct Push {
    first: u32,
    count: u32,
    tape_base: u32,
    pad: u32,
}

var<push_constant> pc: Push;

@group(0) @binding(0) var<storage, read_write> recs: array<u32>;
@group(0) @binding(1) var<storage, read> tape: array<u32>;

const TAG: u32 = 0x7FE20001u;
const MAX_CHAIN: u32 = 32u;
const REC_WORDS: u32 = 32u;

// a modelview without its last row (0 0 0 1), column by column
struct M {
    c0: vec3<f32>,
    c1: vec3<f32>,
    c2: vec3<f32>,
    c3: vec3<f32>,
}

fn tf(i: u32) -> f32 {
    return bitcast<f32>(tape[pc.tape_base + i]);
}

fn tv(i: u32) -> vec3<f32> {
    return vec3<f32>(tf(i), tf(i + 1u), tf(i + 2u));
}

// `translate_affine`: the linear part comes back with `+ 0.0`, the fourth column is the sum 0 + a0 x + a1 y + a2 z + a3 * 1 in that order
fn pose_translate(a: M, t: vec3<f32>) -> M {
    let z = vec3<f32>(0.0);
    var o: M;
    o.c0 = a.c0 + z;
    o.c1 = a.c1 + z;
    o.c2 = a.c2 + z;
    var s = z;
    s = s + a.c0 * vec3<f32>(t.x);
    s = s + a.c1 * vec3<f32>(t.y);
    s = s + a.c2 * vec3<f32>(t.z);
    s = s + a.c3 * vec3<f32>(1.0);
    o.c3 = s;
    return o;
}

// `scale_affine`
fn pose_scale(a: M, t: vec3<f32>) -> M {
    let z = vec3<f32>(0.0);
    var o: M;
    o.c0 = a.c0 * vec3<f32>(t.x) + z;
    o.c1 = a.c1 * vec3<f32>(t.y) + z;
    o.c2 = a.c2 * vec3<f32>(t.z) + z;
    o.c3 = a.c3 + z;
    return o;
}

// `mul_affine(a, rotation)`
fn rot_col(a: M, b: vec3<f32>) -> vec3<f32> {
    var s = vec3<f32>(0.0);
    s = s + a.c0 * vec3<f32>(b.x);
    s = s + a.c1 * vec3<f32>(b.y);
    s = s + a.c2 * vec3<f32>(b.z);
    return s;
}

fn pose_rotate(a: M, b0: vec3<f32>, b1: vec3<f32>, b2: vec3<f32>) -> M {
    var o: M;
    o.c0 = rot_col(a, b0);
    o.c1 = rot_col(a, b1);
    o.c2 = rot_col(a, b2);
    // (the rotation's own fourth column is 0 0 0 1)
    o.c3 = rot_col(a, vec3<f32>(0.0)) + a.c3 * vec3<f32>(1.0);
    return o;
}

fn put(base: u32, i: u32, v: f32) {
    recs[base + i] = bitcast<u32>(v);
}

@compute @workgroup_size(64)
fn cs_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= pc.count {
        return;
    }
    let base = (pc.first + gid.x) * REC_WORDS;
    // (a record the CPU wrote whole - or one an earlier dispatch filled - is left alone)
    if recs[base + 23u] != TAG {
        return;
    }
    let node = recs[base];
    let lit = (recs[base + 1u] & 1u) != 0u;

    // the chain, newest op first, back to its literal
    var chain: array<u32, 32>;
    var n = 0u;
    var cur = node;
    loop {
        if tape[pc.tape_base + cur] == 0u {
            break;
        }
        if n >= MAX_CHAIN {
            return;
        }
        chain[n] = cur;
        n = n + 1u;
        cur = tape[pc.tape_base + cur + 1u];
    }
    var m: M;
    m.c0 = tv(cur + 2u);
    m.c1 = tv(cur + 5u);
    m.c2 = tv(cur + 8u);
    m.c3 = tv(cur + 11u);
    for (var i = n; i > 0u; i = i - 1u) {
        let at = chain[i - 1u];
        let kind = tape[pc.tape_base + at];
        if kind == 1u {
            m = pose_translate(m, tv(at + 2u));
        } else if kind == 2u {
            m = pose_scale(m, tv(at + 2u));
        } else {
            m = pose_rotate(m, tv(at + 2u), tv(at + 5u), tv(at + 8u));
        }
    }

    // rows: row r = (c0[r], c1[r], c2[r], c3[r])
    put(base, 0u, m.c0.x);
    put(base, 1u, m.c1.x);
    put(base, 2u, m.c2.x);
    put(base, 3u, m.c3.x);
    put(base, 4u, m.c0.y);
    put(base, 5u, m.c1.y);
    put(base, 6u, m.c2.y);
    put(base, 7u, m.c3.y);
    put(base, 8u, m.c0.z);
    put(base, 9u, m.c1.z);
    put(base, 10u, m.c2.z);
    put(base, 11u, m.c3.z);

    // the normal matrix: the rows of the inverse of the 3x3 (lighting.rs `normal_matrix`, in f32), the rescale factor in n0.w
    var q00 = 0.0;
    var q01 = 0.0;
    var q02 = 0.0;
    var q10 = 0.0;
    var q11 = 0.0;
    var q12 = 0.0;
    var q20 = 0.0;
    var q21 = 0.0;
    var q22 = 0.0;
    var rescale = 0.0;
    if lit {
        // a(i, j): row i, column j
        let a00 = m.c0.x;
        let a10 = m.c0.y;
        let a20 = m.c0.z;
        let a01 = m.c1.x;
        let a11 = m.c1.y;
        let a21 = m.c1.z;
        let a02 = m.c2.x;
        let a12 = m.c2.y;
        let a22 = m.c2.z;
        let det = a00 * (a11 * a22 - a12 * a21) - a01 * (a10 * a22 - a12 * a20) + a02 * (a10 * a21 - a11 * a20);
        let finite = (bitcast<u32>(det) & 0x7F800000u) != 0x7F800000u;
        if det == 0.0 || !finite {
            // (singular: the emulator's block holds the identity then)
            q00 = 1.0;
            q11 = 1.0;
            q22 = 1.0;
            rescale = 1.0;
        } else {
            let d = 1.0 / det;
            q00 = (a11 * a22 - a12 * a21) * d;
            q01 = (a02 * a21 - a01 * a22) * d;
            q02 = (a01 * a12 - a02 * a11) * d;
            q10 = (a12 * a20 - a10 * a22) * d;
            q11 = (a00 * a22 - a02 * a20) * d;
            q12 = (a02 * a10 - a00 * a12) * d;
            q20 = (a10 * a21 - a11 * a20) * d;
            q21 = (a01 * a20 - a00 * a21) * d;
            q22 = (a00 * a11 - a01 * a10) * d;
            let len = sqrt(q20 * q20 + q21 * q21 + q22 * q22);
            rescale = 1.0;
            if len > 0.0 {
                rescale = 1.0 / len;
            }
        }
    }
    put(base, 12u, q00);
    put(base, 13u, q01);
    put(base, 14u, q02);
    put(base, 15u, rescale);
    put(base, 16u, q10);
    put(base, 17u, q11);
    put(base, 18u, q12);
    put(base, 19u, 0.0);
    put(base, 20u, q20);
    put(base, 21u, q21);
    put(base, 22u, q22);
    // (word 23 held the tag; n2.w is 0 in every record)
    put(base, 23u, 0.0);
}
