//! The Vulkan particle sink (VK12, feature `vulkan`): the manager's instances become `render-vk`'s 44-byte records in one [`Batch`]
//! (lit particles first, then layers 0 to 2, with the texture slot of each run); `flush` marks the batch complete. The frame integration
//! (the emulator's frame, VK6 / VK7) takes the batch from the shared queue where vanilla draws the particles (after the entities, before the
//! block entities) and gives it to `render_vk::particles::ParticlePass::record` with the frame's state (matrices, fog, lightmap).
//!
//! Install: `let (sink, queue) = VkParticleSink::new(); manager.sink = Box::new(sink);` once the renderer is Vulkan. The sink looks up the
//! cell light once per tick (`caches_light`).

use super::fx::ViewVectors;
use super::sink::{LayerBatch, ParticleInstance, ParticleSink, Shape};
use crate::atlas::Atlas;
use crate::Ctx;
use render_vk::particles::{Batch, Instance, Shape as VkShape, TextureSlot, View};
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
    /// The complete pass' batch and view, leaving the queue empty; None while no pass is complete.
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

#[cfg(test)]
mod tests {
    use super::*;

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
