//! LK-2: the block textures of the distant terrain as one `R8G8B8A8_UNORM` 2D array image, a layer per tile with its whole mip chain (the client builds the
//! chains: coverage alpha, no fringes), and the two samplers the shader reads it with. A layer cannot bleed into its neighbour (the old atlas sampling could
//! not be filtered at all). The image is made again when the tables change (a resource reload: the device is idle then); a layer is rewritten through a staging
//! buffer in the frame's upload command buffer when an animated tile shows another frame ([`TileArray::record_layers`]).

use std::sync::Arc;

use ash::vk;
use gpu_allocator::vulkan::Allocation;

use crate::device::Device;
use crate::error::{VkCtx, VkError};
use crate::particles::tex::{one_time_submit, HostBuffer};

/// Bytes of a layer's whole chain: `edge` squared and its halvings, four bytes a texel.
pub fn chain_bytes(edge: u32) -> usize {
    let mut n = 0usize;
    let mut e = edge.max(1) as usize;
    loop {
        n += e * e * 4;
        if e == 1 {
            return n;
        }
        e /= 2;
    }
}

/// Mip levels of a layer of this edge (a power of two): `log2(edge) + 1`.
pub fn levels_of(edge: u32) -> u32 {
    edge.max(1).ilog2() + 1
}

/// The anisotropy of the filtered sampler (capped by the device; `MC_LOD_ANISO` overrides it for measurements).
pub const ANISOTROPY: f32 = 4.0;
/// The look's start values (the shader reads them from the frame's look lane): the far levels' per-voxel luminance variation (far-look slice, user 2026-11-18:
/// DH-style, about 5 %; level 0 has none, the grain of the old tier C is gone), the point tier's limit in texels a pixel, the gradient bias of the filtered tier
/// (0.5: one level sharper than the footprint says).
pub const VARIATION: f32 = 0.05;
pub const TIER_A_RATE: f32 = 2.0;
pub const GRAD_BIAS: f32 = 0.5;
/// LK-3: the scale of the layers of leaves a face stands for (`n = 1 + K * depth * voxel * fill`), and the shade of the leaves a filtered face's holes show
/// (1 = none): look lane of the frame (`cam.w`, `camf.w`), `MC_LOD_LEAF_K` / `MC_LOD_LEAF_DARK` override them for tuning.
/// (LK-3 tuning on the bench world, view 32, scenes S / E: K 1 closed the canopy (std L/T 0.74 / 0.71, dE worse); 0.1 and a shade of 0.6 give std 0.87 / 0.80,
/// dE 6.4 / 6.3 against 7.8 / 8.9 without; the sky fraction under 256 blocks equals the truth's, the rest is the haze LK-7 adds.)
pub const LEAF_K: f32 = 0.1;
pub const LEAF_DARK: f32 = 0.6;

pub struct TileArray {
    device: Arc<Device>,
    pub image: vk::Image,
    pub view: vk::ImageView,
    alloc: Option<Allocation>,
    pub edge: u32,
    pub levels: u32,
    pub layers: u32,
}

impl TileArray {
    /// An array of `layers` layers of `edge` squared texels (a power of two) with all their mip levels, filled from `images` (per layer the levels, finest first;
    /// a layer without levels is zero). Left in `SHADER_READ_ONLY_OPTIMAL`.
    pub fn new(device: &Arc<Device>, edge: u32, layers: u32, images: &[Vec<Vec<u8>>]) -> Result<TileArray, VkError> {
        let (edge, layers) = (edge.max(1), layers.max(1));
        let levels = levels_of(edge);
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(vk::Format::R8G8B8A8_UNORM)
            .extent(vk::Extent3D { width: edge, height: edge, depth: 1 })
            .mip_levels(levels)
            .array_layers(layers)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);
        let image = unsafe { device.raw().create_image(&info, None) }.ctx("vkCreateImage")?;
        let mut me = TileArray { device: device.clone(), image, view: vk::ImageView::null(), alloc: None, edge, levels, layers };
        let req = unsafe { device.raw().get_image_memory_requirements(image) };
        let alloc = device.allocate("lod tile array", req, gpu_allocator::MemoryLocation::GpuOnly, false)?;
        let bound = unsafe { device.raw().bind_image_memory(image, alloc.memory(), alloc.offset()) };
        me.alloc = Some(alloc);
        bound.map_err(|e| VkError::Vk("vkBindImageMemory", e))?;
        let view_info = vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(vk::ImageViewType::TYPE_2D_ARRAY)
            .format(vk::Format::R8G8B8A8_UNORM)
            .subresource_range(vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).level_count(levels).layer_count(layers));
        me.view = unsafe { device.raw().create_image_view(&view_info, None) }.ctx("vkCreateImageView")?;
        // the whole content through one staging buffer: layer after layer, each chain finest level first
        let per_layer = chain_bytes(edge);
        let mut bytes = vec![0u8; per_layer * layers as usize];
        let mut regions = Vec::new();
        for (layer, chain) in images.iter().enumerate().take(layers as usize) {
            let mut at = layer * per_layer;
            for (level, data) in chain.iter().enumerate().take(levels as usize) {
                let e = (edge >> level).max(1);
                if data.len() != (e * e * 4) as usize {
                    break;
                }
                bytes[at..at + data.len()].copy_from_slice(data);
                regions.push(region(at as u64, layer as u32, level as u32, e));
                at += data.len();
            }
        }
        let mut staging = HostBuffer::new(device, bytes.len() as u64, vk::BufferUsageFlags::TRANSFER_SRC, gpu_allocator::MemoryLocation::CpuToGpu, "lod tile staging")?;
        staging.write(0, &bytes)?;
        let range = full_range(levels, layers);
        one_time_submit(device, |cmd| unsafe {
            let d = device.raw();
            d.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TOP_OF_PIPE,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[barrier(image, range, vk::ImageLayout::UNDEFINED, vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::AccessFlags::empty(), vk::AccessFlags::TRANSFER_WRITE)],
            );
            d.cmd_copy_buffer_to_image(cmd, staging.buffer, image, vk::ImageLayout::TRANSFER_DST_OPTIMAL, &regions);
            d.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::FRAGMENT_SHADER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[barrier(image, range, vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL, vk::AccessFlags::TRANSFER_WRITE, vk::AccessFlags::SHADER_READ)],
            );
        })?;
        drop(staging);
        Ok(me)
    }

    /// Records the rewrite of whole layers (`(layer, offset of its chain in `staging`)`, the chain laid out as [`TileArray::new`] does) into `cmd`, which must be
    /// outside a rendering scope. Frames in flight that sample the layers finish first (the barrier waits for earlier fragment work).
    pub fn record_layers(&self, cmd: vk::CommandBuffer, staging: vk::Buffer, layers: &[(u32, u64)]) {
        if layers.is_empty() {
            return;
        }
        let range = full_range(self.levels, self.layers);
        let mut regions = Vec::new();
        for &(layer, offset) in layers {
            let mut at = offset;
            for level in 0..self.levels {
                let e = (self.edge >> level).max(1);
                regions.push(region(at, layer, level, e));
                at += (e * e * 4) as u64;
            }
        }
        unsafe {
            let d = self.device.raw();
            d.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::FRAGMENT_SHADER,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[barrier(self.image, range, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL, vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::AccessFlags::SHADER_READ, vk::AccessFlags::TRANSFER_WRITE)],
            );
            d.cmd_copy_buffer_to_image(cmd, staging, self.image, vk::ImageLayout::TRANSFER_DST_OPTIMAL, &regions);
            d.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::FRAGMENT_SHADER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[barrier(self.image, range, vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL, vk::AccessFlags::TRANSFER_WRITE, vk::AccessFlags::SHADER_READ)],
            );
        }
    }
}

impl Drop for TileArray {
    fn drop(&mut self) {
        unsafe {
            if self.view != vk::ImageView::null() {
                self.device.raw().destroy_image_view(self.view, None);
            }
            self.device.raw().destroy_image(self.image, None);
        }
        if let Some(a) = self.alloc.take() {
            self.device.free(a);
        }
    }
}

fn full_range(levels: u32, layers: u32) -> vk::ImageSubresourceRange {
    vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).level_count(levels).layer_count(layers)
}

fn barrier(image: vk::Image, range: vk::ImageSubresourceRange, old: vk::ImageLayout, new: vk::ImageLayout, src: vk::AccessFlags, dst: vk::AccessFlags) -> vk::ImageMemoryBarrier<'static> {
    vk::ImageMemoryBarrier::default()
        .old_layout(old)
        .new_layout(new)
        .src_access_mask(src)
        .dst_access_mask(dst)
        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .image(image)
        .subresource_range(range)
}

fn region(buffer_offset: u64, layer: u32, level: u32, edge: u32) -> vk::BufferImageCopy {
    vk::BufferImageCopy::default()
        .buffer_offset(buffer_offset)
        .image_subresource(vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).mip_level(level).base_array_layer(layer).layer_count(1))
        .image_extent(vk::Extent3D { width: edge, height: edge, depth: 1 })
}

/// The shader's two samplers: nearest (the real chunks' look, level 0 only by the shader's choice) and trilinear with anisotropy; both repeat (a merged quad tiles
/// the texture once per block).
pub fn make_samplers(device: &Arc<Device>) -> Result<(vk::Sampler, vk::Sampler), VkError> {
    let base = vk::SamplerCreateInfo::default()
        .address_mode_u(vk::SamplerAddressMode::REPEAT)
        .address_mode_v(vk::SamplerAddressMode::REPEAT)
        .address_mode_w(vk::SamplerAddressMode::REPEAT)
        .min_lod(0.0)
        .max_lod(vk::LOD_CLAMP_NONE);
    let point = unsafe { device.raw().create_sampler(&base.mag_filter(vk::Filter::NEAREST).min_filter(vk::Filter::NEAREST).mipmap_mode(vk::SamplerMipmapMode::NEAREST), None) }.ctx("vkCreateSampler")?;
    let mut tri = base.mag_filter(vk::Filter::LINEAR).min_filter(vk::Filter::LINEAR).mipmap_mode(vk::SamplerMipmapMode::LINEAR);
    let want = std::env::var("MC_LOD_ANISO").ok().and_then(|v| v.parse().ok()).unwrap_or(ANISOTROPY);
    let aniso = f32::min(want, device.max_anisotropy());
    if aniso > 1.0 {
        tri = tri.anisotropy_enable(true).max_anisotropy(aniso);
    }
    match unsafe { device.raw().create_sampler(&tri, None) }.ctx("vkCreateSampler") {
        Ok(t) => Ok((point, t)),
        Err(e) => {
            unsafe { device.raw().destroy_sampler(point, None) };
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chain_of_16_is_five_levels_and_1365_texels() {
        assert_eq!(levels_of(16), 5);
        assert_eq!(levels_of(64), 7);
        assert_eq!(levels_of(1), 1);
        assert_eq!(chain_bytes(16), (256 + 64 + 16 + 4 + 1) * 4);
        assert_eq!(chain_bytes(1), 4);
    }
}
