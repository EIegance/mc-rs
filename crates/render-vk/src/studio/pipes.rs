//! The immutable GPU state of the studio host (ST-VK): shader modules, descriptor-set and pipeline layouts, pipelines and samplers, made once.

use std::sync::Arc;

use ash::vk;

use super::util::{self, PipeBuilder};
use crate::device::Device;
use crate::error::{VkCtx, VkError};
use crate::shaders;

/// The format of the views' scene and final images.
pub const VIEW_FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;
pub const DEPTH_FORMAT: vk::Format = vk::Format::D32_SFLOAT;


pub struct Pipes {
    pub device: Arc<Device>,
    // -- the terrain scene
    pub scene_module: vk::ShaderModule,
    /// Set 0 of the scene, the far field and the x-ray: the frame's globals, the atlas and its sampler.
    pub set0_layout: vk::DescriptorSetLayout,
    /// Set 1 of the terrain: vertices, chunk records, draw commands, draw counter.
    pub scene_set1_layout: vk::DescriptorSetLayout,
    pub scene_layout: vk::PipelineLayout,
    pub cull: vk::Pipeline,
    pub sky: vk::Pipeline,
    pub opaque: vk::Pipeline,
    pub trans: vk::Pipeline,
    pub ghost_pre: vk::Pipeline,
    pub ghost_col: vk::Pipeline,
    // -- the far field
    pub far_module: vk::ShaderModule,
    pub far_set1_layout: vk::DescriptorSetLayout,
    pub far_layout: vk::PipelineLayout,
    pub far: vk::Pipeline,
    // -- the x-ray
    pub xray_module: vk::ShaderModule,
    pub xray_set1_layout: vk::DescriptorSetLayout,
    pub xray_layout: vk::PipelineLayout,
    pub xray: vk::Pipeline,
    // -- the finishing pass
    pub post_module: vk::ShaderModule,
    pub post_set_layout: vk::DescriptorSetLayout,
    pub post_layout: vk::PipelineLayout,
    pub post: vk::Pipeline,
    pub linear_sampler: vk::Sampler,
    // -- samplers of the atlas: with and without mips
    pub atlas_mips: vk::Sampler,
    pub atlas_nearest: vk::Sampler,
}

fn layout(device: &Device, sets: &[vk::DescriptorSetLayout], push: Option<(vk::ShaderStageFlags, u32)>) -> Result<vk::PipelineLayout, VkError> {
    let ranges: Vec<vk::PushConstantRange> = push.into_iter().map(|(s, n)| vk::PushConstantRange::default().stage_flags(s).offset(0).size(n)).collect();
    unsafe { device.raw().create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(sets).push_constant_ranges(&ranges), None) }.ctx("vkCreatePipelineLayout")
}

impl Pipes {
    pub fn new(device: &Arc<Device>) -> Result<Pipes, VkError> {
        use vk::DescriptorType as D;
        use vk::ShaderStageFlags as S;
        let d = &**device;
        let vf = S::VERTEX | S::FRAGMENT;
        let vfc = vf | S::COMPUTE;
        let scene_module = util::shader_module(d, &shaders::studio_scene_spirv())?;
        let far_module = util::shader_module(d, &shaders::studio_far_spirv())?;
        let xray_module = util::shader_module(d, &shaders::studio_xray_spirv())?;
        let post_module = util::shader_module(d, &shaders::studio_post_spirv())?;
        let set0_layout = util::set_layout(d, &[(D::UNIFORM_BUFFER, vfc), (D::SAMPLED_IMAGE, S::FRAGMENT), (D::SAMPLER, S::FRAGMENT)])?;
        let scene_set1_layout = util::set_layout(d, &[(D::STORAGE_BUFFER, S::VERTEX), (D::STORAGE_BUFFER, S::VERTEX | S::COMPUTE), (D::STORAGE_BUFFER, S::COMPUTE), (D::STORAGE_BUFFER, S::COMPUTE)])?;
        let far_set1_layout = util::set_layout(d, &[(D::SAMPLED_IMAGE, vf), (D::SAMPLED_IMAGE, S::FRAGMENT), (D::UNIFORM_BUFFER, vf)])?;
        let xray_set1_layout = util::set_layout(d, &[(D::STORAGE_BUFFER, S::FRAGMENT), (D::STORAGE_BUFFER, S::FRAGMENT)])?;
        let post_set_layout = util::set_layout(d, &[(D::SAMPLED_IMAGE, S::FRAGMENT), (D::SAMPLED_IMAGE, S::FRAGMENT), (D::SAMPLER, S::FRAGMENT)])?;
        let scene_layout = layout(d, &[set0_layout, scene_set1_layout], Some((vfc, 4)))?;
        let far_layout = layout(d, &[set0_layout, far_set1_layout], Some((vf, 4)))?;
        let xray_layout = layout(d, &[set0_layout, xray_set1_layout], Some((S::FRAGMENT, 48)))?;
        let post_layout = layout(d, &[post_set_layout], Some((S::FRAGMENT, 48)))?;

        let cull_info = [vk::ComputePipelineCreateInfo::default()
            .stage(vk::PipelineShaderStageCreateInfo::default().stage(S::COMPUTE).module(scene_module).name(c"cs_cull"))
            .layout(scene_layout)];
        let cull = unsafe { d.raw().create_compute_pipelines(vk::PipelineCache::null(), &cull_info, None) }.map_err(|(_, e)| VkError::Vk("vkCreateComputePipelines", e))?[0];

        let pb = |layout: vk::PipelineLayout, module: vk::ShaderModule, vs: &'static std::ffi::CStr, fs: &'static std::ffi::CStr| PipeBuilder {
            device: d,
            layout,
            module,
            vs,
            fs,
            color_format: VIEW_FORMAT,
            depth_format: Some(DEPTH_FORMAT),
            blend: None,
            color_write: true,
            depth_test: true,
            depth_write: true,
            vertex_input: None,
        };
        let sky = PipeBuilder { depth_test: false, depth_write: false, ..pb(scene_layout, scene_module, c"vs_sky", c"fs_sky") }.build()?;
        let opaque = pb(scene_layout, scene_module, c"vs_main", c"fs_main").build()?;
        let trans = PipeBuilder { blend: Some(false), depth_write: false, ..pb(scene_layout, scene_module, c"vs_main", c"fs_main") }.build()?;
        let ghost_pre = PipeBuilder { color_write: false, ..pb(scene_layout, scene_module, c"vs_main", c"fs_main") }.build()?;
        let ghost_col = PipeBuilder { blend: Some(false), depth_write: false, ..pb(scene_layout, scene_module, c"vs_main", c"fs_main") }.build()?;
        let far = pb(far_layout, far_module, c"vs_main", c"fs_main").build()?;
        // the x-ray draws over the finished scene: no depth, premultiplied blending
        let xray = PipeBuilder { depth_format: None, depth_test: false, depth_write: false, blend: Some(true), ..pb(xray_layout, xray_module, c"vs_main", c"fs_main") }.build()?;
        let post = PipeBuilder { depth_format: None, depth_test: false, depth_write: false, ..pb(post_layout, post_module, c"vs_main", c"fs_main") }.build()?;

        let linear_sampler = util::sampler(d, true, false, 1.0, false)?;
        // (magnification stays nearest like the GL viewer's; only minification blends the mips)
        let atlas_info = vk::SamplerCreateInfo::default()
            .mag_filter(vk::Filter::NEAREST)
            .min_filter(vk::Filter::LINEAR)
            .mipmap_mode(vk::SamplerMipmapMode::LINEAR)
            .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .max_lod(vk::LOD_CLAMP_NONE);
        let atlas_info = if d.max_anisotropy() > 1.0 { atlas_info.anisotropy_enable(true).max_anisotropy(8.0f32.min(d.max_anisotropy())) } else { atlas_info };
        let atlas_mips = unsafe { d.raw().create_sampler(&atlas_info, None) }.ctx("vkCreateSampler")?;
        let atlas_nearest = util::sampler(d, false, false, 1.0, false)?;
        Ok(Pipes {
            device: device.clone(),
            scene_module,
            set0_layout,
            scene_set1_layout,
            scene_layout,
            cull,
            sky,
            opaque,
            trans,
            ghost_pre,
            ghost_col,
            far_module,
            far_set1_layout,
            far_layout,
            far,
            xray_module,
            xray_set1_layout,
            xray_layout,
            xray,
            post_module,
            post_set_layout,
            post_layout,
            post,
            linear_sampler,
            atlas_mips,
            atlas_nearest,
        })
    }
}

impl Drop for Pipes {
    fn drop(&mut self) {
        let d = self.device.raw();
        // SAFETY: the host waits for the device before dropping its pipes
        unsafe {
            for p in [self.cull, self.sky, self.opaque, self.trans, self.ghost_pre, self.ghost_col, self.far, self.xray, self.post] {
                d.destroy_pipeline(p, None);
            }
            for l in [self.scene_layout, self.far_layout, self.xray_layout, self.post_layout] {
                d.destroy_pipeline_layout(l, None);
            }
            for l in [self.set0_layout, self.scene_set1_layout, self.far_set1_layout, self.xray_set1_layout, self.post_set_layout] {
                d.destroy_descriptor_set_layout(l, None);
            }
            for m in [self.scene_module, self.far_module, self.xray_module, self.post_module] {
                d.destroy_shader_module(m, None);
            }
            for s in [self.linear_sampler, self.atlas_mips, self.atlas_nearest] {
                d.destroy_sampler(s, None);
            }
        }
    }
}
