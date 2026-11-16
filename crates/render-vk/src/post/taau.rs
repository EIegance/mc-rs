//! The TAAU passes (AA-2): the resolve pass reconstructs the output from the jittered world target and the history, the sharpen pass writes
//! the frame. The maths and the reset rules are in `emu::taau`; the shaders are `taau_resolve.wgsl` and `taau_sharpen.wgsl`.
//!
//! The history is a pair of RGBA16F images of the output's size, shared by the frames in flight (they run in order on one queue and every
//! use is separated by a barrier): frame N writes `history[w]`, reads `history[1 - w]`, then N + 1 swaps the roles. Both are left in
//! `SHADER_READ_ONLY_OPTIMAL` between the passes.

use std::sync::Arc;

use ash::vk;
use gpu_allocator::MemoryLocation;

use crate::device::{Device, Target};
use crate::emu::ring::Buffer;
use crate::emu::taau::{self, History, Reset, TaauFrame};
use crate::error::{VkCtx, VkError};
use crate::frame::DEPTH_FORMAT;
use crate::shaders::{taau_resolve_spirv, taau_sharpen_spirv};

/// The history's format: sixteen bits a channel, so a blend of a tenth does not stall on the rounding of an 8-bit image.
pub const HISTORY_FORMAT: vk::Format = vk::Format::R16G16B16A16_SFLOAT;

/// The blend towards the new colour where the history is trusted (a tenth: about nineteen frames of memory).
pub const BLEND: f32 = 0.1;

/// The Gaussian's exponent of the reconstruction filter, in source pixels: the filter has the same width in *output* pixels at every scale
/// (`KERNEL` over the squared distance in output pixels), so a smaller picture does not blur more: the history collects what the single frame
/// misses.
pub fn kernel_exponent(src: (u32, u32), out: (u32, u32)) -> f32 {
    let ratio = out.0.max(1) as f32 / src.0.max(1) as f32;
    KERNEL * ratio * ratio
}

/// The Gaussian's exponent in output pixels.
pub const KERNEL: f32 = 2.4;

/// The wide Gaussian's exponent in output pixels (bilinear's width at half scale): the colour of a pixel whose history is rejected.
pub const KERNEL_WIDE: f32 = 0.6;

/// The distances (YCoCg, luma 0 to 1) the clip had to move the history by where the rejection starts and where it is complete.
pub const REJECT: (f32, f32) = (0.02, 0.2);

/// The clip box of the history in standard deviations of the neighbourhood: tight enough to cut ghosts, wide enough to keep sub-pixel detail.
pub const GAMMA: f32 = 1.25;

/// The least share of the new colour in a pixel that moves with an entity (its history is resampled by a fraction of a pixel every frame: a
/// low blend would blur it more with every frame; 0.5 to 0.65 gave the lowest error against the native picture, `vk_taau_shots.py`).
pub const MOVER_BLEND: f32 = 0.5;

/// Frame slots the passes keep descriptor sets for.
const MAX_SLOTS: usize = 8;

const RESOLVE_PUSH: u32 = 128;

/// The most mover rectangles the resolve pass takes (`taau_resolve.wgsl` `Dyn`).
pub const MAX_RECTS: usize = 64;

/// Floats of one mover in the uniform block (three `vec4`).
const MOVER_FLOATS: usize = 12;

/// The bytes of the movers' uniform block: the count (a `vec4<u32>`) and the movers.
const RECTS_BYTES: u64 = 16 + 4 * MOVER_FLOATS as u64 * MAX_RECTS as u64;

/// One thing that moves without the camera: `[x0, y0, x1, y1]` its screen rectangle (uv, y down), `[dx, dy, dz, dw]` the clip-space (GL, previous
/// frame's projection) vector its pixels moved by since the frame before, `[zlo, zhi, mode, 0]` the range of the target's depth values its pixels
/// have and the mode: 1 = the vector is known (its pixels reproject by it, the other pixels of the rectangle by the camera), anything else = the
/// history is not used in the rectangle.
pub type Mover = [f32; MOVER_FLOATS];

/// The block the resolve pass reads its movers from: the count, then each mover's twelve floats; the movers past the limit are merged into the
/// last one (a bounding box without a vector: conservative).
pub fn rects_block(rects: &[Mover]) -> Vec<u8> {
    let mut list: Vec<Mover> = rects.iter().copied().filter(|r| r.iter().all(|v| v.is_finite())).collect();
    if list.len() > MAX_RECTS {
        let tail = list.split_off(MAX_RECTS - 1);
        let mut all = tail[0];
        for r in &tail {
            all = [all[0].min(r[0]), all[1].min(r[1]), all[2].max(r[2]), all[3].max(r[3]), 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        }
        all[8..].fill(0.0);
        list.push(all);
    }
    let mut b = vec![0u8; RECTS_BYTES as usize];
    b[..4].copy_from_slice(&(list.len() as u32).to_le_bytes());
    for (i, r) in list.iter().enumerate() {
        for (k, v) in r.iter().enumerate() {
            let at = 16 + (i * MOVER_FLOATS + k) * 4;
            b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
    }
    b
}
const SHARPEN_PUSH: u32 = 16;

/// The resolve pass' push constants (128 bytes; the layout of `taau_resolve.wgsl`).
pub fn resolve_push(reproj: &[f32; 16], src: (u32, u32), out: (u32, u32), jitter: [f32; 2], use_history: bool) -> [u8; RESOLVE_PUSH as usize] {
    let mut v = [0f32; 32];
    v[..16].copy_from_slice(reproj);
    v[16] = src.0 as f32;
    v[17] = src.1 as f32;
    v[18] = out.0 as f32;
    v[19] = out.1 as f32;
    v[20] = jitter[0];
    v[21] = jitter[1];
    // (v[22], v[23]: padding before the vec4)
    v[24] = if use_history { 1.0 } else { 0.0 };
    v[25] = BLEND;
    v[26] = kernel_exponent(src, out);
    v[27] = GAMMA;
    let ratio = out.0.max(1) as f32 / src.0.max(1) as f32;
    v[28] = KERNEL_WIDE * ratio * ratio;
    v[29] = REJECT.0;
    v[30] = REJECT.1;
    v[31] = MOVER_BLEND;
    let mut b = [0u8; RESOLVE_PUSH as usize];
    for (i, x) in v.iter().enumerate() {
        b[i * 4..i * 4 + 4].copy_from_slice(&x.to_le_bytes());
    }
    b
}

/// The sharpen pass' push constants.
pub fn sharpen_push(con: f32) -> [u8; SHARPEN_PUSH as usize] {
    let mut b = [0u8; SHARPEN_PUSH as usize];
    b[..4].copy_from_slice(&con.to_le_bytes());
    b
}

pub struct Taau {
    device: Arc<Device>,
    resolve_shader: vk::ShaderModule,
    sharpen_shader: vk::ShaderModule,
    resolve_set_layout: vk::DescriptorSetLayout,
    sharpen_set_layout: vk::DescriptorSetLayout,
    resolve_layout: vk::PipelineLayout,
    sharpen_layout: vk::PipelineLayout,
    pool: vk::DescriptorPool,
    sampler: vk::Sampler,
    resolve_pipeline: vk::Pipeline,
    /// The sharpen pass' pipeline for the frame's colour format.
    sharpen_pipeline: Option<(vk::Format, vk::Pipeline)>,
    history: [Target; 2],
    size: (u32, u32),
    /// The history images were just made (in `UNDEFINED`).
    fresh: bool,
    /// The image this frame writes (the other one is the previous frame's result).
    write: usize,
    /// Per (slot, history read): the set and the views it names (colour, depth, history).
    resolve_sets: Vec<(vk::DescriptorSet, ([vk::ImageView; 3], u64))>,
    /// Per history image: the set reading it.
    sharpen_sets: Vec<(vk::DescriptorSet, vk::ImageView)>,
    /// One uniform block of mover rectangles per frame slot.
    rect_buffers: Vec<Buffer>,
    pub tracker: History,
    /// Why the last resolve ran without history (None: it used it).
    pub last_reset: Option<Reset>,
}

impl Taau {
    pub fn new(device: &Arc<Device>) -> Result<Taau, VkError> {
        let d = device.raw();
        let mut me = Taau {
            device: device.clone(),
            resolve_shader: vk::ShaderModule::null(),
            sharpen_shader: vk::ShaderModule::null(),
            resolve_set_layout: vk::DescriptorSetLayout::null(),
            sharpen_set_layout: vk::DescriptorSetLayout::null(),
            resolve_layout: vk::PipelineLayout::null(),
            sharpen_layout: vk::PipelineLayout::null(),
            pool: vk::DescriptorPool::null(),
            sampler: vk::Sampler::null(),
            resolve_pipeline: vk::Pipeline::null(),
            sharpen_pipeline: None,
            history: [Target::null(), Target::null()],
            size: (0, 0),
            fresh: false,
            write: 0,
            resolve_sets: Vec::new(),
            sharpen_sets: Vec::new(),
            rect_buffers: Vec::new(),
            tracker: History::default(),
            last_reset: None,
        };
        // (on an error from here `Drop` destroys what exists)
        let rs = taau_resolve_spirv();
        me.resolve_shader = unsafe { d.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&rs), None) }.ctx("vkCreateShaderModule")?;
        let ss = taau_sharpen_spirv();
        me.sharpen_shader = unsafe { d.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&ss), None) }.ctx("vkCreateShaderModule")?;
        let image = |b: u32| vk::DescriptorSetLayoutBinding::default().binding(b).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).descriptor_count(1).stage_flags(vk::ShaderStageFlags::FRAGMENT);
        let resolve_bindings = [
            image(0),
            image(1),
            image(2),
            vk::DescriptorSetLayoutBinding::default().binding(3).descriptor_type(vk::DescriptorType::SAMPLER).descriptor_count(1).stage_flags(vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default().binding(4).descriptor_type(vk::DescriptorType::UNIFORM_BUFFER).descriptor_count(1).stage_flags(vk::ShaderStageFlags::FRAGMENT),
        ];
        me.resolve_set_layout = unsafe { d.create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&resolve_bindings), None) }
            .ctx("vkCreateDescriptorSetLayout")?;
        let sharpen_bindings = [image(0)];
        me.sharpen_set_layout = unsafe { d.create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&sharpen_bindings), None) }
            .ctx("vkCreateDescriptorSetLayout")?;
        let layouts = [me.resolve_set_layout];
        let ranges = [vk::PushConstantRange::default().stage_flags(vk::ShaderStageFlags::FRAGMENT).offset(0).size(RESOLVE_PUSH)];
        me.resolve_layout = unsafe { d.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&layouts).push_constant_ranges(&ranges), None) }
            .ctx("vkCreatePipelineLayout")?;
        let layouts = [me.sharpen_set_layout];
        let ranges = [vk::PushConstantRange::default().stage_flags(vk::ShaderStageFlags::FRAGMENT).offset(0).size(SHARPEN_PUSH)];
        me.sharpen_layout = unsafe { d.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&layouts).push_constant_ranges(&ranges), None) }
            .ctx("vkCreatePipelineLayout")?;
        let sets = (MAX_SLOTS * 2 + 2) as u32;
        let sizes = [
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::SAMPLED_IMAGE).descriptor_count(MAX_SLOTS as u32 * 2 * 3 + 2),
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::SAMPLER).descriptor_count(MAX_SLOTS as u32 * 2),
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::UNIFORM_BUFFER).descriptor_count(MAX_SLOTS as u32 * 2),
        ];
        me.pool = unsafe { d.create_descriptor_pool(&vk::DescriptorPoolCreateInfo::default().max_sets(sets).pool_sizes(&sizes), None) }.ctx("vkCreateDescriptorPool")?;
        let mut all = vec![me.resolve_set_layout; MAX_SLOTS * 2];
        all.extend([me.sharpen_set_layout; 2]);
        let allocated = unsafe { d.allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(me.pool).set_layouts(&all)) }
            .ctx("vkAllocateDescriptorSets")?;
        me.resolve_sets = allocated[..MAX_SLOTS * 2].iter().map(|s| (*s, ([vk::ImageView::null(); 3], 0))).collect();
        me.sharpen_sets = allocated[MAX_SLOTS * 2..].iter().map(|s| (*s, vk::ImageView::null())).collect();
        // bilinear: the Catmull-Rom filter is built from linear taps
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
        let samp = [vk::DescriptorImageInfo::default().sampler(me.sampler)];
        for (set, _) in &me.resolve_sets {
            let w = vk::WriteDescriptorSet::default().dst_set(*set).dst_binding(3).descriptor_type(vk::DescriptorType::SAMPLER).image_info(&samp);
            unsafe { d.update_descriptor_sets(&[w], &[]) };
        }
        for i in 0..MAX_SLOTS {
            let b = Buffer::new(device, "TAAU mover rectangles", RECTS_BYTES, vk::BufferUsageFlags::UNIFORM_BUFFER, MemoryLocation::CpuToGpu)?;
            let empty = rects_block(&[]);
            // SAFETY: the buffer is host visible and mapped, RECTS_BYTES long
            unsafe { std::ptr::copy_nonoverlapping(empty.as_ptr(), b.mapped(), empty.len()) };
            let info = [vk::DescriptorBufferInfo::default().buffer(b.buffer).offset(0).range(RECTS_BYTES)];
            for set in &me.resolve_sets[i * 2..i * 2 + 2] {
                let w = vk::WriteDescriptorSet::default().dst_set(set.0).dst_binding(4).descriptor_type(vk::DescriptorType::UNIFORM_BUFFER).buffer_info(&info);
                unsafe { d.update_descriptor_sets(&[w], &[]) };
            }
            me.rect_buffers.push(b);
        }
        me.resolve_pipeline = me.make_pipeline(me.resolve_shader, me.resolve_layout, HISTORY_FORMAT, false)?;
        Ok(me)
    }

    fn make_pipeline(&self, shader: vk::ShaderModule, layout: vk::PipelineLayout, color_format: vk::Format, with_depth: bool) -> Result<vk::Pipeline, VkError> {
        let stages = [
            vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::VERTEX).module(shader).name(c"vs_main"),
            vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::FRAGMENT).module(shader).name(c"fs_main"),
        ];
        let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
        let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default().topology(vk::PrimitiveTopology::TRIANGLE_LIST);
        let viewport = vk::PipelineViewportStateCreateInfo::default().viewport_count(1).scissor_count(1);
        let raster = vk::PipelineRasterizationStateCreateInfo::default().polygon_mode(vk::PolygonMode::FILL).cull_mode(vk::CullModeFlags::NONE).line_width(1.0);
        let multisample = vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(vk::SampleCountFlags::TYPE_1);
        // (the sharpen pass draws in the frame's scope, which has a depth attachment; neither pass tests or writes it)
        let depth_state = vk::PipelineDepthStencilStateCreateInfo::default();
        let attachment = [vk::PipelineColorBlendAttachmentState::default().blend_enable(false).color_write_mask(vk::ColorComponentFlags::RGBA)];
        let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&attachment);
        let states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
        let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&states);
        let formats = [color_format];
        let mut rendering = vk::PipelineRenderingCreateInfo::default().color_attachment_formats(&formats);
        if with_depth {
            rendering = rendering.depth_attachment_format(DEPTH_FORMAT);
        }
        let info = [vk::GraphicsPipelineCreateInfo::default()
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
        let p = unsafe { self.device.raw().create_graphics_pipelines(self.device.pipeline_cache(), &info, None) }.map_err(|(_, e)| VkError::Vk("vkCreateGraphicsPipelines", e))?[0];
        Ok(p)
    }

    /// Makes the history images `size` big (waiting for the device when they existed): they start in `UNDEFINED` and the tracker forgets.
    fn ensure_history(&mut self, size: (u32, u32)) -> Result<(), VkError> {
        if self.size == size && self.history[0].image != vk::Image::null() {
            return Ok(());
        }
        let d = self.device.raw().clone();
        // SAFETY: the device is alive; the call only waits
        unsafe {
            let _ = d.device_wait_idle();
        }
        for h in &mut self.history {
            self.device.destroy_target(h);
        }
        self.size = (0, 0);
        for s in &mut self.resolve_sets {
            s.1 = ([vk::ImageView::null(); 3], 0);
        }
        for s in &mut self.sharpen_sets {
            s.1 = vk::ImageView::null();
        }
        let extent = vk::Extent2D { width: size.0, height: size.1 };
        for i in 0..2 {
            self.history[i] = self.device.create_target(
                extent,
                HISTORY_FORMAT,
                vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
                vk::ImageAspectFlags::COLOR,
                "TAAU history",
            )?;
        }
        self.size = size;
        self.fresh = true;
        self.write = 0;
        self.tracker.clear();
        Ok(())
    }

    /// The bytes the history holds now.
    pub fn bytes(&self) -> u64 {
        u64::from(self.size.0) * u64::from(self.size.1) * 8 * 2
    }

    /// Records the resolve pass on `cmd` (outside any rendering scope): `color_view` (the world target, `SHADER_READ_ONLY_OPTIMAL`) and
    /// `depth_view` (`DEPTH_STENCIL_READ_ONLY_OPTIMAL`) are `src` pixels big; the result goes to the history, `out` pixels big. Leaves it in
    /// `SHADER_READ_ONLY_OPTIMAL`. Call [`Taau::sharpen`] next.
    #[allow(clippy::too_many_arguments)]
    pub fn resolve(
        &mut self,
        cmd: vk::CommandBuffer,
        slot: usize,
        serial: u64,
        frame: &TaauFrame,
        color_view: vk::ImageView,
        depth_view: vk::ImageView,
        src: (u32, u32),
        out: vk::Extent2D,
        movers: &[Mover],
    ) -> Result<(), VkError> {
        let out_size = (out.width, out.height);
        self.ensure_history(out_size)?;
        let dev = self.device.clone();
        let d = dev.raw();
        let subresource = vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).level_count(1).layer_count(1);
        let barrier = |image: vk::Image, from: vk::ImageLayout, to: vk::ImageLayout, sa: vk::AccessFlags, da: vk::AccessFlags| {
            vk::ImageMemoryBarrier::default()
                .src_access_mask(sa)
                .dst_access_mask(da)
                .old_layout(from)
                .new_layout(to)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(image)
                .subresource_range(subresource)
        };
        if self.fresh {
            // both images are read as "the previous frame" before they are written: give them a layout
            let b: Vec<_> = self
                .history
                .iter()
                .map(|h| barrier(h.image, vk::ImageLayout::UNDEFINED, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL, vk::AccessFlags::empty(), vk::AccessFlags::SHADER_READ))
                .collect();
            unsafe { d.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::TOP_OF_PIPE, vk::PipelineStageFlags::FRAGMENT_SHADER, vk::DependencyFlags::empty(), &[], &[], &b) };
            self.fresh = false;
        }
        // the history of the frame before, when it may be used
        let usable = self.tracker.advance(&frame.camera, serial, out_size, frame.cut);
        let reproj = match usable {
            Ok(prev) => taau::reproject(&frame.camera, &prev),
            Err(_) => None,
        };
        self.last_reset = usable.err().or(if reproj.is_none() { Some(Reset::Cut) } else { None });
        let (w, r) = (self.write, 1 - self.write);
        // the write image: the passes of the frames before only read it
        let to_attachment = barrier(
            self.history[w].image,
            vk::ImageLayout::UNDEFINED,
            vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
            vk::AccessFlags::SHADER_READ,
            vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
        );
        unsafe {
            d.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::FRAGMENT_SHADER,
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_attachment],
            )
        };
        // the mover rectangles of this frame (the slot's own buffer: its earlier frame is done)
        if let Some(buf) = self.rect_buffers.get(slot % MAX_SLOTS) {
            let block = rects_block(movers);
            // SAFETY: the buffer is host visible and mapped, RECTS_BYTES long (the block is exactly that)
            unsafe { std::ptr::copy_nonoverlapping(block.as_ptr(), buf.mapped(), block.len()) };
        }
        let views = [color_view, depth_view, self.history[r].view];
        let Some((set, bound)) = self.resolve_sets.get_mut((slot % MAX_SLOTS) * 2 + r) else { return Err(VkError::Missing("a TAAU descriptor set")) };
        // (keyed on the world-target generation too: a driver may hand the handle of a destroyed view to its successor)
        let key = (views, super::world_generation());
        if *bound != key {
            let color = [vk::DescriptorImageInfo::default().image_view(views[0]).image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
            let depth = [vk::DescriptorImageInfo::default().image_view(views[1]).image_layout(vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL)];
            let hist = [vk::DescriptorImageInfo::default().image_view(views[2]).image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
            let writes = [
                vk::WriteDescriptorSet::default().dst_set(*set).dst_binding(0).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).image_info(&color),
                vk::WriteDescriptorSet::default().dst_set(*set).dst_binding(1).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).image_info(&depth),
                vk::WriteDescriptorSet::default().dst_set(*set).dst_binding(2).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).image_info(&hist),
            ];
            unsafe { d.update_descriptor_sets(&writes, &[]) };
            *bound = key;
        }
        let set = *set;
        let identity = taau::IDENTITY.map(|v| v as f32);
        let push = resolve_push(&reproj.unwrap_or(identity), src, out_size, frame.jitter, reproj.is_some());
        let att = [vk::RenderingAttachmentInfo::default()
            .image_view(self.history[w].view)
            .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            // (every pixel is written)
            .load_op(vk::AttachmentLoadOp::DONT_CARE)
            .store_op(vk::AttachmentStoreOp::STORE)];
        let info = vk::RenderingInfo::default().render_area(vk::Rect2D { offset: vk::Offset2D { x: 0, y: 0 }, extent: out }).layer_count(1).color_attachments(&att);
        let viewport = vk::Viewport { x: 0.0, y: 0.0, width: out.width as f32, height: out.height as f32, min_depth: 0.0, max_depth: 1.0 };
        // SAFETY: `cmd` is recording outside a rendering scope; every object is alive until the frame is done
        unsafe {
            dev.cmd_begin_rendering(cmd, &info);
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, self.resolve_pipeline);
            d.cmd_set_viewport(cmd, 0, &[viewport]);
            d.cmd_set_scissor(cmd, 0, &[vk::Rect2D { offset: vk::Offset2D { x: 0, y: 0 }, extent: out }]);
            d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, self.resolve_layout, 0, &[set], &[]);
            d.cmd_push_constants(cmd, self.resolve_layout, vk::ShaderStageFlags::FRAGMENT, 0, &push);
            d.cmd_draw(cmd, 3, 1, 0, 0);
            dev.cmd_end_rendering(cmd);
        }
        let to_read = barrier(
            self.history[w].image,
            vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
            vk::AccessFlags::SHADER_READ,
        );
        unsafe {
            d.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                vk::PipelineStageFlags::FRAGMENT_SHADER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_read],
            )
        };
        Ok(())
    }

    /// Draws the sharpened result of [`Taau::resolve`] over the whole frame inside the open rendering scope of `cmd` (the frame's colour image
    /// and depth attachment), with RCAS' `con` (0: a copy), and swaps the history images. The caller binds its own state again afterwards.
    pub fn sharpen(&mut self, cmd: vk::CommandBuffer, color_format: vk::Format, extent: vk::Extent2D, con: f32) -> Result<(), VkError> {
        let pipeline = match self.sharpen_pipeline {
            Some((f, p)) if f == color_format => p,
            _ => {
                if let Some((_, old)) = self.sharpen_pipeline.take() {
                    // (the command buffer being recorded may use it already: it goes when the frames in flight are done, not at once)
                    self.device.retire(move |d| unsafe { d.raw().destroy_pipeline(old, None) });
                }
                let p = self.make_pipeline(self.sharpen_shader, self.sharpen_layout, color_format, true)?;
                self.sharpen_pipeline = Some((color_format, p));
                p
            }
        };
        let d = self.device.raw();
        let w = self.write;
        let view = self.history[w].view;
        let Some((set, bound)) = self.sharpen_sets.get_mut(w) else { return Err(VkError::Missing("a TAAU sharpen descriptor set")) };
        if *bound != view {
            let image = [vk::DescriptorImageInfo::default().image_view(view).image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
            let write = vk::WriteDescriptorSet::default().dst_set(*set).dst_binding(0).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).image_info(&image);
            unsafe { d.update_descriptor_sets(&[write], &[]) };
            *bound = view;
        }
        let set = *set;
        // SAFETY: a scope is open on `cmd`; the pipeline, layout and set are alive and made for this colour format
        unsafe {
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, pipeline);
            d.cmd_set_viewport(cmd, 0, &[vk::Viewport { x: 0.0, y: 0.0, width: extent.width as f32, height: extent.height as f32, min_depth: 0.0, max_depth: 1.0 }]);
            d.cmd_set_scissor(cmd, 0, &[vk::Rect2D { offset: vk::Offset2D { x: 0, y: 0 }, extent }]);
            d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, self.sharpen_layout, 0, &[set], &[]);
            d.cmd_push_constants(cmd, self.sharpen_layout, vk::ShaderStageFlags::FRAGMENT, 0, &sharpen_push(con));
            d.cmd_draw(cmd, 3, 1, 0, 0);
        }
        self.write = 1 - self.write;
        Ok(())
    }

    /// The next frame has no use for the history (the pass failed halfway): start over.
    pub fn forget(&mut self) {
        self.tracker.clear();
    }

    /// Releases every Vulkan object (the device is idle or the frames that used them are done).
    pub fn destroy(&mut self) {
        let d = self.device.raw().clone();
        // SAFETY: nothing recorded or in flight uses these objects any more (the caller waited for the device)
        unsafe {
            let _ = d.device_wait_idle();
            for h in &mut self.history {
                self.device.destroy_target(h);
            }
            for b in &mut self.rect_buffers {
                b.destroy(&self.device);
            }
            self.rect_buffers.clear();
            if let Some((_, p)) = self.sharpen_pipeline.take() {
                d.destroy_pipeline(p, None);
            }
            if self.resolve_pipeline != vk::Pipeline::null() {
                d.destroy_pipeline(self.resolve_pipeline, None);
                self.resolve_pipeline = vk::Pipeline::null();
            }
            if self.sampler != vk::Sampler::null() {
                d.destroy_sampler(self.sampler, None);
                self.sampler = vk::Sampler::null();
            }
            if self.pool != vk::DescriptorPool::null() {
                d.destroy_descriptor_pool(self.pool, None);
                self.pool = vk::DescriptorPool::null();
            }
            for l in [&mut self.resolve_layout, &mut self.sharpen_layout] {
                if *l != vk::PipelineLayout::null() {
                    d.destroy_pipeline_layout(*l, None);
                    *l = vk::PipelineLayout::null();
                }
            }
            for l in [&mut self.resolve_set_layout, &mut self.sharpen_set_layout] {
                if *l != vk::DescriptorSetLayout::null() {
                    d.destroy_descriptor_set_layout(*l, None);
                    *l = vk::DescriptorSetLayout::null();
                }
            }
            for s in [&mut self.resolve_shader, &mut self.sharpen_shader] {
                if *s != vk::ShaderModule::null() {
                    d.destroy_shader_module(*s, None);
                    *s = vk::ShaderModule::null();
                }
            }
        }
    }
}

impl Drop for Taau {
    fn drop(&mut self) {
        self.destroy();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(b: &[u8], i: usize) -> f32 {
        f32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap())
    }

    #[test]
    fn the_resolve_push_block_is_the_layout_the_shader_reads() {
        let m: [f32; 16] = std::array::from_fn(|i| i as f32 + 0.5);
        let b = resolve_push(&m, (960, 540), (1920, 1080), [0.25, -0.125], true);
        assert_eq!(b.len(), 128);
        assert_eq!([f(&b, 28), f(&b, 29), f(&b, 30), f(&b, 31)], [KERNEL_WIDE * 4.0, REJECT.0, REJECT.1, MOVER_BLEND]);
        for (i, v) in m.iter().enumerate() {
            assert_eq!(f(&b, i), *v);
        }
        assert_eq!([f(&b, 16), f(&b, 17), f(&b, 18), f(&b, 19)], [960.0, 540.0, 1920.0, 1080.0]);
        assert_eq!([f(&b, 20), f(&b, 21)], [0.25, -0.125]);
        // the vec4 starts at 96: x use-history, y blend, z kernel exponent, w gamma
        assert_eq!([f(&b, 24), f(&b, 25), f(&b, 26), f(&b, 27)], [1.0, BLEND, KERNEL * 4.0, GAMMA]);
        assert_eq!(f(&resolve_push(&m, (1, 1), (2, 2), [0.0; 2], false), 24), 0.0);
        // the filter is as wide in output pixels at every scale
        assert_eq!(f(&resolve_push(&m, (800, 600), (800, 600), [0.0; 2], true), 26), KERNEL);
        assert_eq!(kernel_exponent((960, 540), (1920, 1080)), KERNEL * 4.0);
    }

    #[test]
    fn the_rectangles_block_is_the_count_and_the_floats_and_merges_the_overflow() {
        let rect = |x0: f32, y0: f32, x1: f32, y1: f32| -> Mover { [x0, y0, x1, y1, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0] };
        let b = rects_block(&[rect(0.1, 0.2, 0.3, 0.4), rect(0.5, 0.5, 0.6, 0.7)]);
        assert_eq!(b.len(), 16 + 48 * MAX_RECTS);
        assert_eq!(u32::from_le_bytes(b[..4].try_into().unwrap()), 2);
        assert_eq!([f(&b, 4), f(&b, 5), f(&b, 6), f(&b, 7)], [0.1, 0.2, 0.3, 0.4]);
        assert_eq!([f(&b, 4 + 12), f(&b, 4 + 15)], [0.5, 0.7]);
        // the vector and the depth range of a mover with a known motion are in the block
        let mut known = rect(0.0, 0.0, 1.0, 1.0);
        known[4..12].copy_from_slice(&[0.25, -0.5, 0.0, 0.125, 0.01, 0.02, 1.0, 0.0]);
        let b = rects_block(&[known]);
        assert_eq!([f(&b, 8), f(&b, 9), f(&b, 11), f(&b, 12), f(&b, 13), f(&b, 14)], [0.25, -0.5, 0.125, 0.01, 0.02, 1.0]);
        assert_eq!(u32::from_le_bytes(rects_block(&[])[..4].try_into().unwrap()), 0);
        // past the limit the rest become one bounding box
        let many: Vec<Mover> = (0..100).map(|i| { let mut m = rect(i as f32 * 0.01, 0.0, i as f32 * 0.01 + 0.005, 1.0); m[10] = 1.0; m }).collect();
        let b = rects_block(&many);
        assert_eq!(u32::from_le_bytes(b[..4].try_into().unwrap()) as usize, MAX_RECTS);
        let last = 4 + (MAX_RECTS - 1) * 12;
        assert!(f(&b, last) <= 0.63 && (f(&b, last + 2) - 0.995).abs() < 1e-4, "the last box covers the tail: {} .. {}", f(&b, last), f(&b, last + 2));
        assert_eq!(f(&b, last + 10), 0.0, "the merged box has no vector");
        // a broken rectangle is left out
        let mut broken = rect(0.0, 0.0, 1.0, 1.0);
        broken[0] = f32::NAN;
        assert_eq!(u32::from_le_bytes(rects_block(&[broken, [0.0; 12]])[..4].try_into().unwrap()), 1);
    }

    #[test]
    fn the_sharpen_push_block_is_the_con() {
        assert_eq!(f(&sharpen_push(0.5), 0), 0.5);
        assert_eq!(sharpen_push(0.5).len(), 16);
    }
}
