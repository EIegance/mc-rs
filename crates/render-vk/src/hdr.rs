//! HDR output (not vanilla, off by default; `docs/extensions/hdr/PLAN.md`). With the `hdr` option on at start-up and a window surface that lists an
//! HDR colour space, the client draws every frame into a per-slot RGBA16F image (the "frame" the client sees: every pipeline is made for its format)
//! instead of the swapchain image; this module's full-screen pass then writes the swapchain image:
//!
//! - SDR swapchain (HDR lost at run time): the frame clamped to 0..1, what a UNORM target would have held;
//! - HDR10 (`HDR10_ST2084` with a 10-bit format): the picture in nits (see [`to_nits`]), BT.709 to BT.2020, PQ encoded;
//! - scRGB (`EXTENDED_SRGB_LINEAR` with RGBA16F): the picture in nits / 80, linear BT.709.
//!
//! The frame's values 0..1 are the SDR picture as today (gamma encoded, white = paper white); values above 1 are highlights that only marked sources
//! write (the terrain's emissive texels, the emulator's draws flagged HDR-emissive). `shaders/hdr.wgsl` repeats [`to_nits`] / [`pq_oetf`] line by
//! line; the unit tests pin the arithmetic here.
//!
//! With the option off nothing in this module runs: the frame is the swapchain image, as before.

use std::sync::Arc;

use ash::vk;

use crate::device::Device;
use crate::error::{VkCtx, VkError};

/// The format of the frame the client draws into while HDR is on.
pub const FRAME_FORMAT: vk::Format = vk::Format::R16G16B16A16_SFLOAT;

/// What the swapchain takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    /// An SDR swapchain (`SRGB_NONLINEAR`, 8-bit UNORM): the frame clamped to 0..1.
    Sdr,
    /// `HDR10_ST2084`: PQ-encoded BT.2020.
    Hdr10,
    /// `EXTENDED_SRGB_LINEAR`: linear BT.709, 1.0 = 80 nits.
    ScRgb,
}

impl Output {
    /// The shader's mode word.
    pub fn code(self) -> u32 {
        match self {
            Output::Sdr => 0,
            Output::Hdr10 => 1,
            Output::ScRgb => 2,
        }
    }

    /// The log's name.
    pub fn name(self) -> &'static str {
        match self {
            Output::Sdr => "SDR",
            Output::Hdr10 => "HDR10 (PQ)",
            Output::ScRgb => "scRGB",
        }
    }
}

/// The HDR surface format out of what the surface lists: HDR10 with a 10-bit format first (half the bandwidth of RGBA16F, what Windows composes
/// natively), else scRGB with RGBA16F. `None`: the surface has no HDR colour space (an SDR display, or HDR off in Windows).
pub fn choose_hdr_surface_format(formats: &[vk::SurfaceFormatKHR]) -> Option<(vk::SurfaceFormatKHR, Output)> {
    let find = |space: vk::ColorSpaceKHR, fmts: &[vk::Format]| fmts.iter().find_map(|f| formats.iter().copied().find(|s| s.format == *f && s.color_space == space));
    if let Some(s) = find(vk::ColorSpaceKHR::HDR10_ST2084_EXT, &[vk::Format::A2B10G10R10_UNORM_PACK32, vk::Format::A2R10G10B10_UNORM_PACK32]) {
        return Some((s, Output::Hdr10));
    }
    find(vk::ColorSpaceKHR::EXTENDED_SRGB_LINEAR_EXT, &[vk::Format::R16G16B16A16_SFLOAT]).map(|s| (s, Output::ScRgb))
}

/// `hdr_max_nits` "Auto" while the display's own peak is not known.
pub const AUTO_MAX_NITS: f32 = 1000.0;
/// `hdr_paper_white`'s default.
pub const DEFAULT_PAPER_WHITE: f32 = 200.0;
/// The roll-off starts at this share of the max brightness.
pub const KNEE: f32 = 0.75;

/// The two sliders, in nits, the SDR decode and the calibration screen's test pattern.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HdrParams {
    pub paper_white: f32,
    pub max_nits: f32,
    /// `hdr_gamma`: the SDR picture is decoded with the pure 2.2 power (what an SDR monitor shows; true, the default) or the piecewise sRGB curve (false).
    pub gamma22: bool,
    /// The calibration screen's max-brightness pattern (see [`Calibration`]); `None` outside it.
    pub calib: Option<Calibration>,
}

impl Default for HdrParams {
    fn default() -> Self {
        HdrParams { paper_white: DEFAULT_PAPER_WHITE, max_nits: AUTO_MAX_NITS, gamma22: true, calib: None }
    }
}

/// The calibration screen's max-brightness test (modelled on the clip-point test of the Windows "HDR Calibration" tool, written anew): a field far brighter
/// than any display (`CALIB_FIELD_NITS`, which the display clips to its peak) with a disc at the test luminance `nits`. While the display can show `nits`
/// the disc is darker than the field and stands out; at the display's clip point the disc and the field are the same and the disc disappears. The pass
/// draws it over the frame inside `rect` (window pixels x0, y0, x1, y1, origin top left), bypassing paper white and the roll-off.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Calibration {
    pub rect: [f32; 4],
    pub nits: f32,
}

/// The luminance of the calibration field around the disc (PQ 1.0).
pub const CALIB_FIELD_NITS: f32 = 10_000.0;
/// The disc's radius as a share of the shorter side of the rect.
pub const CALIB_DISC: f32 = 0.34;

static CALIBRATION: std::sync::Mutex<Option<Calibration>> = std::sync::Mutex::new(None);

/// The calibration screen sets the pattern it wants drawn (every frame it is open) and clears it when it closes.
pub fn set_calibration(c: Option<Calibration>) {
    *CALIBRATION.lock().unwrap_or_else(|e| e.into_inner()) = c;
}

/// The pattern the next frame draws.
pub fn calibration() -> Option<Calibration> {
    *CALIBRATION.lock().unwrap_or_else(|e| e.into_inner())
}

/// The luminance the pattern gives the pixel centre (`x`, `y`): `None` outside the rect (the frame shows), the field or the disc inside it.
pub fn calibration_nits(c: &Calibration, x: f32, y: f32) -> Option<f32> {
    let [x0, y0, x1, y1] = c.rect;
    if x < x0 || x >= x1 || y < y0 || y >= y1 {
        return None;
    }
    let (cx, cy, r) = ((x0 + x1) * 0.5, (y0 + y1) * 0.5, CALIB_DISC * (x1 - x0).min(y1 - y0));
    Some(if (x - cx) * (x - cx) + (y - cy) * (y - cy) <= r * r { c.nits } else { CALIB_FIELD_NITS })
}

impl HdrParams {
    /// The values the pass uses: paper white 10..=10000, max brightness at least paper white.
    pub fn sane(self) -> HdrParams {
        let pw = if self.paper_white.is_finite() { self.paper_white.clamp(10.0, 10_000.0) } else { DEFAULT_PAPER_WHITE };
        let mx = if self.max_nits.is_finite() && self.max_nits > 0.0 { self.max_nits.clamp(pw, 10_000.0) } else { AUTO_MAX_NITS.max(pw) };
        let calib = self.calib.filter(|c| c.nits.is_finite() && c.nits > 0.0 && c.rect.iter().all(|v| v.is_finite()));
        HdrParams { paper_white: pw, max_nits: mx, gamma22: self.gamma22, calib }
    }
}

/// The sRGB EOTF (the piecewise curve Windows maps SDR content with in HDR mode): encoded 0..1 to linear 0..1.
pub fn srgb_eotf(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// The pure power-2.2 decode: what an SDR monitor (gamma 2.2) shows for the encoded value, encoded 0..1 to linear 0..1. Darker shadows than
/// [`srgb_eotf`] (code 32 of 255 comes out 1.4 times lighter with the sRGB curve, code 8 five times): the whole difference between a punchy and a washed-out look.
pub fn gamma22_eotf(c: f32) -> f32 {
    c.max(0.0).powf(2.2)
}

/// The decode of the frame's SDR range for the chosen curve.
pub fn eotf(c: f32, gamma22: bool) -> f32 {
    if gamma22 {
        gamma22_eotf(c)
    } else {
        srgb_eotf(c)
    }
}

/// ST 2084 (PQ): absolute luminance in nits to the signal 0..1.
pub fn pq_oetf(nits: f32) -> f32 {
    const M1: f32 = 2610.0 / 16384.0;
    const M2: f32 = 2523.0 / 4096.0 * 128.0;
    const C1: f32 = 3424.0 / 4096.0;
    const C2: f32 = 2413.0 / 4096.0 * 32.0;
    const C3: f32 = 2392.0 / 4096.0 * 32.0;
    let y = (nits / 10_000.0).clamp(0.0, 1.0).powf(M1);
    ((C1 + C2 * y) / (1.0 + C3 * y)).powf(M2)
}

/// The roll-off of a luminance `x` towards `peak`: unchanged up to `KNEE * peak`, then an exponential approach to `peak` (slope 1 at the knee, never
/// above `peak`).
pub fn rolloff(x: f32, peak: f32) -> f32 {
    let k = KNEE * peak;
    if x <= k {
        return x;
    }
    let room = peak - k;
    k + room * (1.0 - (-(x - k) / room).exp())
}

/// A frame colour (gamma encoded; above 1 = highlight) to linear BT.709 in nits. A colour whose channels are all 0..1 is the SDR picture: the sRGB
/// EOTF times paper white. A highlight (largest channel `m` above 1) keeps its hue (`c / m`) and gets paper white x (1 + (m - 1) x (max / paper
/// white - 1)): `m` = 2 is the max brightness. Then the largest channel rolls off towards the max brightness (the hue kept).
pub fn to_nits(c: [f32; 3], p: HdrParams) -> [f32; 3] {
    let p = p.sane();
    let c = c.map(|v| if v.is_finite() { v.max(0.0) } else { 0.0 });
    let m = c[0].max(c[1]).max(c[2]);
    if m <= 1.0 {
        // (the SDR picture: never rolled off, paper white is at most the max brightness)
        return c.map(|v| eotf(v, p.gamma22) * p.paper_white);
    }
    let ratio = (p.max_nits / p.paper_white).max(1.0);
    let boost = 1.0 + (m - 1.0) * (ratio - 1.0);
    let mut n = c.map(|v| eotf(v / m, p.gamma22) * p.paper_white * boost);
    let mx = n[0].max(n[1]).max(n[2]);
    if mx > KNEE * p.max_nits {
        let s = rolloff(mx, p.max_nits) / mx;
        n = n.map(|v| v * s);
    }
    n
}

/// Linear BT.709 to linear BT.2020 (ITU-R BT.2087).
pub const BT709_TO_BT2020: [[f32; 3]; 3] = [[0.627_404, 0.329_282, 0.043_314], [0.069_097, 0.919_540, 0.011_361], [0.016_392, 0.088_013, 0.895_595]];

/// What the pass writes for a frame colour (the shader's output; alpha is 1).
pub fn encode(c: [f32; 3], out: Output, p: HdrParams) -> [f32; 3] {
    match out {
        Output::Sdr => c.map(|v| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }),
        Output::ScRgb => to_nits(c, p).map(|v| v / 80.0),
        Output::Hdr10 => {
            let n = to_nits(c, p);
            let m = BT709_TO_BT2020;
            [0, 1, 2].map(|r| pq_oetf((m[r][0] * n[0] + m[r][1] * n[1] + m[r][2] * n[2]).max(0.0)))
        }
    }
}

/// The size of the push-constant block of `hdr.wgsl`.
pub const PUSH_SIZE: usize = 36;

/// The push-constant block of `hdr.wgsl`: mode (bits 0-7 the output, bit 8 the 2.2 decode), paper white, max nits, knee, the calibration rect
/// (x0, y0, x1, y1) and the disc's nits (0 = no calibration pattern): 36 bytes.
pub fn push_bytes(out: Output, p: HdrParams) -> [u8; PUSH_SIZE] {
    let p = p.sane();
    let mut b = [0u8; PUSH_SIZE];
    b[0..4].copy_from_slice(&(out.code() | if p.gamma22 { 0x100 } else { 0 }).to_le_bytes());
    b[4..8].copy_from_slice(&p.paper_white.to_le_bytes());
    b[8..12].copy_from_slice(&p.max_nits.to_le_bytes());
    b[12..16].copy_from_slice(&KNEE.to_le_bytes());
    if let Some(c) = p.calib {
        for (i, v) in c.rect.iter().enumerate() {
            b[16 + 4 * i..20 + 4 * i].copy_from_slice(&v.to_le_bytes());
        }
        b[32..36].copy_from_slice(&c.nits.to_le_bytes());
    }
    b
}

/// The metadata of an HDR swapchain: the container's primaries (BT.2020 for HDR10, BT.709 for scRGB), D65, the max brightness as the content's peak
/// and paper white as its frame average.
pub fn metadata(out: Output, p: HdrParams) -> vk::HdrMetadataEXT<'static> {
    let p = p.sane();
    let xy = |x: f32, y: f32| vk::XYColorEXT { x, y };
    let (r, g, b) = match out {
        Output::ScRgb | Output::Sdr => (xy(0.64, 0.33), xy(0.30, 0.60), xy(0.15, 0.06)),
        Output::Hdr10 => (xy(0.708, 0.292), xy(0.170, 0.797), xy(0.131, 0.046)),
    };
    vk::HdrMetadataEXT::default()
        .display_primary_red(r)
        .display_primary_green(g)
        .display_primary_blue(b)
        .white_point(xy(0.3127, 0.3290))
        .max_luminance(p.max_nits)
        .min_luminance(0.0)
        .max_content_light_level(p.max_nits)
        .max_frame_average_light_level(p.paper_white)
}

/// An IEEE half to f32.
pub fn f16_to_f32(h: u16) -> f32 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exp = (h >> 10) & 0x1F;
    let frac = f32::from(h & 0x3FF);
    match exp {
        0 => sign * frac * (1.0 / 16_777_216.0),
        31 => {
            if frac == 0.0 {
                sign * f32::INFINITY
            } else {
                f32::NAN
            }
        }
        e => sign * (1.0 + frac / 1024.0) * 2f32.powi(i32::from(e) - 15),
    }
}

/// RGBA16F pixels (little-endian halves) to RGBA8 as a UNORM target would hold them (clamped, rounded): the SDR look of an HDR frame (screenshots).
pub fn rgba16f_to_rgba8(src: &[u8]) -> Vec<u8> {
    src.as_chunks::<2>()
        .0
        .iter()
        .map(|h| {
            let v = f16_to_f32(u16::from_le_bytes(*h));
            if v.is_nan() {
                0
            } else {
                (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
            }
        })
        .collect()
}

/// The most frame slots the pass keeps a descriptor set for.
const MAX_SLOTS: usize = 8;

/// The full-screen pass from the frame to the swapchain image.
pub struct HdrPass {
    device: Arc<Device>,
    shader: vk::ShaderModule,
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    pool: vk::DescriptorPool,
    /// One descriptor set per frame slot and the (view, generation) it names.
    sets: Vec<(vk::DescriptorSet, (vk::ImageView, u64))>,
    pipelines: Vec<(vk::Format, vk::Pipeline)>,
}

impl HdrPass {
    pub fn new(device: &Arc<Device>) -> Result<HdrPass, VkError> {
        let d = device.raw();
        let mut me = HdrPass {
            device: device.clone(),
            shader: vk::ShaderModule::null(),
            set_layout: vk::DescriptorSetLayout::null(),
            layout: vk::PipelineLayout::null(),
            pool: vk::DescriptorPool::null(),
            sets: Vec::new(),
            pipelines: Vec::new(),
        };
        // (on an error from here `Drop` destroys what exists)
        let spirv = crate::shaders::hdr_spirv();
        me.shader = unsafe { d.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&spirv), None) }.ctx("vkCreateShaderModule")?;
        let bindings =
            [vk::DescriptorSetLayoutBinding::default().binding(0).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).descriptor_count(1).stage_flags(vk::ShaderStageFlags::FRAGMENT)];
        me.set_layout = unsafe { d.create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings), None) }
            .ctx("vkCreateDescriptorSetLayout")?;
        let layouts = [me.set_layout];
        let ranges = [vk::PushConstantRange::default().stage_flags(vk::ShaderStageFlags::FRAGMENT).offset(0).size(PUSH_SIZE as u32)];
        me.layout = unsafe { d.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&layouts).push_constant_ranges(&ranges), None) }
            .ctx("vkCreatePipelineLayout")?;
        let sizes = [vk::DescriptorPoolSize::default().ty(vk::DescriptorType::SAMPLED_IMAGE).descriptor_count(MAX_SLOTS as u32)];
        me.pool = unsafe { d.create_descriptor_pool(&vk::DescriptorPoolCreateInfo::default().max_sets(MAX_SLOTS as u32).pool_sizes(&sizes), None) }
            .ctx("vkCreateDescriptorPool")?;
        let all = vec![me.set_layout; MAX_SLOTS];
        let sets = unsafe { d.allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(me.pool).set_layouts(&all)) }
            .ctx("vkAllocateDescriptorSets")?;
        me.sets = sets.into_iter().map(|s| (s, (vk::ImageView::null(), 0))).collect();
        Ok(me)
    }

    fn pipeline(&mut self, format: vk::Format) -> Result<vk::Pipeline, VkError> {
        if let Some((_, p)) = self.pipelines.iter().find(|(f, _)| *f == format) {
            return Ok(*p);
        }
        let stages = [
            vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::VERTEX).module(self.shader).name(c"vs_main"),
            vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::FRAGMENT).module(self.shader).name(c"fs_main"),
        ];
        let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
        let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default().topology(vk::PrimitiveTopology::TRIANGLE_LIST);
        let viewport = vk::PipelineViewportStateCreateInfo::default().viewport_count(1).scissor_count(1);
        let raster = vk::PipelineRasterizationStateCreateInfo::default()
            .polygon_mode(vk::PolygonMode::FILL)
            .cull_mode(vk::CullModeFlags::NONE)
            .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
            .line_width(1.0);
        let multisample = vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(vk::SampleCountFlags::TYPE_1);
        let blend_att = [vk::PipelineColorBlendAttachmentState::default().blend_enable(false).color_write_mask(vk::ColorComponentFlags::RGBA)];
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
            .layout(self.layout)];
        let p = unsafe { self.device.raw().create_graphics_pipelines(self.device.pipeline_cache(), &info, None) }
            .map_err(|(_, e)| VkError::Vk("vkCreateGraphicsPipelines", e))?[0];
        self.pipelines.push((format, p));
        Ok(p)
    }

    /// Records the pass on `cmd` (outside any rendering scope): `src_view` (the frame, `SHADER_READ_ONLY_OPTIMAL`) is encoded for `out` into the
    /// whole of `dst_view` (the swapchain image, `COLOR_ATTACHMENT_OPTIMAL`, left in it). `generation` changes whenever the frame images are made
    /// again (a destroyed view's handle may come back for its successor).
    #[allow(clippy::too_many_arguments)]
    pub fn record(
        &mut self,
        cmd: vk::CommandBuffer,
        slot: usize,
        src_view: vk::ImageView,
        generation: u64,
        dst_view: vk::ImageView,
        dst_format: vk::Format,
        extent: vk::Extent2D,
        out: Output,
        params: HdrParams,
    ) -> Result<(), VkError> {
        let pipeline = self.pipeline(dst_format)?;
        let dev = self.device.clone();
        let d = dev.raw();
        let Some((set, bound)) = self.sets.get_mut(slot % MAX_SLOTS) else { return Err(VkError::Missing("an HDR descriptor set")) };
        if *bound != (src_view, generation) {
            let image = [vk::DescriptorImageInfo::default().image_view(src_view).image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
            let w = vk::WriteDescriptorSet::default().dst_set(*set).dst_binding(0).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).image_info(&image);
            // SAFETY: the frames that read the set with its old view are complete (the frame images are made again only after a device wait)
            unsafe { d.update_descriptor_sets(&[w], &[]) };
            *bound = (src_view, generation);
        }
        let set = *set;
        let att = [vk::RenderingAttachmentInfo::default()
            .image_view(dst_view)
            .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .load_op(vk::AttachmentLoadOp::DONT_CARE)
            .store_op(vk::AttachmentStoreOp::STORE)];
        let area = vk::Rect2D { offset: vk::Offset2D { x: 0, y: 0 }, extent };
        let info = vk::RenderingInfo::default().render_area(area).layer_count(1).color_attachments(&att);
        let viewport = vk::Viewport { x: 0.0, y: 0.0, width: extent.width as f32, height: extent.height as f32, min_depth: 0.0, max_depth: 1.0 };
        // SAFETY: `cmd` is recording outside a rendering scope; every object is alive until the frame is done
        unsafe {
            dev.cmd_begin_rendering(cmd, &info);
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, pipeline);
            d.cmd_set_viewport(cmd, 0, &[viewport]);
            d.cmd_set_scissor(cmd, 0, &[area]);
            d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, self.layout, 0, &[set], &[]);
            d.cmd_push_constants(cmd, self.layout, vk::ShaderStageFlags::FRAGMENT, 0, &push_bytes(out, params));
            d.cmd_draw(cmd, 3, 1, 0, 0);
            dev.cmd_end_rendering(cmd);
        }
        Ok(())
    }
}

impl Drop for HdrPass {
    fn drop(&mut self) {
        let d = self.device.raw();
        // SAFETY: the owner waited for the device: nothing in flight uses these objects
        unsafe {
            for (_, p) in self.pipelines.drain(..) {
                d.destroy_pipeline(p, None);
            }
            if self.pool != vk::DescriptorPool::null() {
                d.destroy_descriptor_pool(self.pool, None);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn pq_hits_the_published_points() {
        assert!(close(pq_oetf(0.0), 0.000_000_7, 1e-5), "{}", pq_oetf(0.0));
        assert!(close(pq_oetf(10_000.0), 1.0, 1e-6));
        // (the ST 2084 table: 100 nits = 0.5081, 1000 nits = 0.7518, 203 nits (BT.2408 reference white) = 0.5806)
        assert!(close(pq_oetf(100.0), 0.508_1, 5e-4), "{}", pq_oetf(100.0));
        assert!(close(pq_oetf(1000.0), 0.751_8, 5e-4), "{}", pq_oetf(1000.0));
        assert!(close(pq_oetf(203.0), 0.580_6, 5e-4), "{}", pq_oetf(203.0));
        // beyond the range: clamped
        assert_eq!(pq_oetf(20_000.0), pq_oetf(10_000.0));
        assert_eq!(pq_oetf(-5.0), pq_oetf(0.0));
        // monotonic
        let mut last = -1.0;
        for i in 0..=1000 {
            let v = pq_oetf(i as f32 * 10.0);
            assert!(v > last, "at {}", i * 10);
            last = v;
        }
    }

    #[test]
    fn the_srgb_eotf_is_the_piecewise_curve() {
        assert_eq!(srgb_eotf(0.0), 0.0);
        assert!(close(srgb_eotf(1.0), 1.0, 1e-6));
        assert!(close(srgb_eotf(0.04045), 0.04045 / 12.92, 1e-7));
        assert!(close(srgb_eotf(0.5), 0.214_04, 1e-4));
    }

    #[test]
    fn the_sdr_range_is_paper_white_times_the_eotf_and_white_is_paper_white() {
        let p = HdrParams { paper_white: 200.0, max_nits: 1000.0, gamma22: false, calib: None };
        let w = to_nits([1.0, 1.0, 1.0], p);
        assert!(w.iter().all(|v| close(*v, 200.0, 1e-3)), "{w:?}");
        let g = to_nits([0.5, 0.25, 0.0], p);
        assert!(close(g[0], srgb_eotf(0.5) * 200.0, 1e-3) && close(g[1], srgb_eotf(0.25) * 200.0, 1e-3) && g[2] == 0.0, "{g:?}");
        // a paper white above the knee of a low max still never passes the max
        let q = HdrParams { paper_white: 400.0, max_nits: 400.0, gamma22: false, calib: None };
        assert!(to_nits([1.0; 3], q).iter().all(|v| *v <= 400.0));
    }

    #[test]
    fn highlights_rise_to_the_max_brightness_and_never_pass_it() {
        let p = HdrParams { paper_white: 200.0, max_nits: 1000.0, gamma22: false, calib: None };
        let at = |m: f32| to_nits([m, m, m], p)[0];
        // continuous at 1, rising, close to the max at 2, never above it
        assert!(close(at(1.0), 200.0, 1e-3) && close(at(1.0001), 200.0, 0.5));
        let mut last = 0.0;
        for i in 0..=400 {
            let v = at(i as f32 * 0.01);
            assert!(v >= last - 1e-3, "falls at {}", i as f32 * 0.01);
            assert!(v <= 1000.0 + 1e-3, "{v}");
            last = v;
        }
        assert!(at(2.0) > 850.0, "{}", at(2.0));
        assert!(at(100.0) <= 1000.0 && at(100.0) > 999.0);
        // the max slider moves the highlights only
        let lo = HdrParams { paper_white: 200.0, max_nits: 400.0, gamma22: false, calib: None };
        assert!(to_nits([2.0; 3], lo)[0] < at(2.0));
        assert!(close(to_nits([0.7; 3], lo)[0], at(0.7), 1e-3));
    }

    #[test]
    fn a_highlight_keeps_its_hue() {
        let p = HdrParams { paper_white: 200.0, max_nits: 1000.0, gamma22: false, calib: None };
        // lava-orange twice over: the channel ratios are those of the colour at its SDR brightness
        let n = to_nits([2.0, 0.8, 0.0], p);
        let base = to_nits([1.0, 0.4, 0.0], p);
        assert!(close(n[1] / n[0], base[1] / base[0], 1e-4), "{n:?} {base:?}");
        assert_eq!(n[2], 0.0);
        assert!(n[0] > base[0] * 3.0);
    }

    #[test]
    fn bad_values_do_not_poison_the_picture() {
        let p = HdrParams { paper_white: f32::NAN, max_nits: 0.0, gamma22: false, calib: None }.sane();
        assert_eq!(p, HdrParams { paper_white: DEFAULT_PAPER_WHITE, max_nits: AUTO_MAX_NITS, gamma22: false, calib: None });
        let n = to_nits([f32::NAN, -1.0, f32::INFINITY], HdrParams::default());
        assert_eq!(n, [0.0, 0.0, 0.0]);
        // max below paper white: max = paper white
        assert_eq!(HdrParams { paper_white: 300.0, max_nits: 100.0, gamma22: false, calib: None }.sane().max_nits, 300.0);
    }

    #[test]
    fn the_encodings() {
        let p = HdrParams { gamma22: false, ..HdrParams::default() };
        assert_eq!(encode([1.5, 0.5, -0.2], Output::Sdr, p), [1.0, 0.5, 0.0]);
        // scRGB: white = paper white / 80
        let s = encode([1.0; 3], Output::ScRgb, p);
        assert!(s.iter().all(|v| close(*v, 2.5, 1e-4)), "{s:?}");
        // HDR10: a grey stays grey through the primaries (the matrix rows sum to 1) and is PQ of its nits
        let h = encode([1.0; 3], Output::Hdr10, p);
        assert!(h.iter().all(|v| close(*v, pq_oetf(200.0), 1e-4)), "{h:?}");
        for row in BT709_TO_BT2020 {
            assert!(close(row.iter().sum::<f32>(), 1.0, 1e-5));
        }
        // black is black
        assert!(encode([0.0; 3], Output::Hdr10, p).iter().all(|v| *v < 1e-5));
    }

    #[test]
    fn the_hdr_surface_format_prefers_hdr10_then_scrgb() {
        let f = |format, color_space| vk::SurfaceFormatKHR { format, color_space };
        let srgb = f(vk::Format::B8G8R8A8_UNORM, vk::ColorSpaceKHR::SRGB_NONLINEAR);
        let hdr10 = f(vk::Format::A2B10G10R10_UNORM_PACK32, vk::ColorSpaceKHR::HDR10_ST2084_EXT);
        let hdr10r = f(vk::Format::A2R10G10B10_UNORM_PACK32, vk::ColorSpaceKHR::HDR10_ST2084_EXT);
        let scrgb = f(vk::Format::R16G16B16A16_SFLOAT, vk::ColorSpaceKHR::EXTENDED_SRGB_LINEAR_EXT);
        assert_eq!(choose_hdr_surface_format(&[srgb, scrgb, hdr10]), Some((hdr10, Output::Hdr10)));
        assert_eq!(choose_hdr_surface_format(&[srgb, hdr10r]), Some((hdr10r, Output::Hdr10)));
        assert_eq!(choose_hdr_surface_format(&[srgb, scrgb]), Some((scrgb, Output::ScRgb)));
        assert_eq!(choose_hdr_surface_format(&[srgb]), None);
        assert_eq!(choose_hdr_surface_format(&[]), None);
        // a 10-bit format in the sRGB colour space is not HDR, scRGB needs the float format
        assert_eq!(choose_hdr_surface_format(&[f(vk::Format::A2B10G10R10_UNORM_PACK32, vk::ColorSpaceKHR::SRGB_NONLINEAR)]), None);
        assert_eq!(choose_hdr_surface_format(&[f(vk::Format::B8G8R8A8_UNORM, vk::ColorSpaceKHR::EXTENDED_SRGB_LINEAR_EXT)]), None);
    }

    #[test]
    fn the_push_block_is_mode_paper_white_max_knee_and_the_pattern() {
        let b = push_bytes(Output::Hdr10, HdrParams { paper_white: 250.0, max_nits: 1500.0, gamma22: false, calib: None });
        assert_eq!(u32::from_le_bytes(b[0..4].try_into().unwrap()), 1);
        let f = |i: usize| f32::from_le_bytes(b[i..i + 4].try_into().unwrap());
        assert_eq!([f(4), f(8), f(12)], [250.0, 1500.0, KNEE]);
        assert_eq!([f(16), f(20), f(24), f(28), f(32)], [0.0; 5], "no pattern");
        let g = push_bytes(Output::ScRgb, HdrParams { gamma22: true, calib: Some(Calibration { rect: [10.0, 20.0, 110.0, 220.0], nits: 600.0 }), ..HdrParams::default() });
        assert_eq!(u32::from_le_bytes(g[0..4].try_into().unwrap()), 2 | 0x100);
        let h = |i: usize| f32::from_le_bytes(g[i..i + 4].try_into().unwrap());
        assert_eq!([h(16), h(20), h(24), h(28), h(32)], [10.0, 20.0, 110.0, 220.0, 600.0]);
        assert_eq!(g.len(), PUSH_SIZE);
        assert_eq!(Output::Sdr.code(), 0);
        assert_eq!(Output::ScRgb.code(), 2);
    }

    #[test]
    fn halves_convert_and_the_readback_is_the_unorm_picture() {
        assert_eq!(f16_to_f32(0x0000), 0.0);
        assert_eq!(f16_to_f32(0x3C00), 1.0);
        assert_eq!(f16_to_f32(0x3800), 0.5);
        assert_eq!(f16_to_f32(0xC000), -2.0);
        assert_eq!(f16_to_f32(0x4000), 2.0);
        assert_eq!(f16_to_f32(0x7C00), f32::INFINITY);
        assert!(f16_to_f32(0x7E00).is_nan());
        assert!(close(f16_to_f32(0x0001), 5.960_464_5e-8, 1e-12));
        // 1.0, 0.5, 2.0 (a highlight: clamped), -2.0 (clamped to 0)
        let px: Vec<u8> = [0x3C00u16, 0x3800, 0x4000, 0xC000].iter().flat_map(|h| h.to_le_bytes()).collect();
        assert_eq!(rgba16f_to_rgba8(&px), vec![255, 128, 255, 0]);
    }

    #[test]
    fn the_metadata_names_the_container_and_the_sliders() {
        let m = metadata(Output::Hdr10, HdrParams { paper_white: 200.0, max_nits: 1400.0, gamma22: false, calib: None });
        assert_eq!((m.max_luminance, m.max_content_light_level, m.max_frame_average_light_level), (1400.0, 1400.0, 200.0));
        assert_eq!((m.display_primary_red.x, m.white_point.x), (0.708, 0.3127));
        assert_eq!(metadata(Output::ScRgb, HdrParams::default()).display_primary_red.x, 0.64);
    }

    #[test]
    fn gamma22_is_the_pure_power_and_darker_in_the_shadows() {
        assert_eq!(gamma22_eotf(0.0), 0.0);
        assert!(close(gamma22_eotf(1.0), 1.0, 1e-6));
        assert!(close(gamma22_eotf(0.5), 0.217_64, 1e-4), "{}", gamma22_eotf(0.5));
        let r32 = srgb_eotf(32.0 / 255.0) / gamma22_eotf(32.0 / 255.0);
        let r8 = srgb_eotf(8.0 / 255.0) / gamma22_eotf(8.0 / 255.0);
        assert!(close(r32, 1.39, 0.1) && close(r8, 4.95, 0.3), "{r32} {r8}");
        // mid grey is within 5 % either way
        assert!(close(srgb_eotf(0.6) / gamma22_eotf(0.6), 1.0, 0.05));
        assert_eq!(eotf(0.25, true), gamma22_eotf(0.25));
        assert_eq!(eotf(0.25, false), srgb_eotf(0.25));
        // through the whole mapping: 2.2 gives the dark texel fewer nits, white is still paper white
        let (a, b) = (HdrParams { gamma22: true, ..HdrParams::default() }, HdrParams { gamma22: false, ..HdrParams::default() });
        assert!(to_nits([0.1; 3], a)[0] < to_nits([0.1; 3], b)[0]);
        assert!(close(to_nits([1.0; 3], a)[0], 200.0, 1e-3) && close(to_nits([1.0; 3], b)[0], 200.0, 1e-3));
        assert!(HdrParams::default().gamma22);
    }

    #[test]
    fn the_sdr_range_matches_an_sdr_monitor_at_the_chosen_paper_white() {
        // the reference: a monitor with gamma 2.2 whose white is `pw` nits shows code v as pw x (v/255)^2.2; HDR10 must give the same nits for every code
        for pw in [80.0f32, 200.0, 400.0] {
            let p = HdrParams { paper_white: pw, max_nits: 1000.0, gamma22: true, calib: None };
            for code in 0..=255u32 {
                let v = code as f32 / 255.0;
                let n = to_nits([v; 3], p)[0];
                assert!(close(n, pw * (v as f64).powf(2.2) as f32, 1e-3 * pw), "pw {pw} code {code}");
                // and the HDR10 signal of a grey is PQ of those nits on all three channels (709 -> 2020 keeps grey: no change of saturation)
                let e = encode([v; 3], Output::Hdr10, p);
                assert!(e.iter().all(|x| close(*x, pq_oetf(n), 2e-4)), "pw {pw} code {code} {e:?}");
            }
        }
        // a colour keeps its chromaticity: 709 red lands on the BT.2020 coordinates of the matrix's first column
        let p = HdrParams { gamma22: true, ..HdrParams::default() };
        let red = encode([1.0, 0.0, 0.0], Output::Hdr10, p);
        assert!(close(red[0], pq_oetf(0.627_404 * 200.0), 1e-4) && close(red[1], pq_oetf(0.069_097 * 200.0), 1e-4) && close(red[2], pq_oetf(0.016_392 * 200.0), 1e-4), "{red:?}");
        // scRGB: linear 709, 1.0 = 80 nits
        let sc = encode([1.0, 0.0, 0.0], Output::ScRgb, p);
        assert!(close(sc[0], 2.5, 1e-4) && sc[1] == 0.0 && sc[2] == 0.0);
    }

    #[test]
    fn the_sdr_range_is_never_rolled_off_even_with_paper_white_at_the_max() {
        let p = HdrParams { paper_white: 400.0, max_nits: 400.0, gamma22: true, calib: None };
        assert!(close(to_nits([1.0; 3], p)[0], 400.0, 1e-3));
        assert!(close(to_nits([0.9; 3], p)[0], 400.0 * 0.9f32.powf(2.2), 1e-2));
    }

    #[test]
    fn the_calibration_pattern_is_a_disc_at_the_test_level_in_a_bright_field() {
        let c = Calibration { rect: [100.0, 50.0, 300.0, 250.0], nits: 700.0 };
        assert_eq!(calibration_nits(&c, 99.5, 100.0), None);
        assert_eq!(calibration_nits(&c, 150.0, 250.0), None);
        assert_eq!(calibration_nits(&c, 150.0, 60.0), Some(CALIB_FIELD_NITS), "the corner is field");
        assert_eq!(calibration_nits(&c, 200.0, 150.0), Some(700.0), "the centre is the disc");
        // the disc's edge: radius 0.34 of the shorter side (200) = 68
        assert_eq!(calibration_nits(&c, 200.0 + 67.0, 150.0), Some(700.0));
        assert_eq!(calibration_nits(&c, 200.0 + 69.0, 150.0), Some(CALIB_FIELD_NITS));
        // a display with peak P clips both: below P the disc stands out, from P on it is gone
        let peak = 600.0f32;
        let seen = |n: f32| n.min(peak);
        assert!(seen(CALIB_FIELD_NITS) - seen(500.0) > 0.0);
        assert_eq!(seen(CALIB_FIELD_NITS), seen(700.0));
    }

    #[test]
    fn a_bad_calibration_is_dropped_by_sane() {
        let bad = HdrParams { calib: Some(Calibration { rect: [0.0, 0.0, f32::NAN, 1.0], nits: 500.0 }), ..HdrParams::default() };
        assert_eq!(bad.sane().calib, None);
        let zero = HdrParams { calib: Some(Calibration { rect: [0.0, 0.0, 10.0, 10.0], nits: 0.0 }), ..HdrParams::default() };
        assert_eq!(zero.sane().calib, None);
        let ok = HdrParams { calib: Some(Calibration { rect: [0.0, 0.0, 10.0, 10.0], nits: 500.0 }), ..HdrParams::default() };
        assert_eq!(ok.sane().calib, ok.calib);
    }
}
