//! VOX POI index (plan section 3): per-chunk lists of the beds' heads, the bell and the workstations. Built lazily from a chunk's sections on the first
//! query, kept up to date by one hook in `observers_saw` (every block write passes it), dropped when its chunk unloads.

use super::*;
use crate::vox_ext::Poi;
use mc_backports::ids;

/// Whether a block id is a point of interest (a bed block, the bell, a workstation of the table).
pub fn is_poi_id(id: i32) -> bool {
    matches!(id, 26 | 116 | 117 | 118 | 200 | 206..=218)
}

impl World {
    /// The block-change hook: `(x, y, z)` now holds a new block. A chunk without a list is not touched (its list is built from the blocks later).
    #[inline]
    pub(in crate::world) fn vox_poi_hook(&mut self, x: i32, y: i32, z: i32) {
        if self.vox.is_none() {
            return;
        }
        self.vox_poi_hook_slow(x, y, z);
    }

    #[inline(never)]
    fn vox_poi_hook_slow(&mut self, x: i32, y: i32, z: i32) {
        let key = (x >> 4, z >> 4);
        let listed = self.vox.as_ref().is_some_and(|v| v.poi.chunks.contains_key(&key));
        if !listed {
            return;
        }
        let id = self.get_block(x, y, z);
        let meta = if id == 26 { self.get_block_metadata(x, y, z) } else { 0 };
        let Some(v) = self.vox.as_mut() else { return };
        if let Some(list) = v.poi.chunks.get_mut(&key) {
            list.retain(|p| !(p.x == x && p.y == y && p.z == z));
            if is_poi_id(id) && (id != 26 || meta & 8 != 0) {
                list.push(Poi { x, y, z, id: id as u16 });
            }
        }
    }

    /// A chunk left the world: its list goes.
    pub(in crate::world) fn vox_poi_forget_chunk(&mut self, cx: i32, cz: i32) {
        if let Some(v) = self.vox.as_mut() {
            v.poi.chunks.remove(&(cx, cz));
        }
    }

    /// Builds the list of a loaded chunk that has none (a scan of its sections).
    fn vox_poi_build(&mut self, cx: i32, cz: i32) {
        if !self.chunks.contains_key(&(cx, cz)) {
            return;
        }
        // (audit 1115 #4: the deep and high bands of an extended world are scanned too; reading a cell of a band parses it)
        let bounds = self.bounds;
        if bounds.min_y < 0 {
            self.get_block(cx * 16, bounds.min_y, cz * 16);
        }
        if bounds.max_y > 256 {
            self.get_block(cx * 16, 256, cz * 16);
        }
        let Some(chunk) = self.chunks.get(&(cx, cz)) else { return };
        let mut list = Vec::new();
        for si in (bounds.min_y >> 4)..((bounds.max_y + 15) >> 4) {
            let Some(s) = chunk.section_at(si * 16) else { continue };
            for ly in 0..16 {
                for lz in 0..16 {
                    for lx in 0..16 {
                        let id = s.get_block(lx, ly, lz);
                        if id != 0 && is_poi_id(id) && (id != 26 || s.get_metadata(lx, ly, lz) & 8 != 0) {
                            list.push(Poi { x: cx * 16 + lx, y: si * 16 + ly, z: cz * 16 + lz, id: id as u16 });
                        }
                    }
                }
            }
        }
        if let Some(v) = self.vox.as_mut() {
            v.poi.chunks.insert((cx, cz), list);
        }
    }

    /// Every POI within `r` blocks horizontally of `(x, z)` and `dy` vertically of `y` that `keep` accepts, nearest first. Chunks that are not
    /// loaded are skipped.
    pub(in crate::world) fn vox_poi_near(&mut self, x: i32, y: i32, z: i32, r: i32, dy: i32, keep: impl Fn(u16) -> bool) -> Vec<Poi> {
        if self.vox.is_none() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for cx in ((x - r) >> 4)..=((x + r) >> 4) {
            for cz in ((z - r) >> 4)..=((z + r) >> 4) {
                if !self.vox.as_ref().is_some_and(|v| v.poi.chunks.contains_key(&(cx, cz))) {
                    self.vox_poi_build(cx, cz);
                }
                let Some(list) = self.vox.as_ref().and_then(|v| v.poi.chunks.get(&(cx, cz))) else { continue };
                for p in list {
                    if (p.x - x).abs() <= r && (p.z - z).abs() <= r && (p.y - y).abs() <= dy && keep(p.id) {
                        out.push(*p);
                    }
                }
            }
        }
        out.sort_by_key(|p| ((p.x - x).pow(2) + (p.y - y).pow(2) + (p.z - z).pow(2), p.x, p.y, p.z));
        out
    }

    /// The nearest bell within `r` of a point.
    pub(in crate::world) fn vox_nearest_bell(&mut self, x: i32, y: i32, z: i32, r: i32) -> Option<[i32; 3]> {
        self.vox_poi_near(x, y, z, r, 24, |id| id == ids::BELL).first().map(|p| [p.x, p.y, p.z])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_poi_ids_are_the_beds_the_bell_and_the_workstations() {
        for id in [26, 116, 117, 118, 200, 206, 207, 208, 216, 218] {
            assert!(is_poi_id(id), "{id}");
        }
        for id in [0, 1, 54, 58, 219] {
            assert!(!is_poi_id(id), "{id}");
        }
    }
}
