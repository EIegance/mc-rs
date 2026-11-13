//! A particle pass in a frame of its own (VK12's test and bench harness): [`Replay`] makes an offscreen colour and a reverse-Z depth target,
//! fills them with a background picture and a depth buffer, runs [`ParticlePass`] over them and reads the colour back. [`Dump`] is the
//! file the GL client writes at the particle pass (`MC_PART_DUMP`): the picture and depth before the pass, the picture after it (what
//! OpenGL drew), the frame state, the particles and the textures. Rendering the dump's particles over its "before" picture and comparing
//! with its "after" picture is the look gate of the native particles: the same frame, the same state, only the pass differs.

use std::sync::Arc;

use ash::vk;
use gpu_allocator::MemoryLocation;

use super::data::{Batch, Fog, FogMode, FrameState, Instance, Run, TextureSlot, View};
use super::tex::{one_time_submit, HostBuffer};
use super::{ParticlePass, RecordStats};
use crate::device::{Device, Target};
use crate::error::VkError;
use crate::headless::Frame;

/// The colour format of the replay target (RGBA bytes, so a readback needs no swizzle).
pub const REPLAY_FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;

const MAGIC: &[u8; 8] = b"MCPDUMP1";

/// One texture of a dump: the slot, its size, whether GL sampled it linearly, and the RGBA pixels (row 0 at the top).
#[derive(Clone, Debug, PartialEq)]
pub struct DumpTexture {
    pub slot: TextureSlot,
    pub width: u32,
    pub height: u32,
    pub linear: bool,
    pub rgba: Vec<u8>,
}

/// What the client writes at the particle pass (see the module docs). Pictures are RGBA, row 0 at the top.
#[derive(Clone, Debug, PartialEq)]
pub struct Dump {
    pub width: u32,
    pub height: u32,
    /// The frame before the pass.
    pub before: Vec<u8>,
    /// The frame after OpenGL's pass.
    pub after: Vec<u8>,
    /// The depth buffer before the pass in the pass' convention (1 - OpenGL's value; 0 where nothing was drawn), `width * height` floats.
    pub depth: Vec<f32>,
    pub state: FrameState,
    pub batch: Batch,
    pub textures: Vec<DumpTexture>,
}

struct Writer(Vec<u8>);

impl Writer {
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn f32(&mut self, v: f32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn bytes(&mut self, b: &[u8]) {
        self.u32(b.len() as u32);
        self.0.extend_from_slice(b);
    }
}

struct Reader<'a>(&'a [u8], usize);

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let end = self.1.checked_add(n).filter(|e| *e <= self.0.len()).ok_or("the dump is truncated")?;
        let s = &self.0[self.1..end];
        self.1 = end;
        Ok(s)
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().map_err(|_| "short read")?))
    }
    fn f32(&mut self) -> Result<f32, String> {
        Ok(f32::from_bits(self.u32()?))
    }
    fn bytes(&mut self) -> Result<Vec<u8>, String> {
        let n = self.u32()? as usize;
        Ok(self.take(n)?.to_vec())
    }
}

impl Dump {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut w = Writer(Vec::new());
        w.0.extend_from_slice(MAGIC);
        w.u32(self.width);
        w.u32(self.height);
        w.bytes(&self.before);
        w.bytes(&self.after);
        for d in &self.depth {
            w.f32(*d);
        }
        for v in self.state.modelview.iter().chain(&self.state.projection) {
            w.f32(*v);
        }
        let v = &self.state.view;
        for x in [v.dx, v.dy, v.dz, v.forwards, v.sideways] {
            w.f32(x);
        }
        let f = &self.state.fog;
        w.u32(f.mode as u32);
        for x in [f.start, f.end, f.density, f.color[0], f.color[1], f.color[2], f.color[3]] {
            w.f32(x);
        }
        w.u32(u32::from(f.radial));
        for px in self.state.lightmap {
            w.u32(px);
        }
        w.u32(self.state.current_light);
        w.u32(self.batch.instances.len() as u32);
        for i in &self.batch.instances {
            let mut b = [0u8; Instance::SIZE];
            i.write_to(&mut b);
            w.0.extend_from_slice(&b);
        }
        w.u32(self.batch.runs.len() as u32);
        for r in &self.batch.runs {
            w.u32(r.texture as u32);
            w.u32(r.first);
            w.u32(r.count);
        }
        w.u32(self.textures.len() as u32);
        for t in &self.textures {
            w.u32(t.slot as u32);
            w.u32(t.width);
            w.u32(t.height);
            w.u32(u32::from(t.linear));
            w.bytes(&t.rgba);
        }
        w.0
    }

    pub fn from_bytes(b: &[u8]) -> Result<Dump, String> {
        let mut r = Reader(b, 0);
        if r.take(8)? != MAGIC {
            return Err("not a particle dump".into());
        }
        let (width, height) = (r.u32()?, r.u32()?);
        let before = r.bytes()?;
        let after = r.bytes()?;
        let px = width as usize * height as usize;
        if before.len() != px * 4 || after.len() != px * 4 {
            return Err("the pictures do not match the size".into());
        }
        let mut depth = Vec::with_capacity(px);
        for _ in 0..px {
            depth.push(r.f32()?);
        }
        let mut modelview = [0f32; 16];
        let mut projection = [0f32; 16];
        for v in modelview.iter_mut().chain(projection.iter_mut()) {
            *v = r.f32()?;
        }
        let view = View { dx: r.f32()?, dy: r.f32()?, dz: r.f32()?, forwards: r.f32()?, sideways: r.f32()? };
        let mode = match r.u32()? {
            0 => FogMode::Off,
            1 => FogMode::Linear,
            2 => FogMode::Exp,
            3 => FogMode::Exp2,
            4 => FogMode::Curve,
            m => return Err(format!("fog mode {m}")),
        };
        let (start, end, density) = (r.f32()?, r.f32()?, r.f32()?);
        let color = [r.f32()?, r.f32()?, r.f32()?, r.f32()?];
        let radial = r.u32()? != 0;
        let mut lightmap = [0u32; 256];
        for p in lightmap.iter_mut() {
            *p = r.u32()?;
        }
        let current_light = r.u32()?;
        let n = r.u32()? as usize;
        let mut instances = Vec::with_capacity(n);
        for _ in 0..n {
            instances.push(Instance::read_from(r.take(Instance::SIZE)?));
        }
        let nr = r.u32()? as usize;
        let mut runs = Vec::with_capacity(nr);
        for _ in 0..nr {
            let slot = u8::try_from(r.u32()?).ok().and_then(TextureSlot::from_index).ok_or("texture slot")?;
            runs.push(Run { texture: slot, first: r.u32()?, count: r.u32()?, blend: Default::default() });
        }
        let nt = r.u32()? as usize;
        let mut textures = Vec::with_capacity(nt);
        for _ in 0..nt {
            let slot = u8::try_from(r.u32()?).ok().and_then(TextureSlot::from_index).ok_or("texture slot")?;
            let (w, h, linear) = (r.u32()?, r.u32()?, r.u32()? != 0);
            let rgba = r.bytes()?;
            if rgba.len() != w as usize * h as usize * 4 {
                return Err("a texture does not match its size".into());
            }
            textures.push(DumpTexture { slot, width: w, height: h, linear, rgba });
        }
        Ok(Dump {
            width,
            height,
            before,
            after,
            depth,
            state: FrameState { modelview, projection, view, fog: Fog { mode, start, end, density, color, radial }, lightmap, current_light },
            batch: Batch { instances, runs },
            textures,
        })
    }
}

/// How two pictures differ.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DiffStats {
    pub pixels: u64,
    /// Pixels whose largest channel difference is above the tolerance.
    pub differing: u64,
    /// `differing` in per cent of all pixels.
    pub percent: f64,
    pub max: u8,
    pub mean: f64,
}

/// Compares two RGBA pictures of the same size: a pixel differs when a colour channel is off by more than `tol` (alpha is not compared).
pub fn compare(a: &[u8], b: &[u8], tol: u8) -> DiffStats {
    assert_eq!(a.len(), b.len(), "pictures of different sizes");
    let pixels = (a.len() / 4) as u64;
    let (mut differing, mut max, mut sum) = (0u64, 0u8, 0u64);
    for (pa, pb) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0.iter()) {
        let d = (0..3).map(|i| pa[i].abs_diff(pb[i])).max().unwrap_or(0);
        if d > tol {
            differing += 1;
        }
        max = max.max(d);
        sum += u64::from(d);
    }
    DiffStats { pixels, differing, percent: differing as f64 * 100.0 / pixels.max(1) as f64, max, mean: sum as f64 / pixels.max(1) as f64 }
}

/// A frame for the particle pass: colour and depth targets, a pass, a readback buffer.
pub struct Replay {
    device: Arc<Device>,
    pub pass: ParticlePass,
    color: Target,
    depth: Target,
    extent: vk::Extent2D,
}

impl Replay {
    pub fn new(device: &Arc<Device>, width: u32, height: u32) -> Result<Replay, VkError> {
        let extent = vk::Extent2D { width, height };
        let color = device.create_target(
            extent,
            REPLAY_FORMAT,
            vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::TRANSFER_DST,
            vk::ImageAspectFlags::COLOR,
            "replay colour",
        )?;
        let mut me = Replay { device: device.clone(), pass: ParticlePass::new(device, REPLAY_FORMAT, crate::frame::DEPTH_FORMAT, 1)?, color, depth: Target::null(), extent };
        me.depth = device.create_target(
            extent,
            crate::frame::DEPTH_FORMAT,
            vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_DST,
            vk::ImageAspectFlags::DEPTH,
            "replay depth",
        )?;
        Ok(me)
    }

    pub fn extent(&self) -> (u32, u32) {
        (self.extent.width, self.extent.height)
    }

    /// Loads the textures of a dump into the pass.
    pub fn load_textures(&mut self, textures: &[DumpTexture]) -> Result<(), VkError> {
        for t in textures {
            self.pass.upload_texture(t.slot, t.width, t.height, &t.rgba, t.linear)?;
        }
        Ok(())
    }

    /// Fills the targets with `background` (RGBA, row 0 at the top) and `depth` (reverse-Z floats, one per pixel; None: cleared to 0 = far),
    /// runs the pass over them and returns the picture.
    pub fn render(&mut self, background: &[u8], depth: Option<&[f32]>, state: &FrameState, batch: &Batch) -> Result<(Frame, RecordStats), VkError> {
        let (w, h) = (self.extent.width, self.extent.height);
        assert_eq!(background.len(), (w * h * 4) as usize, "background size");
        let px = (w * h) as usize;
        let mut up = HostBuffer::new(&self.device, (px * 4) as u64, vk::BufferUsageFlags::TRANSFER_SRC, MemoryLocation::CpuToGpu, "replay background")?;
        up.write(0, background)?;
        let mut dup = HostBuffer::new(&self.device, (px * 4) as u64, vk::BufferUsageFlags::TRANSFER_SRC, MemoryLocation::CpuToGpu, "replay depth upload")?;
        match depth {
            Some(d) => {
                assert_eq!(d.len(), px, "depth size");
                let bytes: Vec<u8> = d.iter().flat_map(|v| v.to_le_bytes()).collect();
                dup.write(0, &bytes)?;
            }
            None => dup.write(0, &vec![0u8; px * 4])?,
        }
        let down = HostBuffer::new(&self.device, (px * 4) as u64, vk::BufferUsageFlags::TRANSFER_DST, MemoryLocation::GpuToCpu, "replay readback")?;
        let mut stats = RecordStats::default();
        let mut failed = None;
        let (color, depth_t, extent) = (self.color.image, self.depth.image, self.extent);
        let (color_view, depth_view) = (self.color.view, self.depth.view);
        let dev = self.device.clone();
        let pass = &mut self.pass;
        one_time_submit(&dev, |cmd| unsafe {
            let d = dev.raw();
            let crange = vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).level_count(1).layer_count(1);
            let drange = crange.aspect_mask(vk::ImageAspectFlags::DEPTH);
            let barrier = |image: vk::Image, range: vk::ImageSubresourceRange, old: vk::ImageLayout, new: vk::ImageLayout, src: vk::AccessFlags, dst: vk::AccessFlags| {
                vk::ImageMemoryBarrier::default()
                    .old_layout(old)
                    .new_layout(new)
                    .src_access_mask(src)
                    .dst_access_mask(dst)
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .image(image)
                    .subresource_range(range)
            };
            let all = vk::PipelineStageFlags::ALL_COMMANDS;
            d.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TOP_OF_PIPE,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[
                    barrier(color, crange, vk::ImageLayout::UNDEFINED, vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::AccessFlags::empty(), vk::AccessFlags::TRANSFER_WRITE),
                    barrier(depth_t, drange, vk::ImageLayout::UNDEFINED, vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::AccessFlags::empty(), vk::AccessFlags::TRANSFER_WRITE),
                ],
            );
            let region = |aspect: vk::ImageAspectFlags| {
                vk::BufferImageCopy::default()
                    .image_subresource(vk::ImageSubresourceLayers::default().aspect_mask(aspect).layer_count(1))
                    .image_extent(vk::Extent3D { width: w, height: h, depth: 1 })
            };
            d.cmd_copy_buffer_to_image(cmd, up.buffer, color, vk::ImageLayout::TRANSFER_DST_OPTIMAL, &[region(vk::ImageAspectFlags::COLOR)]);
            d.cmd_copy_buffer_to_image(cmd, dup.buffer, depth_t, vk::ImageLayout::TRANSFER_DST_OPTIMAL, &[region(vk::ImageAspectFlags::DEPTH)]);
            d.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TRANSFER,
                all,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[
                    barrier(color, crange, vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL, vk::AccessFlags::TRANSFER_WRITE, vk::AccessFlags::COLOR_ATTACHMENT_READ | vk::AccessFlags::COLOR_ATTACHMENT_WRITE),
                    barrier(
                        depth_t,
                        drange,
                        vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                        vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL,
                        vk::AccessFlags::TRANSFER_WRITE,
                        vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_READ | vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE,
                    ),
                ],
            );
            let color_att = [vk::RenderingAttachmentInfo::default()
                .image_view(color_view)
                .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::LOAD)
                .store_op(vk::AttachmentStoreOp::STORE)];
            let depth_att = vk::RenderingAttachmentInfo::default()
                .image_view(depth_view)
                .image_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::LOAD)
                .store_op(vk::AttachmentStoreOp::DONT_CARE);
            let rendering = vk::RenderingInfo::default()
                .render_area(vk::Rect2D { offset: vk::Offset2D { x: 0, y: 0 }, extent })
                .layer_count(1)
                .color_attachments(&color_att)
                .depth_attachment(&depth_att);
            dev.cmd_begin_rendering(cmd, &rendering);
            match pass.record(cmd, 0, extent, state, batch) {
                Ok(s) => stats = s,
                Err(e) => failed = Some(e),
            }
            dev.cmd_end_rendering(cmd);
            d.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[barrier(color, crange, vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL, vk::ImageLayout::TRANSFER_SRC_OPTIMAL, vk::AccessFlags::COLOR_ATTACHMENT_WRITE, vk::AccessFlags::TRANSFER_READ)],
            );
            d.cmd_copy_image_to_buffer(cmd, color, vk::ImageLayout::TRANSFER_SRC_OPTIMAL, down.buffer, &[region(vk::ImageAspectFlags::COLOR)]);
            let to_host = vk::BufferMemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                .dst_access_mask(vk::AccessFlags::HOST_READ)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .buffer(down.buffer)
                .size(vk::WHOLE_SIZE);
            d.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::HOST, vk::DependencyFlags::empty(), &[], &[to_host], &[]);
        })?;
        if let Some(e) = failed {
            return Err(e);
        }
        let rgba = down.read(px * 4)?;
        Ok((Frame { width: w, height: h, rgba }, stats))
    }

    /// The CPU time of [`ParticlePass::record`] for `batch`: `iterations` records (each is a complete pass over the targets; the frame slot's
    /// buffers are reused as in a running game), timed one by one, in milliseconds, sorted. The GPU runs them after the timing.
    pub fn time_record(&mut self, state: &FrameState, batch: &Batch, iterations: usize) -> Result<Vec<f64>, VkError> {
        let extent = self.extent;
        let (color_view, depth_view) = (self.color.view, self.depth.view);
        let (color, depth_t) = (self.color.image, self.depth.image);
        let dev = self.device.clone();
        let pass = &mut self.pass;
        let mut times = Vec::with_capacity(iterations);
        let mut failed = None;
        one_time_submit(&dev, |cmd| unsafe {
            let d = dev.raw();
            let crange = vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).level_count(1).layer_count(1);
            let drange = crange.aspect_mask(vk::ImageAspectFlags::DEPTH);
            let to = |image: vk::Image, range: vk::ImageSubresourceRange, new: vk::ImageLayout, dst: vk::AccessFlags| {
                vk::ImageMemoryBarrier::default()
                    .old_layout(vk::ImageLayout::UNDEFINED)
                    .new_layout(new)
                    .dst_access_mask(dst)
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .image(image)
                    .subresource_range(range)
            };
            d.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TOP_OF_PIPE,
                vk::PipelineStageFlags::ALL_COMMANDS,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[
                    to(color, crange, vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL, vk::AccessFlags::COLOR_ATTACHMENT_READ | vk::AccessFlags::COLOR_ATTACHMENT_WRITE),
                    to(depth_t, drange, vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL, vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_READ | vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE),
                ],
            );
            let color_att = [vk::RenderingAttachmentInfo::default()
                .image_view(color_view)
                .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::DONT_CARE)
                .store_op(vk::AttachmentStoreOp::STORE)];
            let depth_att = vk::RenderingAttachmentInfo::default()
                .image_view(depth_view)
                .image_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::DONT_CARE)
                .store_op(vk::AttachmentStoreOp::DONT_CARE);
            let rendering = vk::RenderingInfo::default()
                .render_area(vk::Rect2D { offset: vk::Offset2D { x: 0, y: 0 }, extent })
                .layer_count(1)
                .color_attachments(&color_att)
                .depth_attachment(&depth_att);
            for _ in 0..iterations {
                dev.cmd_begin_rendering(cmd, &rendering);
                let t = std::time::Instant::now();
                let r = pass.record(cmd, 0, extent, state, batch);
                times.push(t.elapsed().as_secs_f64() * 1000.0);
                dev.cmd_end_rendering(cmd);
                if let Err(e) = r {
                    failed = Some(e);
                    break;
                }
            }
        })?;
        if let Some(e) = failed {
            return Err(e);
        }
        times.sort_by(|a, b| a.total_cmp(b));
        Ok(times)
    }

    /// Renders a dump (its textures must be loaded) over its own background and depth.
    pub fn render_dump(&mut self, dump: &Dump) -> Result<(Frame, RecordStats), VkError> {
        self.render(&dump.before, Some(&dump.depth), &dump.state, &dump.batch)
    }
}

impl Drop for Replay {
    fn drop(&mut self) {
        unsafe {
            let _ = self.device.raw().device_wait_idle();
        }
        self.device.destroy_target(&mut self.color);
        self.device.destroy_target(&mut self.depth);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::particles::data::Shape;

    fn dump() -> Dump {
        let mut lightmap = [0u32; 256];
        lightmap[3] = 0xFF01_0203;
        let mut batch = Batch::default();
        batch.push(TextureSlot::Sheet, Instance::new([1.0, 2.0, 3.0], 0.1, [0.0, 0.5, 0.0, 0.5], [9, 8, 7, 6], Some(48), Shape::Billboard));
        batch.push(TextureSlot::Footprint, Instance::new([4.0, 5.0, 6.0], 0.125, [0.0, 1.0, 0.0, 1.0], [1, 1, 1, 50], None, Shape::Ground));
        Dump {
            width: 2,
            height: 1,
            before: vec![1, 2, 3, 255, 4, 5, 6, 255],
            after: vec![9, 9, 9, 255, 8, 8, 8, 255],
            depth: vec![0.25, 0.75],
            state: FrameState {
                modelview: std::array::from_fn(|i| i as f32),
                projection: std::array::from_fn(|i| -(i as f32)),
                view: View { dx: 1.0, dy: 2.0, dz: 3.0, forwards: 4.0, sideways: 5.0 },
                fog: Fog { mode: FogMode::Linear, start: 6.0, end: 7.0, density: 8.0, color: [0.1, 0.2, 0.3, 0.4], radial: true },
                lightmap,
                current_light: 99,
            },
            batch,
            textures: vec![DumpTexture { slot: TextureSlot::Blocks, width: 1, height: 2, linear: true, rgba: vec![1, 2, 3, 4, 5, 6, 7, 8] }],
        }
    }

    #[test]
    fn a_dump_round_trips() {
        let d = dump();
        assert_eq!(Dump::from_bytes(&d.to_bytes()).unwrap(), d);
    }

    #[test]
    fn a_damaged_dump_is_refused() {
        let bytes = dump().to_bytes();
        assert!(Dump::from_bytes(&bytes[..bytes.len() - 3]).is_err());
        assert!(Dump::from_bytes(b"nope").is_err());
        let mut bad = bytes.clone();
        bad[0] = b'X';
        assert!(Dump::from_bytes(&bad).is_err());
    }

    #[test]
    fn compare_counts_pixels_above_the_tolerance() {
        let a = [10u8, 10, 10, 255, 20, 20, 20, 255, 30, 30, 30, 255, 40, 40, 40, 255];
        let mut b = a;
        b[4] = 22; // +2 in one channel
        b[8] = 33; // +3
        b[15] = 0; // alpha is not compared
        let s = compare(&a, &b, 2);
        assert_eq!((s.pixels, s.differing, s.max), (4, 1, 3));
        assert_eq!(s.percent, 25.0);
        assert_eq!(compare(&a, &b, 0).differing, 2);
        assert_eq!(compare(&a, &a, 0).percent, 0.0);
        assert!((compare(&a, &b, 5).mean - 1.25).abs() < 1e-9);
    }
}
