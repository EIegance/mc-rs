//! Light shafts (ATM-7; **not vanilla**, an extension, off by default): screen-space "god rays" of the sun or the moon on the finished world image.
//!
//! Two passes (`shaders/shafts.wgsl`) recorded by the emulator when the world ends, before any anti-aliasing: a radial blur at a quarter of the
//! world target's size that marches from each pixel toward the light's screen position and adds up the sky pixels (the depth is still the cleared
//! value) under a glow around the light, then an additive composite over the world's colour at full size, weighted by the air between the camera
//! and the pixel. The client decides whether there is anything to draw (the light is in front of the camera and near the picture, above the
//! horizon, not raining, ...) and hands over a [`ShaftParams`] each frame it wants shafts; with none (the setting off, the light behind the camera)
//! no pass is recorded and no image exists.
//!
//! The world's depth must be a sampled single-sample image: with multisampling the passes are skipped (the client does not ask for them then).

use std::sync::Arc;

use ash::vk;

use crate::device::{Device, Target};
use crate::error::{VkCtx, VkError};
use crate::shaders::shafts_spirv;

/// The most frame slots the pass keeps resources for.
const MAX_SLOTS: usize = 8;

/// The glow's radius around the light, in units of the picture's height: the rays are as long as the sky near the light is wide.
pub const GLOW_RADIUS: f32 = 0.36;
/// The air distance (blocks) in which a pixel takes 63 % of the shafts (`1 - e^-1`): a trunk at 3 blocks gets 6 %, 24 blocks 39 %, the sky all.
pub const AIR_DISTANCE: f32 = 48.0;
/// The shafts below this strength are not drawn at all.
pub const MIN_STRENGTH: f32 = 0.004;

/// What the client asks of one frame's shafts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShaftParams {
    /// The light's place in the picture (uv, y down; it may lie outside 0..1: a light just beyond the edge still throws rays in).
    pub light_uv: [f32; 2],
    /// The shafts' colour times their strength (what the rays add where nothing blocks them).
    pub color: [f32; 3],
    /// The picture's width / height.
    pub aspect: f32,
}

/// The size of the shafts' working image for a world target of `extent`: a quarter in each direction, rounded up, at least 1 x 1.
pub fn quarter_extent(extent: vk::Extent2D) -> vk::Extent2D {
    vk::Extent2D { width: extent.width.div_ceil(4).max(1), height: extent.height.div_ceil(4).max(1) }
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Where the light in world direction `dir` (a unit vector toward it) shows in the picture of the camera `proj` (GL projection, column major) and `mv`
/// (model-view, column major; only its rotation matters for a direction): the uv (y down) and how far the picture still holds it (1 inside, down to 0 well
/// beyond the edge). `None` when the light is behind the camera or so far outside the picture that it throws no rays in.
pub fn project_light(proj: &[f32; 16], mv: &[f32; 16], dir: [f32; 3]) -> Option<([f32; 2], f32)> {
    let e = [
        mv[0] * dir[0] + mv[4] * dir[1] + mv[8] * dir[2],
        mv[1] * dir[0] + mv[5] * dir[1] + mv[9] * dir[2],
        mv[2] * dir[0] + mv[6] * dir[1] + mv[10] * dir[2],
    ];
    let clip = |row: usize| proj[row] * e[0] + proj[4 + row] * e[1] + proj[8 + row] * e[2];
    let w = clip(3);
    // (a light behind the camera, or on the camera's plane: no shafts)
    if w.is_nan() || w <= 1e-4 {
        return None;
    }
    let (nx, ny) = (clip(0) / w, clip(1) / w);
    if !nx.is_finite() || !ny.is_finite() {
        return None;
    }
    let fade = 1.0 - smoothstep(1.0, 1.7, nx.abs().max(ny.abs()));
    if fade <= 0.0 {
        return None;
    }
    Some(([0.5 + 0.5 * nx, 0.5 - 0.5 * ny], fade))
}

/// The frame's shafts of a light in world direction `dir` with `color` (0..1 channels) at `strength` (0..1): `None` when there is nothing to draw (behind
/// the camera, beyond the picture, or too faint to see).
pub fn frame(proj: &[f32; 16], mv: &[f32; 16], dir: [f32; 3], color: [f32; 3], strength: f32) -> Option<ShaftParams> {
    let (uv, fade) = project_light(proj, mv, dir)?;
    let s = strength.clamp(0.0, 1.0) * fade;
    if s < MIN_STRENGTH {
        return None;
    }
    let aspect = if proj[0].abs() > 1e-6 { (proj[5] / proj[0]).abs() } else { 1.0 };
    Some(ShaftParams { light_uv: uv, color: [color[0] * s, color[1] * s, color[2] * s], aspect })
}

const PUSH_BYTES: u32 = 64;

/// The push-constant block of `shafts.wgsl` (64 bytes).
pub fn push_bytes(p: &ShaftParams, full: vk::Extent2D, quarter: vk::Extent2D) -> [u8; PUSH_BYTES as usize] {
    let vals: [f32; 16] = [
        p.light_uv[0],
        p.light_uv[1],
        GLOW_RADIUS,
        p.aspect,
        p.color[0],
        p.color[1],
        p.color[2],
        1.0,
        full.width.max(1) as f32,
        full.height.max(1) as f32,
        quarter.width.max(1) as f32,
        quarter.height.max(1) as f32,
        1.0 / AIR_DISTANCE,
        0.0,
        0.0,
        0.0,
    ];
    let mut out = [0u8; PUSH_BYTES as usize];
    for (i, v) in vals.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    out
}

#[derive(Default)]
struct Slot {
    extent: vk::Extent2D,
    /// The working image (RGBA8 at a quarter of the world target).
    image: Option<Target>,
    set: vk::DescriptorSet,
    /// (the depth view, the working image's view, the world-target generation the set was written at)
    bound: (vk::ImageView, vk::ImageView, u64),
}

pub struct Shafts {
    device: Arc<Device>,
    shader: vk::ShaderModule,
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    pool: vk::DescriptorPool,
    sampler: vk::Sampler,
    blur_pipe: vk::Pipeline,
    /// The composite pipelines by the world target's colour format.
    compose_pipes: Vec<(i32, vk::Pipeline)>,
    slots: Vec<Slot>,
}

const WORK_FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;

fn pipeline(device: &Device, shader: vk::ShaderModule, layout: vk::PipelineLayout, fs: &'static std::ffi::CStr, format: vk::Format, additive: bool) -> Result<vk::Pipeline, VkError> {
    let stages = [
        vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::VERTEX).module(shader).name(c"vs_main"),
        vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::FRAGMENT).module(shader).name(fs),
    ];
    let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
    let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default().topology(vk::PrimitiveTopology::TRIANGLE_LIST);
    let viewport = vk::PipelineViewportStateCreateInfo::default().viewport_count(1).scissor_count(1);
    let raster = vk::PipelineRasterizationStateCreateInfo::default().polygon_mode(vk::PolygonMode::FILL).cull_mode(vk::CullModeFlags::NONE).front_face(vk::FrontFace::COUNTER_CLOCKWISE).line_width(1.0);
    let multisample = vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(vk::SampleCountFlags::TYPE_1);
    let blend_att = [vk::PipelineColorBlendAttachmentState::default()
        .blend_enable(additive)
        .src_color_blend_factor(vk::BlendFactor::ONE)
        .dst_color_blend_factor(vk::BlendFactor::ONE)
        .color_blend_op(vk::BlendOp::ADD)
        .src_alpha_blend_factor(vk::BlendFactor::ZERO)
        .dst_alpha_blend_factor(vk::BlendFactor::ONE)
        .alpha_blend_op(vk::BlendOp::ADD)
        .color_write_mask(vk::ColorComponentFlags::RGBA)];
    let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_att);
    let states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&states);
    let formats = [format];
    let mut rendering = vk::PipelineRenderingCreateInfo::default().color_attachment_formats(&formats);
    let info = [vk::GraphicsPipelineCreateInfo::default()
        .push_next(&mut rendering)
        .stages(&stages)
        .vertex_input_state(&vertex_input)
        .input_assembly_state(&input_assembly)
        .viewport_state(&viewport)
        .rasterization_state(&raster)
        .multisample_state(&multisample)
        .color_blend_state(&blend)
        .dynamic_state(&dynamic)
        .layout(layout)];
    // SAFETY: every object the create info points at is alive for the call
    Ok(unsafe { device.raw().create_graphics_pipelines(device.pipeline_cache(), &info, None) }.map_err(|(_, e)| VkError::Vk("vkCreateGraphicsPipelines", e))?[0])
}

impl Shafts {
    pub fn new(device: &Arc<Device>) -> Result<Shafts, VkError> {
        let d = device.raw();
        let mut me = Shafts {
            device: device.clone(),
            shader: vk::ShaderModule::null(),
            set_layout: vk::DescriptorSetLayout::null(),
            layout: vk::PipelineLayout::null(),
            pool: vk::DescriptorPool::null(),
            sampler: vk::Sampler::null(),
            blur_pipe: vk::Pipeline::null(),
            compose_pipes: Vec::new(),
            slots: (0..MAX_SLOTS).map(|_| Slot::default()).collect(),
        };
        // (on an error from here `Drop` destroys what exists)
        let spirv = shafts_spirv();
        me.shader = unsafe { d.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&spirv), None) }.ctx("vkCreateShaderModule")?;
        let bindings = [
            vk::DescriptorSetLayoutBinding::default().binding(0).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).descriptor_count(1).stage_flags(vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default().binding(1).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).descriptor_count(1).stage_flags(vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default().binding(2).descriptor_type(vk::DescriptorType::SAMPLER).descriptor_count(1).stage_flags(vk::ShaderStageFlags::FRAGMENT),
        ];
        me.set_layout = unsafe { d.create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings), None) }.ctx("vkCreateDescriptorSetLayout")?;
        let layouts = [me.set_layout];
        let ranges = [vk::PushConstantRange::default().stage_flags(vk::ShaderStageFlags::FRAGMENT).offset(0).size(PUSH_BYTES)];
        me.layout = unsafe { d.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&layouts).push_constant_ranges(&ranges), None) }.ctx("vkCreatePipelineLayout")?;
        let sizes = [
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::SAMPLED_IMAGE).descriptor_count(2 * MAX_SLOTS as u32),
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::SAMPLER).descriptor_count(MAX_SLOTS as u32),
        ];
        me.pool = unsafe { d.create_descriptor_pool(&vk::DescriptorPoolCreateInfo::default().max_sets(MAX_SLOTS as u32).pool_sizes(&sizes), None) }.ctx("vkCreateDescriptorPool")?;
        me.sampler = unsafe {
            d.create_sampler(
                &vk::SamplerCreateInfo::default()
                    .mag_filter(vk::Filter::LINEAR)
                    .min_filter(vk::Filter::LINEAR)
                    .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
                    .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                    .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                    .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE),
                None,
            )
        }
        .ctx("vkCreateSampler")?;
        me.blur_pipe = pipeline(device, me.shader, me.layout, c"fs_blur", WORK_FORMAT, false)?;
        Ok(me)
    }

    fn compose_pipeline(&mut self, color_format: vk::Format) -> Result<vk::Pipeline, VkError> {
        if let Some((_, p)) = self.compose_pipes.iter().find(|(f, _)| *f == color_format.as_raw()) {
            return Ok(*p);
        }
        let p = pipeline(&self.device, self.shader, self.layout, c"fs_compose", color_format, true)?;
        self.compose_pipes.push((color_format.as_raw(), p));
        Ok(p)
    }

    /// Makes the slot's working image and descriptor set for the world target's `extent` and `depth_view`.
    fn prepare_slot(&mut self, slot: usize, extent: vk::Extent2D, depth_view: vk::ImageView) -> Result<(), VkError> {
        let dev = self.device.clone();
        let d = dev.raw();
        let q = quarter_extent(extent);
        let s = &mut self.slots[slot % MAX_SLOTS];
        if s.extent != extent || s.image.is_none() {
            // (the frames in flight may still read the old image: it goes when they are done)
            if let Some(t) = s.image.take() {
                dev.retire_target(t);
            }
            let usage = vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED;
            s.image = Some(dev.create_target(q, WORK_FORMAT, usage, vk::ImageAspectFlags::COLOR, "light shafts")?);
            s.extent = extent;
            s.bound = (vk::ImageView::null(), vk::ImageView::null(), 0);
        }
        if s.set == vk::DescriptorSet::null() {
            let layouts = [self.set_layout];
            let sets = unsafe { d.allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(self.pool).set_layouts(&layouts)) }.ctx("vkAllocateDescriptorSets")?;
            s.set = sets[0];
            s.bound = (vk::ImageView::null(), vk::ImageView::null(), 0);
        }
        let Some(image_view) = s.image.as_ref().map(|t| t.view) else { return Err(VkError::Missing("the light shafts image")) };
        // (a descriptor set is rewritten on a change of its images only: the commands of an earlier frame may still use it otherwise)
        let key = (depth_view, image_view, super::world_generation());
        if s.bound != key {
            let depth = [vk::DescriptorImageInfo::default().image_view(depth_view).image_layout(vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL)];
            let work = [vk::DescriptorImageInfo::default().image_view(image_view).image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
            let samp = [vk::DescriptorImageInfo::default().sampler(self.sampler)];
            let writes = [
                vk::WriteDescriptorSet::default().dst_set(s.set).dst_binding(0).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).image_info(&depth),
                vk::WriteDescriptorSet::default().dst_set(s.set).dst_binding(1).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).image_info(&work),
                vk::WriteDescriptorSet::default().dst_set(s.set).dst_binding(2).descriptor_type(vk::DescriptorType::SAMPLER).image_info(&samp),
            ];
            // SAFETY: the set belongs to this slot, whose last frame is complete; the views are alive
            unsafe { d.update_descriptor_sets(&writes, &[]) };
            s.bound = key;
        }
        Ok(())
    }

    /// Records the two passes on `cmd` (outside any rendering scope) for the world just drawn: `color_view` / `depth_image` / `depth_view` are the world
    /// target's (the colour in `COLOR_ATTACHMENT_OPTIMAL`, which it is left in with the shafts added; the depth in `DEPTH_ATTACHMENT_OPTIMAL`, which it is
    /// left out of: it ends in `DEPTH_STENCIL_READ_ONLY_OPTIMAL`). The caller binds its own state again afterwards.
    #[allow(clippy::too_many_arguments)]
    pub fn record(
        &mut self,
        cmd: vk::CommandBuffer,
        slot: usize,
        color_format: vk::Format,
        color_view: vk::ImageView,
        depth_image: vk::Image,
        depth_view: vk::ImageView,
        extent: vk::Extent2D,
        params: &ShaftParams,
    ) -> Result<(), VkError> {
        self.prepare_slot(slot, extent, depth_view)?;
        let compose = self.compose_pipeline(color_format)?;
        let dev = self.device.clone();
        let d = dev.raw();
        let s = &self.slots[slot % MAX_SLOTS];
        let (Some(work), set) = (s.image.as_ref(), s.set) else { return Err(VkError::Missing("the light shafts image")) };
        let q = quarter_extent(extent);
        let push = push_bytes(params, extent, q);
        let attach = vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL;
        let read = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
        let fs = vk::PipelineStageFlags::FRAGMENT_SHADER;
        let co = vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT;
        let tests = vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS | vk::PipelineStageFlags::LATE_FRAGMENT_TESTS;
        let color_range = vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).level_count(1).layer_count(1);
        let depth_range = vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::DEPTH).level_count(1).layer_count(1);
        let barrier = |image: vk::Image, range: vk::ImageSubresourceRange, from: vk::ImageLayout, to: vk::ImageLayout, src: vk::AccessFlags, dst: vk::AccessFlags| {
            vk::ImageMemoryBarrier::default()
                .old_layout(from)
                .new_layout(to)
                .src_access_mask(src)
                .dst_access_mask(dst)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(image)
                .subresource_range(range)
        };
        let pass = |view: vk::ImageView, pipe: vk::Pipeline, load: vk::AttachmentLoadOp, ext: vk::Extent2D| unsafe {
            let att = [vk::RenderingAttachmentInfo::default().image_view(view).image_layout(attach).load_op(load).store_op(vk::AttachmentStoreOp::STORE)];
            let scissor = vk::Rect2D { offset: vk::Offset2D { x: 0, y: 0 }, extent: ext };
            let info = vk::RenderingInfo::default().render_area(scissor).layer_count(1).color_attachments(&att);
            dev.cmd_begin_rendering(cmd, &info);
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, pipe);
            d.cmd_set_viewport(cmd, 0, &[vk::Viewport { x: 0.0, y: 0.0, width: ext.width as f32, height: ext.height as f32, min_depth: 0.0, max_depth: 1.0 }]);
            d.cmd_set_scissor(cmd, 0, &[scissor]);
            d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, self.layout, 0, &[set], &[]);
            d.cmd_push_constants(cmd, self.layout, vk::ShaderStageFlags::FRAGMENT, 0, &push);
            d.cmd_draw(cmd, 3, 1, 0, 0);
            dev.cmd_end_rendering(cmd);
        };
        let memory = [vk::MemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
            .dst_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_READ | vk::AccessFlags::COLOR_ATTACHMENT_WRITE)];
        // SAFETY: `cmd` is recording outside a rendering scope; every object is alive until the frame is done
        unsafe {
            // the world's depth becomes a texture (its writes done), the working image of the last use of this slot is free to be written
            d.cmd_pipeline_barrier(
                cmd,
                tests | fs,
                tests | fs | co,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[
                    barrier(depth_image, depth_range, vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL, vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL, vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE, vk::AccessFlags::SHADER_READ),
                    barrier(work.image, color_range, vk::ImageLayout::UNDEFINED, attach, vk::AccessFlags::SHADER_READ, vk::AccessFlags::COLOR_ATTACHMENT_WRITE),
                ],
            );
        }
        pass(work.view, self.blur_pipe, vk::AttachmentLoadOp::DONT_CARE, q);
        // SAFETY: as above
        unsafe {
            d.cmd_pipeline_barrier(cmd, co, fs, vk::DependencyFlags::empty(), &[], &[], &[barrier(work.image, color_range, attach, read, vk::AccessFlags::COLOR_ATTACHMENT_WRITE, vk::AccessFlags::SHADER_READ)]);
            // (the world's colour: what the scene wrote is read by the blend)
            d.cmd_pipeline_barrier(cmd, co, co, vk::DependencyFlags::empty(), &memory, &[], &[]);
        }
        pass(color_view, compose, vk::AttachmentLoadOp::LOAD, extent);
        Ok(())
    }

    /// Releases every Vulkan object (the device is idle or the frames that used them are done).
    pub fn destroy(&mut self) {
        let d = self.device.raw();
        // SAFETY: nothing recorded or in flight uses these objects any more (the caller waited for the device)
        unsafe {
            for s in &mut self.slots {
                if let Some(mut t) = s.image.take() {
                    self.device.destroy_target(&mut t);
                }
                s.set = vk::DescriptorSet::null();
            }
            if self.blur_pipe != vk::Pipeline::null() {
                d.destroy_pipeline(self.blur_pipe, None);
                self.blur_pipe = vk::Pipeline::null();
            }
            for (_, p) in self.compose_pipes.drain(..) {
                d.destroy_pipeline(p, None);
            }
            if self.sampler != vk::Sampler::null() {
                d.destroy_sampler(self.sampler, None);
                self.sampler = vk::Sampler::null();
            }
            if self.pool != vk::DescriptorPool::null() {
                d.destroy_descriptor_pool(self.pool, None);
                self.pool = vk::DescriptorPool::null();
            }
            if self.layout != vk::PipelineLayout::null() {
                d.destroy_pipeline_layout(self.layout, None);
                self.layout = vk::PipelineLayout::null();
            }
            if self.set_layout != vk::DescriptorSetLayout::null() {
                d.destroy_descriptor_set_layout(self.set_layout, None);
                self.set_layout = vk::DescriptorSetLayout::null();
            }
            if self.shader != vk::ShaderModule::null() {
                d.destroy_shader_module(self.shader, None);
                self.shader = vk::ShaderModule::null();
            }
        }
    }
}

impl Drop for Shafts {
    fn drop(&mut self) {
        // SAFETY: the device is alive (this holds a reference); the frames that used the objects are done after the wait
        unsafe {
            let _ = self.device.raw().device_wait_idle();
        }
        self.destroy();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A GL perspective projection (column major) like `glu_perspective`.
    fn perspective(fov_deg: f32, aspect: f32) -> [f32; 16] {
        let f = 1.0 / (fov_deg.to_radians() / 2.0).tan();
        let (n, far) = (0.05f32, 512.0f32);
        let mut m = [0f32; 16];
        m[0] = f / aspect;
        m[5] = f;
        m[10] = (far + n) / (n - far);
        m[11] = -1.0;
        m[14] = 2.0 * far * n / (n - far);
        m
    }

    /// The model-view of a camera looking along -z (the identity).
    fn identity() -> [f32; 16] {
        let mut m = [0f32; 16];
        for i in 0..4 {
            m[i * 5] = 1.0;
        }
        m
    }

    #[test]
    fn the_working_image_is_a_quarter_of_the_world_target_rounded_up() {
        let q = |w, h| quarter_extent(vk::Extent2D { width: w, height: h });
        assert_eq!((q(1920, 1080).width, q(1920, 1080).height), (480, 270));
        assert_eq!((q(1921, 1081).width, q(1921, 1081).height), (481, 271));
        assert_eq!((q(3, 2).width, q(3, 2).height), (1, 1));
        // (never empty, whatever the target)
        assert_eq!((q(0, 0).width, q(0, 0).height), (1, 1));
    }

    #[test]
    fn a_light_straight_ahead_is_in_the_middle_of_the_picture() {
        let (uv, fade) = project_light(&perspective(70.0, 16.0 / 9.0), &identity(), [0.0, 0.0, -1.0]).expect("in front of the camera");
        assert!((uv[0] - 0.5).abs() < 1e-5 && (uv[1] - 0.5).abs() < 1e-5, "{uv:?}");
        assert_eq!(fade, 1.0);
    }

    #[test]
    fn a_light_up_and_to_the_right_is_up_and_right_in_the_picture() {
        // y down: "up" is a small v
        let (uv, _) = project_light(&perspective(90.0, 1.0), &identity(), [0.3, 0.3, -1.0]).expect("in front of the camera");
        assert!(uv[0] > 0.5 && uv[1] < 0.5, "{uv:?}");
        assert!((uv[0] - 0.65).abs() < 1e-4 && (uv[1] - 0.35).abs() < 1e-4, "{uv:?}");
    }

    #[test]
    fn a_light_behind_the_camera_throws_no_shafts() {
        let (p, mv) = (perspective(70.0, 16.0 / 9.0), identity());
        assert!(project_light(&p, &mv, [0.0, 0.0, 1.0]).is_none());
        assert!(project_light(&p, &mv, [0.4, 0.3, 1.0]).is_none());
        // (on the camera's plane, to the side: also none)
        assert!(project_light(&p, &mv, [1.0, 0.0, 0.0]).is_none());
        assert!(frame(&p, &mv, [0.0, 0.0, 1.0], [1.0, 1.0, 1.0], 1.0).is_none());
    }

    #[test]
    fn a_light_far_outside_the_picture_is_dropped_and_one_at_the_edge_fades() {
        let (p, mv) = (perspective(70.0, 16.0 / 9.0), identity());
        // 80 degrees to the side of a 70 degree vertical field of view: well outside
        assert!(project_light(&p, &mv, [0.98, 0.0, -0.17]).is_none());
        // just outside the right edge: still there, partly faded
        let right_edge = (35.0f32.to_radians().tan() * 16.0 / 9.0, 0.0, -1.0);
        let (uv, fade) = project_light(&p, &mv, [right_edge.0 * 1.2, right_edge.1, right_edge.2]).expect("just outside");
        assert!(uv[0] > 1.0 && fade > 0.0 && fade < 1.0, "{uv:?} {fade}");
    }

    #[test]
    fn the_frames_strength_scales_the_colour_and_a_faint_light_is_not_drawn() {
        let (p, mv) = (perspective(70.0, 16.0 / 9.0), identity());
        let f = frame(&p, &mv, [0.0, 0.0, -1.0], [1.0, 0.5, 0.25], 0.5).expect("drawn");
        assert_eq!(f.color, [0.5, 0.25, 0.125]);
        assert!((f.aspect - 16.0 / 9.0).abs() < 1e-5);
        assert!(frame(&p, &mv, [0.0, 0.0, -1.0], [1.0, 1.0, 1.0], 0.0).is_none());
        assert!(frame(&p, &mv, [0.0, 0.0, -1.0], [1.0, 1.0, 1.0], MIN_STRENGTH * 0.5).is_none());
        // (a strength above 1 is capped)
        assert_eq!(frame(&p, &mv, [0.0, 0.0, -1.0], [1.0, 1.0, 1.0], 7.0).unwrap().color, [1.0, 1.0, 1.0]);
    }

    #[test]
    fn a_camera_turned_away_loses_the_light_and_turned_toward_it_finds_it() {
        // the camera yawed 180 degrees about y (model-view = rotation): the light at -z is now behind it
        let mut mv = [0f32; 16];
        mv[0] = -1.0;
        mv[10] = -1.0;
        mv[5] = 1.0;
        mv[15] = 1.0;
        let p = perspective(70.0, 16.0 / 9.0);
        assert!(project_light(&p, &mv, [0.0, 0.0, -1.0]).is_none());
        assert!(project_light(&p, &mv, [0.0, 0.0, 1.0]).is_some());
    }

    #[test]
    fn the_push_block_lays_out_the_values_the_shader_reads() {
        let params = ShaftParams { light_uv: [0.25, 0.75], color: [0.1, 0.2, 0.3], aspect: 1.5 };
        let b = push_bytes(&params, vk::Extent2D { width: 1920, height: 1080 }, vk::Extent2D { width: 480, height: 270 });
        let f = |i: usize| f32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap());
        assert_eq!([f(0), f(1), f(2), f(3)], [0.25, 0.75, GLOW_RADIUS, 1.5]);
        assert_eq!([f(4), f(5), f(6), f(7)], [0.1, 0.2, 0.3, 1.0]);
        assert_eq!([f(8), f(9), f(10), f(11)], [1920.0, 1080.0, 480.0, 270.0]);
        assert_eq!(f(12), 1.0 / AIR_DISTANCE);
        assert_eq!(b.len() as u32, PUSH_BYTES);
    }
}
