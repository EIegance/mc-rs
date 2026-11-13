// The reverse-Z depth of a vertex (shared part: build.rs puts it in front of emu, terrain, lod and particle). `p` is the GL projection (column major),
// `eye` the eye-space position it is applied to and `clip = p * eye`. The pass' depth is `(w - z) / 2` (1 at the near plane, 0 at the far plane).
// With the far plane over `HP_FAR` blocks (a render distance over 32 chunks, or the LOD range) `w` and `z` are both about the distance and their difference,
// which is small, is lost in f32 rounding (about 2 blocks at 1280): the difference is taken on the matrix rows instead, where it is exact. Up to
// `HP_FAR` the original expression is kept, so those pictures stay the same bit for bit. `crates/render-vk/src/depth.rs` repeats this gate.
const HP_FAR: f32 = 1040.0;

fn reverse_z_depth(p: mat4x4<f32>, eye: vec4<f32>, clip: vec4<f32>) -> f32 {
    // a gluPerspective matrix with far = b / (a + 1) > HP_FAR (a = p[2][2] < -1 and b = p[3][2] < 0, so the product flips the test)
    if p[2][3] == -1.0 && p[3][3] == 0.0 && p[2][2] < -1.0 && p[3][2] < HP_FAR * (p[2][2] + 1.0) {
        let row = vec4<f32>(p[0][3] - p[0][2], p[1][3] - p[1][2], p[2][3] - p[2][2], p[3][3] - p[3][2]);
        return dot(row, eye) * 0.5;
    }
    return (clip.w - clip.z) * 0.5;
}
