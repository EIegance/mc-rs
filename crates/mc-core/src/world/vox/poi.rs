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
        // VOX-THREATS hook 10: a block written into a cell of a damage ledger (the player's own repair or build wins; a lookup, none while the ledgers are empty)
        self.vox_threat_block_changed(x, y, z);
        // (alpha 5: a store whose workstation is gone is lost; a lookup, none while there are no stores)
        self.vox_stores_block_changed(x, y, z);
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

    /// A4-6: rebuilds the online players' spawn points of this world when 100 ticks have passed since the last time.
    pub(in crate::world) fn vox_spawn_beds_refresh(&mut self) {
        let now = self.time;
        let Some(v) = self.vox.as_ref() else { return };
        if v.rt.spawn_at.is_some_and(|t| now >= t && now - t < 100) {
            return;
        }
        let set: std::collections::HashSet<[i32; 3]> =
            self.entity_map.values().filter_map(|e| if let Entity::Player(p) = e { p.spawn_point.map(|(x, y, z)| [x, y, z]) } else { None }).collect();
        if let Some(v) = self.vox.as_mut() {
            v.rt.spawn_online = set;
            v.rt.spawn_at = Some(now);
        }
    }

    /// A4-6: a player slept in a bed at `at` and set the spawn point there (called from the wake-up; nothing without the overhaul).
    pub(in crate::world) fn vox_note_spawn_bed(&mut self, at: (i32, i32, i32)) {
        if let Some(v) = self.vox.as_mut() {
            v.rt.spawn_online.insert([at.0, at.1, at.2]);
        }
    }

    /// A4-6: the server's list of the saved players' spawn points (replaces the last one).
    pub fn vox_set_saved_spawns(&mut self, spawns: impl IntoIterator<Item = (i32, i32, i32)>) {
        if let Some(v) = self.vox.as_mut() {
            v.rt.spawn_saved = spawns.into_iter().map(|(x, y, z)| [x, y, z]).collect();
        }
    }

    /// A4-6: whether the bed whose head block is at `head` is the spawn point of a player (online or saved; the foot cell counts too).
    pub(in crate::world) fn vox_is_spawn_bed(&self, head: [i32; 3]) -> bool {
        let Some(v) = self.vox.as_ref() else { return false };
        let (a, b) = (&v.rt.spawn_online, &v.rt.spawn_saved);
        if a.is_empty() && b.is_empty() {
            return false;
        }
        const OFF: [(i32, i32); 4] = [(0, 1), (-1, 0), (0, -1), (1, 0)];
        let meta = (self.chunks.get(&(head[0] >> 4, head[2] >> 4)))
            .and_then(|c| c.sections.get((head[1] >> 4) as usize)?.as_ref())
            .map_or(0, |s| s.get_metadata(head[0] & 15, head[1] & 15, head[2] & 15));
        let (dx, dz) = OFF[(meta & 3) as usize];
        let foot = [head[0] - dx, head[1], head[2] - dz];
        a.contains(&head) || b.contains(&head) || a.contains(&foot) || b.contains(&foot)
    }

    /// Every POI within `r` blocks horizontally of `(x, z)` and `dy` vertically of `y` that `keep` accepts, nearest first. Chunks that are not
    /// loaded are skipped.
    pub(in crate::world) fn vox_poi_near(&mut self, x: i32, y: i32, z: i32, r: i32, dy: i32, keep: impl Fn(u16) -> bool) -> Vec<Poi> {
        if self.vox.is_none() {
            return Vec::new();
        }
        self.vox_spawn_beds_refresh();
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
        // A4-6: a bed a player set the spawn point in is never offered
        out.retain(|p| p.id != 26 || !self.vox_is_spawn_bed([p.x, p.y, p.z]));
        out.sort_by_key(|p| ((p.x - x).pow(2) + (p.y - y).pow(2) + (p.z - z).pow(2), p.x, p.y, p.z));
        out
    }

    /// The nearest bell within `r` of a point.
    pub(in crate::world) fn vox_nearest_bell(&mut self, x: i32, y: i32, z: i32, r: i32) -> Option<[i32; 3]> {
        // (playtest 1115 V1: only a bell that is attached counts; one on the ground is inert)
        let bells = self.vox_poi_near(x, y, z, r, 24, |id| id == ids::BELL);
        bells.into_iter().find(|p| self.bell_functions(p.x, p.y, p.z)).map(|p| [p.x, p.y, p.z])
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
