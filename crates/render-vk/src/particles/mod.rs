//! Native Vulkan particles (slice VK12, `docs/CLIENT_PERF_VULKAN.md` 6.1a / 6.3): instanced billboards instead of the emulator's
//! per-vertex immediate mode. The client's `ParticleSink` fills a [`Batch`] (one 44-byte [`Instance`] per visible particle, after the
//! frustum culling of VK1); the pass uploads it with the frame's [`FrameState`] (matrices, fog, lightmap) and draws one instanced draw
//! per texture run. The vertex shader builds vanilla's camera-facing corners; the fragment shader is the particle pass' fixed function
//! (texture x colour x lightmap, alpha test, fog, `SRC_ALPHA` blending).
//!
//! **Hook for the frame integration.** [`ParticlePass::record`] records into a command buffer that is inside a dynamic-rendering scope
//! (colour + reverse-Z `D32_SFLOAT` depth attachments, `LOAD` ops, the formats the pass was made with). The depth convention is the track's
//! (D3): cleared to 0, nearer is larger, tested `GREATER_OR_EQUAL`, never written by the pass; [`data::reverse_z`] is the one mapping from
//! OpenGL clip space (the emulator and the native terrain must use the same). Where the particles belong in the frame is where vanilla
//! draws them: after the entities and the block entities (GameRenderer.renderWorld). [`replay::Replay`] is a complete frame around the pass (background,
//! depth, readback) for the tests and the bench.

pub mod data;
pub mod replay;
pub mod tex;

use std::sync::Arc;

use ash::vk;
use gpu_allocator::MemoryLocation;

pub use data::{Batch, Fog, FogMode, FrameState, Instance, Run, RunBlend, Shape, TextureSlot, View};
use tex::{make_sampler, HostBuffer, SampledImage};

use crate::device::{Device, Graveyard};
use crate::error::{VkCtx, VkError};

fn words(bytes: &[u8]) -> Vec<u32> {
    bytes.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect()
}

/// The SPIR-V of `shaders/particle.wgsl` (entry points `vs_main`, `fs_main`).
pub fn particle_spirv() -> Vec<u32> {
    words(include_bytes!(concat!(env!("OUT_DIR"), "/particle.spv")))
}

/// The byte distance between the frame slots in the uniform buffer (a multiple of the 256-byte limit of `minUniformBufferOffsetAlignment`).
const UNIFORM_STRIDE: u64 = 1536;
const _: () = assert!(UNIFORM_STRIDE as usize >= data::UNIFORM_SIZE && UNIFORM_STRIDE.is_multiple_of(256));
/// The first instance buffer holds this many particles; it doubles when a frame needs more.
const FIRST_CAPACITY: usize = 4096;

/// What one [`ParticlePass::record`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RecordStats {
    /// Instanced draws recorded (one per texture run with a texture).
    pub draws: u32,
    /// Particles drawn.
    pub instances: u32,
    /// Runs that were not drawn because their texture slot has none.
    pub skipped_runs: u32,
    /// Instance bytes written to the frame's buffer.
    pub bytes: u64,
}

struct TexEntry {
    set: vk::DescriptorSet,
    /// The image and sampler the pass made (`upload_texture`); an external view's owner is the caller.
    owned: Option<SampledImage>,
    /// A sampler made for an external view.
    own_sampler: vk::Sampler,
}

struct FrameRes {
    instances: Option<HostBuffer>,
    capacity: usize,
}

pub struct ParticlePass {
    device: Arc<Device>,
    shader: vk::ShaderModule,
    frame_layout: vk::DescriptorSetLayout,
    tex_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    /// By sample count (F2): the pass draws into single-sample and multisampled attachments; made when first needed.
    /// (sample count, additive): the additive one (ATM-2) is made when a batch first has an additive run.
    pipelines: std::collections::HashMap<(u32, bool), vk::Pipeline>,
    formats: (vk::Format, vk::Format),
    /// ATM-5: draws into the World Studio's forward-Z depth buffer (`LESS_OR_EQUAL`, the shader writes forward depth) instead of the game's reverse-Z.
    forward: bool,
    pool: vk::DescriptorPool,
    frame_set: vk::DescriptorSet,
    uniform: HostBuffer,
    frames: Vec<FrameRes>,
    textures: [Option<TexEntry>; TextureSlot::COUNT],
    /// Textures replaced while frames that may sample them are in flight (see [`ParticlePass::retire_entry`]).
    grave: Graveyard<TexEntry>,
    scratch: Vec<u8>,
}

impl ParticlePass {
    /// A pass for `frames` frame slots in flight, drawing into attachments of `color_format` and `depth_format` (the frame loop's
    /// `OFFSCREEN_FORMAT` and `DEPTH_FORMAT`).
    pub fn new(device: &Arc<Device>, color_format: vk::Format, depth_format: vk::Format, frames: usize) -> Result<ParticlePass, VkError> {
        Self::new_with(device, color_format, depth_format, frames, false)
    }

    /// [`ParticlePass::new`] for a forward-Z depth buffer (the World Studio's views: cleared to 1, nearer is smaller, tested `LESS_OR_EQUAL`).
    pub fn new_forward(device: &Arc<Device>, color_format: vk::Format, depth_format: vk::Format, frames: usize) -> Result<ParticlePass, VkError> {
        Self::new_with(device, color_format, depth_format, frames, true)
    }

    fn new_with(device: &Arc<Device>, color_format: vk::Format, depth_format: vk::Format, frames: usize, forward: bool) -> Result<ParticlePass, VkError> {
        assert!(frames > 0, "a pass needs at least one frame slot");
        let d = device.raw();
        let spirv = particle_spirv();
        let shader = unsafe { d.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&spirv), None) }.ctx("vkCreateShaderModule")?;
        let mut me = ParticlePass {
            device: device.clone(),
            shader,
            frame_layout: vk::DescriptorSetLayout::null(),
            tex_layout: vk::DescriptorSetLayout::null(),
            layout: vk::PipelineLayout::null(),
            pipelines: std::collections::HashMap::new(),
            formats: (color_format, depth_format),
            forward,
            pool: vk::DescriptorPool::null(),
            frame_set: vk::DescriptorSet::null(),
            uniform: HostBuffer::new(device, UNIFORM_STRIDE * frames as u64, vk::BufferUsageFlags::UNIFORM_BUFFER, MemoryLocation::CpuToGpu, "particle uniforms")?,
            frames: (0..frames).map(|_| FrameRes { instances: None, capacity: 0 }).collect(),
            textures: Default::default(),
            grave: Graveyard::default(),
            scratch: Vec::new(),
        };
        // (on an error from here `Drop` destroys what exists)
        me.init()?;
        Ok(me)
    }

    fn init(&mut self) -> Result<(), VkError> {
        let d = self.device.raw().clone();
        let frame_bindings = [vk::DescriptorSetLayoutBinding::default()
            .binding(0)
            .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC)
            .descriptor_count(1)
            .stage_flags(vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT)];
        self.frame_layout = unsafe { d.create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&frame_bindings), None) }
            .ctx("vkCreateDescriptorSetLayout")?;
        let tex_bindings = [
            vk::DescriptorSetLayoutBinding::default().binding(0).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).descriptor_count(1).stage_flags(vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default().binding(1).descriptor_type(vk::DescriptorType::SAMPLER).descriptor_count(1).stage_flags(vk::ShaderStageFlags::FRAGMENT),
        ];
        self.tex_layout = unsafe { d.create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&tex_bindings), None) }
            .ctx("vkCreateDescriptorSetLayout")?;
        let set_layouts = [self.frame_layout, self.tex_layout];
        self.layout = unsafe { d.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&set_layouts), None) }.ctx("vkCreatePipelineLayout")?;

        let sizes = [
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC).descriptor_count(1),
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::SAMPLED_IMAGE).descriptor_count(2 * TextureSlot::COUNT as u32),
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::SAMPLER).descriptor_count(2 * TextureSlot::COUNT as u32),
        ];
        self.pool = unsafe {
            d.create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default().flags(vk::DescriptorPoolCreateFlags::FREE_DESCRIPTOR_SET).max_sets(2 * TextureSlot::COUNT as u32 + 1).pool_sizes(&sizes),
                None,
            )
        }
        .ctx("vkCreateDescriptorPool")?;
        let frame_layouts = [self.frame_layout];
        self.frame_set = unsafe { d.allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(self.pool).set_layouts(&frame_layouts)) }
            .ctx("vkAllocateDescriptorSets")?[0];
        let buffer_info = [vk::DescriptorBufferInfo::default().buffer(self.uniform.buffer).offset(0).range(data::UNIFORM_SIZE as u64)];
        let write = vk::WriteDescriptorSet::default().dst_set(self.frame_set).dst_binding(0).descriptor_type(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC).buffer_info(&buffer_info);
        unsafe { d.update_descriptor_sets(&[write], &[]) };

        let p = self.make_pipeline(vk::SampleCountFlags::TYPE_1, false)?;
        self.pipelines.insert((1, false), p);
        Ok(())
    }

    /// The pipeline for attachments of `samples` samples (F2).
    fn make_pipeline(&self, samples: vk::SampleCountFlags, additive: bool) -> Result<vk::Pipeline, VkError> {
        let d = self.device.raw().clone();
        let stages = [
            vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::VERTEX).module(self.shader).name(c"vs_main"),
            vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::FRAGMENT).module(self.shader).name(c"fs_main"),
        ];
        let bindings = [vk::VertexInputBindingDescription::default().binding(0).stride(Instance::SIZE as u32).input_rate(vk::VertexInputRate::INSTANCE)];
        let attributes = [
            vk::VertexInputAttributeDescription::default().location(0).binding(0).format(vk::Format::R32G32B32_SFLOAT).offset(0),
            vk::VertexInputAttributeDescription::default().location(1).binding(0).format(vk::Format::R32_SFLOAT).offset(12),
            vk::VertexInputAttributeDescription::default().location(2).binding(0).format(vk::Format::R32G32B32A32_SFLOAT).offset(16),
            vk::VertexInputAttributeDescription::default().location(3).binding(0).format(vk::Format::R8G8B8A8_UNORM).offset(32),
            vk::VertexInputAttributeDescription::default().location(4).binding(0).format(vk::Format::R32_UINT).offset(36),
            vk::VertexInputAttributeDescription::default().location(5).binding(0).format(vk::Format::R32_UINT).offset(40),
        ];
        let vertex_input = vk::PipelineVertexInputStateCreateInfo::default().vertex_binding_descriptions(&bindings).vertex_attribute_descriptions(&attributes);
        let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default().topology(vk::PrimitiveTopology::TRIANGLE_LIST);
        let viewport = vk::PipelineViewportStateCreateInfo::default().viewport_count(1).scissor_count(1);
        // (GL had face culling on in the particle pass; the viewport's negative height keeps GL's winding: counter-clockwise is front)
        let raster = vk::PipelineRasterizationStateCreateInfo::default()
            .polygon_mode(vk::PolygonMode::FILL)
            .cull_mode(vk::CullModeFlags::BACK)
            .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
            .line_width(1.0);
        let multisample = vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(samples);
        // reverse-Z: GL's LEQUAL becomes GREATER_OR_EQUAL; glDepthMask(false). The World Studio's forward-Z buffer keeps LEQUAL.
        let compare = if self.forward { vk::CompareOp::LESS_OR_EQUAL } else { vk::CompareOp::GREATER_OR_EQUAL };
        let depth_state = vk::PipelineDepthStencilStateCreateInfo::default().depth_test_enable(true).depth_write_enable(false).depth_compare_op(compare);
        // glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA) for colour and alpha; the additive pipeline (ATM-2) adds `src * a` and keeps the alpha
        let (dst_color, src_alpha, dst_alpha) = if additive {
            (vk::BlendFactor::ONE, vk::BlendFactor::ZERO, vk::BlendFactor::ONE)
        } else {
            (vk::BlendFactor::ONE_MINUS_SRC_ALPHA, vk::BlendFactor::SRC_ALPHA, vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
        };
        let blend_att = [vk::PipelineColorBlendAttachmentState::default()
            .blend_enable(true)
            .src_color_blend_factor(vk::BlendFactor::SRC_ALPHA)
            .dst_color_blend_factor(dst_color)
            .color_blend_op(vk::BlendOp::ADD)
            .src_alpha_blend_factor(src_alpha)
            .dst_alpha_blend_factor(dst_alpha)
            .alpha_blend_op(vk::BlendOp::ADD)
            .color_write_mask(vk::ColorComponentFlags::RGBA)];
        let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_att);
        let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
        let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);
        let color_formats = [self.formats.0];
        let mut rendering = vk::PipelineRenderingCreateInfo::default().color_attachment_formats(&color_formats).depth_attachment_format(self.formats.1);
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
            .layout(self.layout)];
        let p = unsafe { d.create_graphics_pipelines(self.device.pipeline_cache(), &pci, None) }.map_err(|(_, e)| VkError::Vk("vkCreateGraphicsPipelines", e))?[0];
        Ok(p)
    }

    /// A texture that is replaced: the frames in flight (the one being recorded too) may sample it, so with a frame loop on the device it
    /// waits in the graveyard until they are done (a wait for the device does not cover the command buffer being recorded); without one
    /// the device is waited for and the texture freed at once.
    fn retire_entry(&mut self, old: TexEntry) {
        if self.device.driven() {
            let dev = self.device.clone();
            self.grave.push(&dev, old);
        } else {
            // SAFETY: the device is alive; the call only waits
            unsafe {
                let _ = self.device.raw().device_wait_idle();
            }
            self.free_entry(old);
        }
    }

    /// Frees the replaced textures no frame in flight can sample any more.
    fn sweep_grave(&mut self) {
        let dev = self.device.clone();
        for e in self.grave.take_done(&dev) {
            self.free_entry(e);
        }
    }

    /// Replaced textures still waiting for their frames (tests).
    pub fn retired_textures(&self) -> usize {
        self.grave.len()
    }

    fn free_entry(&self, entry: TexEntry) {
        unsafe {
            let _ = self.device.raw().free_descriptor_sets(self.pool, &[entry.set]);
            if entry.own_sampler != vk::Sampler::null() {
                self.device.raw().destroy_sampler(entry.own_sampler, None);
            }
        }
        drop(entry.owned);
    }

    fn write_texture_set(&self, view: vk::ImageView, sampler: vk::Sampler) -> Result<vk::DescriptorSet, VkError> {
        let d = self.device.raw();
        let layouts = [self.tex_layout];
        let set = unsafe { d.allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(self.pool).set_layouts(&layouts)) }.ctx("vkAllocateDescriptorSets")?[0];
        let image = [vk::DescriptorImageInfo::default().image_view(view).image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let samp = [vk::DescriptorImageInfo::default().sampler(sampler)];
        let writes = [
            vk::WriteDescriptorSet::default().dst_set(set).dst_binding(0).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).image_info(&image),
            vk::WriteDescriptorSet::default().dst_set(set).dst_binding(1).descriptor_type(vk::DescriptorType::SAMPLER).image_info(&samp),
        ];
        unsafe { d.update_descriptor_sets(&writes, &[]) };
        Ok(set)
    }

    /// Uploads `rgba` as the texture of `slot` (the pass owns it). A texture the slot held is freed; when the slot had one the device is
    /// waited for first (a frame in flight may still sample it: the replacement happens on a resource reload, not every frame).
    pub fn upload_texture(&mut self, slot: TextureSlot, width: u32, height: u32, rgba: &[u8], linear: bool) -> Result<(), VkError> {
        self.sweep_grave();
        let image = SampledImage::from_rgba(&self.device, width, height, rgba, linear)?;
        let set = self.write_texture_set(image.view(), image.sampler)?;
        if let Some(old) = self.textures[slot.index()].replace(TexEntry { set, owned: Some(image), own_sampler: vk::Sampler::null() }) {
            self.retire_entry(old);
        }
        Ok(())
    }

    /// Uses an image of the caller's as the texture of `slot` (the emulator's atlas, for instance): `view` must be a 2D RGBA view in
    /// `SHADER_READ_ONLY_OPTIMAL` whenever a frame that draws `slot` runs, and outlive those frames.
    pub fn set_external_texture(&mut self, slot: TextureSlot, view: vk::ImageView, linear: bool) -> Result<(), VkError> {
        self.sweep_grave();
        let sampler = make_sampler(&self.device, linear)?;
        let set = match self.write_texture_set(view, sampler) {
            Ok(s) => s,
            Err(e) => {
                unsafe { self.device.raw().destroy_sampler(sampler, None) };
                return Err(e);
            }
        };
        if let Some(old) = self.textures[slot.index()].replace(TexEntry { set, owned: None, own_sampler: sampler }) {
            self.retire_entry(old);
        }
        Ok(())
    }

    /// True when `slot` has a texture.
    pub fn has_texture(&self, slot: TextureSlot) -> bool {
        self.textures[slot.index()].is_some()
    }

    /// Records the pass for frame slot `slot` (the frame in flight; its previous use must have finished): uploads the frame state and the
    /// instances, and draws one instanced draw per run. `cmd` must be inside a rendering scope with the formats the pass was made for;
    /// `extent` is the attachments' size.
    pub fn record(&mut self, cmd: vk::CommandBuffer, slot: usize, extent: vk::Extent2D, state: &FrameState, batch: &Batch) -> Result<RecordStats, VkError> {
        self.record_samples(cmd, slot, extent, vk::SampleCountFlags::TYPE_1, state, batch)
    }

    /// [`ParticlePass::record`] into attachments of `samples` samples per texel (F2: the multisampled world); the pipeline for that count is
    /// made the first time it is asked for.
    pub fn record_samples(
        &mut self,
        cmd: vk::CommandBuffer,
        slot: usize,
        extent: vk::Extent2D,
        samples: vk::SampleCountFlags,
        state: &FrameState,
        batch: &Batch,
    ) -> Result<RecordStats, VkError> {
        assert!(slot < self.frames.len(), "frame slot {slot} of {}", self.frames.len());
        self.sweep_grave();
        let mut stats = RecordStats::default();
        if batch.is_empty() {
            return Ok(stats);
        }
        let need = batch.instances.len();
        if self.frames[slot].capacity < need {
            let capacity = need.max(self.frames[slot].capacity * 2).max(FIRST_CAPACITY);
            let buffer = HostBuffer::new(&self.device, (capacity * Instance::SIZE) as u64, vk::BufferUsageFlags::VERTEX_BUFFER, MemoryLocation::CpuToGpu, "particle instances")?;
            self.frames[slot] = FrameRes { instances: Some(buffer), capacity };
        }
        self.scratch.clear();
        self.scratch.resize(need * Instance::SIZE, 0);
        for (i, inst) in batch.instances.iter().enumerate() {
            inst.write_to(&mut self.scratch[i * Instance::SIZE..]);
        }
        stats.bytes = self.scratch.len() as u64;
        let buffer = match self.frames[slot].instances.as_mut() {
            Some(b) => {
                b.write(0, &self.scratch)?;
                b.buffer
            }
            None => return Err(VkError::Alloc("no instance buffer".into())),
        };
        let mut block = state.uniform_bytes();
        // ATM-4: the frame's haze (zeros stay zeros: with none set the shader skips the part)
        crate::atmos::put_current(&mut block, data::UNIFORM_OFF_ATMOS);
        if self.forward {
            block[data::UNIFORM_OFF_FORWARD..data::UNIFORM_OFF_FORWARD + 4].copy_from_slice(&1u32.to_le_bytes());
        }
        self.uniform.write(slot as u64 * UNIFORM_STRIDE, &block)?;
        let any_additive = batch.runs.iter().any(|r| r.blend == RunBlend::Additive);
        for additive in [false, true] {
            if (additive && !any_additive) || self.pipelines.contains_key(&(samples.as_raw(), additive)) {
                continue;
            }
            let p = self.make_pipeline(samples, additive)?;
            self.pipelines.insert((samples.as_raw(), additive), p);
        }
        let pipeline = self.pipelines[&(samples.as_raw(), false)];
        let mut additive_now = false;

        let d = self.device.raw();
        let full = vk::Rect2D { offset: vk::Offset2D { x: 0, y: 0 }, extent };
        unsafe {
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, pipeline);
            // (a negative height flips y: the matrices are OpenGL's)
            d.cmd_set_viewport(cmd, 0, &[vk::Viewport { x: 0.0, y: extent.height as f32, width: extent.width as f32, height: -(extent.height as f32), min_depth: 0.0, max_depth: 1.0 }]);
            d.cmd_set_scissor(cmd, 0, &[full]);
            d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, self.layout, 0, &[self.frame_set], &[(slot as u64 * UNIFORM_STRIDE) as u32]);
            d.cmd_bind_vertex_buffers(cmd, 0, &[buffer], &[0]);
            for run in &batch.runs {
                let Some(t) = &self.textures[run.texture.index()] else {
                    stats.skipped_runs += 1;
                    continue;
                };
                let additive = run.blend == RunBlend::Additive;
                if additive != additive_now {
                    additive_now = additive;
                    d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, self.pipelines[&(samples.as_raw(), additive)]);
                }
                d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, self.layout, 1, &[t.set], &[]);
                d.cmd_draw(cmd, 6, run.count, 0, run.first);
                stats.draws += 1;
                stats.instances += run.count;
            }
        }
        Ok(stats)
    }
}

impl Drop for ParticlePass {
    fn drop(&mut self) {
        let d = self.device.raw().clone();
        unsafe {
            let _ = d.device_wait_idle();
        }
        for slot in 0..TextureSlot::COUNT {
            if let Some(e) = self.textures[slot].take() {
                self.free_entry(e);
            }
        }
        for e in self.grave.take_all() {
            self.free_entry(e);
        }
        self.frames.clear();
        unsafe {
            for (_, p) in self.pipelines.drain() {
                d.destroy_pipeline(p, None);
            }
            if self.pool != vk::DescriptorPool::null() {
                d.destroy_descriptor_pool(self.pool, None);
            }
            if self.layout != vk::PipelineLayout::null() {
                d.destroy_pipeline_layout(self.layout, None);
            }
            if self.frame_layout != vk::DescriptorSetLayout::null() {
                d.destroy_descriptor_set_layout(self.frame_layout, None);
            }
            if self.tex_layout != vk::DescriptorSetLayout::null() {
                d.destroy_descriptor_set_layout(self.tex_layout, None);
            }
            d.destroy_shader_module(self.shader, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_spirv_has_the_magic_number_and_both_entry_points() {
        let w = particle_spirv();
        assert_eq!(w[0], 0x0723_0203);
        let bytes: Vec<u8> = w.iter().flat_map(|x| x.to_le_bytes()).collect();
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("vs_main") && text.contains("fs_main"));
    }

    #[test]
    fn the_forward_flag_sits_in_the_third_word_of_the_flags() {
        // modelview, projection, fog colour, fog, two view vectors = 192 bytes; the flags follow: radial fog, current light, forward
        assert_eq!(data::UNIFORM_OFF_FORWARD, 192 + 8);
        let mut state = FrameState {
            modelview: [0.0; 16],
            projection: [0.0; 16],
            view: View { dx: 0.0, dy: 0.0, dz: 0.0, forwards: 0.0, sideways: 0.0 },
            fog: Fog::OFF,
            lightmap: [0; 256],
            current_light: 7,
        };
        state.fog.radial = true;
        let b = state.uniform_bytes();
        let word = |i: usize| u32::from_le_bytes(b[192 + i * 4..192 + i * 4 + 4].try_into().unwrap());
        assert_eq!((word(0), word(1), word(2)), (1, 7, 0), "the frame state leaves the forward word to the pass");
    }

    #[test]
    fn the_uniform_slices_hold_the_block_and_respect_the_offset_alignment() {
        assert!(UNIFORM_STRIDE as usize >= data::UNIFORM_SIZE);
        assert_eq!(UNIFORM_STRIDE % 256, 0);
    }
}
