//! `VkTerrainSink`: the native Vulkan terrain behind the `TerrainSink` of VK8 (slice VK9, `docs/CLIENT_PERF_VULKAN.md` D4; **not vanilla**,
//! an extension). `render_vk::terrain::Terrain` keeps the arenas and does the drawing in the frame loop; this adapter converts the
//! mesher's batches to compact vertices (on the meshing workers when the performance layer is on, else here), hands over the atlas pixels
//! and draws each pass with the camera, fog and lightmap the game set up: inside the GL emulator's frame, at the place where the game draws
//! the pass (VK7b), between the emulated passes of the sky, the entities and the rest.
//!
//! Only built with the cargo feature `vulkan`.

use std::sync::Arc;

use render_gl::TessBuffer;
use render_vk::terrain::{self, CompactLayer, Fog, FogMode, PassParams, Terrain};

use crate::terrain_sink::{FogKind, PassDraw, Prepared, SectionHandle, SectionPreparer, SectionUpload, TerrainSink, LAYERS};

/// `Tesselator` batch of layer `layer` -> compact vertices (what a worker runs). The opaque layer (0) is stored by facing (VK10), the
/// translucent one in the mesher's order.
pub fn compact_batch(layer: usize, b: &TessBuffer) -> CompactLayer {
    terrain::compact_layer(layer, &b.data, b.vertex_count, b.mode, b.textured, b.colored, b.has_brightness)
}

/// The converter the meshing workers run.
struct Preparer;

impl SectionPreparer for Preparer {
    fn prepare(&self, layers: [Option<&TessBuffer>; LAYERS]) -> [Option<Prepared>; LAYERS] {
        let mut layer = 0;
        layers.map(|l| {
            let made = l.map(|b| Arc::new(compact_batch(layer, b)) as Prepared);
            layer += 1;
            made
        })
    }
}

pub struct VkTerrainSink {
    terrain: Arc<Terrain>,
    /// The handles of the pass being queued (kept between frames to spare the allocation).
    handles: Vec<u32>,
    warned: bool,
}

impl VkTerrainSink {
    pub fn new(terrain: Arc<Terrain>) -> VkTerrainSink {
        VkTerrainSink { terrain, handles: Vec::new(), warned: false }
    }
}

fn fog_of(f: &crate::terrain_sink::FogState) -> Fog {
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
        color: f.color,
        radial: f.radial,
    }
}

impl TerrainSink for VkTerrainSink {
    fn upload_section(&mut self, up: &SectionUpload) -> SectionHandle {
        let mut layers: [Option<Arc<CompactLayer>>; LAYERS] = [None, None];
        for (l, slot) in layers.iter_mut().enumerate() {
            *slot = match (up.prepared[l], up.layers[l]) {
                // made on a worker
                (Some(p), _) => match p.clone().downcast::<CompactLayer>() {
                    Ok(c) => Some(c),
                    Err(_) => panic!("a prepared section layer that is not compact vertices"),
                },
                (None, Some(b)) => Some(Arc::new(compact_batch(l, b))),
                (None, None) => None,
            };
        }
        SectionHandle(self.terrain.upload_section(up.key, up.lod, layers))
    }

    fn remove_section(&mut self, key: crate::terrain_sink::SectionKey, handle: SectionHandle) {
        self.terrain.remove_section(key, handle.0);
    }

    fn draw_pass(&mut self, pass: &PassDraw) {
        let Some(view) = pass.view else {
            if !self.warned {
                eprintln!("[client] the native terrain was asked to draw a pass without the camera's view; nothing is drawn");
                self.warned = true;
            }
            return;
        };
        self.handles.clear();
        self.handles.extend(pass.sections.iter().map(|s| s.handle));
        let params = PassParams {
            layer: pass.layer,
            depth_only: pass.depth_only,
            cam: pass.cam,
            proj: view.proj,
            model_view: view.model_view,
            fog: fog_of(&view.fog),
            // `glAlphaFunc(GL_GREATER, 0.1)` (Minecraft.startGame), never changed for the terrain
            alpha_ref: 0.1,
            lightmap: view.lightmap,
        };
        // (no frame in progress, a minimised window: the pass is not drawn, and nothing is queued for a later frame)
        let (terrain, handles) = (&self.terrain, &self.handles);
        render_vk::emu::native_pass(|nf| terrain.draw_pass_in_frame(nf, params, handles));
    }

    fn wants_view(&self) -> bool {
        true
    }

    fn atlas_image(&mut self, width: u32, height: u32, rgba: &[u8]) {
        self.terrain.set_atlas(width, height, rgba.to_vec());
    }

    fn atlas_region(&mut self, x: u32, y: u32, width: u32, height: u32, rgba: &[u8]) {
        self.terrain.atlas_region(x, y, width, height, rgba.to_vec());
    }

    fn mip_levels(&self) -> u32 {
        self.terrain.wanted_mip_levels()
    }

    fn atlas_mipped(&mut self, width: u32, height: u32, mips: &crate::atlas_mip::AtlasMips) {
        let tiles = terrain::AtlasTiles { tile: mips.tile, big: mips.big.clone() };
        self.terrain.set_atlas_mipped(width, height, mips.base.clone(), tiles, mips.levels.clone());
    }

    fn atlas_mip_region(&mut self, r: &crate::atlas_mip::MipRegion) {
        self.terrain.atlas_mip_region(r.level, r.x, r.y, r.w, r.h, r.rgba.clone());
    }

    fn preparer(&self) -> Option<Arc<dyn SectionPreparer>> {
        Some(Arc::new(Preparer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use render_gl::Tesselator;

    /// A batch the way the mesher makes it: a quad through the real `Tesselator`.
    fn batch() -> TessBuffer {
        let mut t = Tesselator::new();
        t.begin();
        t.color_i(10, 20, 30, 255);
        t.brightness(12 << 20 | 5 << 4);
        for (x, y, u, v) in [(1.0, 2.0, 0.25, 0.5), (2.0, 2.0, 0.5, 0.5), (2.0, 3.0, 0.5, 0.75), (1.0, 3.0, 0.25, 0.75)] {
            t.vertex_uv(x, y, 3.0, u, v);
        }
        t.take()
    }

    #[test]
    fn a_tesselator_batch_becomes_compact_vertices_with_the_light_the_mesher_set() {
        let c = compact_batch(0, &batch());
        assert_eq!((c.quads, c.clamped, c.bytes.len()), (1, 0, 4 * terrain::vertex::VERTEX_SIZE));
        let v = terrain::vertex::decode(&c.bytes);
        assert_eq!(v[0].pos, [1.0, 2.0, 3.0]);
        assert_eq!(v[2].uv, [0.5, 0.75]);
        assert_eq!(v[3].rgba, [10, 20, 30, 255]);
        // `Tesselator.brightness(sky << 20 | block << 4)`: the lightmap coordinate is (16 * block light, 16 * sky light)
        assert_eq!(v[1].light, [5 * 16, 12 * 16]);
        assert_eq!(c.facing_mask, terrain::Facing::PosZ.bit());
    }

    #[test]
    fn the_worker_conversion_gives_what_the_sink_would_make_itself() {
        let b = batch();
        let prepared = Preparer.prepare([Some(&b), None]);
        assert!(prepared[1].is_none());
        let c = prepared[0].clone().expect("layer 0 converted").downcast::<CompactLayer>().expect("compact vertices");
        assert_eq!(*c, compact_batch(0, &b));
    }

    #[test]
    fn the_fog_of_the_game_maps_to_the_renderers() {
        let f = crate::terrain_sink::FogState { kind: FogKind::Exp, start: 0.0, end: 0.0, density: 0.1, color: [0.1, 0.2, 0.3], radial: true };
        let g = fog_of(&f);
        assert_eq!((g.mode, g.density, g.color, g.radial), (FogMode::Exp, 0.1, [0.1, 0.2, 0.3], true));
        assert_eq!(fog_of(&crate::terrain_sink::FogState { kind: FogKind::Linear, ..f }).mode, FogMode::Linear);
    }
}
