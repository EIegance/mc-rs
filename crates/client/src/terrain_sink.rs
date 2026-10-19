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

/// Section coordinates (chunk x, section y, chunk z).
pub type SectionKey = (i32, i32, i32);

/// Number of layers a section has (0 opaque and cut-out, 1 translucent).
pub const LAYERS: usize = 2;

/// What a sink returns for an uploaded section: one opaque name per layer, 0 for a layer that drew nothing. The renderer keeps
/// the name per slot and hands it back in [`SectionDraw::handle`] and [`TerrainSink::remove_section`]. For the GL sink it is the
/// display list; a native sink may use a section table index.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SectionHandle(pub [u32; LAYERS]);

/// One section to upload: the tesselated batch of each layer that drew something.
pub struct SectionUpload<'a> {
    pub key: SectionKey,
    /// The level of detail of this mesh (0: the vanilla one).
    #[allow(dead_code)] // reserved for the native sink (VK9)
    pub lod: u8,
    pub layers: [Option<&'a TessBuffer>; LAYERS],
}

/// One visible section of a pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SectionDraw {
    /// The handle of this pass' layer (never 0).
    pub handle: u32,
    /// The section's origin in blocks, as its window slot holds it now.
    pub origin: (i32, i32, i32),
    #[allow(dead_code)] // reserved for the native sink (VK9)
    pub lod: u8,
}

/// One pass: a layer of the visible sections in the order `WorldRenderer.sortedChunks` gives (nearest first).
pub struct PassDraw<'a> {
    #[allow(dead_code)] // the native sink picks its pipeline by it (VK9)
    pub layer: usize,
    /// The camera drawn at (`prevX + (x - prevX) * tickDelta`).
    pub cam: (f64, f64, f64),
    /// The blocks atlas the sections sample.
    pub atlas: Texture,
    pub sections: &'a [SectionDraw],
}

pub trait TerrainSink {
    /// Makes the section's per-layer content drawable (`RenderChunk.compile`'s `glNewList` .. `glEndList`).
    fn upload_section(&mut self, up: &SectionUpload) -> SectionHandle;
    /// Frees what [`upload_section`](Self::upload_section) made for `key`.
    fn remove_section(&mut self, key: SectionKey, handle: SectionHandle);
    /// Draws one pass with the GL state the caller set up (`WorldRenderer.render` / `renderChunks`). Binds the atlas first.
    fn draw_pass(&mut self, pass: &PassDraw);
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
            match self.groups[..self.used].iter().position(|g| g.0 == rx) {
                Some(i) => self.groups[i].1.push(s.handle),
                None if self.used < self.groups.len() => {
                    let g = &mut self.groups[self.used];
                    g.0 = rx;
                    g.1.clear();
                    g.1.push(s.handle);
                    self.used += 1;
                }
                None => {
                    self.groups.push((rx, vec![s.handle]));
                    self.used += 1;
                }
            }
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

    fn draw_pass(&mut self, pass: &PassDraw) {
        let groups = self.groups.fill(pass.sections);
        pass.atlas.bind();
        for &((rx, rz), ref lists) in groups {
            unsafe {
                gl::PushMatrix();
                gl::Translatef((rx as f64 - pass.cam.0) as f32, (0.0 - pass.cam.1) as f32, (rz as f64 - pass.cam.2) as f32);
                gl::CallLists(lists.len() as i32, gl::UNSIGNED_INT, lists.as_ptr() as *const _);
                gl::PopMatrix();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sd(handle: u32, origin: (i32, i32, i32)) -> SectionDraw {
        SectionDraw { handle, origin, lod: 0 }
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
