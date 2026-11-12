//! The Vulkan particle sink (VK12, feature `vulkan`): the manager's instances become `render-vk`'s 44-byte records in one [`Batch`]
//! (lit particles first, then layers 0 to 2, with the texture slot of each run); `flush` marks the batch complete. The frame integration
//! (the emulator's frame, VK6 / VK7) takes the batch from the shared queue where vanilla draws the particles (after the entities and the block entities, before the
//! water) and gives it to `render_vk::particles::ParticlePass::record` with the frame's state (matrices, fog, lightmap).
//!
//! Install: `let (sink, queue) = VkParticleSink::new(); manager.sink = Box::new(sink);` once the renderer is Vulkan. The sink looks up the
//! cell light once per tick (`caches_light`).
//!
//! VK7b: [`NativeParticleSink`] is the frame integration. It keeps the same batch, and at `flush` (where vanilla's `render` ends: after the
//! entities and the block entities) records `render_vk::particles::ParticlePass` into the GL emulator's frame with the camera, fog and
//! lightmap the game gives it (`set_view`).

use super::fx::ViewVectors;
use super::sink::{LayerBatch, ParticleInstance, ParticleSink, Shape};
use crate::atlas::Atlas;
use crate::terrain_sink::{FogKind, FogState, ViewState};
use crate::Ctx;
use render_gl::gl;
use render_vk::particles::{Batch, Fog, FogMode, FrameState, Instance, ParticlePass, RunBlend, Shape as VkShape, TextureSlot, View};
use render_vk::terrain::Terrain;
use std::sync::{Arc, Mutex};

/// What the sink hands to the frame: the particles of the last complete pass, and the billboard vectors they were built with.
#[derive(Default)]
pub struct Queue {
    pub batch: Batch,
    pub view: Option<View>,
    /// The sink's `flush` ran for `batch` (a complete pass); `take` clears it.
    pub complete: bool,
    /// Passes flushed so far.
    pub passes: u64,
}

impl Queue {
    /// The complete pass' batch and view, leaving the queue empty; None while no pass is complete (the export sink's consumer; the native
    /// sink keeps its own batch).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn take(&mut self) -> Option<(Batch, View)> {
        if !self.complete {
            return None;
        }
        self.complete = false;
        let view = self.view.take()?;
        Some((std::mem::take(&mut self.batch), view))
    }
}

pub type SharedQueue = Arc<Mutex<Queue>>;

pub struct VkParticleSink {
    queue: SharedQueue,
    /// Textures of the lit particles that have no slot, each reported once.
    reported: Vec<&'static str>,
}

impl VkParticleSink {
    pub fn new() -> (VkParticleSink, SharedQueue) {
        let queue: SharedQueue = Arc::default();
        (VkParticleSink { queue: queue.clone(), reported: Vec::new() }, queue)
    }

    fn push(&mut self, slot: TextureSlot, view: ViewVectors, inst: &ParticleInstance) {
        let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        if q.complete {
            // the previous pass was never taken: this one replaces it
            q.batch.clear();
            q.complete = false;
        }
        q.view = Some(view_of(view));
        q.batch.push(slot, convert(inst));
    }
}

fn view_of(v: ViewVectors) -> View {
    View { dx: v.dx, dy: v.dy, dz: v.dz, forwards: v.forwards, sideways: v.sideways }
}

/// An instance as the GPU gets it.
pub fn convert(i: &ParticleInstance) -> Instance {
    Instance::new(i.pos, i.half, i.uv, i.color, i.light, match i.shape {
        Shape::Billboard => VkShape::Billboard,
        Shape::Ground => VkShape::Ground,
    })
}

/// The texture slot of a layer (0 the sheet, 1 the blocks atlas, 2 the items atlas).
pub fn layer_slot(layer: usize) -> TextureSlot {
    match layer {
        0 => TextureSlot::Sheet,
        1 => TextureSlot::Blocks,
        _ => TextureSlot::Items,
    }
}

/// The slot of a lit particle's own texture (`Surface::Own`).
pub fn own_slot(path: &str) -> Option<TextureSlot> {
    if path.ends_with("explosion.png") {
        Some(TextureSlot::Explosion)
    } else if path.ends_with("footprint.png") {
        Some(TextureSlot::Footprint)
    } else {
        None
    }
}

impl ParticleSink for VkParticleSink {
    fn caches_light(&self) -> bool {
        true
    }

    fn begin_layer(&mut self, _ctx: &mut Ctx, _layer: usize, _atlas_tex: u32, _atlas: &Atlas) {}

    fn draw_layer(&mut self, _ctx: &mut Ctx, batch: &LayerBatch) {
        let slot = layer_slot(batch.layer);
        for inst in batch.instances {
            self.push(slot, batch.view, inst);
        }
    }

    fn end_layer(&mut self, _ctx: &mut Ctx, _layer: usize) {}

    fn draw_lit(&mut self, _ctx: &mut Ctx, texture: Option<&'static str>, view: ViewVectors, inst: Option<&ParticleInstance>) {
        let (Some(path), Some(inst)) = (texture, inst) else { return };
        match own_slot(path) {
            Some(slot) => self.push(slot, view, inst),
            None => {
                if !self.reported.contains(&path) {
                    self.reported.push(path);
                    eprintln!("particle texture {path}: no Vulkan slot, not drawn");
                }
            }
        }
    }

    fn flush(&mut self, _ctx: &mut Ctx) {
        let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        q.passes += 1;
        if !q.batch.is_empty() {
            q.complete = true;
        }
    }
}

/// The pass and what it holds, shared by the sinks of successive managers (a world closes and another opens; the pass lives as long as the
/// renderer).
///
/// EMU-RT2: the pass is recorded, and its textures are changed, at their place in the GL emulator's command stream (`Emu::in_stream`): with
/// `emu_thread` on the worker, after the GL calls made before and before those made after. What the game thread decides (which textures it
/// has handed over) is `sent`; what the pass has (the blocks atlas it samples) is `pass`'s.
pub struct NativeShared {
    pub pass: Mutex<PassSide>,
    /// What each slot's texture was handed over from (a key); None: not yet. The game thread's: a changed key makes it again.
    sent: Mutex<[Option<u64>; TextureSlot::COUNT]>,
    /// Emptied batches back from the stream, for the next pass.
    spare: Mutex<Vec<Batch>>,
}

/// What the stream's commands touch: the pass, the key of the blocks texture it samples (the terrain's atlas or a copy), the failures
/// reported.
pub struct PassSide {
    pub pass: ParticlePass,
    blocks: Option<u64>,
    reported: [bool; TextureSlot::COUNT],
    failed: bool,
}

impl NativeShared {
    pub fn new(pass: ParticlePass) -> NativeShared {
        NativeShared {
            pass: Mutex::new(PassSide { pass, blocks: None, reported: [false; TextureSlot::COUNT], failed: false }),
            sent: Mutex::new([None; TextureSlot::COUNT]),
            spare: Mutex::new(Vec::new()),
        }
    }

    fn sent(&self) -> std::sync::MutexGuard<'_, [Option<u64>; TextureSlot::COUNT]> {
        self.sent.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The pass' side under its lock.
fn side(shared: &NativeShared) -> std::sync::MutexGuard<'_, PassSide> {
    shared.pass.lock().unwrap_or_else(|e| e.into_inner())
}

/// The resources were reloaded (a pack was switched): every texture is made again at its next use.
pub fn forget_textures(shared: &SharedNative) {
    *shared.sent() = [None; TextureSlot::COUNT];
    let s = Arc::clone(shared);
    in_stream(move || side(&s).blocks = None);
}

pub type SharedNative = Arc<NativeShared>;

/// Runs `f` at this point of the GL command stream: queued for the emulator's worker with `emu_thread`, else now; now when there is no
/// emulator.
fn in_stream(f: impl FnOnce() + Send + 'static) {
    match render_vk::emu::active() {
        Some(emu) => emu.in_stream(move |_| f()),
        None => f(),
    }
}

/// The particle pass' fog from the game's.
pub fn fog_of(f: &FogState) -> Fog {
    Fog {
        mode: match f.kind {
            FogKind::Off => FogMode::Off,
            FogKind::Linear => FogMode::Linear,
            FogKind::Exp => FogMode::Exp,
            FogKind::Curve => FogMode::Curve,
        },
        start: f.start,
        end: f.end,
        density: f.density,
        color: [f.color[0], f.color[1], f.color[2], 1.0],
        radial: f.radial,
    }
}

/// The lightmap coordinate a vertex without its own takes, from the unit's current texture coordinate: `(sky << 16) | block` in the
/// `Tesselator.brightness` packing (the footprint).
pub fn current_light_of(c: [f32; 4]) -> u32 {
    ((c[1] as i32 as u32 & 0xFFFF) << 16) | (c[0] as i32 as u32 & 0xFFFF)
}

/// Uploads `rgba` as `slot`'s texture in the stream ([`upload_now`]).
fn upload_in_stream(shared: &SharedNative, slot: TextureSlot, width: u32, height: u32, rgba: Vec<u8>, blocks_key: Option<u64>) {
    let s = Arc::clone(shared);
    in_stream(move || upload_now(&s, slot, width, height, &rgba, blocks_key));
}

/// Uploads `rgba` as `slot`'s texture now (a command of the stream; it must not queue another); a failure is reported once and hands the
/// slot back (the game thread tries again at its next use).
fn upload_now(s: &NativeShared, slot: TextureSlot, width: u32, height: u32, rgba: &[u8], blocks_key: Option<u64>) {
    let mut p = side(s);
    match p.pass.upload_texture(slot, width, height, rgba, false) {
        Ok(()) => {
            if let Some(k) = blocks_key {
                p.blocks = Some(k);
            }
        }
        Err(e) => {
            if !std::mem::replace(&mut p.reported[slot.index()], true) {
                eprintln!("[client] particle texture {slot:?} ({e}): not available, its particles are not drawn");
            }
            drop(p);
            s.sent()[slot.index()] = None;
        }
    }
}

/// The Vulkan sink of the frame integration (VK7b; `particle_path=native`).
pub struct NativeParticleSink {
    shared: SharedNative,
    /// The native terrain, whose atlas the block particles sample (None: the sink uploads its own copy).
    terrain: Option<Arc<Terrain>>,
    batch: Batch,
    vectors: Option<View>,
    view: Option<ViewState>,
    /// Texture paths already reported as missing.
    reported: Vec<String>,
}

impl NativeParticleSink {
    pub fn new(shared: SharedNative, terrain: Option<Arc<Terrain>>) -> NativeParticleSink {
        NativeParticleSink { shared, terrain, batch: Batch::default(), vectors: None, view: None, reported: Vec::new() }
    }

    fn push(&mut self, slot: TextureSlot, view: ViewVectors, inst: &ParticleInstance) {
        self.vectors = Some(view_of(view));
        self.batch.push(slot, convert(inst));
    }

    fn report(&mut self, what: &str) {
        if !self.reported.iter().any(|r| r == what) {
            eprintln!("[client] particle texture {what}: not available, its particles are not drawn");
            self.reported.push(what.to_string());
        }
    }

    /// `slot`'s texture from the PNG at `path` (once).
    fn ensure_png(&mut self, ctx: &mut Ctx, slot: TextureSlot, path: &str) {
        if self.shared.sent()[slot.index()].is_some() {
            return;
        }
        let Some(img) = ctx.res.get(path).ok().and_then(|b| render_gl::Image::decode_png(&b).ok()) else {
            self.report(path);
            return;
        };
        self.upload(slot, img.width, img.height, img.rgba, 0);
    }

    fn upload(&mut self, slot: TextureSlot, width: u32, height: u32, rgba: Vec<u8>, key: u64) {
        self.shared.sent()[slot.index()] = Some(key);
        upload_in_stream(&self.shared, slot, width, height, rgba, (slot == TextureSlot::Blocks).then_some(key));
    }

    /// The blocks atlas: the terrain's own image where there is one (it follows the animated sprites), else the first frames. Whether the
    /// terrain's atlas is ready is known in the stream (its upload is there too): a copy of the first frames goes along the first time.
    fn ensure_blocks(&mut self, atlas: &Atlas) {
        let first = {
            let mut sent = self.shared.sent();
            let first = sent[TextureSlot::Blocks.index()].is_none();
            sent[TextureSlot::Blocks.index()].get_or_insert(0);
            first
        };
        let Some(terrain) = self.terrain.clone() else {
            if first {
                let img = atlas.first_frames_image();
                upload_in_stream(&self.shared, TextureSlot::Blocks, img.width, img.height, img.rgba.clone(), Some(0));
            }
            return;
        };
        let copy = first.then(|| {
            let img = atlas.first_frames_image();
            (img.width, img.height, img.rgba.clone())
        });
        let s = Arc::clone(&self.shared);
        in_stream(move || {
            let mut p = side(&s);
            if let Some((view, generation)) = terrain.atlas_view() {
                let key = 1 << 32 | generation;
                if p.blocks != Some(key) {
                    match p.pass.set_external_texture(TextureSlot::Blocks, view, false) {
                        Ok(()) => p.blocks = Some(key),
                        Err(e) => {
                            if !std::mem::replace(&mut p.reported[TextureSlot::Blocks.index()], true) {
                                eprintln!("[client] particle texture the blocks atlas ({e}): not available, its particles are not drawn");
                            }
                        }
                    }
                }
                return;
            }
            // (the terrain's atlas is not drawn yet: a copy of the first frames, once)
            if p.blocks.is_none() {
                if let Some((w, h, rgba)) = copy {
                    drop(p);
                    upload_now(&s, TextureSlot::Blocks, w, h, &rgba, Some(0));
                }
            }
        });
    }
}

impl ParticleSink for NativeParticleSink {
    fn caches_light(&self) -> bool {
        true
    }

    fn wants_view(&self) -> bool {
        true
    }

    fn set_view(&mut self, view: &ViewState) {
        self.view = Some(view.clone());
    }

    fn begin_layer(&mut self, ctx: &mut Ctx, layer: usize, _atlas_tex: u32, atlas: &Atlas) {
        match layer {
            0 => self.ensure_png(ctx, TextureSlot::Sheet, "textures/particle/particles.png"),
            1 => self.ensure_blocks(atlas),
            _ => {}
        }
    }

    fn draw_layer(&mut self, ctx: &mut Ctx, batch: &LayerBatch) {
        let slot = layer_slot(batch.layer);
        if slot == TextureSlot::Items && self.shared.sent()[slot.index()].is_none() {
            // (built by `bind_atlas_sprite` just before)
            if let Some(img) = ctx.atlases[1].as_ref().map(|(a, _)| a.first_frames_image()) {
                let (w, h, rgba) = (img.width, img.height, img.rgba.clone());
                self.upload(slot, w, h, rgba, 0);
            }
        }
        for inst in batch.instances {
            self.push(slot, batch.view, inst);
        }
    }

    fn end_layer(&mut self, _ctx: &mut Ctx, _layer: usize) {}

    fn draw_lit(&mut self, ctx: &mut Ctx, texture: Option<&'static str>, view: ViewVectors, inst: Option<&ParticleInstance>) {
        let (Some(path), Some(inst)) = (texture, inst) else { return };
        match own_slot(path) {
            Some(slot) => {
                self.ensure_png(ctx, slot, path);
                self.push(slot, view, inst);
            }
            None => self.report(path),
        }
    }

    fn draw_content(&mut self, ctx: &mut Ctx, batch: &crate::atmos_client::ContentBatch) {
        use crate::atmos_client::Sheet;
        if batch.particles.is_empty() {
            return;
        }
        if batch.particles.iter().any(|p| p.sheet == Sheet::Vanilla) {
            self.ensure_png(ctx, TextureSlot::Sheet, "textures/particle/particles.png");
        }
        if let Some((generation, atlas)) = batch.atlas {
            // (the atlas image goes up once per generation; `forget_textures` makes it again after a resource reload)
            if !atlas.rgba.is_empty() && self.shared.sent()[TextureSlot::Content.index()] != Some(generation) {
                self.upload(TextureSlot::Content, crate::atmos_client::ATLAS_SIZE, crate::atmos_client::ATLAS_SIZE, atlas.rgba.clone(), generation);
            }
        }
        self.vectors = Some(view_of(batch.view));
        for p in batch.particles {
            let slot = match p.sheet {
                Sheet::Vanilla => TextureSlot::Sheet,
                Sheet::Content => TextureSlot::Content,
            };
            let inst = Instance::new(p.pos, p.half, p.uv, p.color, Some(p.light), VkShape::Billboard);
            let inst = if p.rot != 0.0 { inst.with_rotation(p.rot) } else { inst };
            self.batch.push_blend(slot, if p.additive { RunBlend::Additive } else { RunBlend::Alpha }, inst);
        }
    }

    fn flush(&mut self, _ctx: &mut Ctx) {
        let (vectors, view) = (self.vectors.take(), self.view.take());
        let (Some(vectors), Some(vs)) = (vectors, view) else {
            self.batch.clear();
            return;
        };
        if self.batch.is_empty() {
            return;
        }
        let mut state = FrameState {
            modelview: vs.model_view,
            projection: vs.proj,
            view: vectors,
            fog: fog_of(&vs.fog),
            lightmap: vs.lightmap,
            current_light: 0,
        };
        // unit 1's current texture coordinate (the lightmap coordinate of a particle without its own): the GL calls of the read, the value
        // read on the emulator's side where `glGetFloatv(GL_CURRENT_TEXTURE_COORDS)` would have read it (unit 1 is the client unit in between;
        // the switch back to unit 0 changes no coordinate), so the stream holds no sync point (EMU-RT2)
        unsafe {
            gl::ClientActiveTexture(gl::TEXTURE1);
            gl::ClientActiveTexture(gl::TEXTURE0);
        }
        let Some(emu) = render_vk::emu::active() else {
            self.batch.clear();
            return;
        };
        let spare = self.shared.spare.lock().unwrap_or_else(|e| e.into_inner()).pop().unwrap_or_default();
        let mut batch = std::mem::replace(&mut self.batch, spare);
        let s = Arc::clone(&self.shared);
        // (no frame in progress, a minimised window: the pass is not drawn)
        emu.in_stream(move |i| {
            let t = i.st.texcoord[1];
            state.current_light = current_light_of([t[0], t[1], 0.0, 1.0]);
            let r = i.native_pass(|nf| {
                nf.stamp(render_vk::emu::gpass::Pass::Particles, true);
                let r = side(&s).pass.record_samples(nf.cmd, nf.target.slot, nf.target.extent, nf.target.samples, &state, &batch);
                nf.stamp(render_vk::emu::gpass::Pass::Particles, false);
                r
            });
            if let Some(Err(e)) = r {
                let mut p = side(&s);
                if !std::mem::replace(&mut p.failed, true) {
                    eprintln!("[client] the particle pass failed: {e}");
                }
            }
            batch.clear();
            let mut spare = s.spare.lock().unwrap_or_else(|e| e.into_inner());
            if spare.len() < 2 {
                spare.push(batch);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fog_of_the_game_maps_to_the_particle_pass() {
        let f = FogState { kind: FogKind::Linear, start: 10.0, end: 40.0, density: 0.0, color: [0.1, 0.2, 0.3], radial: true };
        let g = fog_of(&f);
        assert_eq!((g.mode, g.start, g.end, g.color, g.radial), (FogMode::Linear, 10.0, 40.0, [0.1, 0.2, 0.3, 1.0], true));
        assert_eq!(fog_of(&FogState { kind: FogKind::Exp, density: 0.1, ..f }).mode, FogMode::Exp);
        assert_eq!(fog_of(&FogState { kind: FogKind::Off, ..f }).mode, FogMode::Off);
    }

    #[test]
    fn the_current_texture_coordinate_packs_as_the_tesselators_brightness() {
        // block light 5 * 16 = 80 in x, sky light 12 * 16 = 192 in y (`set_lightmap_coords`)
        assert_eq!(current_light_of([80.0, 192.0, 0.0, 1.0]), 192 << 16 | 80);
        assert_eq!(current_light_of([0.0, 0.0, 0.0, 1.0]), 0);
        assert_eq!(current_light_of([240.0, 240.0, 0.0, 1.0]), 240 << 16 | 240);
    }

    fn inst(x: f32, light: Option<i32>, shape: Shape) -> ParticleInstance {
        ParticleInstance { pos: [x, 2.0, 3.0], half: 0.2, uv: [0.1, 0.2, 0.3, 0.4], color: [1, 2, 3, 4], light, shape, normal_up: false }
    }

    fn vv() -> ViewVectors {
        ViewVectors { dx: 1.0, dy: 2.0, dz: 3.0, forwards: 4.0, sideways: 5.0 }
    }

    #[test]
    fn an_instance_converts_field_for_field() {
        let a = convert(&inst(1.5, Some(0x00A0_0030), Shape::Billboard));
        assert_eq!((a.pos, a.half, a.uv, a.color), ([1.5, 2.0, 3.0], 0.2, [0.1, 0.2, 0.3, 0.4], [1, 2, 3, 4]));
        assert_eq!((a.shape(), a.own_light()), (VkShape::Billboard, Some(0x00A0_0030)));
        let g = convert(&inst(0.0, None, Shape::Ground));
        assert_eq!((g.shape(), g.own_light()), (VkShape::Ground, None));
    }

    #[test]
    fn the_slots_follow_the_layers_and_the_own_textures() {
        assert_eq!([0, 1, 2].map(layer_slot), [TextureSlot::Sheet, TextureSlot::Blocks, TextureSlot::Items]);
        assert_eq!(own_slot("textures/entity/explosion.png"), Some(TextureSlot::Explosion));
        assert_eq!(own_slot("textures/particle/footprint.png"), Some(TextureSlot::Footprint));
        assert_eq!(own_slot("textures/particle/other.png"), None);
    }

    #[test]
    fn a_queue_hands_over_only_a_complete_pass_once() {
        let (mut sink, queue) = VkParticleSink::new();
        sink.push(TextureSlot::Blocks, vv(), &inst(1.0, Some(5), Shape::Billboard));
        sink.push(TextureSlot::Blocks, vv(), &inst(2.0, Some(5), Shape::Billboard));
        sink.push(TextureSlot::Footprint, vv(), &inst(3.0, None, Shape::Ground));
        assert!(queue.lock().unwrap().take().is_none(), "not flushed yet");
        {
            let mut q = queue.lock().unwrap();
            q.passes += 1;
            q.complete = true;
        }
        let (batch, view) = queue.lock().unwrap().take().expect("complete");
        assert_eq!(batch.len(), 3);
        assert_eq!(batch.runs.len(), 2);
        assert_eq!((view.dx, view.sideways), (1.0, 5.0));
        assert!(queue.lock().unwrap().take().is_none(), "taken once");
        // an untaken pass is replaced by the next one
        sink.push(TextureSlot::Sheet, vv(), &inst(1.0, Some(5), Shape::Billboard));
        queue.lock().unwrap().complete = true;
        sink.push(TextureSlot::Sheet, vv(), &inst(9.0, Some(5), Shape::Billboard));
        let q = queue.lock().unwrap();
        assert_eq!((q.batch.len(), q.complete), (1, false));
        assert_eq!(q.batch.instances[0].pos[0], 9.0);
    }
}
