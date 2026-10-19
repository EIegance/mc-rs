//! A batch of the native entity path (N1): the part draws that follow one another under the same GL state. [`Prep`] is that state as the
//! emulator would turn it into a draw (dynamic state, pipeline key, uniform block, push constants, textures, viewport), built by the same
//! functions as a plain draw's, with what changes from part to part left out: the modelview and the normal matrix (the instance has them), the
//! current colour, normal and texture coordinates. Two parts with equal `Prep`s are drawn together; the first that differs ends the batch.

use ash::vk;

use crate::emu::draw::{build_uniform_with, Push, UB_OFF_MAT_AMB, UB_OFF_MAT_DIF, UB_OFF_MAT_EMIS, UB_SIZE};
use crate::emu::glenum as g;
use crate::emu::matrix::Mat4;
use crate::emu::pipeline::{write_mask_bits, BlendKey, DynState, PipelineKey, Prim};
use crate::emu::state::{GlState, VertexInputs, FLAG_CM_AMBIENT, FLAG_CM_DIFFUSE, FLAG_CM_EMISSION};

/// The attributes a model part's mesh carries: the texture coordinate and the normal (the colour and the lightmap coordinate are the instance's).
pub const PART_INPUTS: VertexInputs = VertexInputs { color: false, uv0: true, uv1: false, normal: true };

/// Everything of a draw that the parts of one batch share.
#[derive(Clone, Debug, PartialEq)]
pub struct Prep {
    pub dynst: DynState,
    pub key: PipelineKey,
    pub ub: [u8; UB_SIZE],
    pub push: Push,
    pub tex: [u32; 2],
    pub viewport: Option<[i32; 4]>,
}

/// Whether the state lets a part be batched. A logic op other than `GL_COPY` draws a draw twice with other blends: the emulator's own path
/// does that.
pub fn batchable(st: &GlState) -> bool {
    !(st.cap(g::COLOR_LOGIC_OP) && st.logic_op != g::COPY)
}

impl Prep {
    /// The batch state of `st`; `color_format` is the frame's target, `dyn_blend` whether the device has the dynamic blend state.
    pub fn of(st: &GlState, color_format: vk::Format, dyn_blend: bool) -> Prep {
        let blend = BlendKey::of(st);
        let mask = write_mask_bits(&st.color_mask);
        let mut dynst = DynState::derive(st, Prim::Quads);
        dynst.blend = blend;
        dynst.write_mask = mask;
        let mut push = Push::of(st, PART_INPUTS);
        // (the shader reads none of these for a part: the instance has the colour and lightmap coordinate, the mesh the rest)
        push.color = [0.0; 4];
        push.uv0 = [0.0; 2];
        push.uv1 = [0.0; 2];
        push.normal = [0.0; 3];
        let [proj, _, t0, t1] = st.matrices();
        // (the modelview and so the normal matrix of the block are the instance's: the block is built for the identity)
        let mut ub = build_uniform_with(st, [proj, Mat4::IDENTITY, t0, t1]);
        // `glColor` writes the tracked material while GL_COLOR_MATERIAL is on, and the shader takes the colour (the instance's) for what is
        // tracked: the block's copy of it is not read, and must not tell two colours apart
        for (flag, at) in [(FLAG_CM_AMBIENT, UB_OFF_MAT_AMB), (FLAG_CM_DIFFUSE, UB_OFF_MAT_DIF), (FLAG_CM_EMISSION, UB_OFF_MAT_EMIS)] {
            if push.flags & flag != 0 {
                ub[at..at + 16].fill(0);
            }
        }
        let mut tex = [0u32; 2];
        for (unit, t) in tex.iter_mut().enumerate() {
            *t = if st.tex2d[unit] { st.bound[unit] } else { 0 };
        }
        Prep { dynst, key: PipelineKey::for_parts(color_format, blend, mask, dyn_blend).instanced(), ub, push, tex, viewport: st.viewport }
    }
}

/// Consecutive instances of one mesh: drawn by one instanced draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    pub mesh: u32,
    pub first_instance: u32,
    pub count: u32,
}

/// The runs of a batch whose instance `i` shows mesh `meshes[i]`, in order (the draw order of the parts is kept).
pub fn runs(meshes: &[u32]) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::new();
    runs_into(meshes, &mut out);
    out
}

/// [`runs`] into a buffer kept by the caller (it is cleared first).
pub fn runs_into(meshes: &[u32], out: &mut Vec<Run>) {
    out.clear();
    for (i, &m) in meshes.iter().enumerate() {
        match out.last_mut() {
            Some(r) if r.mesh == m => r.count += 1,
            _ => out.push(Run { mesh: m, first_instance: i as u32, count: 1 }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emu::state::{FLAG_LIGHTING, FLAG_VERTEX_NORMAL, FLAG_VERTEX_UV0};

    const FMT: vk::Format = vk::Format::B8G8R8A8_UNORM;

    fn prep(st: &GlState) -> Prep {
        Prep::of(st, FMT, true)
    }

    /// The state of the entity pass: textured, lit by two lights with colour material, blending off, depth test on.
    fn entity_state() -> GlState {
        let mut s = GlState::default();
        s.set_cap(g::TEXTURE_2D, true);
        s.bound[0] = 7;
        s.set_cap(g::DEPTH_TEST, true);
        s.depth_func = g::LEQUAL;
        s.set_cap(g::LIGHTING, true);
        s.set_cap(g::LIGHT0, true);
        s.set_cap(g::LIGHT0 + 1, true);
        s.set_cap(g::COLOR_MATERIAL, true);
        s.set_cap(g::RESCALE_NORMAL, true);
        s.light.cm_face = g::FRONT_AND_BACK;
        s.light.cm_mode = g::AMBIENT_AND_DIFFUSE;
        s
    }

    #[test]
    fn what_changes_from_part_to_part_is_not_in_the_prep() {
        let mut s = entity_state();
        let a = prep(&s);
        // a part further on: another modelview, colour, normal, texture coordinates and lightmap coordinate
        s.modelview.mult(&Mat4::translate(3.0, 1.0, -2.0).mul(&Mat4::rotate(40.0, 0.0, 1.0, 0.0)));
        s.color = [0.5, 0.25, 1.0, 0.5];
        s.light.track_color(s.color);
        s.normal = [0.0, 1.0, 0.0];
        s.texcoord = [[0.5, 0.5], [240.0, 16.0]];
        assert_eq!(a, prep(&s));
        assert_ne!(a.push.flags & FLAG_LIGHTING, 0);
        assert_ne!(a.push.flags & FLAG_VERTEX_UV0, 0);
        assert_ne!(a.push.flags & FLAG_VERTEX_NORMAL, 0);
    }

    #[test]
    fn the_tracked_material_is_not_told_apart_but_an_untracked_one_is() {
        let mut s = entity_state();
        let a = prep(&s);
        // colour material tracks ambient and diffuse: the emission is the material's own
        s.light.cm_mode = g::AMBIENT_AND_DIFFUSE;
        assert_eq!(a.ub[UB_OFF_MAT_AMB..UB_OFF_MAT_AMB + 16], [0; 16]);
        assert_eq!(a.ub[UB_OFF_MAT_DIF..UB_OFF_MAT_DIF + 16], [0; 16]);
        // without colour material the block's material is read: another colour does not matter, another material does
        s.set_cap(g::COLOR_MATERIAL, false);
        let b = prep(&s);
        assert_ne!(a, b);
        assert_ne!(b.ub[UB_OFF_MAT_DIF..UB_OFF_MAT_DIF + 16], [0; 16]);
    }

    #[test]
    fn the_state_that_makes_another_draw_is_in_the_prep() {
        let base = entity_state();
        let a = prep(&base);
        let changed: Vec<(&str, GlState)> = vec![
            ("texture", { let mut s = base.clone(); s.bound[0] = 8; s }),
            ("texture off", { let mut s = base.clone(); s.set_cap(g::TEXTURE_2D, false); s }),
            ("lightmap", { let mut s = base.clone(); s.set_active_unit(g::TEXTURE1); s.set_cap(g::TEXTURE_2D, true); s.bound[1] = 3; s }),
            ("blend", { let mut s = base.clone(); s.set_cap(g::BLEND, true); s.blend_src = g::SRC_ALPHA; s.blend_dst = g::ONE_MINUS_SRC_ALPHA; s }),
            ("depth mask", { let mut s = base.clone(); s.depth_mask = false; s }),
            ("depth func", { let mut s = base.clone(); s.depth_func = g::EQUAL; s }),
            ("cull", { let mut s = base.clone(); s.set_cap(g::CULL_FACE, true); s }),
            ("alpha test", { let mut s = base.clone(); s.set_cap(g::ALPHA_TEST, true); s.alpha_func = g::GREATER; s.alpha_ref = 0.1; s }),
            ("fog", { let mut s = base.clone(); s.set_cap(g::FOG, true); s.fog.mode = g::LINEAR; s.fog.start = 10.0; s.fog.end = 20.0; s }),
            ("lighting", { let mut s = base.clone(); s.set_cap(g::LIGHTING, false); s }),
            ("a light", { let mut s = base.clone(); s.set_cap(g::LIGHT0 + 1, false); s }),
            ("projection", { let mut s = base.clone(); s.projection.mult(&Mat4::scale(2.0, 2.0, 1.0)); s }),
            ("texture matrix", { let mut s = base.clone(); s.texture[0].mult(&Mat4::translate(0.5, 0.0, 0.0)); s }),
            ("viewport", { let mut s = base.clone(); s.viewport = Some([0, 0, 100, 100]); s }),
            ("colour mask", { let mut s = base.clone(); s.color_mask = [true, true, true, false]; s }),
            ("polygon offset", { let mut s = base.clone(); s.set_cap(g::POLYGON_OFFSET_FILL, true); s.polygon_offset = [-1.0, -1.0]; s }),
        ];
        for (what, s) in &changed {
            assert_ne!(a, prep(s), "{what} must end a batch");
        }
    }

    #[test]
    fn a_logic_op_is_not_batchable() {
        let mut s = entity_state();
        assert!(batchable(&s));
        s.set_cap(g::COLOR_LOGIC_OP, true);
        assert!(batchable(&s), "GL_COPY changes nothing");
        s.logic_op = g::OR_REVERSE;
        assert!(!batchable(&s));
        s.set_cap(g::COLOR_LOGIC_OP, false);
        assert!(batchable(&s));
    }

    #[test]
    fn the_key_is_the_instanced_pipeline() {
        let s = entity_state();
        let p = prep(&s);
        assert!(p.key.instanced);
        assert!(!PipelineKey::derive(&s, FMT, true).instanced);
        assert_eq!(p.dynst.topology, vk::PrimitiveTopology::TRIANGLE_LIST);
    }

    #[test]
    fn runs_join_consecutive_instances_of_one_mesh_and_keep_the_order() {
        assert_eq!(runs(&[]), vec![]);
        assert_eq!(runs(&[4]), vec![Run { mesh: 4, first_instance: 0, count: 1 }]);
        assert_eq!(
            runs(&[1, 1, 2, 2, 2, 1, 3]),
            vec![
                Run { mesh: 1, first_instance: 0, count: 2 },
                Run { mesh: 2, first_instance: 2, count: 3 },
                Run { mesh: 1, first_instance: 5, count: 1 },
                Run { mesh: 3, first_instance: 6, count: 1 },
            ]
        );
        // the instances of the runs cover the batch exactly once
        let meshes = [5, 5, 6, 5, 5, 5, 7, 7];
        let total: u32 = runs(&meshes).iter().map(|r| r.count).sum();
        assert_eq!(total as usize, meshes.len());
    }

    #[test]
    fn a_kept_buffer_holds_the_runs_of_the_last_batch_only() {
        let mut buf = Vec::new();
        runs_into(&[1, 1, 2], &mut buf);
        assert_eq!(buf, runs(&[1, 1, 2]));
        // the next batch replaces them (nothing of the earlier one is left, and the first instance counts from 0 again)
        runs_into(&[9], &mut buf);
        assert_eq!(buf, vec![Run { mesh: 9, first_instance: 0, count: 1 }]);
        runs_into(&[], &mut buf);
        assert!(buf.is_empty());
    }
}
