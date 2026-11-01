//! The draw list of the native terrain (slice VK10): which facing buckets of a section can be seen, the `VkDrawIndexedIndirectCommand`s of
//! a section, and the ring buffer the commands are built in. No Vulkan state besides the ring's buffers; the command building is unit-tested.
//!
//! **Facing buckets.** The opaque layer is stored by facing (`vertex.rs`), so a section's back-facing quads are one range to leave out.
//! `bucket_may_face` is the test: GL (and the pipeline) cull a counter-clockwise quad when the eye is behind its plane, so a positive
//! bucket whose smallest plane is above the eye, or a negative one whose largest plane is below it, has no quad GL would draw. A margin of
//! 0.05 block keeps the buckets the eye is next to (the rasteriser's own rounding decides there).

use ash::vk;
use gpu_allocator::MemoryLocation;

use super::book::LayerShape;
use super::gpu::Buf;
use super::vertex::{bucket_facing, BUCKETS, SOLID_FIRST};
use crate::device::Device;
use crate::error::VkError;

/// Bytes of a `VkDrawIndexedIndirectCommand`.
pub const CMD_SIZE: usize = 20;
/// Commands in one `vkCmdDrawIndexedIndirect` (`maxDrawIndirectCount` is at least 65535 with `multiDrawIndirect`).
pub const MAX_COUNT: usize = 32768;
/// The first size of a ring chunk.
const MIN_CHUNK: u64 = 256 * 1024;
/// Blocks of slack before a bucket counts as back-facing.
pub const BACK_MARGIN: f64 = 0.05;
/// The shader scales a section by 1.000001 about its centre (`RenderChunk.glTranslate`).
const SECTION_SCALE: f64 = 1.000001;

/// One draw: a run of quads of a section, `vkCmdDrawIndexed(index_count, 1, 0, vertex_offset, first_instance)`. The index buffer is the shared
/// quad pattern (`0 1 2 2 3 0` + 4 per quad) and `vertex_offset` is the run's first vertex in the arena.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DrawCmd {
    pub index_count: u32,
    pub vertex_offset: i32,
    /// The section's slot in the table.
    pub first_instance: u32,
}

impl DrawCmd {
    /// The bytes of the `VkDrawIndexedIndirectCommand`: index count, instance count (1), first index (0), vertex offset, first instance.
    pub fn to_bytes(self) -> [u8; CMD_SIZE] {
        let mut b = [0u8; CMD_SIZE];
        b[0..4].copy_from_slice(&self.index_count.to_le_bytes());
        b[4..8].copy_from_slice(&1u32.to_le_bytes());
        b[8..12].copy_from_slice(&0u32.to_le_bytes());
        b[12..16].copy_from_slice(&self.vertex_offset.to_le_bytes());
        b[16..20].copy_from_slice(&self.first_instance.to_le_bytes());
        b
    }

    pub fn quads(&self) -> u32 {
        self.index_count / 6
    }
}

/// The eye in a section's local frame (the frame its vertices are in), from the eye and the section's origin in camera-relative space.
pub fn section_eye(eye_rel: [f64; 3], origin_rel: [f64; 3]) -> [f64; 3] {
    [eye_rel[0] - origin_rel[0], eye_rel[1] - origin_rel[1], eye_rel[2] - origin_rel[2]]
}

/// The buckets of the pass that draws the cut-out quads (and the translucent layer), the solid ones, and all of them (a pass that treats the solid quads
/// as cut-out ones: `vk_solid_split` off, or the solid pipeline not usable).
pub const CUTOUT_BUCKETS: std::ops::Range<usize> = 0..SOLID_FIRST;
pub const SOLID_BUCKETS: std::ops::Range<usize> = SOLID_FIRST..BUCKETS;
pub const ALL_BUCKETS: std::ops::Range<usize> = 0..BUCKETS;

/// Whether some quad of bucket `b` (`+X +Y +Z -X -Y -Z`, cut-out or solid: `bucket_facing(b) < 6`) can face an eye at `eye` (section-local blocks): false only
/// when every quad of the facing is behind the eye, which GL culls. `planes` are the facings' (the solid quads' share the cut-out ones' bound).
pub fn bucket_may_face(b: usize, planes: &[i16; 6], eye: [f64; 3]) -> bool {
    let b = bucket_facing(b);
    let a = b % 3;
    // the plane, where the shader puts it: the section is scaled about its centre
    let plane = (f64::from(planes[b]) / 1024.0 - 8.0) * SECTION_SCALE + 8.0;
    if b < 3 {
        eye[a] >= plane - BACK_MARGIN
    } else {
        eye[a] <= plane + BACK_MARGIN
    }
}

/// What `section_commands` left out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Skipped {
    pub buckets: u32,
    pub quads: u32,
}

/// The draws of the buckets `buckets` of one layer of a section whose vertices start at `first` (vertex index in the arena), `slot` its table slot. With
/// `eye` (the eye in the section's frame) the axis-aligned buckets that face away are left out; runs of buckets that are drawn and touch in memory
/// are one command. Returns what was left out.
pub fn section_commands(shape: &LayerShape, first: u32, slot: u32, eye: Option<[f64; 3]>, buckets: std::ops::Range<usize>, push: &mut impl FnMut(DrawCmd)) -> Skipped {
    let mut skipped = Skipped::default();
    // the run being built: (first quad, quads)
    let mut run: Option<(u32, u32)> = None;
    let mut at: u32 = shape.bucket_quads[..buckets.start].iter().sum();
    let flush = |run: &mut Option<(u32, u32)>, push: &mut dyn FnMut(DrawCmd)| {
        if let Some((start, quads)) = run.take() {
            push(DrawCmd { index_count: quads * 6, vertex_offset: first.wrapping_add(start * 4) as i32, first_instance: slot });
        }
    };
    for b in buckets {
        let c = shape.bucket_quads[b];
        if c == 0 {
            continue;
        }
        let drawn = match eye {
            Some(e) if bucket_facing(b) < 6 => bucket_may_face(b, &shape.planes, e),
            _ => true,
        };
        if drawn {
            match run.as_mut() {
                Some((_, q)) => *q += c,
                None => run = Some((at, c)),
            }
        } else {
            skipped.buckets += 1;
            skipped.quads += c;
            flush(&mut run, push);
        }
        at += c;
    }
    flush(&mut run, push);
    skipped
}

/// Per frame slot, the buffers the indirect commands are built in (host-visible, written by the CPU): a ring that starts over each frame
/// and grows by chunks (a command run is never split across two buffers).
#[derive(Default)]
pub struct Ring {
    chunks: Vec<Buf>,
    /// Bytes used of the last chunk.
    cursor: u64,
    /// The frame (number of frames submitted) the ring is being filled for.
    tag: Option<u64>,
    /// The size to make the next chunk when the earlier chunks were merged into one.
    next_size: u64,
}

impl Ring {
    /// Starts the frame `tag`: the commands of the slot's last frame are done (the begin of the frame waited for its fence), the room is
    /// reused. A second call with the same tag (a frame recorded twice) keeps what is there.
    pub fn begin(&mut self, dev: &Device, tag: u64) {
        if self.tag == Some(tag) {
            return;
        }
        self.tag = Some(tag);
        self.cursor = 0;
        if self.chunks.len() > 1 {
            // (one chunk of the size that was needed, so that a steady frame needs no growth)
            self.next_size = self.chunks.iter().map(|c| c.size).sum();
            self.destroy(dev);
        }
    }

    /// Writes `cmds` into the ring; returns the buffer and the byte offset of the first command.
    pub fn push(&mut self, dev: &Device, cmds: &[DrawCmd]) -> Result<(vk::Buffer, u64), VkError> {
        self.push_inner(dev, cmds, false).map(|(b, at, _)| (b, at))
    }

    /// Writes `cmds` into the ring behind a `u32` holding their number (for `vkCmdDrawIndexedIndirectCount`); returns the buffer, the offset of
    /// the first command and the offset of the count.
    pub fn push_counted(&mut self, dev: &Device, cmds: &[DrawCmd]) -> Result<(vk::Buffer, u64, u64), VkError> {
        self.push_inner(dev, cmds, true)
    }

    fn push_inner(&mut self, dev: &Device, cmds: &[DrawCmd], counted: bool) -> Result<(vk::Buffer, u64, u64), VkError> {
        let head = if counted { 4 } else { 0 };
        let bytes = head + (cmds.len() * CMD_SIZE) as u64;
        let fits = self.chunks.last().is_some_and(|c| self.cursor + bytes <= c.size);
        if !fits {
            let size = bytes.max(MIN_CHUNK).max(self.next_size).max(self.chunks.last().map_or(0, |c| c.size * 2));
            self.chunks.push(Buf::new(dev, "terrain indirect commands", size, vk::BufferUsageFlags::INDIRECT_BUFFER, MemoryLocation::CpuToGpu)?);
            self.cursor = 0;
        }
        let at = self.cursor;
        let chunk = self.chunks.last_mut().ok_or(VkError::Missing("an indirect buffer"))?;
        let buffer = chunk.buffer;
        let mapped = chunk.mapped().ok_or(VkError::Missing("a mapped indirect buffer"))?;
        if counted {
            mapped[at as usize..at as usize + 4].copy_from_slice(&(cmds.len() as u32).to_le_bytes());
        }
        for (i, c) in cmds.iter().enumerate() {
            let o = (at + head) as usize + i * CMD_SIZE;
            mapped[o..o + CMD_SIZE].copy_from_slice(&c.to_bytes());
        }
        self.cursor += bytes;
        Ok((buffer, at + head, at))
    }

    /// The size of the buffers held.
    pub fn bytes(&self) -> u64 {
        self.chunks.iter().map(|c| c.size).sum()
    }

    /// Makes the written commands visible to the device (memory that is not coherent).
    pub fn flush(&self, dev: &Device) {
        for c in &self.chunks {
            c.flush(dev);
        }
    }

    pub fn destroy(&mut self, dev: &Device) {
        for mut c in self.chunks.drain(..) {
            c.destroy(dev);
        }
        self.cursor = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(q: [u32; 7], planes: [i16; 6]) -> LayerShape {
        LayerShape { bucket_quads: crate::terrain::vertex::cutout_buckets(q), planes, ..LayerShape::default() }
    }

    fn cmds(s: &LayerShape, first: u32, slot: u32, eye: Option<[f64; 3]>) -> (Vec<DrawCmd>, Skipped) {
        cmds_of(s, first, slot, eye, ALL_BUCKETS)
    }

    fn cmds_of(s: &LayerShape, first: u32, slot: u32, eye: Option<[f64; 3]>, buckets: std::ops::Range<usize>) -> (Vec<DrawCmd>, Skipped) {
        let mut v = Vec::new();
        let sk = section_commands(s, first, slot, eye, buckets, &mut |c| v.push(c));
        (v, sk)
    }

    #[test]
    fn the_solid_buckets_are_their_own_pass_behind_the_cutout_ones_in_memory() {
        // cut-out: +X 2, +Y 1, rest 1 undefined (4 quads); solid: +X 3, -Z 2 (5 quads)
        let mut s = shape([2, 1, 0, 0, 0, 0, 1], [8 * 1024; 6]);
        s.bucket_quads[SOLID_FIRST] = 3;
        s.bucket_quads[crate::terrain::vertex::bucket_of(5, true)] = 2;
        let eye = Some([20.0, 20.0, 2.0]);
        // the cut-out pass: +X and +Y and the undefined bucket are one run; the solid quads are not in it
        let (c, sk) = cmds_of(&s, 100, 4, eye, CUTOUT_BUCKETS);
        assert_eq!(c, vec![DrawCmd { index_count: 24, vertex_offset: 100, first_instance: 4 }]);
        assert_eq!(sk, Skipped::default());
        // the solid pass starts after the 4 cut-out quads; -Z faces an eye at z 2 < 8, +X (x 20 >= 8) faces too: one run
        let (c, _) = cmds_of(&s, 100, 4, eye, SOLID_BUCKETS);
        assert_eq!(c, vec![DrawCmd { index_count: 30, vertex_offset: 116, first_instance: 4 }]);
        // the eye behind the solid -Z quads: they are left out like the cut-out ones would be
        let (c, sk) = cmds_of(&s, 100, 4, Some([20.0, 20.0, 20.0]), SOLID_BUCKETS);
        assert_eq!(c, vec![DrawCmd { index_count: 18, vertex_offset: 116, first_instance: 4 }]);
        assert_eq!(sk, Skipped { buckets: 1, quads: 2 });
        // a pass over every bucket is one run when everything faces the eye
        let (c, _) = cmds_of(&s, 0, 0, Some([20.0, 20.0, 2.0]), ALL_BUCKETS);
        assert_eq!(c, vec![DrawCmd { index_count: 54, vertex_offset: 0, first_instance: 0 }]);
        // with the solid quads of one facing behind the eye the two passes together draw what the one pass over all buckets draws
        let all: u32 = cmds_of(&s, 0, 0, Some([20.0, 20.0, 20.0]), ALL_BUCKETS).0.iter().map(DrawCmd::quads).sum();
        let split: u32 = [CUTOUT_BUCKETS, SOLID_BUCKETS].into_iter().flat_map(|r| cmds_of(&s, 0, 0, Some([20.0, 20.0, 20.0]), r).0).map(|c| c.quads()).sum();
        assert_eq!(all, split);
    }

    #[test]
    fn the_bucket_order_makes_fewer_commands_than_the_facing_order_did() {
        // one quad per bucket, planes in the middle of the section, the eye in each of the eight octants: the buckets that face it and the
        // quads that are not axis-aligned are drawn, and touching buckets are one command
        let s = shape([1; 7], [8 * 1024; 6]);
        let mut total = 0;
        for o in 0..8 {
            let eye = [if o & 1 == 0 { 20.0 } else { -4.0 }, if o & 2 == 0 { 20.0 } else { -4.0 }, if o & 4 == 0 { 20.0 } else { -4.0 }];
            let (c, _) = cmds_of(&s, 0, 0, Some(eye), CUTOUT_BUCKETS);
            assert_eq!(c.iter().map(DrawCmd::quads).sum::<u32>(), 4, "three facings and the undefined quad");
            total += c.len();
        }
        // (the order +X +Y +Z -X -Y -Z other made 18 over the eight octants)
        assert_eq!(total, 16);
    }

    #[test]
    fn a_command_is_the_vulkan_layout() {
        let b = DrawCmd { index_count: 18, vertex_offset: -3, first_instance: 7 }.to_bytes();
        let w = |i: usize| u32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap());
        assert_eq!([w(0), w(1), w(2), w(3) as i32 as u32, w(4)], [18, 1, 0, (-3i32) as u32, 7]);
        assert_eq!(CMD_SIZE, std::mem::size_of::<[u32; 5]>());
    }

    #[test]
    fn without_an_eye_a_section_is_one_command_over_all_its_quads() {
        let s = shape([2, 0, 3, 1, 0, 0, 4], [0; 6]);
        let (c, sk) = cmds(&s, 100, 5, None);
        assert_eq!(c, vec![DrawCmd { index_count: 60, vertex_offset: 100, first_instance: 5 }]);
        assert_eq!(sk, Skipped::default());
    }

    #[test]
    fn a_bucket_that_faces_away_is_left_out_and_the_runs_either_side_stay_apart() {
        // planes: +X at 8, +Y at 8 ...; the eye is below the +Z plane (eye.z 2 < 8): +Z is behind the eye's side. In memory the buckets are +X (1 quad), +Z (3), +Y (2)
        let s = shape([1, 2, 3, 0, 0, 0, 0], [8 * 1024; 6]);
        let (c, sk) = cmds(&s, 0, 9, Some([20.0, 20.0, 2.0]));
        // +X: eye.x 20 >= 8 drawn; +Z: 2 < 8 skipped; +Y: 20 >= 8 drawn
        assert_eq!(c, vec![DrawCmd { index_count: 6, vertex_offset: 0, first_instance: 9 }, DrawCmd { index_count: 12, vertex_offset: 16, first_instance: 9 }]);
        assert_eq!(sk, Skipped { buckets: 1, quads: 3 });
        // +X and +Z next to each other in memory are one command
        let (c, sk) = cmds(&s, 0, 9, Some([20.0, 2.0, 20.0]));
        assert_eq!(c, vec![DrawCmd { index_count: 24, vertex_offset: 0, first_instance: 9 }]);
        assert_eq!(sk, Skipped { buckets: 1, quads: 2 });
        // everything drawn: one merged command
        let (c, sk) = cmds(&s, 40, 9, Some([20.0, 20.0, 20.0]));
        assert_eq!(c, vec![DrawCmd { index_count: 36, vertex_offset: 40, first_instance: 9 }]);
        assert_eq!(sk, Skipped::default());
    }

    #[test]
    fn negative_buckets_face_an_eye_below_their_plane() {
        // -X at plane 8 with 2 quads, -Z at plane 8 with 1 quad (-Z is stored first)
        let s = shape([0, 0, 0, 2, 0, 1, 0], [8 * 1024; 6]);
        let (c, _) = cmds(&s, 0, 1, Some([2.0, 0.0, 20.0]));
        assert_eq!(c, vec![DrawCmd { index_count: 12, vertex_offset: 4, first_instance: 1 }], "-X faces an eye at x 2 < 8, -Z does not at z 20 > 8: the run starts after -Z's quad");
        let (c, _) = cmds(&s, 0, 1, Some([20.0, 0.0, 2.0]));
        assert_eq!(c, vec![DrawCmd { index_count: 6, vertex_offset: 0, first_instance: 1 }], "-Z only");
    }

    #[test]
    fn the_unaligned_bucket_is_always_drawn() {
        let s = shape([0, 0, 0, 0, 0, 0, 5], [0; 6]);
        let (c, sk) = cmds(&s, 8, 0, Some([1000.0, -1000.0, 1000.0]));
        assert_eq!(c.len(), 1);
        assert_eq!((c[0].index_count, sk), (30, Skipped::default()));
    }

    #[test]
    fn the_margin_keeps_a_bucket_the_eye_is_next_to() {
        let s = shape([1, 0, 0, 0, 0, 0, 0], [8 * 1024, 0, 0, 0, 0, 0]);
        // the scaled plane is 8 (the centre does not move): an eye 0.04 below it still draws, 0.06 below does not
        assert_eq!(cmds(&s, 0, 0, Some([7.96, 0.0, 0.0])).0.len(), 1);
        assert_eq!(cmds(&s, 0, 0, Some([7.94, 0.0, 0.0])).0.len(), 0);
    }

    #[test]
    fn a_plane_away_from_the_centre_moves_with_the_section_scale() {
        // a plane at local 16 sits at 16.000008 in the scaled section
        let s = shape([1, 0, 0, 0, 0, 0, 0], [16 * 1024, 0, 0, 0, 0, 0]);
        assert_eq!(cmds(&s, 0, 0, Some([16.0 - 0.06, 0.0, 0.0])).0.len(), 0);
        assert_eq!(cmds(&s, 0, 0, Some([16.0 - 0.04, 0.0, 0.0])).0.len(), 1);
    }

    #[test]
    fn the_eye_is_taken_into_the_section_frame() {
        assert_eq!(section_eye([10.0, 20.0, 30.0], [16.0, 0.0, -16.0]), [-6.0, 20.0, 46.0]);
    }

    #[test]
    fn every_quad_is_drawn_once_or_skipped_whatever_the_eye() {
        // the quads of the commands plus the skipped ones are all the section's quads
        let s = shape([3, 1, 4, 1, 5, 9, 2], [3000, 5000, 7000, 11_000, 13_000, 2000]);
        for eye in [[0.0, 0.0, 0.0], [16.0, 16.0, 16.0], [8.0, 8.0, 8.0], [-30.0, 40.0, 6.0], [4.0, 12.0, 9.0]] {
            let (c, sk) = cmds(&s, 0, 0, Some(eye));
            let drawn: u32 = c.iter().map(DrawCmd::quads).sum();
            assert_eq!(drawn + sk.quads, 25, "{eye:?}");
            // commands do not overlap and stay inside the section's vertices
            let mut end = 0;
            for d in &c {
                assert!(d.vertex_offset as u32 >= end && d.vertex_offset as u32 + d.quads() * 4 <= 100);
                end = d.vertex_offset as u32 + d.quads() * 4;
            }
        }
    }
}
