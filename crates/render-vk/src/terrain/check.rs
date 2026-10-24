//! The terrain self-check (P8-4): proof that what the GPU holds is what the book says. With `MC_VK_TERRAIN_CHECK=N` (or
//! `Terrain::set_self_check(N)`) every Nth frame, at the end of its transfers, the renderer
//!
//! - checks on the CPU that every live section's ranges lie inside its region arena (the logical capacity and the buffer behind it), do not
//!   overlap another live range of the arena, match the mesh the section was uploaded for (vertex count, bytes) and that the section's table
//!   entry holds its origin and level of detail;
//! - copies every arena with live sections into a host-visible buffer (recorded behind the frame's uploads, read once the frame is done) and
//!   compares each live range with the mesh's bytes: a range that was overwritten by a copy of another upload (a missing barrier), left
//!   zero or stale is reported with the section, the first differing vertex and the arena.
//!
//! Violations count (`Terrain::check_violations`) and the first 50 go to stderr as `[terrain-check] ...`. The pure parts here are unit-tested.

use std::sync::Arc;

use super::book::{RegionKey, SectionKey};
use super::gpu::Buf;
use super::vertex::{CompactLayer, PaletteForm};

/// The live ranges `(first, count, owner)` of one arena.
pub type Ranges = Vec<(u32, u32, SectionKey)>;

/// What one live range of an arena must hold.
pub struct Expect {
    pub key: SectionKey,
    pub layer: usize,
    pub region: RegionKey,
    pub first: u32,
    pub data: Arc<CompactLayer>,
    /// The palette form that was uploaded instead of `data.bytes` (SOD-5).
    pub form: Option<Arc<PaletteForm>>,
    /// The bytes a vertex takes in the arena.
    pub stride: usize,
}

/// One arena copy in flight: the buffer the arenas were copied into, where each one starts in it, and what is expected.
pub struct Job {
    /// The frame (counting from 1) whose command buffer holds the copies: the data can be read once it is done.
    pub frame: u64,
    pub buf: Buf,
    pub arenas: Vec<((RegionKey, usize), u64)>,
    pub expect: Vec<Expect>,
}

/// The violations found so far: each distinct finding once (a broken range is found again by every later check until it is made again).
#[derive(Default)]
pub struct Log {
    pub violations: u64,
    pub lines: Vec<String>,
    seen: std::collections::HashSet<String>,
}

impl Log {
    /// `msg` names the finding without the frame; `frame` (the frame of the copy it was found in) is added to the line that is printed.
    pub fn report(&mut self, frame: Option<u64>, msg: String) {
        if !self.seen.insert(msg.clone()) {
            return;
        }
        self.violations += 1;
        if self.lines.len() < 50 {
            let line = frame.map_or_else(|| msg.clone(), |f| format!("frame {f}: {msg}"));
            eprintln!("[terrain-check] {line}");
            self.lines.push(line);
        }
    }
}

/// The first vertex (index within the range) where `arena` differs from `mesh` for a range that starts at vertex `first`, with `stride` bytes a
/// vertex; `Some(0)` for a range that is not inside the arena's bytes.
pub fn first_difference(arena: &[u8], first: u32, mesh: &[u8], stride: usize) -> Option<usize> {
    let from = first as usize * stride;
    let Some(got) = arena.get(from..from + mesh.len()) else { return Some(0) };
    if got == mesh {
        return None;
    }
    let at = got.iter().zip(mesh).position(|(a, b)| a != b).unwrap_or(0);
    Some(at / stride)
}

/// The pairs of ranges `(first, count, owner)` that overlap (sorted by start; each pair once, adjacent ranges do not overlap).
pub fn overlapping<T: Copy>(ranges: &mut [(u32, u32, T)]) -> Vec<(T, T)> {
    ranges.sort_by_key(|r| (r.0, r.1));
    let mut out = Vec::new();
    // the range reaching furthest so far
    let mut reach: Option<(u32, T)> = None;
    for &(first, count, owner) in ranges.iter() {
        if let Some((end, o)) = reach {
            if first < end {
                out.push((o, owner));
            }
        }
        let end = first.saturating_add(count);
        if reach.is_none_or(|(e, _)| end > e) {
            reach = Some((end, owner));
        }
    }
    out
}

/// The section table entry's words the check reads: the origin (3 x i32) and the level of detail.
pub fn entry_matches(entry: &[u8], key: SectionKey, lod: u8) -> bool {
    let word = |i: usize| entry.get(i * 4..i * 4 + 4).map(|b| i32::from_le_bytes(b.try_into().unwrap_or_default()));
    word(0) == Some(key.0.wrapping_mul(16)) && word(1) == Some(key.1.wrapping_mul(16)) && word(2) == Some(key.2.wrapping_mul(16)) && word(3) == Some(i32::from(lod))
}

#[cfg(test)]
mod tests {
    use super::super::vertex::VERTEX_SIZE;
    use super::*;

    #[test]
    fn a_range_equal_to_the_mesh_has_no_difference_and_a_changed_vertex_is_found() {
        const V: usize = VERTEX_SIZE;
        let mut arena = vec![0u8; V * 8];
        let mesh: Vec<u8> = (0..V * 3).map(|i| i as u8 | 1).collect();
        arena[V * 2..V * 5].copy_from_slice(&mesh);
        assert_eq!(first_difference(&arena, 2, &mesh, V), None);
        arena[V * 4 + 3] ^= 0xFF;
        assert_eq!(first_difference(&arena, 2, &mesh, V), Some(2), "the third vertex of the range");
        assert_eq!(first_difference(&arena, 0, &mesh, V), Some(0), "another place");
        assert_eq!(first_difference(&arena, 7, &mesh, V), Some(0), "a range that runs past the arena");
        // the 16-byte palette vertices: the same, counted in 16s
        let mut small = vec![0u8; 16 * 8];
        let few: Vec<u8> = (0..16 * 3).map(|i| i as u8 | 1).collect();
        small[16 * 2..16 * 5].copy_from_slice(&few);
        assert_eq!(first_difference(&small, 2, &few, 16), None);
        small[16 * 4 + 3] ^= 0xFF;
        assert_eq!(first_difference(&small, 2, &few, 16), Some(2));
    }

    #[test]
    fn overlaps_are_found_whatever_the_order_and_neighbours_do_not_overlap() {
        let mut r = [(30, 10, 'c'), (0, 10, 'a'), (10, 20, 'b')];
        assert!(overlapping(&mut r).is_empty(), "0..10, 10..30, 30..40 touch");
        let mut r = [(0, 10, 'a'), (9, 5, 'b'), (40, 4, 'c')];
        assert_eq!(overlapping(&mut r), vec![('a', 'b')]);
        // one long range over several short ones
        let mut r = [(0, 100, 'a'), (10, 5, 'b'), (50, 5, 'c')];
        assert_eq!(overlapping(&mut r), vec![('a', 'b'), ('a', 'c')]);
    }

    #[test]
    fn a_table_entry_is_the_section_origin_and_lod() {
        let mut e = [0u8; 32];
        for (i, v) in [-32i32, 48, 16, 3].into_iter().enumerate() {
            e[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        assert!(entry_matches(&e, (-2, 3, 1), 3));
        assert!(!entry_matches(&e, (-2, 3, 1), 0));
        assert!(!entry_matches(&e, (-2, 3, 2), 3));
        assert!(!entry_matches(&e[..8], (-2, 3, 1), 3), "a short entry");
    }
}
