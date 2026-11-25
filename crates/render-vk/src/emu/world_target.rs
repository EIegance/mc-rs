//! Render Scale (LOWEND-2; **not vanilla**, Rust-only, off by default): the 3D world is drawn into an offscreen colour + depth target of a
//! share of the window's size and stretched over the frame; the GUI is drawn on the frame itself afterwards, at the window's size.
//!
//! The client calls [`world_begin`] before `Game::render_world` and [`world_end`] after it (both only with a scale under 100 %: at 100 %
//! nothing is recorded, the frame is the old frame). Both are commands of the GL stream ([`super::in_stream`]), so a threaded emulator runs
//! them in order with the draws. Between the two, `FrameState.ctx` holds the world target's views, images and extent: every pass that reads
//! the frame's targets (terrain, particles, entities, marks, mid-frame clears) follows without knowing. The game keeps calling
//! `glViewport(0, 0, display_w, display_h)`; [`scale_viewport`] shrinks it while the world target is bound, and lines (the block outline)
//! keep their pixel width on the frame ([`line_width`]).
//!
//! Anti-aliasing (F2, F3; **not vanilla**, off by default) rides on the same bracket: the client passes the mode with the scale. MSAA draws the
//! world into multisampled targets of the world target's size (`FrameState.msaa`) and resolves them into its colour image (or into the frame's
//! own at 100 %); FXAA / SMAA need the world as a texture, so they bind the world target even at 100 % and filter it into the frame (or, below
//! 100 %, into an intermediate image of the world's size that the upscale then reads: the filter works on the pixels that were drawn).
//!
//! One target pair per frame slot (the upscale pass of frame N may still read its image while frame N + 1 draws the next one). A change of
//! the window size or of the scale makes them again after `vkDeviceWaitIdle` (rare, and simpler than retiring them one by one).

use std::sync::Arc;

use ash::vk;

use super::rec::{FrameState, MsaaScope};
use super::Inner;
use crate::device::{Device, Target};
use crate::error::{VkCtx, VkError};
use crate::frame::{FrameCtx, DEPTH_FORMAT};
use crate::post::{AaMode, MsaaTargets, Post};
use crate::shaders::{fsr_easu_spirv, upscale_spirv};

/// How the world target is stretched over the frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Upscaler {
    /// The source texel under the pixel centre: crisp, best at 50 %.
    Nearest,
    /// A linear-clamp sample at the pixel centre.
    Bilinear,
    /// Sharp Bilinear (LOWEND-4): RCAS (AMD FSR 1's sharpening) over five bilinear samples, one pass. The strength in per cent; 0 is plain
    /// bilinear.
    SharpBilinear(u8),
    /// FSR 1 (LOWEND-4): EASU into an image of the frame's size, then RCAS into the frame; two passes. The strength in per cent; 0 skips RCAS
    /// (EASU writes the frame).
    Fsr(u8),
}

impl Upscaler {
    /// The shader's mode and RCAS constant of the single-pass forms (`upscale.wgsl`); FSR 1 has its passes of its own, and where one is not
    /// possible (its image could not be made) the picture is bilinear.
    fn mode(self) -> (u32, f32) {
        match self {
            Upscaler::Nearest => (0, 0.0),
            Upscaler::Bilinear | Upscaler::Fsr(_) => (1, 0.0),
            Upscaler::SharpBilinear(p) => {
                let con = crate::emu::fsr::rcas_con(p);
                if con > 0.0 {
                    (2, con)
                } else {
                    (1, 0.0)
                }
            }
        }
    }
}

/// The smallest share (per cent) the option allows.
pub const MIN_PERCENT: u32 = 25;

/// The world target's size for a frame of `frame` pixels at `percent` per cent: `round(size * percent / 100)`, at least 1.
pub fn world_extent(frame: (u32, u32), percent: u32) -> (u32, u32) {
    let p = u64::from(percent.clamp(MIN_PERCENT, 100));
    let f = |n: u32| ((u64::from(n) * p + 50) / 100).max(1) as u32;
    (f(frame.0), f(frame.1))
}

/// The game's viewport `[x, y, w, h]` (in frame pixels) in the world target: x and y round down, w and h to the nearest, at least 1.
pub fn scale_viewport(vp: [i32; 4], percent: u32) -> [i32; 4] {
    let p = i64::from(percent.clamp(MIN_PERCENT, 100));
    let floor = |n: i32| (i64::from(n) * p).div_euclid(100) as i32;
    let round = |n: i32| ((i64::from(n) * p + 50).div_euclid(100) as i32).max(1);
    [floor(vp[0]), floor(vp[1]), round(vp[2]), round(vp[3])]
}

/// A line's width in the world target: `width * scale` (at least 1 pixel), so the outline keeps its width on the frame.
pub fn line_width(width: f32, percent: u32) -> f32 {
    if percent >= 100 {
        return width.max(1.0);
    }
    (width * (percent.clamp(MIN_PERCENT, 100) as f32 / 100.0)).max(1.0)
}

/// What a frame in the world scope remembers: the frame's own context (restored by [`world_end`]) and the share.
#[derive(Clone, Copy, Debug)]
pub struct WorldScope {
    pub saved: FrameCtx,
    pub percent: u32,
    /// The post-process pass the world goes through when it ends (`Off` and `Msaa` have none); `Taau` is the temporal upscaler.
    pub post: AaMode,
    /// ATM-7: the light shafts' passes run on the world before it goes on (the client asked for them when the scope began).
    pub shafts: bool,
}

const PUSH_BYTES: u32 = 24;

fn push_bytes(src: (u32, u32), dst: (u32, u32), mode: u32, con: f32) -> [u8; PUSH_BYTES as usize] {
    let mut b = [0u8; PUSH_BYTES as usize];
    for (i, v) in [src.0 as f32, src.1 as f32, dst.0 as f32, dst.1 as f32].into_iter().enumerate() {
        b[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    b[16..20].copy_from_slice(&mode.to_le_bytes());
    b[20..24].copy_from_slice(&con.to_le_bytes());
    b
}

/// A full-screen-triangle pipeline for `module` (`vs_main` / `fs_main`) writing one `color_format` attachment; `depth`: the pass runs in the
/// frame's scope, which has a depth attachment that it neither tests nor writes.
fn fullscreen_pipeline(d: &ash::Device, cache: vk::PipelineCache, module: vk::ShaderModule, layout: vk::PipelineLayout, color_format: vk::Format, depth: bool) -> Result<vk::Pipeline, VkError> {
    let stages = [
        vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::VERTEX).module(module).name(c"vs_main"),
        vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::FRAGMENT).module(module).name(c"fs_main"),
    ];
    let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
    let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default().topology(vk::PrimitiveTopology::TRIANGLE_LIST);
    let viewport = vk::PipelineViewportStateCreateInfo::default().viewport_count(1).scissor_count(1);
    let raster = vk::PipelineRasterizationStateCreateInfo::default().polygon_mode(vk::PolygonMode::FILL).cull_mode(vk::CullModeFlags::NONE).line_width(1.0);
    let multisample = vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(vk::SampleCountFlags::TYPE_1);
    let depth_state = vk::PipelineDepthStencilStateCreateInfo::default();
    let attachment = [vk::PipelineColorBlendAttachmentState::default().blend_enable(false).color_write_mask(vk::ColorComponentFlags::RGBA)];
    let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&attachment);
    let states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&states);
    let color_formats = [color_format];
    let mut rendering = vk::PipelineRenderingCreateInfo::default().color_attachment_formats(&color_formats);
    if depth {
        rendering = rendering.depth_attachment_format(DEPTH_FORMAT);
    }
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
    // SAFETY: every object the create info points at is alive for the call
    Ok(unsafe { d.create_graphics_pipelines(cache, &pci, None) }.map_err(|(_, e)| VkError::Vk("vkCreateGraphicsPipelines", e))?[0])
}

/// FSR 1's EASU pass (LOWEND-4): its shader, layout (the upscale pass's descriptor set, 64 bytes of push constants) and two pipelines, one for
/// the intermediate image (no depth attachment) and one for the frame's scope (RCAS off: EASU writes the frame itself).
struct Easu {
    shader: vk::ShaderModule,
    layout: vk::PipelineLayout,
    into_image: vk::Pipeline,
    into_frame: vk::Pipeline,
}

impl Easu {
    fn new(d: &ash::Device, cache: vk::PipelineCache, set_layout: vk::DescriptorSetLayout, color_format: vk::Format) -> Result<Easu, VkError> {
        let mut me = Easu { shader: vk::ShaderModule::null(), layout: vk::PipelineLayout::null(), into_image: vk::Pipeline::null(), into_frame: vk::Pipeline::null() };
        let made = (|| -> Result<(), VkError> {
            let spirv = fsr_easu_spirv();
            me.shader = unsafe { d.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&spirv), None) }.ctx("vkCreateShaderModule")?;
            let set_layouts = [set_layout];
            let ranges = [vk::PushConstantRange::default().stage_flags(vk::ShaderStageFlags::FRAGMENT).offset(0).size(64)];
            me.layout = unsafe { d.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&set_layouts).push_constant_ranges(&ranges), None) }
                .ctx("vkCreatePipelineLayout")?;
            me.into_image = fullscreen_pipeline(d, cache, me.shader, me.layout, color_format, false)?;
            me.into_frame = fullscreen_pipeline(d, cache, me.shader, me.layout, color_format, true)?;
            Ok(())
        })();
        match made {
            Ok(()) => Ok(me),
            Err(e) => {
                me.destroy(d);
                Err(e)
            }
        }
    }

    fn destroy(&self, d: &ash::Device) {
        // SAFETY: the device is idle or the objects are not in use; null handles are skipped
        unsafe {
            if self.into_image != vk::Pipeline::null() {
                d.destroy_pipeline(self.into_image, None);
            }
            if self.into_frame != vk::Pipeline::null() {
                d.destroy_pipeline(self.into_frame, None);
            }
            if self.layout != vk::PipelineLayout::null() {
                d.destroy_pipeline_layout(self.layout, None);
            }
            if self.shader != vk::ShaderModule::null() {
                d.destroy_shader_module(self.shader, None);
            }
        }
    }
}

struct WorldSlot {
    color: Target,
    depth: Target,
    /// The result of a post-process pass below 100 % (the upscale reads it instead of `color`); null unless `has_post`.
    post: Target,
    /// FSR 1's EASU result, an image of the frame's size (null unless FSR 1 ran at this size).
    fsr: Target,
    /// The upscale's descriptor sets reading `color`, `post` and `fsr`.
    set: vk::DescriptorSet,
    post_set: vk::DescriptorSet,
    fsr_set: vk::DescriptorSet,
}

/// The world targets of the frame slots, the upscale pipeline and its descriptors.
pub struct WorldTargets {
    device: Arc<Device>,
    color_format: vk::Format,
    size: (u32, u32),
    /// The slots hold the intermediate image of a post-process pass.
    has_post: bool,
    /// The slots' depth images can be sampled (TAAU reads them).
    depth_sampled: bool,
    slots: Vec<WorldSlot>,
    /// FSR 1's EASU pass, made on first use.
    easu: Option<Easu>,
    /// The size of the slots' `fsr` images (0 x 0: none).
    fsr_size: (u32, u32),
    shader: vk::ShaderModule,
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
    sampler: vk::Sampler,
    pool: vk::DescriptorPool,
}

impl WorldTargets {
    fn new(device: &Arc<Device>, color_format: vk::Format, frames: usize) -> Result<WorldTargets, VkError> {
        let mut me = WorldTargets {
            device: device.clone(),
            color_format,
            size: (0, 0),
            has_post: false,
            depth_sampled: false,
            slots: Vec::new(),
            easu: None,
            fsr_size: (0, 0),
            shader: vk::ShaderModule::null(),
            set_layout: vk::DescriptorSetLayout::null(),
            layout: vk::PipelineLayout::null(),
            pipeline: vk::Pipeline::null(),
            sampler: vk::Sampler::null(),
            pool: vk::DescriptorPool::null(),
        };
        // (on an error from here `Drop` destroys what exists)
        me.init(frames)?;
        Ok(me)
    }

    fn init(&mut self, frames: usize) -> Result<(), VkError> {
        let d = self.device.raw().clone();
        let spirv = upscale_spirv();
        self.shader = unsafe { d.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&spirv), None) }.ctx("vkCreateShaderModule")?;
        let bindings = [
            vk::DescriptorSetLayoutBinding::default().binding(0).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).descriptor_count(1).stage_flags(vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default().binding(1).descriptor_type(vk::DescriptorType::SAMPLER).descriptor_count(1).stage_flags(vk::ShaderStageFlags::FRAGMENT),
        ];
        self.set_layout = unsafe { d.create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings), None) }
            .ctx("vkCreateDescriptorSetLayout")?;
        let set_layouts = [self.set_layout];
        let ranges = [vk::PushConstantRange::default().stage_flags(vk::ShaderStageFlags::FRAGMENT).offset(0).size(PUSH_BYTES)];
        self.layout = unsafe { d.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&set_layouts).push_constant_ranges(&ranges), None) }
            .ctx("vkCreatePipelineLayout")?;
        let sampler = vk::SamplerCreateInfo::default()
            .mag_filter(vk::Filter::LINEAR)
            .min_filter(vk::Filter::LINEAR)
            .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
            .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .min_lod(0.0)
            .max_lod(0.0);
        self.sampler = unsafe { d.create_sampler(&sampler, None) }.ctx("vkCreateSampler")?;
        let sizes = [
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::SAMPLED_IMAGE).descriptor_count(3 * frames as u32),
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::SAMPLER).descriptor_count(3 * frames as u32),
        ];
        self.pool = unsafe { d.create_descriptor_pool(&vk::DescriptorPoolCreateInfo::default().max_sets(3 * frames as u32).pool_sizes(&sizes), None) }
            .ctx("vkCreateDescriptorPool")?;
        let stages = [
            vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::VERTEX).module(self.shader).name(c"vs_main"),
            vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::FRAGMENT).module(self.shader).name(c"fs_main"),
        ];
        let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
        let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default().topology(vk::PrimitiveTopology::TRIANGLE_LIST);
        let viewport = vk::PipelineViewportStateCreateInfo::default().viewport_count(1).scissor_count(1);
        let raster = vk::PipelineRasterizationStateCreateInfo::default().polygon_mode(vk::PolygonMode::FILL).cull_mode(vk::CullModeFlags::NONE).line_width(1.0);
        let multisample = vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(vk::SampleCountFlags::TYPE_1);
        // (the scope has a depth attachment; the pass neither tests nor writes it)
        let depth_state = vk::PipelineDepthStencilStateCreateInfo::default();
        let attachment = [vk::PipelineColorBlendAttachmentState::default().blend_enable(false).color_write_mask(vk::ColorComponentFlags::RGBA)];
        let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&attachment);
        let states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
        let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&states);
        let color_formats = [self.color_format];
        let mut rendering = vk::PipelineRenderingCreateInfo::default().color_attachment_formats(&color_formats).depth_attachment_format(DEPTH_FORMAT);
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
        self.pipeline = unsafe { d.create_graphics_pipelines(self.device.pipeline_cache(), &pci, None) }.map_err(|(_, e)| VkError::Vk("vkCreateGraphicsPipelines", e))?[0];
        // (the slots' images are made by `resize`)
        self.slots = (0..frames)
            .map(|_| WorldSlot {
                color: Target::null(),
                depth: Target::null(),
                post: Target::null(),
                fsr: Target::null(),
                set: vk::DescriptorSet::null(),
                post_set: vk::DescriptorSet::null(),
                fsr_set: vk::DescriptorSet::null(),
            })
            .collect();
        Ok(())
    }

    /// Makes the target pairs `size` big (after the device is idle, when they existed) and points the descriptor sets at their colour images.
    /// `need_post`: the slots also get the intermediate image of a post-process pass (once made, it stays until the next resize).
    /// `need_depth`: the depth images are also sampled (TAAU).
    /// Whether the targets are made for `size` and carry what is asked for (`resize` then does nothing).
    fn is_current(&self, size: (u32, u32), need_post: bool, need_depth: bool) -> bool {
        self.size == size && (self.has_post || !need_post) && (self.depth_sampled || !need_depth)
    }

    fn resize(&mut self, size: (u32, u32), need_post: bool, need_depth: bool) -> Result<(), VkError> {
        if self.is_current(size, need_post, need_depth) {
            return Ok(());
        }
        let d = self.device.raw().clone();
        // SAFETY: the device is alive; the call only waits
        unsafe {
            let _ = d.device_wait_idle();
        }
        self.free_images();
        // (the new views may carry the handle values of the freed ones: the post passes' descriptor caches must not trust them)
        crate::post::bump_world_generation();
        self.size = (0, 0);
        self.has_post = false;
        self.depth_sampled = false;
        let extent = vk::Extent2D { width: size.0, height: size.1 };
        for i in 0..self.slots.len() {
            let color = self.device.create_target(
                extent,
                self.color_format,
                vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
                vk::ImageAspectFlags::COLOR,
                "render scale colour",
            )?;
            self.slots[i].color = color;
            let depth_usage = if need_depth { vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT | vk::ImageUsageFlags::SAMPLED } else { vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT };
            let depth = self.device.create_target(extent, DEPTH_FORMAT, depth_usage, vk::ImageAspectFlags::DEPTH, "render scale depth")?;
            self.slots[i].depth = depth;
            if need_post {
                let post = self.device.create_target(
                    extent,
                    self.color_format,
                    vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
                    vk::ImageAspectFlags::COLOR,
                    "anti-aliasing result",
                )?;
                self.slots[i].post = post;
            }
        }
        unsafe { d.reset_descriptor_pool(self.pool, vk::DescriptorPoolResetFlags::empty()) }.ctx("vkResetDescriptorPool")?;
        let layouts = vec![self.set_layout; 3 * self.slots.len()];
        let sets = unsafe { d.allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(self.pool).set_layouts(&layouts)) }
            .ctx("vkAllocateDescriptorSets")?;
        let sampler = [vk::DescriptorImageInfo::default().sampler(self.sampler)];
        for (slot, pair) in self.slots.iter_mut().zip(sets.chunks(3)) {
            slot.set = pair[0];
            slot.post_set = pair[1];
            // (written when FSR 1 makes its image)
            slot.fsr_set = pair[2];
            for (set, view) in [(pair[0], slot.color.view), (pair[1], slot.post.view)] {
                if view == vk::ImageView::null() {
                    continue;
                }
                let image = [vk::DescriptorImageInfo::default().image_view(view).image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
                let writes = [
                    vk::WriteDescriptorSet::default().dst_set(set).dst_binding(0).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).image_info(&image),
                    vk::WriteDescriptorSet::default().dst_set(set).dst_binding(1).descriptor_type(vk::DescriptorType::SAMPLER).image_info(&sampler),
                ];
                unsafe { d.update_descriptor_sets(&writes, &[]) };
            }
        }
        self.size = size;
        self.has_post = need_post;
        self.depth_sampled = need_depth;
        Ok(())
    }

    fn free_images(&mut self) {
        for s in &mut self.slots {
            self.device.destroy_target(&mut s.color);
            self.device.destroy_target(&mut s.depth);
            self.device.destroy_target(&mut s.post);
            self.device.destroy_target(&mut s.fsr);
            s.set = vk::DescriptorSet::null();
            s.post_set = vk::DescriptorSet::null();
            s.fsr_set = vk::DescriptorSet::null();
        }
        self.fsr_size = (0, 0);
    }

    /// FSR 1 (LOWEND-4): makes the EASU pass (once) and the slots' images of the frame's size `frame` (after the device is idle, when they
    /// existed at another size), and points the slots' third descriptor set at them.
    fn ensure_fsr(&mut self, frame: (u32, u32)) -> Result<(), VkError> {
        let d = self.device.raw().clone();
        if self.easu.is_none() {
            self.easu = Some(Easu::new(&d, self.device.pipeline_cache(), self.set_layout, self.color_format)?);
        }
        if self.fsr_size == frame {
            return Ok(());
        }
        // SAFETY: the device is alive; the call only waits
        unsafe {
            let _ = d.device_wait_idle();
        }
        self.fsr_size = (0, 0);
        let extent = vk::Extent2D { width: frame.0, height: frame.1 };
        let sampler = [vk::DescriptorImageInfo::default().sampler(self.sampler)];
        for slot in &mut self.slots {
            self.device.destroy_target(&mut slot.fsr);
            slot.fsr = self.device.create_target(
                extent,
                self.color_format,
                vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
                vk::ImageAspectFlags::COLOR,
                "FSR 1 upscaled picture",
            )?;
            let image = [vk::DescriptorImageInfo::default().image_view(slot.fsr.view).image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
            let writes = [
                vk::WriteDescriptorSet::default().dst_set(slot.fsr_set).dst_binding(0).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).image_info(&image),
                vk::WriteDescriptorSet::default().dst_set(slot.fsr_set).dst_binding(1).descriptor_type(vk::DescriptorType::SAMPLER).image_info(&sampler),
            ];
            // SAFETY: the set is allocated (by `resize`), nothing uses it (the device is idle); the view is alive
            unsafe { d.update_descriptor_sets(&writes, &[]) };
        }
        self.fsr_size = frame;
        Ok(())
    }

    /// The bytes the targets hold now (colour 4 bytes, depth 4 bytes a pixel, per slot; FSR 1's image 4 bytes a pixel of the frame).
    pub fn bytes(&self) -> u64 {
        let world = u64::from(self.size.0) * u64::from(self.size.1) * if self.has_post { 12 } else { 8 };
        let fsr = u64::from(self.fsr_size.0) * u64::from(self.fsr_size.1) * 4;
        (world + fsr) * self.slots.len() as u64
    }
}

impl Drop for WorldTargets {
    fn drop(&mut self) {
        let d = self.device.raw().clone();
        // SAFETY: the device is alive (this holds a reference); the objects are destroyed once, after the device is idle
        unsafe {
            let _ = d.device_wait_idle();
            self.free_images();
            if let Some(e) = self.easu.take() {
                e.destroy(&d);
            }
            if self.pipeline != vk::Pipeline::null() {
                d.destroy_pipeline(self.pipeline, None);
            }
            if self.pool != vk::DescriptorPool::null() {
                d.destroy_descriptor_pool(self.pool, None);
            }
            if self.sampler != vk::Sampler::null() {
                d.destroy_sampler(self.sampler, None);
            }
            if self.layout != vk::PipelineLayout::null() {
                d.destroy_pipeline_layout(self.layout, None);
            }
            if self.set_layout != vk::DescriptorSetLayout::null() {
                d.destroy_descriptor_set_layout(self.set_layout, None);
            }
            if self.shader != vk::ShaderModule::null() {
                d.destroy_shader_module(self.shader, None);
            }
        }
    }
}

fn image_barrier(image: vk::Image, aspect: vk::ImageAspectFlags, from: vk::ImageLayout, to: vk::ImageLayout, src: (vk::PipelineStageFlags, vk::AccessFlags), dst: (vk::PipelineStageFlags, vk::AccessFlags)) -> (vk::ImageMemoryBarrier<'static>, vk::PipelineStageFlags, vk::PipelineStageFlags) {
    let b = vk::ImageMemoryBarrier::default()
        .src_access_mask(src.1)
        .dst_access_mask(dst.1)
        .old_layout(from)
        .new_layout(to)
        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .image(image)
        .subresource_range(vk::ImageSubresourceRange::default().aspect_mask(aspect).level_count(1).layer_count(1));
    (b, src.0, dst.0)
}

/// One frame of the idle count of a target set: `wanted` resets it, a present target that stays unwanted for [`crate::emu::TAAU_IDLE_FRAMES`]
/// frames in a row (and is not used by the frame being recorded) is to be released; `true` then (the counter starts over).
fn idle_tick(idle: &mut u32, wanted: bool, present: bool, in_use: bool) -> bool {
    if wanted || !present {
        *idle = 0;
        return false;
    }
    if in_use {
        return false;
    }
    *idle += 1;
    if *idle >= crate::emu::TAAU_IDLE_FRAMES {
        *idle = 0;
        return true;
    }
    false
}

/// One frame of the light shafts' idle count (ATM-7): a frame they ran resets it; after [`crate::emu::TAAU_IDLE_FRAMES`] frames without them a present set
/// is to be released (`true`) and a failure latch opens (a failed build is tried again at most that often).
/// Whether a frame keeps the light shafts' passes alive (ATM-7): the shafts ran, or the option is on and the light merely does not show this frame (under
/// water, Blindness, the sky or sun and moon hidden, no sun in the dimension), so surfacing or toggling the sky does not rebuild the pipelines. Only a frame
/// with the option off (the client sends nothing) or a light that shows but did not draw counts towards freeing them.
fn shafts_held(ran: bool, option_on: bool, light_shows: bool) -> bool {
    ran || (option_on && !light_shows)
}

fn shafts_idle_step(idle: &mut u32, failed: &mut bool, ran: bool, present: bool) -> bool {
    if ran {
        *idle = 0;
        return false;
    }
    *idle += 1;
    if *idle >= crate::emu::TAAU_IDLE_FRAMES {
        *idle = 0;
        *failed = false;
        return present;
    }
    false
}

/// Frees the render-scale and multisampled targets that were not wanted for a while (the setting is off: the memory goes back), once the frames
/// that may still read them are done (`Device::retire`). Switching the feature on again just makes them again.
#[allow(clippy::too_many_arguments)]
fn release_idle_targets(
    device: &Arc<Device>,
    world: &mut Option<Box<WorldTargets>>,
    msaa: &mut Option<crate::post::MsaaTargets>,
    world_idle: &mut u32,
    msaa_idle: &mut u32,
    world_wanted: bool,
    msaa_wanted: bool,
    in_use: bool,
) {
    if idle_tick(world_idle, world_wanted, world.is_some(), in_use) {
        if let Some(t) = world.take() {
            device.retire(move |_| drop(t));
        }
    }
    if idle_tick(msaa_idle, msaa_wanted, msaa.is_some(), in_use) {
        if let Some(m) = msaa.take() {
            device.retire(move |_| drop(m));
        }
    }
}

impl Inner {
    /// [`world_begin`] on the state at hand.
    pub fn world_begin(&mut self, percent: u32, aa: AaMode, shafts: bool) {
        if percent >= 100 && aa == AaMode::Off && !shafts {
            if self.world.is_some() || self.msaa.is_some() {
                let Inner { gpu, frame, world, msaa, world_idle, msaa_idle, .. } = self;
                if let Some(gpu) = gpu.as_ref() {
                    let in_use = frame.as_ref().is_some_and(|f| f.world_used);
                    release_idle_targets(&gpu.device, world, msaa, world_idle, msaa_idle, false, false, in_use);
                }
            }
            return;
        }
        // (the entity parts and merged draws drawn so far belong to the frame's own scope)
        self.flush_batches();
        let Inner { gpu, frame, world, msaa, world_idle, msaa_idle, unsup, .. } = self;
        let (Some(gpu), Some(frame)) = (gpu.as_ref(), frame.as_mut()) else { return };
        if frame.world.is_some() || frame.msaa.is_some() {
            return;
        }
        let device = Arc::clone(&gpu.device);
        let aa = crate::post::effective(aa, device.instance().caps());
        let post = aa.is_post();
        let temporal = aa.is_temporal();
        let samples = if let AaMode::Msaa(n) = aa { n } else { 0 };
        // (ATM-7: light shafts read the world's depth and add to its colour: not with multisampling, whose depth is not in the world target)
        let shafts = shafts && samples == 0;
        let swap = percent < 100 || post || temporal || shafts;
        // (only the one that is switched off goes: MSAA on at 100 % scale frees the scale targets and the other way round)
        release_idle_targets(&device, world, msaa, world_idle, msaa_idle, swap, samples > 0, frame.world_used);
        if !swap && samples == 0 {
            return;
        }
        let ctx = frame.ctx;
        let used_before = frame.world_used;
        frame.end_rendering(&device);
        if swap {
            let size = world_extent((ctx.extent.width, ctx.extent.height), percent);
            if world.as_ref().is_none_or(|t| t.color_format != ctx.color_format || t.slots.len() != ctx.frames_in_flight) {
                *world = None;
                match WorldTargets::new(&device, ctx.color_format, ctx.frames_in_flight) {
                    Ok(t) => *world = Some(Box::new(t)),
                    Err(e) => {
                        unsup.error("the render scale pipeline", &e);
                        return;
                    }
                }
            }
            let Some(t) = world.as_mut() else { return };
            if used_before && !t.is_current(size, post && percent < 100, temporal || shafts) {
                // (a second scope in a frame whose command buffer already uses the images: the targets are made again by the next frame's)
                return;
            }
            let before = t.size;
            if let Err(e) = t.resize(size, post && percent < 100, temporal || shafts) {
                t.size = (0, 0);
                unsup.error("the render scale targets", &e);
                return;
            }
            if before != size {
                eprintln!(
                    "[render-vk] render scale {percent} %: the world is drawn at {}x{} for a {}x{} frame ({:.1} MiB of targets)",
                    size.0,
                    size.1,
                    ctx.extent.width,
                    ctx.extent.height,
                    t.bytes() as f64 / (1024.0 * 1024.0)
                );
            }
            let Some(slot) = t.slots.get(ctx.slot) else { return };
            let (c, cs, cd) = image_barrier(
                slot.color.image,
                vk::ImageAspectFlags::COLOR,
                vk::ImageLayout::UNDEFINED,
                vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                (vk::PipelineStageFlags::FRAGMENT_SHADER | vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT | vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS | vk::PipelineStageFlags::LATE_FRAGMENT_TESTS, vk::AccessFlags::empty()),
                (vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT, vk::AccessFlags::COLOR_ATTACHMENT_WRITE | vk::AccessFlags::COLOR_ATTACHMENT_READ),
            );
            let fragment_tests = vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS | vk::PipelineStageFlags::LATE_FRAGMENT_TESTS;
            let (dp, ds, dd) = image_barrier(
                slot.depth.image,
                vk::ImageAspectFlags::DEPTH,
                vk::ImageLayout::UNDEFINED,
                vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL,
                (vk::PipelineStageFlags::FRAGMENT_SHADER | vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT | vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS | vk::PipelineStageFlags::LATE_FRAGMENT_TESTS, vk::AccessFlags::empty()),
                (fragment_tests, vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_READ | vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE),
            );
            // SAFETY: `ctx.cmd` is recording outside a rendering scope; the images are the slot's own
            unsafe {
                device.raw().cmd_pipeline_barrier(ctx.cmd, cs, cd, vk::DependencyFlags::empty(), &[], &[], &[c]);
                device.raw().cmd_pipeline_barrier(ctx.cmd, ds, dd, vk::DependencyFlags::empty(), &[], &[], &[dp]);
            }
            frame.world_used = true;
            frame.world = Some(WorldScope { saved: ctx, percent, post: if post || temporal { aa } else { AaMode::Off }, shafts });
            frame.ctx.extent = vk::Extent2D { width: size.0, height: size.1 };
            frame.ctx.color_view = slot.color.view;
            frame.ctx.color_image = slot.color.image;
            frame.ctx.depth_view = slot.depth.view;
            frame.ctx.depth_image = slot.depth.image;
        }
        if samples > 0 {
            let extent = frame.ctx.extent;
            if msaa.as_ref().is_none_or(|m| m.extent != extent || m.samples != samples || m.format != ctx.color_format) {
                if used_before && msaa.is_some() {
                    // (as above: not while this frame's command buffer may use the old targets)
                    return;
                }
                *msaa = None;
                match MsaaTargets::new(&device, extent, samples, ctx.color_format) {
                    Ok(m) => {
                        eprintln!("[render-vk] MSAA {}x: the world is drawn at {}x{} ({:.1} MiB of targets)", samples, extent.width, extent.height, m.bytes() as f64 / (1024.0 * 1024.0));
                        *msaa = Some(m);
                    }
                    Err(e) => unsup.error("the multisampled targets", &e),
                }
            }
            if let Some(m) = msaa.as_ref() {
                // (the targets are shared by the frames in flight: these barriers order the last frame's resolve and depth writes before this clear)
                let (c, cs, cd) = image_barrier(
                    m.color.image,
                    vk::ImageAspectFlags::COLOR,
                    vk::ImageLayout::UNDEFINED,
                    vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                    (vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT, vk::AccessFlags::COLOR_ATTACHMENT_WRITE),
                    (vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT, vk::AccessFlags::COLOR_ATTACHMENT_WRITE | vk::AccessFlags::COLOR_ATTACHMENT_READ),
                );
                let fragment_tests = vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS | vk::PipelineStageFlags::LATE_FRAGMENT_TESTS;
                let (dp, ds, dd) = image_barrier(
                    m.depth.image,
                    vk::ImageAspectFlags::DEPTH,
                    vk::ImageLayout::UNDEFINED,
                    vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL,
                    (fragment_tests, vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE),
                    (fragment_tests, vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_READ | vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE),
                );
                // SAFETY: `ctx.cmd` is recording outside a rendering scope; the images are the multisampled targets
                unsafe {
                    device.raw().cmd_pipeline_barrier(ctx.cmd, cs, cd, vk::DependencyFlags::empty(), &[], &[], &[c]);
                    device.raw().cmd_pipeline_barrier(ctx.cmd, ds, dd, vk::DependencyFlags::empty(), &[], &[], &[dp]);
                }
                frame.world_used = true;
                frame.msaa = Some(MsaaScope { samples: m.samples, color_view: m.color.view, depth_view: m.depth.view, started: false });
            }
        }
        frame.reset_bound();
        // (a world drawn straight into the frame begins its scope with its first draw: a world that draws nothing leaves the frame as it was)
        if frame.world.is_some() {
            frame.begin_rendering(&device, false);
        }
    }

    /// Closes a world scope the client left open (the frame ends): the picture must reach the frame's image.
    pub fn world_close(&mut self) {
        if self.frame.as_ref().is_some_and(|f| f.world.is_some() || f.msaa.is_some()) {
            self.world_end(Upscaler::Nearest);
        }
    }

    /// [`world_end`] on the state at hand.
    pub fn world_end(&mut self, upscaler: Upscaler) {
        self.flush_batches();
        let Inner { gpu, frame, world, post, taau, taau_in, taau_idle, taau_rects, shafts_in, shafts_option, shafts_idle, shafts_failed, unsup, .. } = self;
        let (Some(gpu), Some(frame)) = (gpu.as_ref(), frame.as_mut()) else { return };
        let device = Arc::clone(&gpu.device);
        let Some(scope) = frame.world else {
            // (no scope: the shafts did not run; the option is off, or the frame has none)
            let held = shafts_held(false, std::mem::take(shafts_option), shafts_in.take().is_some());
            if shafts_idle_step(shafts_idle, shafts_failed, held, post.as_ref().is_some_and(|p| p.shafts.is_some())) {
                if let Some(z) = post.as_mut().and_then(|p| p.shafts.take()) {
                    device.retire(move |_| drop(z));
                }
            }
            if frame.msaa.is_some() {
                // a multisampled world drawn straight into the frame: ending the scope resolves it
                frame.end_rendering(&device);
                frame.msaa = None;
                // the resolve wrote the frame's image; the GUI's scope loads it
                let after = vk::MemoryBarrier::default()
                    .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
                    .dst_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_READ | vk::AccessFlags::COLOR_ATTACHMENT_WRITE);
                // SAFETY: `ctx.cmd` is recording outside a rendering scope
                unsafe {
                    device.raw().cmd_pipeline_barrier(
                        frame.ctx.cmd,
                        vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                        vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                        vk::DependencyFlags::empty(),
                        &[after],
                        &[],
                        &[],
                    );
                }
                frame.reset_bound();
            }
            return;
        };
        let Some(t) = world.as_mut() else { return };
        // FSR 1 (LOWEND-4): its pass and image are made before anything is recorded; a failure is the plain bilinear upscale
        let mut fsr_ok = false;
        if matches!(upscaler, Upscaler::Fsr(_)) && scope.percent < 100 && !scope.post.is_temporal() {
            match t.ensure_fsr((scope.saved.extent.width, scope.saved.extent.height)) {
                Ok(()) => fsr_ok = true,
                Err(e) => unsup.error("the FSR 1 passes", &e),
            }
        }
        let t: &WorldTargets = t;
        let world_ctx = frame.ctx;
        // (ending the scope resolves a multisampled world into the world target)
        frame.end_rendering(&device);
        frame.msaa = None;
        // ATM-7: the light shafts, added to the world's colour (and the depth left readable for the passes below); a frame the client sent none for, or a scope
        // that was not made for them, records nothing
        let asked = shafts_in.take();
        let option_on = std::mem::take(shafts_option);
        let mut depth_readable = false;
        if let (true, Some(params)) = (scope.shafts, asked) {
            let p = post.get_or_insert_with(Post::default);
            if p.shafts.is_none() && !*shafts_failed {
                match crate::post::shafts::Shafts::new(&device) {
                    Ok(z) => p.shafts = Some(z),
                    Err(e) => {
                        *shafts_failed = true;
                        unsup.error("the light shafts passes", &e);
                    }
                }
            }
            if let Some(z) = p.shafts.as_mut() {
                let run = z.record(scope.saved.cmd, scope.saved.slot, scope.saved.color_format, world_ctx.color_view, world_ctx.depth_image, world_ctx.depth_view, world_ctx.extent, &params);
                match run {
                    Ok(()) => depth_readable = true,
                    Err(e) => unsup.error("the light shafts", &e),
                }
            }
        }
        if shafts_idle_step(shafts_idle, shafts_failed, shafts_held(depth_readable, option_on, asked.is_some()), post.as_ref().is_some_and(|p| p.shafts.is_some())) {
            if let Some(z) = post.as_mut().and_then(|p| p.shafts.take()) {
                device.retire(move |_| drop(z));
            }
        }
        let (c, cs, cd) = image_barrier(
            world_ctx.color_image,
            vk::ImageAspectFlags::COLOR,
            vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            (vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT, vk::AccessFlags::COLOR_ATTACHMENT_WRITE),
            (vk::PipelineStageFlags::FRAGMENT_SHADER, vk::AccessFlags::SHADER_READ),
        );
        // (the frame's own earlier writes, before the pass overwrites every pixel)
        let attachments = vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT | vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS | vk::PipelineStageFlags::LATE_FRAGMENT_TESTS;
        let memory = [vk::MemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE | vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE)
            .dst_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE | vk::AccessFlags::COLOR_ATTACHMENT_READ | vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE | vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_READ)];
        let cmd = scope.saved.cmd;
        // SAFETY: `cmd` is recording outside a rendering scope
        unsafe {
            device.raw().cmd_pipeline_barrier(cmd, cs, cd, vk::DependencyFlags::empty(), &[], &[], &[c]);
            device.raw().cmd_pipeline_barrier(cmd, attachments, attachments, vk::DependencyFlags::empty(), &memory, &[], &[]);
        }
        let Some(slot) = t.slots.get(scope.saved.slot) else { return };
        // the post-process pass: the world target is read, the frame's image (at 100 %) or the intermediate image is written
        let mut upscale_set = slot.set;
        // the temporal upscaler: the resolve pass writes the history, the sharpen pass (below, in the frame's scope) the frame; `sharpen` is
        // RCAS' `con` once the resolve has run (any failure falls back to the plain upscale)
        let mut sharpen: Option<f32> = None;
        if scope.post.is_temporal() {
            let (b, bs, bd) = image_barrier(
                world_ctx.depth_image,
                vk::ImageAspectFlags::DEPTH,
                vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL,
                vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL,
                (vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS | vk::PipelineStageFlags::LATE_FRAGMENT_TESTS, vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE),
                (vk::PipelineStageFlags::FRAGMENT_SHADER, vk::AccessFlags::SHADER_READ),
            );
            // SAFETY: `cmd` is recording outside a rendering scope; the image is the slot's own (the light shafts' barrier already made it readable)
            if !depth_readable {
                unsafe { device.raw().cmd_pipeline_barrier(cmd, bs, bd, vk::DependencyFlags::empty(), &[], &[], &[b]) };
            }
            match taau_in.take() {
                Some(tf) => {
                    *taau_idle = 0;
                    if taau.is_none() {
                        match crate::post::taau::Taau::new(&device) {
                            Ok(z) => *taau = Some(Box::new(z)),
                            Err(e) => unsup.error("the TAAU passes", &e),
                        }
                    }
                    if let Some(z) = taau.as_mut() {
                        let before = z.bytes();
                        let movers = std::mem::take(taau_rects);
                        let run = z.resolve(cmd, scope.saved.slot, scope.saved.serial, &tf, world_ctx.color_view, world_ctx.depth_view, (world_ctx.extent.width, world_ctx.extent.height), scope.saved.extent, &movers);
                        match run {
                            Ok(()) => {
                                if z.bytes() != before {
                                    eprintln!(
                                        "[render-vk] TAAU: the world is drawn at {}x{} for a {}x{} frame ({:.1} MiB of history)",
                                        world_ctx.extent.width,
                                        world_ctx.extent.height,
                                        scope.saved.extent.width,
                                        scope.saved.extent.height,
                                        z.bytes() as f64 / (1024.0 * 1024.0)
                                    );
                                }
                                sharpen = Some(crate::emu::taau::sharpen_con(tf.sharpness));
                            }
                            Err(e) => {
                                z.forget();
                                unsup.error("the TAAU resolve", &e);
                            }
                        }
                    }
                }
                // (the client did not describe the camera of this frame: nothing to reproject with)
                None => {
                    if let Some(z) = taau.as_mut() {
                        z.forget();
                    }
                }
            }
        } else if taau.is_some() {
            // (SESSION-AUDIT 1115: TAAU switched off: its history (two images of the frame's size) is freed after a while, once the frames that may read it are done)
            *taau_idle += 1;
            if *taau_idle >= crate::emu::TAAU_IDLE_FRAMES {
                *taau_idle = 0;
                if let Some(z) = taau.take() {
                    device.retire(move |_| drop(z));
                }
            }
        }
        if scope.post.is_post() {
            let below = scope.percent < 100;
            let dst = if below { (slot.post.image, slot.post.view) } else { (scope.saved.color_image, scope.saved.color_view) };
            if below {
                let (b, bs, bd) = image_barrier(
                    dst.0,
                    vk::ImageAspectFlags::COLOR,
                    vk::ImageLayout::UNDEFINED,
                    vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                    (vk::PipelineStageFlags::FRAGMENT_SHADER, vk::AccessFlags::SHADER_READ),
                    (vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT, vk::AccessFlags::COLOR_ATTACHMENT_WRITE),
                );
                // SAFETY: `cmd` is recording outside a rendering scope; the image is the slot's own
                unsafe { device.raw().cmd_pipeline_barrier(cmd, bs, bd, vk::DependencyFlags::empty(), &[], &[], &[b]) };
            }
            let p = post.get_or_insert_with(Post::default);
            let run = p.record(&device, scope.post, cmd, scope.saved.slot, scope.saved.color_format, (world_ctx.color_image, world_ctx.color_view), dst.1, world_ctx.extent);
            if let Err(e) = run {
                unsup.error("the anti-aliasing pass", &e);
            }
            if below {
                let (b, bs, bd) = image_barrier(
                    dst.0,
                    vk::ImageAspectFlags::COLOR,
                    vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    (vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT, vk::AccessFlags::COLOR_ATTACHMENT_WRITE),
                    (vk::PipelineStageFlags::FRAGMENT_SHADER, vk::AccessFlags::SHADER_READ),
                );
                // SAFETY: `cmd` is recording outside a rendering scope; the image is the slot's own
                unsafe { device.raw().cmd_pipeline_barrier(cmd, bs, bd, vk::DependencyFlags::empty(), &[], &[], &[b]) };
                upscale_set = slot.post_set;
            }
        }
        frame.ctx = scope.saved;
        frame.world = None;
        frame.reset_bound();
        if let (Some(con), Some(z)) = (sharpen, taau.as_mut()) {
            // the colour is overwritten whole by the sharpen pass; the GUI clears the depth itself
            frame.begin_rendering_ops(&device, vk::AttachmentLoadOp::DONT_CARE, vk::AttachmentLoadOp::CLEAR);
            if let Err(e) = z.sharpen(cmd, scope.saved.color_format, scope.saved.extent, con) {
                unsup.error("the TAAU sharpen", &e);
                z.forget();
            }
            // (the pass bound its own pipeline, set and dynamic state)
            frame.reset_bound();
            return;
        }
        if scope.percent >= 100 && !scope.post.is_temporal() && (scope.post.is_post() || !scope.shafts) {
            // the world is in the frame's image (the filter wrote it); the GUI draws on it and clears the depth itself
            frame.begin_rendering_ops(&device, vk::AttachmentLoadOp::LOAD, vk::AttachmentLoadOp::CLEAR);
            return;
        }
        let ext = scope.saved.extent;
        let raw = device.raw();
        if let (true, Some(easu)) = (fsr_ok, t.easu.as_ref()) {
            // FSR 1: EASU reads the world target (or the anti-aliased copy of it) with 12 taps and writes a picture of the frame's size, RCAS
            // sharpens that into the frame (with RCAS off, strength 0, EASU writes the frame itself)
            let con = crate::emu::fsr::rcas_con(if let Upscaler::Fsr(p) = upscaler { p } else { 0 });
            let push = crate::emu::fsr::easu_push(&crate::emu::fsr::easu_constants((t.size.0 as f32, t.size.1 as f32), (ext.width as f32, ext.height as f32)));
            let viewport = vk::Viewport { x: 0.0, y: 0.0, width: ext.width as f32, height: ext.height as f32, min_depth: 0.0, max_depth: 1.0 };
            let scissor = vk::Rect2D { offset: vk::Offset2D { x: 0, y: 0 }, extent: ext };
            if con > 0.0 {
                let (b, bs, bd) = image_barrier(
                    slot.fsr.image,
                    vk::ImageAspectFlags::COLOR,
                    vk::ImageLayout::UNDEFINED,
                    vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                    (vk::PipelineStageFlags::FRAGMENT_SHADER, vk::AccessFlags::SHADER_READ),
                    (vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT, vk::AccessFlags::COLOR_ATTACHMENT_WRITE),
                );
                // SAFETY: `cmd` is recording outside a rendering scope; the image is the slot's own
                unsafe { raw.cmd_pipeline_barrier(cmd, bs, bd, vk::DependencyFlags::empty(), &[], &[], &[b]) };
                let att = [vk::RenderingAttachmentInfo::default()
                    .image_view(slot.fsr.view)
                    .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    // (every pixel is written)
                    .load_op(vk::AttachmentLoadOp::DONT_CARE)
                    .store_op(vk::AttachmentStoreOp::STORE)];
                let info = vk::RenderingInfo::default().render_area(scissor).layer_count(1).color_attachments(&att);
                // SAFETY: `cmd` is recording outside a rendering scope; the pipeline, layout and set are alive and made for this colour format
                unsafe {
                    device.cmd_begin_rendering(cmd, &info);
                    raw.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, easu.into_image);
                    raw.cmd_set_viewport(cmd, 0, &[viewport]);
                    raw.cmd_set_scissor(cmd, 0, &[scissor]);
                    raw.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, easu.layout, 0, &[upscale_set], &[]);
                    raw.cmd_push_constants(cmd, easu.layout, vk::ShaderStageFlags::FRAGMENT, 0, &push);
                    raw.cmd_draw(cmd, 3, 1, 0, 0);
                    device.cmd_end_rendering(cmd);
                }
                let (b, bs, bd) = image_barrier(
                    slot.fsr.image,
                    vk::ImageAspectFlags::COLOR,
                    vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    (vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT, vk::AccessFlags::COLOR_ATTACHMENT_WRITE),
                    (vk::PipelineStageFlags::FRAGMENT_SHADER, vk::AccessFlags::SHADER_READ),
                );
                // SAFETY: as above
                unsafe { raw.cmd_pipeline_barrier(cmd, bs, bd, vk::DependencyFlags::empty(), &[], &[], &[b]) };
                frame.begin_rendering_ops(&device, vk::AttachmentLoadOp::DONT_CARE, vk::AttachmentLoadOp::CLEAR);
                // SAFETY: a scope is open on `cmd`; the pipeline, layout and set are alive and made for this colour format
                unsafe {
                    raw.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, t.pipeline);
                    raw.cmd_set_viewport(cmd, 0, &[viewport]);
                    raw.cmd_set_scissor(cmd, 0, &[scissor]);
                    raw.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, t.layout, 0, &[slot.fsr_set], &[]);
                    let pc = push_bytes((ext.width, ext.height), (ext.width, ext.height), 3, con);
                    raw.cmd_push_constants(cmd, t.layout, vk::ShaderStageFlags::FRAGMENT, 0, &pc);
                    raw.cmd_draw(cmd, 3, 1, 0, 0);
                }
            } else {
                frame.begin_rendering_ops(&device, vk::AttachmentLoadOp::DONT_CARE, vk::AttachmentLoadOp::CLEAR);
                // SAFETY: a scope is open on `cmd`; the pipeline, layout and set are alive and made for this colour format
                unsafe {
                    raw.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, easu.into_frame);
                    raw.cmd_set_viewport(cmd, 0, &[viewport]);
                    raw.cmd_set_scissor(cmd, 0, &[scissor]);
                    raw.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, easu.layout, 0, &[upscale_set], &[]);
                    raw.cmd_push_constants(cmd, easu.layout, vk::ShaderStageFlags::FRAGMENT, 0, &push);
                    raw.cmd_draw(cmd, 3, 1, 0, 0);
                }
            }
            // (the passes bound their own pipelines, sets and dynamic state)
            frame.reset_bound();
            return;
        }
        // the colour is overwritten whole; the GUI clears the depth itself, so a cleared depth is what it expects
        frame.begin_rendering_ops(&device, vk::AttachmentLoadOp::DONT_CARE, vk::AttachmentLoadOp::CLEAR);
        // SAFETY: a scope is open on `cmd`; the pipeline, layout and set are alive and made for this colour format
        unsafe {
            raw.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, t.pipeline);
            raw.cmd_set_viewport(cmd, 0, &[vk::Viewport { x: 0.0, y: 0.0, width: ext.width as f32, height: ext.height as f32, min_depth: 0.0, max_depth: 1.0 }]);
            raw.cmd_set_scissor(cmd, 0, &[vk::Rect2D { offset: vk::Offset2D { x: 0, y: 0 }, extent: ext }]);
            raw.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, t.layout, 0, &[upscale_set], &[]);
            // (ATM-7: light shafts at 100 %: the world target is copied over the frame 1:1, nearest, no sharpening)
            let (mode, con) = if scope.percent >= 100 { (0, 0.0) } else { upscaler.mode() };
            let pc = push_bytes(t.size, (ext.width, ext.height), mode, con);
            raw.cmd_push_constants(cmd, t.layout, vk::ShaderStageFlags::FRAGMENT, 0, &pc);
            raw.cmd_draw(cmd, 3, 1, 0, 0);
        }
        // (the pass bound its own pipeline, set and dynamic state)
        frame.reset_bound();
    }

    /// The scale (per cent) the frame is drawn at now: 100 outside the world scope.
    pub fn world_percent(&self) -> u32 {
        self.frame.as_ref().and_then(|f| f.world).map_or(100, |w| w.percent)
    }
}

impl FrameState {
    /// The size of the frame's own target (the window's), whether or not the world target is bound.
    pub fn native_extent(&self) -> vk::Extent2D {
        self.world.map_or(self.ctx.extent, |w| w.saved.extent)
    }

    /// The share (per cent) the frame is drawn at: 100 unless the world target is bound.
    pub fn percent(&self) -> u32 {
        self.world.map_or(100, |w| w.percent)
    }
}

impl super::Emu {
    /// The world camera of the TAAU frame about to end (AA-2), at this point of the GL stream: the unjittered projection, the model-view, the
    /// camera's position and the jitter that was put in the projection.
    pub fn taau_camera(&self, frame: crate::emu::taau::TaauFrame) {
        self.in_stream(move |inner| inner.taau_in = Some(frame));
    }

    /// The screen rectangles (uv: x0, y0, x1, y1, y down) of the entities the TAAU frame about to end drew, at this point of the GL stream: the
    /// resolve reprojects their pixels by their own motion (or does not use the history inside them: see `post::taau::Mover`).
    pub fn taau_dynamic(&self, rects: Vec<crate::post::taau::Mover>) {
        self.in_stream(move |inner| inner.taau_rects = rects);
    }

    /// Switches the frame to the world target (`percent` per cent of the window, 25 to 99) and/or the anti-aliasing targets of `aa` at this
    /// point of the GL stream: everything drawn until [`super::Emu::world_end`] goes to them. A no-op at 100 with `AaMode::Off`.
    pub fn world_begin(&self, percent: u32, aa: AaMode) {
        self.world_begin_with(percent, aa, false);
    }

    /// [`Emu::world_begin`] with the light shafts (ATM-7) too: `shafts` brings the world target in at 100 % with `AaMode::Off`, and the frame's
    /// [`Emu::shafts_frame`] is drawn on the world when it ends. A no-op at 100 with `AaMode::Off` and no shafts.
    pub fn world_begin_with(&self, percent: u32, aa: AaMode, shafts: bool) {
        if percent < 100 || aa != AaMode::Off || shafts {
            self.in_stream(move |inner| inner.world_begin(percent, aa, shafts));
        }
    }

    /// ATM-7: the light shafts of the frame about to end, at this point of the GL stream (`None`: none this frame); taken by the frame's `world_end`.
    pub fn shafts_frame(&self, frame: Option<crate::post::shafts::ShaftParams>) {
        self.in_stream(move |inner| {
            inner.shafts_in = frame;
            inner.shafts_option = true;
        });
    }

    /// Ends the world scope at this point of the GL stream: the world target is filtered (FXAA) and stretched over the frame (`upscaler`), the
    /// multisampled targets are resolved, and the frame is back as the GUI draws on it. A no-op when no world scope is open.
    pub fn world_end(&self, upscaler: Upscaler) {
        self.in_stream(move |inner| inner.world_end(upscaler));
    }
}

/// [`super::Emu::world_begin`] on the registered emulator (nothing without one).
pub fn world_begin(percent: u32, aa: AaMode) {
    if let Some(emu) = super::active() {
        emu.world_begin(percent, aa);
    }
}

/// [`super::Emu::world_begin_with`] on the registered emulator (nothing without one).
pub fn world_begin_with(percent: u32, aa: AaMode, shafts: bool) {
    if let Some(emu) = super::active() {
        emu.world_begin_with(percent, aa, shafts);
    }
}

/// [`super::Emu::shafts_frame`] on the registered emulator (nothing without one).
pub fn shafts_frame(frame: Option<crate::post::shafts::ShaftParams>) {
    if let Some(emu) = super::active() {
        emu.shafts_frame(frame);
    }
}

/// [`super::Emu::taau_dynamic`] on the registered emulator (nothing without one).
pub fn taau_dynamic(rects: Vec<crate::post::taau::Mover>) {
    if let Some(emu) = super::active() {
        emu.taau_dynamic(rects);
    }
}

/// [`super::Emu::taau_camera`] on the registered emulator (nothing without one).
pub fn taau_camera(frame: crate::emu::taau::TaauFrame) {
    if let Some(emu) = super::active() {
        emu.taau_camera(frame);
    }
}

/// [`super::Emu::world_end`] on the registered emulator (nothing without one).
pub fn world_end(upscaler: Upscaler) {
    if let Some(emu) = super::active() {
        emu.world_end(upscaler);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unwanted_targets_are_released_after_the_idle_frames_and_wanted_ones_never() {
        let mut idle = 0;
        // wanted or absent: never released, the count stays at 0
        for _ in 0..1000 {
            assert!(!idle_tick(&mut idle, true, true, false));
            assert!(!idle_tick(&mut idle, false, false, false));
        }
        assert_eq!(idle, 0);
        // unwanted and present: released on the TAAU_IDLE_FRAMES-th frame, then absent
        for i in 1..crate::emu::TAAU_IDLE_FRAMES {
            assert!(!idle_tick(&mut idle, false, true, false), "frame {i}");
        }
        assert!(idle_tick(&mut idle, false, true, false));
        assert_eq!(idle, 0);
        // switching on again in between starts the count over
        for _ in 0..crate::emu::TAAU_IDLE_FRAMES - 1 {
            idle_tick(&mut idle, false, true, false);
        }
        assert!(!idle_tick(&mut idle, true, true, false));
        assert!(!idle_tick(&mut idle, false, true, false));
        assert_eq!(idle, 1);
        // never while the frame being recorded uses them
        let mut idle = crate::emu::TAAU_IDLE_FRAMES - 1;
        assert!(!idle_tick(&mut idle, false, true, true));
        assert!(idle_tick(&mut idle, false, true, false));
    }

    #[test]
    fn the_light_shafts_are_freed_after_the_idle_frames_and_a_failed_build_is_tried_again_only_then() {
        let (mut idle, mut failed) = (0, false);
        // frames with shafts never free them
        for _ in 0..1000 {
            assert!(!shafts_idle_step(&mut idle, &mut failed, true, true));
        }
        // off: freed on the TAAU_IDLE_FRAMES-th frame, once
        failed = true;
        for i in 1..crate::emu::TAAU_IDLE_FRAMES {
            assert!(!shafts_idle_step(&mut idle, &mut failed, false, true), "frame {i}");
            assert!(failed, "the latch holds meanwhile");
        }
        assert!(shafts_idle_step(&mut idle, &mut failed, false, true));
        assert!(!failed, "the latch opens with it");
        // nothing present: nothing to free
        for _ in 0..crate::emu::TAAU_IDLE_FRAMES {
            assert!(!shafts_idle_step(&mut idle, &mut failed, false, false));
        }
    }

    #[test]
    fn a_light_that_does_not_show_with_the_option_on_does_not_free_the_shafts_but_the_option_off_does() {
        let (mut idle, mut failed) = (0, false);
        // option on, light hidden (surfaced from water, sky toggled): held for any number of frames, nothing freed
        for i in 0..crate::emu::TAAU_IDLE_FRAMES * 5 {
            assert!(!shafts_idle_step(&mut idle, &mut failed, shafts_held(false, true, false), true), "frame {i}");
        }
        // option off (the client sends nothing): freed after the idle frames
        let mut freed = 0;
        for _ in 0..crate::emu::TAAU_IDLE_FRAMES {
            freed += u32::from(shafts_idle_step(&mut idle, &mut failed, shafts_held(false, false, false), true));
        }
        assert_eq!(freed, 1);
        // a light that shows but did not draw still counts (a failed build is retried after the idle frames)
        idle = 0;
        failed = true;
        for _ in 0..crate::emu::TAAU_IDLE_FRAMES {
            shafts_idle_step(&mut idle, &mut failed, shafts_held(false, true, true), false);
        }
        assert!(!failed);
    }

    #[test]
    fn the_world_size_is_the_rounded_share_and_never_zero() {
        assert_eq!(world_extent((1920, 1080), 50), (960, 540));
        assert_eq!(world_extent((1920, 1080), 75), (1440, 810));
        assert_eq!(world_extent((3840, 2160), 100), (3840, 2160));
        // odd sizes round to the nearest
        assert_eq!(world_extent((855, 481), 50), (428, 241));
        assert_eq!(world_extent((854, 480), 25), (214, 120));
        assert_eq!(world_extent((1, 1), 25), (1, 1));
        assert_eq!(world_extent((3, 3), 25), (1, 1));
        // out of range is limited
        assert_eq!(world_extent((100, 100), 5), (25, 25));
        assert_eq!(world_extent((100, 100), 400), (100, 100));
    }

    #[test]
    fn the_whole_frame_viewport_is_the_world_target() {
        for (w, h) in [(1920, 1080), (855, 481), (1, 1), (3, 7), (4001, 2999)] {
            for p in (25..=100).step_by(5) {
                let (ew, eh) = world_extent((w, h), p);
                assert_eq!(scale_viewport([0, 0, w as i32, h as i32], p), [0, 0, ew as i32, eh as i32], "{w}x{h} at {p} %");
            }
        }
    }

    #[test]
    fn the_viewport_at_100_per_cent_is_the_game_s() {
        assert_eq!(scale_viewport([0, 0, 854, 480], 100), [0, 0, 854, 480]);
        assert_eq!(scale_viewport([13, 7, 100, 50], 100), [13, 7, 100, 50]);
    }

    #[test]
    fn a_viewport_rounds_its_origin_down_and_its_size_to_the_nearest() {
        assert_eq!(scale_viewport([5, 5, 11, 11], 50), [2, 2, 6, 6]);
        assert_eq!(scale_viewport([-5, 0, 10, 10], 50), [-3, 0, 5, 5]);
        // never empty
        assert_eq!(scale_viewport([0, 0, 1, 1], 25), [0, 0, 1, 1]);
        assert_eq!(scale_viewport([0, 0, 0, 0], 50)[2..], [1, 1]);
    }

    #[test]
    fn a_line_keeps_its_width_on_the_frame() {
        // GL's default width is 1; the emulator never draws thinner
        assert_eq!(line_width(1.0, 100), 1.0);
        assert_eq!(line_width(0.5, 100), 1.0);
        assert_eq!(line_width(2.0, 100), 2.0);
        assert_eq!(line_width(2.0, 50), 1.0);
        assert_eq!(line_width(4.0, 50), 2.0);
        assert_eq!(line_width(1.0, 50), 1.0);
        assert_eq!(line_width(4.0, 75), 3.0);
    }

    #[test]
    fn the_push_block_is_the_sizes_the_mode_and_the_rcas_constant() {
        let (mode, con) = Upscaler::Bilinear.mode();
        let b = push_bytes((960, 540), (1920, 1080), mode, con);
        assert_eq!(f32::from_le_bytes(b[0..4].try_into().unwrap()), 960.0);
        assert_eq!(f32::from_le_bytes(b[4..8].try_into().unwrap()), 540.0);
        assert_eq!(f32::from_le_bytes(b[8..12].try_into().unwrap()), 1920.0);
        assert_eq!(f32::from_le_bytes(b[12..16].try_into().unwrap()), 1080.0);
        assert_eq!(u32::from_le_bytes(b[16..20].try_into().unwrap()), 1);
        assert_eq!(f32::from_le_bytes(b[20..24].try_into().unwrap()), 0.0);
        let (mode, con) = Upscaler::Nearest.mode();
        assert_eq!(u32::from_le_bytes(push_bytes((1, 1), (1, 1), mode, con)[16..20].try_into().unwrap()), 0);
        let (mode, con) = Upscaler::SharpBilinear(50).mode();
        let b = push_bytes((1, 1), (1, 1), mode, con);
        assert_eq!(u32::from_le_bytes(b[16..20].try_into().unwrap()), 2);
        assert_eq!(f32::from_le_bytes(b[20..24].try_into().unwrap()), 0.5);
    }

    /// Sharp Bilinear at 0 % is plain bilinear (the pass has nothing to do); a failed FSR 1 is bilinear too.
    #[test]
    fn the_single_pass_forms_fall_back_to_bilinear() {
        assert_eq!(Upscaler::SharpBilinear(0).mode(), (1, 0.0));
        assert_eq!(Upscaler::Fsr(50).mode(), (1, 0.0));
        assert_eq!(Upscaler::SharpBilinear(100).mode(), (2, 1.0));
    }
}
