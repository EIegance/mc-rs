//! The far field (ST-VK): the clipmap heightfield drawn beyond the near terrain. The CPU, which stays exact, fills one layer of a height array and a colour
//! array per level ([`super::FarUpload`]); `studio_far.wgsl` makes the grid mesh from the vertex index and shades it from the height gradient.

use std::sync::Arc;

use ash::vk;

use super::pipes::Pipes;
use super::proj::{self, ClipLevel, CLIP_LEVELS, CLIP_SIZE};
use super::util::{self, HostBuffer, Image};
use super::{FarParams, FarUpload, SceneParams};
use crate::device::Device;
use crate::error::VkError;

/// The data of one level as the GPU has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Held {
    spacing: u32,
    origin: [i32; 2],
}

pub struct FarField {
    device: Arc<Device>,
    pipes: Arc<Pipes>,
    heights: Image,
    colors: Image,
    ubo: Vec<HostBuffer>,
    pool: vk::DescriptorPool,
    sets: Vec<vk::DescriptorSet>,
    held: [Option<Held>; CLIP_LEVELS],
    /// The images hold uploaded data (else the first transition starts from `UNDEFINED`).
    inited: bool,
}

/// The bytes of the uniform block the shader reads: four levels `(origin x, z, spacing, size | hole x0, z0, x1, z1)` and the haze.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FarU {
    levels: [[f32; 8]; CLIP_LEVELS],
    fog: [f32; 4],
}

impl FarField {
    pub fn new(device: &Arc<Device>, pipes: &Arc<Pipes>, fif: usize) -> Result<FarField, VkError> {
        let extent = vk::Extent2D { width: CLIP_SIZE, height: CLIP_SIZE };
        let usage = vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST;
        let heights = Image::new(device, extent, vk::Format::R32_SFLOAT, usage, vk::ImageAspectFlags::COLOR, CLIP_LEVELS as u32, 1, "far heights")?;
        let colors = Image::new(device, extent, vk::Format::R8G8B8A8_UNORM, usage, vk::ImageAspectFlags::COLOR, CLIP_LEVELS as u32, 1, "far colors")?;
        let mut ubo = Vec::new();
        for _ in 0..fif {
            ubo.push(HostBuffer::new(device, std::mem::size_of::<FarU>() as u64, vk::BufferUsageFlags::UNIFORM_BUFFER, gpu_allocator::MemoryLocation::CpuToGpu, "far uniforms")?);
        }
        let pool = util::pool(device, fif as u32, &[(vk::DescriptorType::SAMPLED_IMAGE, 2 * fif as u32), (vk::DescriptorType::UNIFORM_BUFFER, fif as u32)], false)?;
        let mut sets = Vec::new();
        for u in &ubo {
            let set = util::alloc_set(device, pool, pipes.far_set1_layout)?;
            util::write_image(device, set, 0, vk::DescriptorType::SAMPLED_IMAGE, heights.view, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL, vk::Sampler::null());
            util::write_image(device, set, 1, vk::DescriptorType::SAMPLED_IMAGE, colors.view, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL, vk::Sampler::null());
            util::write_buffer(device, set, 2, vk::DescriptorType::UNIFORM_BUFFER, u.buffer, u.size);
            sets.push(set);
        }
        Ok(FarField { device: device.clone(), pipes: pipes.clone(), heights, colors, ubo, pool, sets, held: [None; CLIP_LEVELS], inited: false })
    }

    /// Forgets every level (nothing is drawn until new ones arrive).
    pub fn clear(&mut self) {
        self.held = [None; CLIP_LEVELS];
    }

    /// Whether any level has data.
    pub fn any(&self) -> bool {
        self.held.iter().any(|h| h.is_some())
    }

    /// The staging bytes `ups` need.
    pub fn staging_bytes(ups: &[FarUpload]) -> u64 {
        ups.iter().filter(|u| Self::valid(u)).count() as u64 * (CLIP_SIZE * CLIP_SIZE * 8) as u64
    }

    fn valid(u: &FarUpload) -> bool {
        (u.level as usize) < CLIP_LEVELS && u.size == CLIP_SIZE && u.heights.len() == (CLIP_SIZE * CLIP_SIZE) as usize && u.colors.len() == u.heights.len() && u.spacing > 0
    }

    /// Records the uploads of the levels into `cmd` (outside a rendering scope), staging at `*cursor`.
    pub fn apply(&mut self, cmd: vk::CommandBuffer, staging: &mut HostBuffer, cursor: &mut u64, ups: &[FarUpload]) -> Result<(), VkError> {
        let ups: Vec<&FarUpload> = ups.iter().filter(|u| Self::valid(u)).collect();
        if ups.is_empty() {
            return Ok(());
        }
        let d = self.device.raw();
        let old = if self.inited { vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL } else { vk::ImageLayout::UNDEFINED };
        for img in [&self.heights, &self.colors] {
            util::transition(
                &self.device,
                cmd,
                img,
                old,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                vk::PipelineStageFlags::VERTEX_SHADER | vk::PipelineStageFlags::FRAGMENT_SHADER,
                vk::AccessFlags::SHADER_READ,
                vk::PipelineStageFlags::TRANSFER,
                vk::AccessFlags::TRANSFER_WRITE,
            );
        }
        for u in ups {
            let h: Vec<u8> = u.heights.iter().flat_map(|v| v.to_le_bytes()).collect();
            let c: Vec<u8> = u.colors.iter().flat_map(|v| v.to_le_bytes()).collect();
            for (bytes, image) in [(&h, &self.heights), (&c, &self.colors)] {
                staging.write(*cursor, bytes)?;
                let region = [vk::BufferImageCopy::default()
                    .buffer_offset(*cursor)
                    .image_subresource(vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).mip_level(0).base_array_layer(u.level).layer_count(1))
                    .image_extent(vk::Extent3D { width: CLIP_SIZE, height: CLIP_SIZE, depth: 1 })];
                // SAFETY: `cmd` is recording outside a rendering scope; the image is in TRANSFER_DST_OPTIMAL
                unsafe { d.cmd_copy_buffer_to_image(cmd, staging.buffer, image.image, vk::ImageLayout::TRANSFER_DST_OPTIMAL, &region) };
                *cursor += bytes.len() as u64;
            }
            self.held[u.level as usize] = Some(Held { spacing: u.spacing, origin: u.origin });
        }
        for img in [&self.heights, &self.colors] {
            util::transition(
                &self.device,
                cmd,
                img,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::PipelineStageFlags::TRANSFER,
                vk::AccessFlags::TRANSFER_WRITE,
                vk::PipelineStageFlags::VERTEX_SHADER | vk::PipelineStageFlags::FRAGMENT_SHADER,
                vk::AccessFlags::SHADER_READ,
            );
        }
        self.inited = true;
        Ok(())
    }

    /// The levels as the shader draws them, finest first: `(level, clip level)` of the present ones.
    pub fn present(&self) -> Vec<ClipLevel> {
        self.held
            .iter()
            .enumerate()
            .filter_map(|(i, h)| h.map(|h| ClipLevel { level: i as u32, spacing: h.spacing, size: CLIP_SIZE, origin: h.origin }))
            .collect()
    }

    /// Draws the levels (inside the scene's rendering scope, after the near terrain). `set0` is the frame's globals set.
    pub fn record(&mut self, cmd: vk::CommandBuffer, set0: vk::DescriptorSet, slot: usize, params: &SceneParams, far: &FarParams) -> Result<(), VkError> {
        let present = self.present();
        if present.is_empty() {
            return Ok(());
        }
        let holes = proj::holes(&present, Some(far.near), 2);
        let mut u = FarU::default();
        for (p, hole) in present.iter().zip(&holes) {
            let (ax, az) = (params.anchor.0 as f32, params.anchor.1 as f32);
            u.levels[p.level as usize] = [p.origin[0] as f32 - ax, p.origin[1] as f32 - az, p.spacing as f32, p.size as f32, hole[0] as f32 - ax, hole[1] as f32 - az, hole[2] as f32 - ax, hole[3] as f32 - az];
        }
        u.fog = [far.fog.0, far.fog.1, params.atmos_fog.map_or(if params.dark { 0.55 } else { 0.85 }, |a| a.strength.clamp(0.0, 1.0)), 0.0];
        let buf = self.ubo.get_mut(slot).ok_or(VkError::Missing("a far-field uniform buffer for the frame slot"))?;
        // (the slot's buffer is not read by a pending frame: the renderer waited for the slot's fence)
        // SAFETY: `FarU` is plain f32 data without padding
        let bytes = unsafe { std::slice::from_raw_parts(&u as *const FarU as *const u8, std::mem::size_of::<FarU>()) };
        buf.write(0, bytes)?;
        let d = self.device.raw();
        let quads = (CLIP_SIZE - 1) * (CLIP_SIZE - 1);
        // SAFETY: `cmd` is recording inside a rendering scope matching the far pipeline
        unsafe {
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, self.pipes.far);
            d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, self.pipes.far_layout, 0, &[set0, self.sets[slot]], &[]);
            for p in &present {
                d.cmd_push_constants(cmd, self.pipes.far_layout, vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT, 0, &p.level.to_le_bytes());
                d.cmd_draw(cmd, quads * 6, 1, 0, 0);
            }
        }
        Ok(())
    }
}

impl Drop for FarField {
    fn drop(&mut self) {
        // SAFETY: the host waits for the device before it drops a scene
        unsafe { self.device.raw().destroy_descriptor_pool(self.pool, None) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_uniform_block_matches_the_shader() {
        // four levels of eight floats and the haze: 4 * 32 + 16 bytes, the std140 size of `FarU` in studio_far.wgsl
        assert_eq!(std::mem::size_of::<FarU>(), 144);
    }

    #[test]
    fn only_complete_uploads_are_staged() {
        let good = FarUpload { level: 1, spacing: 16, size: CLIP_SIZE, origin: [0, 0], heights: vec![0.0; (CLIP_SIZE * CLIP_SIZE) as usize], colors: vec![0; (CLIP_SIZE * CLIP_SIZE) as usize] };
        let short = FarUpload { heights: vec![0.0; 10], ..good.clone() };
        let wrong_level = FarUpload { level: 9, ..good.clone() };
        let wrong_size = FarUpload { size: 64, ..good.clone() };
        assert!(FarField::valid(&good));
        assert!(!FarField::valid(&short) && !FarField::valid(&wrong_level) && !FarField::valid(&wrong_size));
        assert_eq!(FarField::staging_bytes(&[good, short, wrong_level, wrong_size]), (CLIP_SIZE * CLIP_SIZE * 8) as u64);
    }
}
