//! From GL state to Vulkan pipeline state. The few bits that make a pipeline (`PipelineKey`: blend function, colour mask, target format)
//! and everything that is set dynamically on the command buffer instead (`DynState`: depth test / write / compare, cull mode,
//! topology; with extended dynamic state 3 also the blend and the colour mask, which then leave the key). Depth is reverse-Z
//! (`docs/CLIENT_PERF_VULKAN.md` D3): the depth buffer is cleared to 0 and a nearer fragment is larger, so GL's compare functions flip.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use ash::vk;

use super::glenum as g;
use super::state::GlState;
use crate::device::Device;
use crate::error::{VkCtx, VkError};

/// The blend function as a pipeline sees it. A disabled blend is normalised to zeros so that it is one pipeline whatever `glBlendFunc` holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BlendKey {
    pub enabled: bool,
    pub src: u32,
    pub dst: u32,
}

impl BlendKey {
    /// The blend of the state: a disabled blend is one key whatever `glBlendFunc` holds.
    pub fn of(st: &GlState) -> BlendKey {
        if st.blend() {
            BlendKey { enabled: true, src: st.blend_src, dst: st.blend_dst }
        } else {
            BlendKey { enabled: false, src: 0, dst: 0 }
        }
    }
}

/// What makes two draws need two pipelines.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PipelineKey {
    pub color_format: i32,
    pub blend: BlendKey,
    /// Bit 0 red .. bit 3 alpha.
    pub write_mask: u8,
    /// The vertex stage is `vs_inst` (the native entity path, N1: one record per instance in a storage buffer) instead of `vs_main`.
    pub instanced: bool,
    /// With `instanced`: the texture of a part is an index in the instance into the bindless arrays of set 4 (N1c, modern tier): the entry points
    /// `vs_inst_b` / `fs_inst_b` of the `emu_bindless` module.
    pub bindless: bool,
    /// The vertex stage is `vs_cloud` (SOD-20, the cached fancy clouds: the scroll is added in the shader, the colour is a second vertex stream).
    pub cloud: bool,
    /// The sample count of the attachments the pipeline draws into (F2: 1 outside a multisampled world).
    pub samples: u8,
}

impl PipelineKey {
    /// `dynamic_blend`: the device has extended dynamic state 3 for blend and colour mask, so neither is part of the pipeline.
    pub fn derive(st: &GlState, color_format: vk::Format, dynamic_blend: bool) -> PipelineKey {
        PipelineKey::for_parts(color_format, BlendKey::of(st), write_mask_bits(&st.color_mask), dynamic_blend)
    }

    /// The key for a blend function and colour write mask (neither is part of it with dynamic blend state).
    pub fn for_parts(color_format: vk::Format, blend: BlendKey, write_mask: u8, dynamic_blend: bool) -> PipelineKey {
        if dynamic_blend {
            return PipelineKey { color_format: color_format.as_raw(), blend: BlendKey { enabled: false, src: 0, dst: 0 }, write_mask: 0xF, instanced: false, bindless: false, cloud: false, samples: 1 };
        }
        let blend = if blend.enabled { blend } else { BlendKey { enabled: false, src: 0, dst: 0 } };
        PipelineKey { color_format: color_format.as_raw(), blend, write_mask, instanced: false, bindless: false, cloud: false, samples: 1 }
    }

    /// The same key for attachments of `samples` samples.
    pub fn with_samples(mut self, samples: u8) -> PipelineKey {
        self.samples = samples.max(1);
        self
    }

    /// The same key for the instanced vertex stage.
    pub fn instanced(mut self) -> PipelineKey {
        self.instanced = true;
        self
    }

    /// The same key for the cloud vertex stage.
    pub fn cloud(mut self) -> PipelineKey {
        self.cloud = true;
        self
    }

    /// The same key for the instanced vertex stage with the bindless texture lookup.
    pub fn bindless(mut self) -> PipelineKey {
        self.instanced = true;
        self.bindless = true;
        self
    }
}

/// `glColorMask` as bits.
pub fn write_mask_bits(m: &[bool; 4]) -> u8 {
    u8::from(m[0]) | u8::from(m[1]) << 1 | u8::from(m[2]) << 2 | u8::from(m[3]) << 3
}

pub fn write_mask_flags(bits: u8) -> vk::ColorComponentFlags {
    let mut f = vk::ColorComponentFlags::empty();
    if bits & 1 != 0 {
        f |= vk::ColorComponentFlags::R;
    }
    if bits & 2 != 0 {
        f |= vk::ColorComponentFlags::G;
    }
    if bits & 4 != 0 {
        f |= vk::ColorComponentFlags::B;
    }
    if bits & 8 != 0 {
        f |= vk::ColorComponentFlags::A;
    }
    f
}

/// A GL blend factor as Vulkan's. `None` for one the emulator does not draw (the constant colours).
pub fn blend_factor(gl: u32) -> Option<vk::BlendFactor> {
    Some(match gl {
        g::ZERO => vk::BlendFactor::ZERO,
        g::ONE => vk::BlendFactor::ONE,
        g::SRC_COLOR => vk::BlendFactor::SRC_COLOR,
        g::ONE_MINUS_SRC_COLOR => vk::BlendFactor::ONE_MINUS_SRC_COLOR,
        g::SRC_ALPHA => vk::BlendFactor::SRC_ALPHA,
        g::ONE_MINUS_SRC_ALPHA => vk::BlendFactor::ONE_MINUS_SRC_ALPHA,
        g::DST_ALPHA => vk::BlendFactor::DST_ALPHA,
        g::ONE_MINUS_DST_ALPHA => vk::BlendFactor::ONE_MINUS_DST_ALPHA,
        g::DST_COLOR => vk::BlendFactor::DST_COLOR,
        g::ONE_MINUS_DST_COLOR => vk::BlendFactor::ONE_MINUS_DST_COLOR,
        g::SRC_ALPHA_SATURATE => vk::BlendFactor::SRC_ALPHA_SATURATE,
        _ => return None,
    })
}

/// The blend equation of a key: `src * sf + dst * df` for colour and alpha with the same factors, as `glBlendFunc` does.
pub fn blend_equation(b: &BlendKey) -> vk::ColorBlendEquationEXT {
    let sf = blend_factor(b.src).unwrap_or(vk::BlendFactor::ONE);
    let df = blend_factor(b.dst).unwrap_or(vk::BlendFactor::ZERO);
    vk::ColorBlendEquationEXT::default()
        .src_color_blend_factor(sf)
        .dst_color_blend_factor(df)
        .color_blend_op(vk::BlendOp::ADD)
        .src_alpha_blend_factor(sf)
        .dst_alpha_blend_factor(df)
        .alpha_blend_op(vk::BlendOp::ADD)
}

/// GL's depth function under reverse-Z (larger depth = nearer): `GL_LESS` passes the nearer fragment, which is the greater value.
pub fn depth_compare(gl: u32) -> vk::CompareOp {
    match gl {
        g::NEVER => vk::CompareOp::NEVER,
        g::LESS => vk::CompareOp::GREATER,
        g::EQUAL => vk::CompareOp::EQUAL,
        g::LEQUAL => vk::CompareOp::GREATER_OR_EQUAL,
        g::GREATER => vk::CompareOp::LESS,
        g::NOTEQUAL => vk::CompareOp::NOT_EQUAL,
        g::GEQUAL => vk::CompareOp::LESS_OR_EQUAL,
        _ => vk::CompareOp::ALWAYS,
    }
}

/// The cull mode: none when `GL_CULL_FACE` is off. Front faces are counter-clockwise, as GL's default (the viewport's negative height
/// keeps GL's winding, see `emu::mod`).
pub fn cull_mode(enabled: bool, gl: u32) -> vk::CullModeFlags {
    if !enabled {
        return vk::CullModeFlags::NONE;
    }
    match gl {
        g::FRONT => vk::CullModeFlags::FRONT,
        g::FRONT_AND_BACK => vk::CullModeFlags::FRONT_AND_BACK,
        _ => vk::CullModeFlags::BACK,
    }
}

/// How a GL primitive is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prim {
    /// Independent triangles, `GL_TRIANGLES`.
    Triangles,
    Strip,
    Fan,
    /// `GL_QUADS`: every four vertices make two indexed triangles.
    Quads,
}

impl Prim {
    /// `None`: lines and points (VK7: lines are expanded to quads).
    pub fn of(mode: u32) -> Option<Prim> {
        Some(match mode {
            g::TRIANGLES => Prim::Triangles,
            g::TRIANGLE_STRIP | g::QUAD_STRIP => Prim::Strip,
            g::TRIANGLE_FAN | g::POLYGON => Prim::Fan,
            g::QUADS => Prim::Quads,
            _ => return None,
        })
    }

    pub fn topology(self) -> vk::PrimitiveTopology {
        match self {
            Prim::Triangles | Prim::Quads => vk::PrimitiveTopology::TRIANGLE_LIST,
            Prim::Strip => vk::PrimitiveTopology::TRIANGLE_STRIP,
            Prim::Fan => vk::PrimitiveTopology::TRIANGLE_FAN,
        }
    }
}

/// The dynamic state a draw needs, derived from the GL state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DynState {
    pub cull: vk::CullModeFlags,
    pub depth_test: bool,
    pub depth_write: bool,
    pub depth_op: vk::CompareOp,
    pub topology: vk::PrimitiveTopology,
    /// With extended dynamic state 3 only: blend enable, equation (from the key's blend) and colour write mask.
    pub blend: BlendKey,
    pub write_mask: u8,
    /// `glPolygonOffset` under reverse-Z: the depth bias `(constant factor, slope factor)`, both zero without `GL_POLYGON_OFFSET_FILL`.
    pub bias: [f32; 2],
    /// SOD-22: the viewport's depth range is `[0, 0]` (see `GlState::depth_flat`).
    pub depth_flat: bool,
}

/// GL's offset moves a polygon towards the viewer for negative values (smaller depth); under reverse-Z nearer is larger, so Vulkan's bias is
/// the negated pair: `units` become the constant factor, `factor` the slope factor.
pub fn depth_bias(enabled: bool, factor: f32, units: f32) -> [f32; 2] {
    if enabled {
        [-units, -factor]
    } else {
        [0.0, 0.0]
    }
}

impl DynState {
    pub fn derive(st: &GlState, prim: Prim) -> DynState {
        DynState {
            cull: cull_mode(st.cull(), st.cull_mode),
            depth_test: st.depth_test(),
            depth_write: st.depth_mask,
            depth_op: depth_compare(st.depth_func),
            topology: prim.topology(),
            blend: BlendKey::of(st),
            write_mask: write_mask_bits(&st.color_mask),
            bias: depth_bias(st.cap(g::POLYGON_OFFSET_FILL), st.polygon_offset[0], st.polygon_offset[1]),
            depth_flat: st.depth_flat,
        }
    }
}

/// A multiplicative hasher for the pipeline cache's small keys (the default SipHash costs more than the lookup is worth per draw).
#[derive(Default, Clone, Copy)]
pub struct FxHasher(u64);

impl Hasher for FxHasher {
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(u64::from(b));
        }
    }

    fn write_u64(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }

    fn write_u32(&mut self, v: u32) {
        self.write_u64(u64::from(v));
    }

    fn write_i32(&mut self, v: i32) {
        self.write_u64(v as u32 as u64);
    }

    fn write_u8(&mut self, v: u8) {
        self.write_u64(u64::from(v));
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

pub type FxMap<K, V> = HashMap<K, V, BuildHasherDefault<FxHasher>>;

/// The pipelines made so far, by key, with the last one looked up (draws repeat their state).
#[derive(Default)]
pub struct PipelineCache {
    map: FxMap<PipelineKey, vk::Pipeline>,
    last: Option<(PipelineKey, vk::Pipeline)>,
    /// Pipelines created (the profile's "pipeline builds").
    pub created: u32,
}

impl PipelineCache {
    pub fn get(&mut self, key: &PipelineKey) -> Option<vk::Pipeline> {
        if let Some((k, p)) = &self.last {
            if k == key {
                return Some(*p);
            }
        }
        let p = *self.map.get(key)?;
        self.last = Some((*key, p));
        Some(p)
    }

    pub fn insert(&mut self, key: PipelineKey, p: vk::Pipeline) {
        self.map.insert(key, p);
        self.last = Some((key, p));
        self.created += 1;
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn destroy(&mut self, device: &Device) {
        for (_, p) in self.map.drain() {
            unsafe { device.raw().destroy_pipeline(p, None) };
        }
        self.last = None;
    }
}

/// The vertex layout of every pipeline: the tesselator's 32 bytes (position, uv0, colour, normal, unit-1 coordinates as raw shorts).
pub fn vertex_attributes() -> [vk::VertexInputAttributeDescription; 5] {
    [
        vk::VertexInputAttributeDescription { location: 0, binding: 0, format: vk::Format::R32G32B32_SFLOAT, offset: 0 },
        vk::VertexInputAttributeDescription { location: 1, binding: 0, format: vk::Format::R32G32_SFLOAT, offset: 12 },
        vk::VertexInputAttributeDescription { location: 2, binding: 0, format: vk::Format::R8G8B8A8_UNORM, offset: 20 },
        vk::VertexInputAttributeDescription { location: 3, binding: 0, format: vk::Format::R8G8B8A8_SNORM, offset: 24 },
        vk::VertexInputAttributeDescription { location: 4, binding: 0, format: vk::Format::R16G16_SINT, offset: 28 },
    ]
}

/// Makes the pipeline for `key` (one uber shader, dynamic rendering into `key.color_format` and D32). `dynamic_blend`: blend enable, equation and
/// colour write mask are dynamic state (extended dynamic state 3), else the key's blend and mask are baked in.
pub fn create_pipeline(
    device: &Device,
    layout: vk::PipelineLayout,
    module: vk::ShaderModule,
    key: &PipelineKey,
    dynamic_blend: bool,
) -> Result<vk::Pipeline, VkError> {
    let stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(module)
            .name(match (key.instanced, key.bindless) {
                (true, true) => c"vs_inst_b",
                (true, false) => c"vs_inst",
                (false, _) if key.cloud => c"vs_cloud",
                (false, _) => c"vs_main",
            }),
        vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::FRAGMENT).module(module).name(match (key.bindless && key.instanced, key.samples > 1) {
            (true, false) => c"fs_inst_b",
            // (F2b: into a multisampled target the alpha test runs per sample, see `fs_main_ms` of emu.wgsl)
            (true, true) => c"fs_inst_b_ms",
            (false, false) => c"fs_main",
            (false, true) => c"fs_main_ms",
        }),
    ];
    let mut bindings = vec![vk::VertexInputBindingDescription { binding: 0, stride: 32, input_rate: vk::VertexInputRate::VERTEX }];
    // (the instanced stage reads the position, texture coordinate and normal only: the colour and lightmap coordinate are the instance's)
    let mut attributes: Vec<_> = vertex_attributes().into_iter().filter(|a| !key.instanced || matches!(a.location, 0 | 1 | 3)).collect();
    if key.cloud {
        // (the clouds' colour comes from a second stream of four bytes per vertex, written each frame: the mesh itself never changes)
        bindings.push(vk::VertexInputBindingDescription { binding: 1, stride: 4, input_rate: vk::VertexInputRate::VERTEX });
        for a in attributes.iter_mut().filter(|a| a.location == 2) {
            (a.binding, a.offset) = (1, 0);
        }
    }
    let vertex_input = vk::PipelineVertexInputStateCreateInfo::default()
        .vertex_binding_descriptions(&bindings)
        .vertex_attribute_descriptions(&attributes);
    let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default().topology(vk::PrimitiveTopology::TRIANGLE_LIST);
    let viewport = vk::PipelineViewportStateCreateInfo::default().viewport_count(1).scissor_count(1);
    let raster = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(vk::CullModeFlags::NONE)
        .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
        // (the bias is dynamic; zero values are no offset)
        .depth_bias_enable(true)
        .line_width(1.0);
    let multisample = vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(crate::post::sample_flags(key.samples));
    let depth_state = vk::PipelineDepthStencilStateCreateInfo::default();
    let (sf, df) = (
        blend_factor(key.blend.src).unwrap_or(vk::BlendFactor::ONE),
        blend_factor(key.blend.dst).unwrap_or(vk::BlendFactor::ZERO),
    );
    let attachment = [vk::PipelineColorBlendAttachmentState::default()
        .blend_enable(key.blend.enabled)
        .src_color_blend_factor(sf)
        .dst_color_blend_factor(df)
        .color_blend_op(vk::BlendOp::ADD)
        .src_alpha_blend_factor(sf)
        .dst_alpha_blend_factor(df)
        .alpha_blend_op(vk::BlendOp::ADD)
        .color_write_mask(write_mask_flags(key.write_mask))];
    let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&attachment);
    let mut states = vec![
        vk::DynamicState::VIEWPORT,
        vk::DynamicState::SCISSOR,
        vk::DynamicState::CULL_MODE,
        vk::DynamicState::DEPTH_TEST_ENABLE,
        vk::DynamicState::DEPTH_WRITE_ENABLE,
        vk::DynamicState::DEPTH_COMPARE_OP,
        vk::DynamicState::PRIMITIVE_TOPOLOGY,
        vk::DynamicState::DEPTH_BIAS,
    ];
    if dynamic_blend {
        states.extend([
            vk::DynamicState::COLOR_BLEND_ENABLE_EXT,
            vk::DynamicState::COLOR_BLEND_EQUATION_EXT,
            vk::DynamicState::COLOR_WRITE_MASK_EXT,
        ]);
    }
    let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&states);
    let color_formats = [vk::Format::from_raw(key.color_format)];
    let mut rendering = vk::PipelineRenderingCreateInfo::default()
        .color_attachment_formats(&color_formats)
        .depth_attachment_format(crate::frame::DEPTH_FORMAT);
    let pci = [vk::GraphicsPipelineCreateInfo::default()
        .push_next(&mut rendering)
        .stages(&stages)
        .vertex_input_state(&vertex_input)
        .input_assembly_state(&input_assembly)
        .viewport_state(&viewport)
        .rasterization_state(&raster)
        .multisample_state(&multisample)
        .depth_stencil_state(&depth_state)
        .color_blend_state(&blend)
        .dynamic_state(&dynamic)
        .layout(layout)];
    let made = unsafe { device.raw().create_graphics_pipelines(vk::PipelineCache::null(), &pci, None) };
    made.map(|v| v[0]).map_err(|(_, e)| VkError::Vk("vkCreateGraphicsPipelines", e))
}

/// Creates the shader module of the uber shader.
pub fn create_shader_module(device: &Device, words: &[u32]) -> Result<vk::ShaderModule, VkError> {
    unsafe { device.raw().create_shader_module(&vk::ShaderModuleCreateInfo::default().code(words), None) }.ctx("vkCreateShaderModule")
}

#[cfg(test)]
mod tests {
    use super::*;
    use ash::vk::Handle;

    const FMT: vk::Format = vk::Format::B8G8R8A8_UNORM;

    #[test]
    fn the_same_state_is_the_same_key_and_blend_funcs_differ() {
        let mut s = GlState::default();
        let a = PipelineKey::derive(&s, FMT, false);
        assert_eq!(a, PipelineKey::derive(&s, FMT, false));
        s.set_cap(g::BLEND, true);
        s.blend_src = g::SRC_ALPHA;
        s.blend_dst = g::ONE_MINUS_SRC_ALPHA;
        let b = PipelineKey::derive(&s, FMT, false);
        assert_ne!(a, b);
        assert_eq!(b.blend, BlendKey { enabled: true, src: g::SRC_ALPHA, dst: g::ONE_MINUS_SRC_ALPHA });
        s.blend_dst = g::ONE;
        assert_ne!(b, PipelineKey::derive(&s, FMT, false));
    }

    #[test]
    fn a_disabled_blend_is_one_pipeline_whatever_the_function_says() {
        let mut s = GlState::default();
        let a = PipelineKey::derive(&s, FMT, false);
        s.blend_src = g::DST_COLOR;
        s.blend_dst = g::SRC_COLOR;
        assert_eq!(a, PipelineKey::derive(&s, FMT, false));
        assert_eq!(a.blend, BlendKey { enabled: false, src: 0, dst: 0 });
    }

    #[test]
    fn the_colour_mask_and_the_format_are_in_the_key() {
        let mut s = GlState::default();
        let a = PipelineKey::derive(&s, FMT, false);
        assert_eq!(a.write_mask, 0xF);
        s.color_mask = [true, true, true, false];
        let b = PipelineKey::derive(&s, FMT, false);
        assert_eq!(b.write_mask, 0b0111);
        assert_ne!(a, b);
        assert_ne!(a, PipelineKey::derive(&GlState::default(), vk::Format::R8G8B8A8_UNORM, false));
        s.color_mask = [false; 4];
        assert_eq!(PipelineKey::derive(&s, FMT, false).write_mask, 0);
    }

    #[test]
    fn depth_cull_and_topology_are_dynamic_not_in_the_key() {
        let mut s = GlState::default();
        let a = PipelineKey::derive(&s, FMT, false);
        s.set_cap(g::DEPTH_TEST, true);
        s.set_cap(g::CULL_FACE, true);
        s.depth_func = g::LEQUAL;
        s.depth_mask = false;
        s.cull_mode = g::FRONT;
        s.set_cap(g::FOG, true);
        s.set_cap(g::ALPHA_TEST, true);
        s.set_cap(g::TEXTURE_2D, true);
        assert_eq!(a, PipelineKey::derive(&s, FMT, false));
    }

    #[test]
    fn with_dynamic_blend_the_key_has_nothing_but_the_format() {
        let mut s = GlState::default();
        let a = PipelineKey::derive(&s, FMT, true);
        assert_eq!((a.write_mask, a.blend.enabled), (0xF, false));
        s.set_cap(g::BLEND, true);
        s.blend_src = g::SRC_ALPHA;
        s.color_mask = [false; 4];
        assert_eq!(a, PipelineKey::derive(&s, FMT, true));
        assert_ne!(a, PipelineKey::derive(&s, vk::Format::R8G8B8A8_UNORM, true));
    }

    #[test]
    fn the_dynamic_state_follows_the_gl_state() {
        let mut s = GlState::default();
        let d = DynState::derive(&s, Prim::Quads);
        assert_eq!(d.cull, vk::CullModeFlags::NONE);
        assert!(!d.depth_test && d.depth_write);
        assert_eq!(d.depth_op, vk::CompareOp::GREATER);
        assert_eq!(d.topology, vk::PrimitiveTopology::TRIANGLE_LIST);
        s.set_cap(g::DEPTH_TEST, true);
        s.set_cap(g::CULL_FACE, true);
        s.depth_func = g::LEQUAL;
        s.depth_mask = false;
        s.set_cap(g::BLEND, true);
        s.blend_src = g::SRC_ALPHA;
        s.blend_dst = g::ONE_MINUS_SRC_ALPHA;
        s.color_mask = [true, false, true, true];
        let d = DynState::derive(&s, Prim::Fan);
        assert_eq!(d.cull, vk::CullModeFlags::BACK);
        assert!(d.depth_test && !d.depth_write);
        assert_eq!(d.depth_op, vk::CompareOp::GREATER_OR_EQUAL);
        assert_eq!(d.topology, vk::PrimitiveTopology::TRIANGLE_FAN);
        assert_eq!(d.blend, BlendKey { enabled: true, src: g::SRC_ALPHA, dst: g::ONE_MINUS_SRC_ALPHA });
        assert_eq!(d.write_mask, 0b1101);
        assert_eq!(d.bias, [0.0, 0.0]);
    }

    /// SOD-22: the flat depth range is part of the draw's dynamic state, so merged draws and entity batches never straddle it.
    #[test]
    fn the_flat_depth_range_is_in_the_dynamic_state() {
        let mut s = GlState::default();
        let plain = DynState::derive(&s, Prim::Quads);
        assert!(!plain.depth_flat);
        s.depth_flat = true;
        let flat = DynState::derive(&s, Prim::Quads);
        assert!(flat.depth_flat);
        assert_ne!(plain, flat);
        s.depth_flat = false;
        assert_eq!(DynState::derive(&s, Prim::Quads), plain);
    }

    #[test]
    fn polygon_offset_becomes_a_negated_depth_bias_only_while_enabled() {
        let mut s = GlState::default();
        s.polygon_offset = [-3.0, -3.0];
        assert_eq!(DynState::derive(&s, Prim::Quads).bias, [0.0, 0.0]);
        s.set_cap(g::POLYGON_OFFSET_FILL, true);
        assert_eq!(DynState::derive(&s, Prim::Quads).bias, [3.0, 3.0]);
        s.polygon_offset = [1.0, 2.0];
        assert_eq!(DynState::derive(&s, Prim::Quads).bias, [-2.0, -1.0]);
        assert_eq!(depth_bias(false, 5.0, 5.0), [0.0, 0.0]);
    }

    #[test]
    fn depth_functions_flip_under_reverse_z() {
        use vk::CompareOp as C;
        let table = [
            (g::NEVER, C::NEVER),
            (g::LESS, C::GREATER),
            (g::EQUAL, C::EQUAL),
            (g::LEQUAL, C::GREATER_OR_EQUAL),
            (g::GREATER, C::LESS),
            (g::NOTEQUAL, C::NOT_EQUAL),
            (g::GEQUAL, C::LESS_OR_EQUAL),
            (g::ALWAYS, C::ALWAYS),
        ];
        for (gl, vk_op) in table {
            assert_eq!(depth_compare(gl), vk_op, "{gl:#x}");
        }
    }

    #[test]
    fn blend_factors_map_one_to_one() {
        use vk::BlendFactor as B;
        let table = [
            (g::ZERO, B::ZERO),
            (g::ONE, B::ONE),
            (g::SRC_COLOR, B::SRC_COLOR),
            (g::ONE_MINUS_SRC_COLOR, B::ONE_MINUS_SRC_COLOR),
            (g::SRC_ALPHA, B::SRC_ALPHA),
            (g::ONE_MINUS_SRC_ALPHA, B::ONE_MINUS_SRC_ALPHA),
            (g::DST_ALPHA, B::DST_ALPHA),
            (g::ONE_MINUS_DST_ALPHA, B::ONE_MINUS_DST_ALPHA),
            (g::DST_COLOR, B::DST_COLOR),
            (g::ONE_MINUS_DST_COLOR, B::ONE_MINUS_DST_COLOR),
            (g::SRC_ALPHA_SATURATE, B::SRC_ALPHA_SATURATE),
        ];
        for (gl, v) in table {
            assert_eq!(blend_factor(gl), Some(v), "{gl:#x}");
        }
        // the constant-colour factors are not drawn
        assert_eq!(blend_factor(0x8001), None);
        let eq = blend_equation(&BlendKey { enabled: true, src: g::SRC_ALPHA, dst: g::ONE_MINUS_SRC_ALPHA });
        assert_eq!(eq.src_color_blend_factor, B::SRC_ALPHA);
        assert_eq!(eq.src_alpha_blend_factor, B::SRC_ALPHA);
        assert_eq!(eq.dst_color_blend_factor, B::ONE_MINUS_SRC_ALPHA);
        assert_eq!(eq.dst_alpha_blend_factor, B::ONE_MINUS_SRC_ALPHA);
    }

    #[test]
    fn the_cull_mode_is_none_without_the_capability() {
        assert_eq!(cull_mode(false, g::BACK), vk::CullModeFlags::NONE);
        assert_eq!(cull_mode(true, g::BACK), vk::CullModeFlags::BACK);
        assert_eq!(cull_mode(true, g::FRONT), vk::CullModeFlags::FRONT);
        assert_eq!(cull_mode(true, g::FRONT_AND_BACK), vk::CullModeFlags::FRONT_AND_BACK);
    }

    #[test]
    fn primitives_map_to_topologies() {
        assert_eq!(Prim::of(g::QUADS), Some(Prim::Quads));
        assert_eq!(Prim::of(g::TRIANGLES), Some(Prim::Triangles));
        assert_eq!(Prim::of(g::TRIANGLE_STRIP), Some(Prim::Strip));
        assert_eq!(Prim::of(g::QUAD_STRIP), Some(Prim::Strip));
        assert_eq!(Prim::of(g::TRIANGLE_FAN), Some(Prim::Fan));
        assert_eq!(Prim::of(g::POLYGON), Some(Prim::Fan));
        for lines in [g::POINTS, g::LINES, g::LINE_LOOP, g::LINE_STRIP] {
            assert_eq!(Prim::of(lines), None);
        }
        assert_eq!(Prim::Quads.topology(), vk::PrimitiveTopology::TRIANGLE_LIST);
        assert_eq!(Prim::Triangles.topology(), vk::PrimitiveTopology::TRIANGLE_LIST);
        assert_eq!(Prim::Strip.topology(), vk::PrimitiveTopology::TRIANGLE_STRIP);
        assert_eq!(Prim::Fan.topology(), vk::PrimitiveTopology::TRIANGLE_FAN);
    }

    #[test]
    fn the_write_mask_bits_round_trip() {
        for bits in 0..16u8 {
            let m = [bits & 1 != 0, bits & 2 != 0, bits & 4 != 0, bits & 8 != 0];
            assert_eq!(write_mask_bits(&m), bits);
            let f = write_mask_flags(bits);
            assert_eq!(f.contains(vk::ColorComponentFlags::R), m[0]);
            assert_eq!(f.contains(vk::ColorComponentFlags::G), m[1]);
            assert_eq!(f.contains(vk::ColorComponentFlags::B), m[2]);
            assert_eq!(f.contains(vk::ColorComponentFlags::A), m[3]);
        }
    }

    #[test]
    fn the_cache_remembers_and_counts() {
        let mut c = PipelineCache::default();
        let s = GlState::default();
        let k = PipelineKey::derive(&s, FMT, false);
        assert!(c.get(&k).is_none() && c.is_empty());
        c.insert(k, vk::Pipeline::from_raw(7));
        assert_eq!(c.get(&k), Some(vk::Pipeline::from_raw(7)));
        let mut s2 = s.clone();
        s2.set_cap(g::BLEND, true);
        let k2 = PipelineKey::derive(&s2, FMT, false);
        assert!(c.get(&k2).is_none());
        c.insert(k2, vk::Pipeline::from_raw(8));
        // the first is still found after the second moved the "last" slot
        assert_eq!(c.get(&k), Some(vk::Pipeline::from_raw(7)));
        assert_eq!((c.len(), c.created), (2, 2));
    }

    #[test]
    fn the_vertex_attributes_cover_the_tesselators_32_bytes() {
        let a = vertex_attributes();
        let offs: Vec<u32> = a.iter().map(|x| x.offset).collect();
        assert_eq!(offs, [0, 12, 20, 24, 28]);
        assert_eq!(a[2].format, vk::Format::R8G8B8A8_UNORM);
        assert_eq!(a[4].format, vk::Format::R16G16_SINT);
        for (i, x) in a.iter().enumerate() {
            assert_eq!(x.location as usize, i);
        }
    }
}
