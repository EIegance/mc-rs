//! SPIR-V compiled from `shaders/*.wgsl` by `build.rs` (naga).

fn words(bytes: &[u8]) -> Vec<u32> {
    bytes.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect()
}

/// The headless test shader: entry points `vs_main` and `fs_main`, one push-constant block (`tri.wgsl`).
pub fn tri_spirv() -> Vec<u32> {
    words(include_bytes!(concat!(env!("OUT_DIR"), "/tri.spv")))
}

/// The fixed-function emulator's uber shader: entry points `vs_main` and `fs_main` (`emu.wgsl`).
pub fn emu_spirv() -> Vec<u32> {
    words(include_bytes!(concat!(env!("OUT_DIR"), "/emu.spv")))
}

/// The modern tier's module: `emu.wgsl` and the bindless entity entry points `vs_inst_b` / `fs_inst_b` (`shaders/parts/emu_bindless.wgsl`). It
/// declares descriptor-indexing capabilities, so only a device that has them (`Device::has_bindless`) may be given it.
pub fn emu_bindless_spirv() -> Vec<u32> {
    words(include_bytes!(concat!(env!("OUT_DIR"), "/emu_bindless.spv")))
}

/// E2's part-pose compute pass: entry point `cs_main` (`entity_pose.wgsl`; no fused multiply-adds, as the CPU's matrix products).
pub fn entity_pose_spirv() -> Vec<u32> {
    words(include_bytes!(concat!(env!("OUT_DIR"), "/entity_pose.spv")))
}

/// The terrain shader: entry points `vs_main` and `fs_main` (`terrain.wgsl`).
pub fn terrain_spirv() -> Vec<u32> {
    words(include_bytes!(concat!(env!("OUT_DIR"), "/terrain.spv")))
}

/// The lean terrain module (GPUCOST2): `terrain.wgsl` without the fade-in, the seam ramp, the glow and the mip levels, entry points `vs_main`, `vs_pal`, `fs_main`, `fs_solid`.
pub fn terrain_lean_spirv() -> Vec<u32> {
    words(include_bytes!(concat!(env!("OUT_DIR"), "/terrain_lean.spv")))
}

/// The World Studio's egui painter: entry points `vs_main` and `fs_main` (`studio_ui.wgsl`).
pub fn studio_ui_spirv() -> Vec<u32> {
    words(include_bytes!(concat!(env!("OUT_DIR"), "/studio_ui.spv")))
}

/// The World Studio's terrain view: `cs_cull`, `vs_main` / `fs_main`, `vs_sky` / `fs_sky` (`studio_scene.wgsl`).
pub fn studio_scene_spirv() -> Vec<u32> {
    words(include_bytes!(concat!(env!("OUT_DIR"), "/studio_scene.spv")))
}

/// The World Studio's far-field clipmap: `vs_main` / `fs_main` (`studio_far.wgsl`).
pub fn studio_far_spirv() -> Vec<u32> {
    words(include_bytes!(concat!(env!("OUT_DIR"), "/studio_far.spv")))
}

/// The World Studio's cave x-ray: `vs_main` / `fs_main` (`studio_xray.wgsl`).
pub fn studio_xray_spirv() -> Vec<u32> {
    words(include_bytes!(concat!(env!("OUT_DIR"), "/studio_xray.spv")))
}

/// The World Studio's finishing pass: `vs_main` / `fs_main` (`studio_post.wgsl`).
pub fn studio_post_spirv() -> Vec<u32> {
    words(include_bytes!(concat!(env!("OUT_DIR"), "/studio_post.spv")))
}

/// Render Scale's upscale pass (LOWEND-2): entry points `vs_main` and `fs_main` (`upscale.wgsl`).
pub fn upscale_spirv() -> Vec<u32> {
    words(include_bytes!(concat!(env!("OUT_DIR"), "/upscale.spv")))
}

/// FSR 1's upscaling pass (LOWEND-4, EASU): entry points `vs_main` and `fs_main` (`fsr_easu.wgsl`).
pub fn fsr_easu_spirv() -> Vec<u32> {
    words(include_bytes!(concat!(env!("OUT_DIR"), "/fsr_easu.spv")))
}

/// The terrain's culling compute shader: entry point `cs_main` (`terrain_cull.wgsl`, VK11).
pub fn terrain_cull_spirv() -> Vec<u32> {
    words(include_bytes!(concat!(env!("OUT_DIR"), "/terrain_cull.spv")))
}

/// The occlusion culling compute half: entry points cs_split and cs_resolve (terrain_occlude.wgsl).
pub fn terrain_occlude_spirv() -> Vec<u32> {
    words(include_bytes!(concat!(env!("OUT_DIR"), "/terrain_occlude.spv")))
}

/// The occlusion culling box raster: entry points vs_box and fs_box (terrain_occlude_box.wgsl).
pub fn terrain_occlude_box_spirv() -> Vec<u32> {
    words(include_bytes!(concat!(env!("OUT_DIR"), "/terrain_occlude_box.spv")))
}

/// The ordered translucent compaction (SOD-7): entry points `cs_flag`, `cs_scan` and `cs_scatter` (`terrain_order.wgsl`).
pub fn terrain_order_spirv() -> Vec<u32> {
    words(include_bytes!(concat!(env!("OUT_DIR"), "/terrain_order.spv")))
}

/// The SMAA post passes (F3): entry points `vs_main`, `fs_edges`, `fs_weights` and `fs_blend` (`smaa.wgsl`).
pub fn smaa_spirv() -> Vec<u32> {
    words(include_bytes!(concat!(env!("OUT_DIR"), "/smaa.spv")))
}

/// The HDR output pass (`hdr.wgsl`, `crate::hdr`): entry points `vs_main` and `fs_main`.
pub fn hdr_spirv() -> Vec<u32> {
    words(include_bytes!(concat!(env!("OUT_DIR"), "/hdr.spv")))
}

/// The FXAA post pass (F2): entry points `vs_main` and `fs_main` (`fxaa.wgsl`).
pub fn fxaa_spirv() -> Vec<u32> {
    words(include_bytes!(concat!(env!("OUT_DIR"), "/fxaa.spv")))
}

/// The light shafts passes (ATM-7): entry points `vs_main`, `fs_blur` and `fs_compose` (`shafts.wgsl`).
pub fn shafts_spirv() -> Vec<u32> {
    words(include_bytes!(concat!(env!("OUT_DIR"), "/shafts.spv")))
}

/// The TAAU resolve pass (AA-2): entry points `vs_main` and `fs_main` (`taau_resolve.wgsl`).
pub fn taau_resolve_spirv() -> Vec<u32> {
    words(include_bytes!(concat!(env!("OUT_DIR"), "/taau_resolve.spv")))
}

/// The TAAU sharpen pass (AA-2): entry points `vs_main` and `fs_main` (`taau_sharpen.wgsl`).
pub fn taau_sharpen_spirv() -> Vec<u32> {
    words(include_bytes!(concat!(env!("OUT_DIR"), "/taau_sharpen.spv")))
}

/// The GPU micro-bench's fill test: entry points `vs_main` and `fs_main` (`microbench_fill.wgsl`).
pub fn microbench_fill_spirv() -> Vec<u32> {
    words(include_bytes!(concat!(env!("OUT_DIR"), "/microbench_fill.spv")))
}

/// The GPU micro-bench's texture test: entry points `vs_main` and `fs_main` (`microbench_tex.wgsl`).
pub fn microbench_tex_spirv() -> Vec<u32> {
    words(include_bytes!(concat!(env!("OUT_DIR"), "/microbench_tex.spv")))
}

/// The GPU micro-bench's compute test: entry point `cs_main` (`microbench_alu.wgsl`).
pub fn microbench_alu_spirv() -> Vec<u32> {
    words(include_bytes!(concat!(env!("OUT_DIR"), "/microbench_alu.spv")))
}

/// The GPU micro-bench's bandwidth test: entry point `cs_main` (`microbench_bw.wgsl`).
pub fn microbench_bw_spirv() -> Vec<u32> {
    words(include_bytes!(concat!(env!("OUT_DIR"), "/microbench_bw.spv")))
}

/// The push-constant block of `tri.wgsl` (std430 layout: colour 0..16, offset 16..24, z 24..28, size 32).
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)]
pub struct TriPush {
    pub color: [f32; 4],
    pub offset: [f32; 2],
    pub z: f32,
    pub _pad: f32,
}

impl TriPush {
    pub const SIZE: u32 = 32;

    pub fn to_bytes(&self) -> [u8; 32] {
        let mut out = [0u8; 32];
        let vals = [
            self.color[0],
            self.color[1],
            self.color[2],
            self.color[3],
            self.offset[0],
            self.offset[1],
            self.z,
            self._pad,
        ];
        for (i, v) in vals.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spirv_has_the_magic_number_and_both_entry_points() {
        let w = tri_spirv();
        assert_eq!(w[0], 0x0723_0203);
        let bytes: Vec<u8> = w.iter().flat_map(|x| x.to_le_bytes()).collect();
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("vs_main"));
        assert!(text.contains("fs_main"));
    }

    #[test]
    fn the_emulator_shader_has_both_entry_points() {
        let w = emu_spirv();
        assert_eq!(w[0], 0x0723_0203);
        let bytes: Vec<u8> = w.iter().flat_map(|x| x.to_le_bytes()).collect();
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("vs_main"));
        assert!(text.contains("fs_main"));
    }

    /// The `OpCapability` values of a SPIR-V module.
    fn capabilities(words: &[u32]) -> Vec<u32> {
        let mut caps = Vec::new();
        let mut at = 5;
        while at < words.len() {
            let (count, op) = ((words[at] >> 16) as usize, words[at] & 0xffff);
            assert!(count > 0, "a broken instruction at word {at}");
            if op == 17 {
                caps.push(words[at + 1]);
            }
            at += count;
        }
        caps
    }

    #[test]
    fn the_bindless_module_needs_the_indexing_capabilities_and_the_baseline_one_does_not() {
        // 5301: ShaderNonUniform, 5302: RuntimeDescriptorArray, 5307: SampledImageArrayNonUniformIndexing
        let indexing = [5301u32, 5302, 5307];
        let base = capabilities(&emu_spirv());
        assert!(!base.iter().any(|c| indexing.contains(c)), "the baseline pipelines must not need descriptor indexing: {base:?}");
        let modern_words = emu_bindless_spirv();
        let modern = capabilities(&modern_words);
        assert!(modern.contains(&5301), "the non-uniform texture index must be decorated: {modern:?}");
        let bytes: Vec<u8> = modern_words.iter().flat_map(|x| x.to_le_bytes()).collect();
        let text = String::from_utf8_lossy(&bytes);
        for entry in ["vs_main", "fs_main", "fs_main_ms", "vs_inst", "vs_inst_b", "fs_inst_b", "fs_inst_b_ms"] {
            assert!(text.contains(entry), "{entry}");
        }
        // (the baseline module has no bindless entry points)
        let base_bytes: Vec<u8> = emu_spirv().iter().flat_map(|x| x.to_le_bytes()).collect();
        assert!(!String::from_utf8_lossy(&base_bytes).contains("fs_inst_b"));
    }

    #[test]
    fn push_bytes_layout() {
        let p = TriPush { color: [1.0, 2.0, 3.0, 4.0], offset: [5.0, 6.0], z: 7.0, _pad: 0.0 };
        let b = p.to_bytes();
        assert_eq!(f32::from_le_bytes(b[0..4].try_into().unwrap()), 1.0);
        assert_eq!(f32::from_le_bytes(b[12..16].try_into().unwrap()), 4.0);
        assert_eq!(f32::from_le_bytes(b[16..20].try_into().unwrap()), 5.0);
        assert_eq!(f32::from_le_bytes(b[20..24].try_into().unwrap()), 6.0);
        assert_eq!(f32::from_le_bytes(b[24..28].try_into().unwrap()), 7.0);
        assert_eq!(std::mem::size_of::<TriPush>(), TriPush::SIZE as usize);
    }
}
