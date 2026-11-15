//! The terrain sink (slice VK8): where a compiled section goes to be drawn, and where the visible sections of one layer are
//! drawn from. `WorldRenderer` (window, sort, visibility, occlusion masks, F3 counts) decides *what* is drawn and in which
//! order; the sink decides *how*. [`GlTerrainSink`] is the vanilla renderer: one display list per section and layer, drawn
//! with `glCallLists` per 1024-block render origin (`RenderChunk.compile`, `ChunkRenderer`). The native Vulkan path (VK9, design D4
//! in `docs/CLIENT_PERF_VULKAN.md`) is the second implementation: regions, arenas and a section table behind the same three calls.
//!
//! D4's shape is carried by the data, not by code yet: [`SectionUpload::lod`] and [`SectionDraw::lod`] are the section table's
//! level field (always 0: a coarser mesh would be another upload of the same key with `lod > 0`), and [`SectionDraw::origin`]
//! lets a sink derive the region (8 x 8 columns x 16 sections) itself.

use render_gl::{gl, TessBuffer, Texture};
use std::any::Any;
use std::sync::Arc;

/// Section coordinates (chunk x, section y, chunk z).
pub type SectionKey = (i32, i32, i32);

/// Number of layers a section has (0 opaque and cut-out, 1 translucent).
pub const LAYERS: usize = 2;

/// What a sink returns for an uploaded section: one opaque name per layer, 0 for a layer that drew nothing. The renderer keeps
/// the name per slot and hands it back in [`SectionDraw::handle`] and [`TerrainSink::remove_section`]. For the GL sink it is the
/// display list; a native sink may use a section table index.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SectionHandle(pub [u32; LAYERS]);

/// What a sink made of a batch on a meshing worker (the native sink's compact vertices): opaque to the renderer, handed back in
/// [`SectionUpload::prepared`].
pub type Prepared = Arc<dyn Any + Send + Sync>;

/// Converts the batches of a compiled section on the meshing worker that made them (`mesh_ahead`), so the main thread only copies the
/// result. Pure: it must not touch any GL or Vulkan state.
#[allow(dead_code)] // used by the performance layer's workers and the native sink
pub trait SectionPreparer: Send + Sync {
    fn prepare(&self, layers: [Option<&TessBuffer>; LAYERS]) -> [Option<Prepared>; LAYERS];
}

/// One section to upload: the tesselated batch of each layer that drew something.
pub struct SectionUpload<'a> {
    pub key: SectionKey,
    /// The level of detail of this mesh (0: the vanilla one).
    #[allow(dead_code)] // read by the native sink
    pub lod: u8,
    pub layers: [Option<&'a TessBuffer>; LAYERS],
    /// What the sink's [`SectionPreparer`] made of the layers on a worker, if it did.
    #[allow(dead_code)] // read by the native sink
    pub prepared: [Option<&'a Prepared>; LAYERS],
}

/// `glFogi(GL_FOG_MODE, ..)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FogKind {
    Off,
    Linear,
    Exp,
    /// VK-FOG (not vanilla, the Vulkan renderer only): linear from 0 to `end`, the amount from the custom fog curve.
    Curve,
}

/// The fog the game set up (`GameRenderer.setupFog`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FogState {
    pub kind: FogKind,
    pub start: f32,
    pub end: f32,
    pub density: f32,
    pub color: [f32; 3],
    /// `GL_NV_fog_distance`'s `GL_EYE_RADIAL_NV`: the fog distance is the distance from the eye, not the depth.
    pub radial: bool,
}

/// The GL state of a terrain pass that a sink without a GL context cannot read back: the world camera's matrices, the fog and the
/// lightmap. Only built for a sink that [`wants_view`](TerrainSink::wants_view).
#[derive(Clone, Debug, PartialEq)]
pub struct ViewState {
    pub proj: [f32; 16],
    pub model_view: [f32; 16],
    pub fog: FogState,
    /// 16 x 16 ARGB, row = sky light, column = block light.
    pub lightmap: [u32; 256],
}

/// One visible section of a pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SectionDraw {
    /// The handle of this pass' layer (never 0).
    pub handle: u32,
    /// The section's origin in blocks, as its window slot holds it now.
    pub origin: (i32, i32, i32),
    #[allow(dead_code)] // reserved for the LOD sections of the native sink (VK11)
    pub lod: u8,
    /// SOD-6: the section graph left this section out (`section_graph`): it draws nothing, but keeps its place in the pass' order. The
    /// order of the groups a sink draws one after the other (the GL sink's render origins, the native sink's regions) is the order in
    /// which their first section appears, and two coplanar quads of different groups tie in depth, where the later group wins a pixel:
    /// so a ghost still makes its group appear where it would have.
    pub ghost: bool,
}

/// One pass: a layer of the visible sections in the order `WorldRenderer.sortedChunks` gives (nearest first).
pub struct PassDraw<'a> {
    #[allow(dead_code)] // read by the native sink (the pipeline is picked by it)
    pub layer: usize,
    /// Colour writes are off (`glColorMask(false, ..)`): the depth-only pass of fancy graphics' water.
    #[allow(dead_code)] // read by the native sink
    pub depth_only: bool,
    /// The camera's matrices, fog and lightmap, for a sink that wants them.
    #[allow(dead_code)] // read by the native sink
    pub view: Option<&'a ViewState>,
    /// The camera drawn at (`prevX + (x - prevX) * tickDelta`).
    pub cam: (f64, f64, f64),
    /// The blocks atlas the sections sample.
    pub atlas: Texture,
    pub sections: &'a [SectionDraw],
    /// The colour pass of the translucent layer draws without depth writes (a frame with stained glass: `WorldRenderer::render_pass`).
    pub no_depth_write: bool,
    /// The translucent sort (`translucent_sort`): the sections come far to near and are drawn in exactly that order; the colour pass (not
    /// `depth_only`) tests depth without writing it and culls the back faces.
    pub sorted: bool,
}

/// Resident pass lists: one pass given as a bitmap over the window's slots (bit `i` of word `i / 64`), for a sink that keeps the slots' handles
/// ([`TerrainSink::set_slot_lists`]) itself. The sections are the ones the game's own list holds for the pass (visible, not left out by the section
/// graph, with a mesh in the layer), without a defined order: the sink draws them as it draws a list.
// Read by the native Vulkan sink (`vk_terrain`) only; the other sinks never draw from bitmaps.
#[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
pub struct PassBits<'a> {
    pub layer: usize,
    pub depth_only: bool,
    pub view: Option<&'a ViewState>,
    pub cam: (f64, f64, f64),
    pub bits: &'a [u64],
}

/// A change of the window's slot table for [`TerrainSink::set_slot_lists`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotLists {
    pub slot: u32,
    pub lists: [u32; 2],
}

pub trait TerrainSink {
    /// Makes the section's per-layer content drawable (`RenderChunk.compile`'s `glNewList` .. `glEndList`).
    fn upload_section(&mut self, up: &SectionUpload) -> SectionHandle;
    /// Frees what [`upload_section`](Self::upload_section) made for `key`.
    fn remove_section(&mut self, key: SectionKey, handle: SectionHandle);
    /// Draws one pass with the GL state the caller set up (`WorldRenderer.render` / `renderChunks`). Binds the atlas first.
    fn draw_pass(&mut self, pass: &PassDraw);

    /// Resident pass lists: whether the sink keeps the window's slot table ([`set_slot_lists`](Self::set_slot_lists)) and draws the opaque pass from a
    /// bitmap of slots ([`draw_pass_bits`](Self::draw_pass_bits)) instead of a list of handles. Only used when the pass leaves the ghosts out
    /// ([`wants_ghosts`](Self::wants_ghosts) false), so the order of the list does not matter, and no ring or fog culling applies (the game checks).
    fn wants_slot_table(&self) -> bool {
        false
    }
    /// The window was made again with `reset` slots (all without lists), then these slots got other handles (`changes`, in order).
    fn set_slot_lists(&mut self, _reset: Option<usize>, _changes: &[SlotLists]) {}
    /// Draws the pass of the slots in its bitmap ([`PassBits`]); only called for a sink that wants the slot table.
    fn draw_pass_bits(&mut self, _pass: &PassBits) {}

    /// The translucent sort: the translucent layer of the uploaded section `key` (`handle`) is now `buf` (the same quads in another order; `prepared`:
    /// what the sink's converter made of it on the sort worker). Returns the section's handle from now on.
    fn resort_translucent(&mut self, _key: SectionKey, handle: SectionHandle, _buf: &TessBuffer, _prepared: Option<&Prepared>) -> SectionHandle {
        handle
    }

    /// Whether the sink needs [`PassDraw::view`] and the atlas pixels (the game then reads them from its own state: nothing is read
    /// back from GL). False for the GL sink.
    fn wants_view(&self) -> bool {
        false
    }
    /// CLIENT-PERF-5: whether the sink reads [`SectionDraw::ghost`] entries in the pass of `layer` (`depth_only`). False: the game leaves the ghosts out of the list
    /// (they draw nothing, and this sink's order does not depend on them), which saves building, sorting and handing over ~94 % of a far list. True is always safe.
    fn wants_ghosts(&self, _layer: usize, _depth_only: bool) -> bool {
        true
    }
    /// The blocks atlas, whole (RGBA, row 0 at the top), at its first frames or a new stitch. Only for a sink that `wants_view`.
    fn atlas_image(&mut self, _width: u32, _height: u32, _rgba: &[u8]) {}
    /// A rectangle of the atlas changed (an animated sprite's next frame). Only for a sink that `wants_view`.
    fn atlas_region(&mut self, _x: u32, _y: u32, _width: u32, _height: u32, _rgba: &[u8]) {}
    /// How many mip levels below the base the sink wants the atlas to have (F5; 0 = none, the default and the vanilla look). Only for a sink that
    /// `wants_view`; the world renderer builds that many (fewer when the sprites' places allow no more) and hands them over with
    /// [`atlas_mipped`](Self::atlas_mipped) instead of [`atlas_image`](Self::atlas_image).
    fn mip_levels(&self) -> u32 {
        0
    }
    /// The blocks atlas with its mip levels, in place of [`atlas_image`](Self::atlas_image) (`mip_levels() > 0`).
    fn atlas_mipped(&mut self, _width: u32, _height: u32, _mips: &crate::atlas_mip::AtlasMips) {}
    /// A rectangle of one level of the atlas changed (an animated sprite's next frame; the base level is level 0), in place of
    /// [`atlas_region`](Self::atlas_region) when the atlas has mip levels.
    fn atlas_mip_region(&mut self, _region: &crate::atlas_mip::MipRegion) {}
    /// The sprites of the atlas that are fully opaque in every animation frame (`[x, y, width, height]` in texels; SOD-10: the quads inside them are solid and need
    /// no alpha test), with the atlas' size. Sent with every atlas the sink gets, before the sections made from it. Only for a sink that `wants_view`.
    fn atlas_opaque(&mut self, _width: u32, _height: u32, _rects: &[[i32; 4]]) {}
    /// SHINE: the emissive mask of the atlas (one byte per texel, the texels that glow in the dark, with its mip chain), sent with every atlas the sink gets. Only the
    /// native Vulkan sink reads it.
    fn atlas_emissive(&mut self, _mask: &crate::shine::EmissiveMask) {}
    /// GFXFIX-3: the dynamic lights of the passes that follow (empty: none). Only the native Vulkan sink lights the terrain with them.
    fn set_dyn_lights(&mut self, _lights: &[crate::dyn_lights::Source]) {}
    /// The converter the meshing workers run on their results, if the sink has one.
    #[allow(dead_code)] // asked for by the performance layer's workers
    fn preparer(&self) -> Option<Arc<dyn SectionPreparer>> {
        None
    }
    /// WG-D6: the sections of a column are `min_sy .. min_sy + count` (the world's bounds; vanilla 0 and 16). The native terrain sizes its regions' boxes by it.
    fn set_section_range(&mut self, _min_sy: i32, _count: i32) {}
    /// RENDER-AUDIT: what the sink's own audit found since the last call (only the native Vulkan sink has one).
    fn take_audit(&mut self) -> Option<SinkAudit> {
        None
    }
}

/// RENDER-AUDIT: the findings of a sink's audit (`TerrainSink::take_audit`).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SinkAudit {
    /// Sections the game draws and the sink cannot: to be meshed again.
    pub lost: Vec<SectionKey>,
    /// Lines for the flight recorder.
    pub lines: Vec<String>,
    /// The once-a-second counters line (None between two seconds).
    pub counters: Option<String>,
}

/// The vanilla path: a display list per section and layer.
#[derive(Default)]
pub struct GlTerrainSink {
    /// The groups of the pass being drawn (kept between passes: no allocation per pass once they have grown).
    groups: GroupBuf,
}

/// `RenderChunk.compile`'s `glNewList` .. `glEndList` for one layer.
fn make_list(key: SectionKey, buf: &TessBuffer) -> u32 {
    let (ox, oy, oz) = (key.0 * 16, key.1 * 16, key.2 * 16);
    unsafe {
        let id = gl::GenLists(1);
        gl::NewList(id, gl::COMPILE);
        gl::PushMatrix();
        // RenderChunk.glTranslate: renderOffset = (x & 1023, y, z & 1023)
        gl::Translatef((ox & 1023) as f32, oy as f32, (oz & 1023) as f32);
        let s = 1.000001f32;
        gl::Translatef(-8.0, -8.0, -8.0);
        gl::Scalef(s, s, s);
        gl::Translatef(8.0, 8.0, 8.0);
        buf.draw();
        gl::PopMatrix();
        gl::EndList();
        id
    }
}

/// The render origin (`ChunkRenderer`) a section at `origin` is drawn from: its position with the low 10 bits cleared.
pub fn render_origin(origin: (i32, i32, i32)) -> (i32, i32) {
    (origin.0 - (origin.0 & 1023), origin.2 - (origin.2 & 1023))
}

/// The groups of [`GroupBuf::fill`].
type Groups = [((i32, i32), Vec<u32>)];

/// The pass' sections grouped by render origin, groups and members in first-seen order (the four `ChunkRenderer`s), in buffers that
/// are kept for the next pass (slice VK-A: the grouping allocated a vector per group and pass, every frame).
#[derive(Default)]
pub struct GroupBuf {
    groups: Vec<((i32, i32), Vec<u32>)>,
    /// How many of `groups` the last fill used (the rest are spare vectors).
    used: usize,
}

impl GroupBuf {
    /// Groups `sections`; the result is valid until the next call.
    pub fn fill(&mut self, sections: &[SectionDraw]) -> &Groups {
        self.used = 0;
        for s in sections {
            let rx = render_origin(s.origin);
            // (a ghost places its group, adds no list)
            let i = match self.groups[..self.used].iter().position(|g| g.0 == rx) {
                Some(i) => i,
                None if self.used < self.groups.len() => {
                    let g = &mut self.groups[self.used];
                    g.0 = rx;
                    g.1.clear();
                    self.used += 1;
                    self.used - 1
                }
                None => {
                    self.groups.push((rx, Vec::new()));
                    self.used += 1;
                    self.used - 1
                }
            };
            if !s.ghost {
                self.groups[i].1.push(s.handle);
            }
        }
        &self.groups[..self.used]
    }

    /// The translucent sort's grouping: the runs of consecutive sections of one render origin, in the list's order (a render origin may come
    /// again later as another run), so that the draws keep the far-to-near order. Ghosts add nothing and split no run.
    pub fn fill_runs(&mut self, sections: &[SectionDraw]) -> &Groups {
        self.used = 0;
        for s in sections.iter().filter(|s| !s.ghost) {
            let rx = render_origin(s.origin);
            if self.used == 0 || self.groups[self.used - 1].0 != rx {
                if self.used == self.groups.len() {
                    self.groups.push((rx, Vec::new()));
                }
                let g = &mut self.groups[self.used];
                g.0 = rx;
                g.1.clear();
                self.used += 1;
            }
            self.groups[self.used - 1].1.push(s.handle);
        }
        &self.groups[..self.used]
    }
}

/// [`GroupBuf::fill`] into a fresh buffer.
#[cfg(test)]
pub fn group_by_render_origin(sections: &[SectionDraw]) -> Vec<((i32, i32), Vec<u32>)> {
    GroupBuf::default().fill(sections).to_vec()
}

impl TerrainSink for GlTerrainSink {
    fn upload_section(&mut self, up: &SectionUpload) -> SectionHandle {
        let mut lists = [0u32; LAYERS];
        for (l, buf) in up.layers.iter().enumerate() {
            if let Some(b) = buf {
                lists[l] = make_list(up.key, b);
            }
        }
        SectionHandle(lists)
    }

    fn remove_section(&mut self, _key: SectionKey, handle: SectionHandle) {
        for l in handle.0 {
            if l != 0 {
                unsafe { gl::DeleteLists(l, 1) };
            }
        }
    }

    fn resort_translucent(&mut self, key: SectionKey, handle: SectionHandle, buf: &TessBuffer, _prepared: Option<&Prepared>) -> SectionHandle {
        let old = handle.0[1];
        if old == 0 {
            return handle;
        }
        let new = make_list(key, buf);
        unsafe { gl::DeleteLists(old, 1) };
        SectionHandle([handle.0[0], new])
    }

    fn draw_pass(&mut self, pass: &PassDraw) {
        let groups = if pass.sorted { self.groups.fill_runs(pass.sections) } else { self.groups.fill(pass.sections) };
        pass.atlas.bind();
        // (the translucent sort's colour pass: blended over what is behind without hiding it, the back faces culled; the game's state is set back after)
        let sorted_colour = pass.sorted && !pass.depth_only;
        if pass.no_depth_write || sorted_colour {
            unsafe { gl::DepthMask(gl::FALSE) };
        }
        if sorted_colour {
            unsafe { gl::Enable(gl::CULL_FACE) };
        }
        for &((rx, rz), ref lists) in groups {
            if lists.is_empty() {
                continue;
            }
            unsafe {
                gl::PushMatrix();
                gl::Translatef((rx as f64 - pass.cam.0) as f32, (0.0 - pass.cam.1) as f32, (rz as f64 - pass.cam.2) as f32);
                gl::CallLists(lists.len() as i32, gl::UNSIGNED_INT, lists.as_ptr() as *const _);
                gl::PopMatrix();
            }
        }
        if sorted_colour {
            unsafe { gl::Disable(gl::CULL_FACE) };
        }
        if pass.no_depth_write || sorted_colour {
            unsafe { gl::DepthMask(gl::TRUE) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sd(handle: u32, origin: (i32, i32, i32)) -> SectionDraw {
        SectionDraw { handle, origin, lod: 0, ghost: false }
    }

    /// SOD-6: a ghost places its group where its section comes first and adds no list; a group of ghosts only is drawn as nothing.
    #[test]
    fn a_ghost_keeps_its_groups_place_and_adds_no_list() {
        let ghost = |h: u32, o: (i32, i32, i32)| SectionDraw { ghost: true, ..sd(h, o) };
        let s = [ghost(1, (0, 0, 0)), sd(2, (1024, 0, 0)), sd(3, (16, 0, 0)), ghost(4, (-16, 0, 0))];
        assert_eq!(group_by_render_origin(&s), vec![((0, 0), vec![3]), ((1024, 0), vec![2]), ((-1024, 0), vec![])]);
    }

    /// The translucent sort: the groups are the runs of one render origin in the list's order, so a far-to-near list stays far to near.
    #[test]
    fn sorted_runs_keep_the_list_order_across_render_origins() {
        let ghost = |h: u32, o: (i32, i32, i32)| SectionDraw { ghost: true, ..sd(h, o) };
        let s = [sd(1, (1024, 0, 0)), sd(2, (1040, 0, 0)), sd(3, (0, 0, 0)), ghost(9, (2048, 0, 0)), sd(4, (16, 0, 0)), sd(5, (1024, 16, 0))];
        let mut buf = GroupBuf::default();
        assert_eq!(buf.fill_runs(&s).to_vec(), vec![((1024, 0), vec![1, 2]), ((0, 0), vec![3, 4]), ((1024, 0), vec![5])]);
        assert!(buf.fill_runs(&[]).is_empty());
        // the merged grouping of the vanilla pass is unchanged afterwards
        assert_eq!(buf.fill(&s).to_vec(), group_by_render_origin(&s));
    }

    #[test]
    fn render_origin_clears_the_low_ten_bits_also_below_zero() {
        assert_eq!(render_origin((0, 0, 0)), (0, 0));
        assert_eq!(render_origin((1, 5, 1)), (0, 0), "(any integer, not only section origins)");
        assert_eq!(render_origin((1008, 64, 1023)), (0, 0));
        assert_eq!(render_origin((1024, 0, 2047)), (1024, 1024));
        assert_eq!(render_origin((-16, 0, -1024)), (-1024, -1024));
        assert_eq!(render_origin((-1040, 0, 5)), (-2048, 0));
    }

    #[test]
    fn groups_keep_first_seen_order_for_groups_and_members() {
        let s = [sd(1, (1024, 0, 0)), sd(2, (0, 0, 0)), sd(3, (1040, 16, 0)), sd(4, (16, 0, 16)), sd(5, (-16, 0, 0))];
        let g = group_by_render_origin(&s);
        assert_eq!(g, vec![((1024, 0), vec![1, 3]), ((0, 0), vec![2, 4]), ((-1024, 0), vec![5])]);
        assert!(group_by_render_origin(&[]).is_empty());
    }

    #[test]
    fn a_reused_buffer_groups_like_a_fresh_one_and_keeps_its_vectors() {
        let a = [sd(1, (1024, 0, 0)), sd(2, (0, 0, 0)), sd(3, (1040, 16, 0)), sd(4, (16, 0, 16)), sd(5, (-16, 0, 0))];
        let b = [sd(9, (0, 0, 0)), sd(8, (2048, 0, 0)), sd(7, (16, 0, 0))];
        let mut buf = GroupBuf::default();
        assert_eq!(buf.fill(&a).to_vec(), group_by_render_origin(&a));
        let cap = buf.groups.len();
        // fewer groups after more: nothing of the earlier fill shows
        assert_eq!(buf.fill(&b).to_vec(), vec![((0, 0), vec![9, 7]), ((2048, 0), vec![8])]);
        assert_eq!(buf.groups.len(), cap, "the spare vectors stay");
        assert!(buf.fill(&[]).is_empty());
        // and back to more groups, reusing the spare ones (a group seen again starts empty)
        assert_eq!(buf.fill(&a).to_vec(), group_by_render_origin(&a));
        assert_eq!(buf.groups.len(), cap);
    }
}
