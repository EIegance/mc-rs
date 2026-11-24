//! `VkTerrainSink`: the native Vulkan terrain behind the `TerrainSink` of VK8 (slice VK9, `docs/CLIENT_PERF_VULKAN.md` D4; **not vanilla**,
//! an extension). `render_vk::terrain::Terrain` keeps the arenas and does the drawing in the frame loop; this adapter converts the
//! mesher's batches to compact vertices (on the meshing workers when the performance layer is on, else here), hands over the atlas pixels
//! and draws each pass with the camera, fog and lightmap the game set up: inside the GL emulator's frame, at the place where the game draws
//! the pass (VK7b), between the emulated passes of the sky, the entities and the rest.
//!
//! EMU-RT2: every call that changes what a pass draws (an upload, a removal, the atlas) and every pass goes into the GL emulator's command
//! stream (`Emu::in_stream`): with `emu_thread` the worker runs them in the order the game made them, between the GL calls made before and
//! after, so the game thread never waits for the worker here. The handles the game keeps are client ids (`Terrain::new_id`), not table
//! slots: the slot is picked when the upload runs. The camera's matrices are the emulator's at `Emu::snapshot_camera` (`set_terrain_view`).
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
    /// The ids of the pass being queued, as bytes (kept between frames to spare the allocation).
    handles: Vec<u8>,
    warned: bool,
    /// RENDER-AUDIT: when the counters line was last made and the audit counters then (the line shows the changes).
    audit_at: std::time::Instant,
    audit_seen: terrain::audit::Summary,
}

impl VkTerrainSink {
    pub fn new(terrain: Arc<Terrain>) -> VkTerrainSink {
        VkTerrainSink { terrain, handles: Vec::new(), warned: false, audit_at: std::time::Instant::now(), audit_seen: terrain::audit::Summary::default() }
    }

    fn warn_no_view(&mut self) {
        if !self.warned {
            eprintln!("[client] the native terrain was asked to draw a pass without the camera's view; nothing is drawn");
            self.warned = true;
        }
    }

    /// Queues the pass whose payload is in `self.handles`: the ids of its sections (4 bytes each, `bits` false) or the bitmap of the window's slots
    /// (`bits` true, see `Terrain::draw_pass_bits_in_frame`).
    #[allow(clippy::too_many_arguments)]
    fn submit(&mut self, view: &crate::terrain_sink::ViewState, layer: usize, depth_only: bool, cam: (f64, f64, f64), no_depth: bool, sorted: bool, bits: bool) {
        let mut params = PassParams {
            layer,
            depth_only,
            cam,
            proj: view.proj,
            model_view: view.model_view,
            fog: fog_of(&view.fog),
            // `glAlphaFunc(GL_GREATER, 0.1)` (Minecraft.startGame), never changed for the terrain
            alpha_ref: 0.1,
            lightmap: view.lightmap,
        };
        let Some(emu) = render_vk::emu::active() else { return };
        let terrain = Arc::clone(&self.terrain);
        // LOD L3: the distant terrain is drawn in the colour passes (the opaque one after the real terrain, the water one before the real water)
        let lod = if depth_only { None } else { crate::lod_draw::pass_hook(&self.terrain) };
        let mip_levels = self.terrain.wanted_mip_levels();
        // (V2-6: the TAAU frame, read here on the game thread: the LOD's level crossfade moves its dither threshold with it)
        let taau_frame = crate::taau::frame_index();
        // (no frame in progress, a minimised window: the pass is not drawn, and nothing is kept for a later frame)
        emu.in_stream_with(&self.handles, move |i, bytes| {
            // the matrices as the game's `glGetFloatv` read them in `set_terrain_view` (`snapshot_camera`, earlier in the stream)
            (params.proj, params.model_view) = i.camera;
            let ids = bytes.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b));
            terrain.set_translucent_no_depth(no_depth || sorted);
            terrain.set_translucent_cull(sorted);
            // (LOD seam: the last real chunk's light ramps toward the distant terrain's; with no distant terrain in this pass the ramp is off)
            terrain.set_seam_rect(lod.as_ref().and_then(|(l, _)| l.seam_rect()));
            i.native_pass(|nf| {
                let draw_lod = |nf: &render_vk::emu::NativeFrame<'_>| {
                    if let Some((l, max_distance)) = &lod {
                        let p = render_vk::lod::DrawParams {
                            layer: params.layer,
                            cam: params.cam,
                            proj: params.proj,
                            model_view: params.model_view,
                            fog: params.fog,
                            lightmap: &params.lightmap,
                            max_distance: *max_distance,
                            mip_levels,
                        };
                        l.set_dither_frame(taau_frame);
                        // (GP-0: the distant terrain's GPU time, apart from the real terrain's)
                        nf.stamp(render_vk::emu::gpass::Pass::Lod, true);
                        let t0 = render_vk::emu::rt_stats::enabled().then(std::time::Instant::now);
                        l.draw_in_frame(nf, &p, terrain.atlas_view());
                        if let Some(t0) = t0 {
                            render_vk::emu::rt_stats::lod_cpu(t0.elapsed().as_nanos() as u64);
                        }
                        nf.stamp(render_vk::emu::gpass::Pass::Lod, false);
                    }
                };
                if params.layer == 1 {
                    draw_lod(nf);
                }
                let layer = params.layer;
                let own = if layer == 0 { render_vk::emu::gpass::Pass::Terrain } else { render_vk::emu::gpass::Pass::Water };
                nf.stamp(own, true);
                if bits {
                    terrain.draw_pass_bits_in_frame(nf, params.clone(), bytes);
                } else {
                    terrain.draw_pass_ids_in_frame(nf, params.clone(), ids);
                }
                nf.stamp(own, false);
                if layer == 0 {
                    draw_lod(nf);
                }
            });
        });
    }

    /// Runs `f` on the terrain at this point of the GL command stream (queued for the emulator's worker with `emu_thread`), or now when there is
    /// no emulator (nothing else draws then).
    fn in_stream(&self, f: impl FnOnce(&Terrain) + Send + 'static) {
        let t = Arc::clone(&self.terrain);
        match render_vk::emu::active() {
            Some(emu) => emu.in_stream(move |_| f(&t)),
            None => f(&t),
        }
    }
}

fn fog_of(f: &crate::terrain_sink::FogState) -> Fog {
    Fog {
        mode: match f.kind {
            _ if render_vk::debug_no_fog() => FogMode::Off,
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
        let draws = layers.each_ref().map(Terrain::layer_draws);
        let id = if draws.contains(&true) { self.terrain.new_id() } else { 0 };
        let (key, lod) = (up.key, up.lod);
        self.in_stream(move |t| t.upload_section_id(id, key, lod, layers));
        SectionHandle(draws.map(|d| if d { id } else { 0 }))
    }

    fn remove_section(&mut self, key: crate::terrain_sink::SectionKey, handle: SectionHandle) {
        // (both layers of a section have the same id; [0, 0] is a section that draws nothing: there is nothing to remove)
        let id = handle.0[0].max(handle.0[1]);
        if id == 0 {
            return;
        }
        self.in_stream(move |t| t.remove_section_id(key, id));
        self.terrain.free_id(id);
    }

    fn resort_translucent(&mut self, key: crate::terrain_sink::SectionKey, handle: SectionHandle, buf: &TessBuffer, prepared: Option<&Prepared>) -> SectionHandle {
        // (the same id: the quads go to the place the layer has, in their new order)
        let id = handle.0[1];
        if id == 0 {
            return handle;
        }
        let layer = match prepared.map(|p| p.clone().downcast::<CompactLayer>()) {
            Some(Ok(c)) => c,
            _ => Arc::new(compact_batch(1, buf)),
        };
        self.in_stream(move |t| t.resort_section_id(id, key, layer));
        handle
    }

    fn draw_pass(&mut self, pass: &PassDraw) {
        let Some(view) = pass.view else {
            self.warn_no_view();
            return;
        };
        self.handles.clear();
        // (SOD-6: a ghost keeps its place for the order of the regions, `render_vk::terrain::GHOST`)
        crate::frame_log::span("t_handles", || self.handles.extend(pass.sections.iter().flat_map(|s| (s.handle | if s.ghost { terrain::GHOST } else { 0 }).to_le_bytes())));
        self.submit(view, pass.layer, pass.depth_only, pass.cam, pass.no_depth_write, pass.sorted, false);
    }

    fn wants_slot_table(&self) -> bool {
        true
    }

    fn set_slot_lists(&mut self, reset: Option<usize>, changes: &[crate::terrain_sink::SlotLists]) {
        let changes: Vec<(u32, [u32; 2])> = changes.iter().map(|c| (c.slot, c.lists)).collect();
        self.in_stream(move |t| t.set_slot_ids(reset, &changes));
    }

    fn draw_pass_bits(&mut self, pass: &crate::terrain_sink::PassBits) {
        let Some(view) = pass.view else {
            self.warn_no_view();
            return;
        };
        self.handles.clear();
        self.handles.extend(pass.bits.iter().flat_map(|w| w.to_le_bytes()));
        self.submit(view, pass.layer, pass.depth_only, pass.cam, false, false, true);
    }

    fn wants_view(&self) -> bool {
        true
    }

    fn wants_ghosts(&self, layer: usize, depth_only: bool) -> bool {
        self.terrain.ghosts_needed(layer, depth_only)
    }

    fn atlas_image(&mut self, width: u32, height: u32, rgba: &[u8]) {
        let rgba = rgba.to_vec();
        self.in_stream(move |t| t.set_atlas(width, height, rgba));
    }

    fn atlas_region(&mut self, x: u32, y: u32, width: u32, height: u32, rgba: &[u8]) {
        let rgba = rgba.to_vec();
        self.in_stream(move |t| t.atlas_region(x, y, width, height, rgba));
    }

    fn atlas_emissive(&mut self, mask: &crate::shine::EmissiveMask) {
        let (w, h, levels) = (mask.width, mask.height, mask.levels.clone());
        self.in_stream(move |t| t.set_emissive_mask(w, h, levels));
    }

    fn atlas_opaque(&mut self, width: u32, height: u32, rects: &[[i32; 4]]) {
        // (for the meshing workers, which read it as they convert a section: not queued in the emulator's stream)
        terrain::solid::set_map(Some(Arc::new(terrain::solid::SolidMap::new(width as i32, height as i32, rects))));
    }

    fn mip_levels(&self) -> u32 {
        self.terrain.wanted_mip_levels()
    }

    fn atlas_mipped(&mut self, width: u32, height: u32, mips: &crate::atlas_mip::AtlasMips) {
        let tiles = terrain::AtlasTiles { tile: mips.tile, big: mips.big.clone() };
        let (base, levels) = (mips.base.clone(), mips.levels.clone());
        self.in_stream(move |t| t.set_atlas_mipped(width, height, base, tiles, levels));
    }

    fn atlas_mip_region(&mut self, r: &crate::atlas_mip::MipRegion) {
        let (level, x, y, w, h, rgba) = (r.level, r.x, r.y, r.w, r.h, r.rgba.clone());
        self.in_stream(move |t| t.atlas_mip_region(level, x, y, w, h, rgba));
    }

    fn set_dyn_lights(&mut self, lights: &[crate::dyn_lights::Source]) {
        let lights: Vec<terrain::DynLight> =
            lights.iter().map(|s| terrain::DynLight { pos: s.pos, level: s.level, cone: s.cone.map(|c| terrain::dynlight::Cone { dir: c.dir, reach: c.reach }) }).collect();
        let curve = crate::dyn_lights::curve().packed();
        let set = (!lights.is_empty()).then(|| Arc::new(terrain::DynLights::new(&lights).with_curve(curve)));
        self.in_stream(move |t| t.set_dyn_lights(set));
    }

    fn preparer(&self) -> Option<Arc<dyn SectionPreparer>> {
        Some(Arc::new(Preparer))
    }

    fn set_section_range(&mut self, min_sy: i32, count: i32) {
        terrain::set_world_y(min_sy * 16, (min_sy + count) * 16);
    }

    fn take_audit(&mut self) -> Option<crate::terrain_sink::SinkAudit> {
        let r = self.terrain.take_audit();
        let counters = (self.audit_at.elapsed() >= std::time::Duration::from_secs(1)).then(|| {
            let (now, was) = (self.terrain.audit_summary(), self.audit_seen);
            let st = self.terrain.ended_frame_stats();
            let f = &st.frame;
            self.audit_at = std::time::Instant::now();
            self.audit_seen = now;
            format!(
                "ids listed {} lost {} | book {} sections {} regions, scan {} faults {} healed {} | pending {} ({} frames) deferred {} failed {} stuck {} | last frame: gpu listed {} regions {} out {} cpu drawn {}/{} up {} B",
                now.listed - was.listed,
                now.lost_listed - was.lost_listed,
                st.sections,
                st.regions,
                now.scanned,
                now.book_faults - was.book_faults,
                now.entries_healed - was.entries_healed,
                now.pending,
                now.pending_frames,
                now.deferred_uploads - was.deferred_uploads,
                now.transfer_failures - was.transfer_failures,
                now.stuck - was.stuck,
                f.gpu_listed,
                f.gpu_regions,
                f.regions_culled,
                f.drawn,
                f.listed,
                st.uploaded_bytes
            )
        });
        (!r.lost.is_empty() || !r.lines.is_empty() || counters.is_some()).then_some(crate::terrain_sink::SinkAudit { lost: r.lost, lines: r.lines, counters })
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
