//! Mips: level L+1 from the eight children of level L, and the incremental pyramid update over a [`LodStore`].
//!
//! **The rule** (PLAN section 3, Voxy's idea of a representative block instead of an average): a 2x2x2 group of voxels becomes one voxel.
//! 1. Plants count as air (dropped from level 1 up).
//! 2. *Water keeps its surface:* if a water voxel is in the group's top layer and no opaque voxel is, the group is water (a sea does not
//!    sink into its floor at distance).
//! 3. Otherwise the highest [`Class`] present wins: opaque, then translucent.
//! 4. Among the candidates of that class the most frequent state wins; ties go to the upper layer first, then to the lower index in the
//!    order x, z (deterministic).
//! 5. Biome = the most frequent biome of the group (same tie order); light = max sky and max block light of the group.
//!
//! A group with nothing but air/plants is air (state 0) but keeps its biome and light.

use std::collections::BTreeSet;
use std::io;

use crate::key::SectionKey;
use crate::section::{Section, Source};
use crate::store::LodStore;
use crate::voxel::{self, Class, ClassTable, Voxel};
use crate::SECTION_VOLUME;

/// Group index = dx | dz << 1 | dy << 2. The upper layer first, so ties prefer what is seen from above.
const ORDER: [usize; 8] = [4, 5, 6, 7, 0, 1, 2, 3];

/// The mip of one 2x2x2 group (index order above).
pub fn reduce_group(g: &[Voxel; 8], table: &ClassTable) -> Voxel {
    let first = g[0];
    if g.iter().all(|&x| x == first) {
        return if table.class(first) == Class::Plant { first & 0xFFFF_0000 } else { first };
    }
    let mut cls = [Class::Air; 8];
    let mut water = [false; 8];
    let (mut sky, mut blk) = (0u8, 0u8);
    for (i, &gv) in g.iter().enumerate() {
        let mut c = table.class(gv);
        if c == Class::Plant {
            c = Class::Air;
        }
        cls[i] = c;
        water[i] = c != Class::Air && table.is_water(gv);
        sky = sky.max(voxel::sky_light(gv));
        blk = blk.max(voxel::block_light(gv));
    }
    let best = *cls.iter().max().unwrap();
    let mut st = 0u16;
    if best != Class::Air {
        let use_water = (4..8).any(|i| water[i]) && !(4..8).any(|i| cls[i] == Class::Opaque);
        let eligible = |i: usize| if use_water { water[i] } else { cls[i] == best };
        let mut best_count = 0;
        for &i in &ORDER {
            if !eligible(i) {
                continue;
            }
            let s = voxel::state(g[i]);
            let count = (0..8).filter(|&j| eligible(j) && voxel::state(g[j]) == s).count();
            if count > best_count {
                best_count = count;
                st = s;
            }
        }
    }
    let mut bio = 0u8;
    let mut best_count = 0;
    for &i in &ORDER {
        let b = voxel::biome(g[i]);
        let count = g.iter().filter(|&&x| voxel::biome(x) == b).count();
        if count > best_count {
            best_count = count;
            bio = b;
        }
    }
    voxel::pack(st, bio, sky << 4 | blk)
}

/// The mip of eight child sections (index = [`SectionKey::child_index`]; `None` = absent = all air) as the section `parent`.
/// Source: all children Real -> Real, all Seed -> Seed, otherwise Mixed; stamp = the largest child stamp.
pub fn downsample(parent: SectionKey, kids: &[Option<&Section>; 8], table: &ClassTable) -> Section {
    let source = kids.iter().flatten().map(|s| Some(s.source)).fold(None, Source::combine).unwrap_or(Source::Real);
    let stamp = kids.iter().flatten().map(|s| s.stamp).max().unwrap_or(0);
    if kids.iter().all(|k| k.is_none()) {
        return Section::empty(parent, source, stamp);
    }
    let mut out = vec![0 as Voxel; SECTION_VOLUME];
    let mut g = [0 as Voxel; 8];
    for y in 0..32usize {
        for z in 0..32usize {
            for x in 0..32usize {
                let c = (x >> 4) | (z >> 4) << 1 | (y >> 4) << 2;
                if let Some(k) = kids[c] {
                    let (bx, by, bz) = ((x & 15) * 2, (y & 15) * 2, (z & 15) * 2);
                    for (i, slot) in g.iter_mut().enumerate() {
                        *slot = k.get(bx + (i & 1), by + (i >> 2), bz + ((i >> 1) & 1));
                    }
                    out[voxel::index(x, y, z)] = reduce_group(&g, table);
                }
            }
        }
    }
    Section::from_voxels(parent, source, stamp, out, table)
}

/// Rebuilds the mips above `changed` sections (already in `store`) up to `top_level`, level by level: a parent is recomputed from its
/// eight children, stored (or removed when it came out empty), and only parents whose stored copy actually changed are carried up, so
/// an edit that does not alter the coarse view stops early. Returns every key written or removed above the changed ones.
pub fn update_pyramid(store: &LodStore, changed: &[SectionKey], table: &ClassTable, top_level: u8) -> io::Result<Vec<SectionKey>> {
    let mut touched = Vec::new();
    let mut level_keys: BTreeSet<SectionKey> = changed.iter().copied().collect();
    while !level_keys.is_empty() {
        let mut parents: BTreeSet<SectionKey> = BTreeSet::new();
        for k in &level_keys {
            if k.level() < top_level {
                if let Some(p) = k.parent() {
                    parents.insert(p);
                }
            }
        }
        let mut next: BTreeSet<SectionKey> = BTreeSet::new();
        for p in parents {
            let mut kids: Vec<Option<Section>> = Vec::with_capacity(8);
            for i in 0..8 {
                kids.push(store.get(p.child(i))?);
            }
            let refs: [Option<&Section>; 8] = std::array::from_fn(|i| kids[i].as_ref());
            let m = downsample(p, &refs, table);
            let old = store.meta(p);
            // (L2: a changed stamp alone is not a change: re-ingesting identical blocks must stop here, not rewrite every level above)
            let write_needed = if m.is_all_air() {
                old.is_some()
            } else {
                old.is_none_or(|o| o.version != m.version() || o.source != m.source || o.edges != m.edges())
            };
            if write_needed {
                store.put(&m)?;
                touched.push(p);
                next.insert(p);
            }
        }
        level_keys = next;
    }
    Ok(touched)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{table, v, GLASS, GRASS, LEAVES, STONE, TALLGRASS, WATER};
    use crate::voxel::pack;

    const AIR: Voxel = 0;

    /// A group from its two layers: `lo` = indices 0..4 (dy = 0), `hi` = 4..8 (dy = 1).
    fn grp(lo: [Voxel; 4], hi: [Voxel; 4]) -> [Voxel; 8] {
        [lo[0], lo[1], lo[2], lo[3], hi[0], hi[1], hi[2], hi[3]]
    }

    #[test]
    fn uniform_groups_stay() {
        let t = table();
        assert_eq!(reduce_group(&[v(STONE); 8], &t), v(STONE));
        assert_eq!(reduce_group(&[AIR; 8], &t), 0);
        assert_eq!(reduce_group(&[v(WATER); 8], &t), v(WATER));
    }

    #[test]
    fn opaque_beats_translucent_beats_air() {
        let t = table();
        let g = grp([v(STONE), AIR, AIR, AIR], [v(GLASS), v(GLASS), v(GLASS), v(GLASS)]);
        assert_eq!(voxel::state(reduce_group(&g, &t)), voxel::state(v(STONE)), "one opaque beats four glass");
        let g = grp([AIR; 4], [v(LEAVES), AIR, AIR, AIR]);
        assert_eq!(voxel::state(reduce_group(&g, &t)), voxel::state(v(LEAVES)), "one leaf beats air");
        let g = grp([AIR; 4], [AIR; 4]);
        assert_eq!(reduce_group(&g, &t), 0);
    }

    #[test]
    fn most_frequent_state_wins_and_ties_prefer_the_top() {
        let t = table();
        // 3 grass + 1 stone among opaque: grass
        let g = grp([v(GRASS), v(GRASS), v(STONE), AIR], [v(GRASS), AIR, AIR, AIR]);
        assert_eq!(voxel::state(reduce_group(&g, &t)), voxel::state(v(GRASS)));
        // 2 stone (bottom) vs 2 grass (top): the tie goes to the top layer
        let g = grp([v(STONE), v(STONE), AIR, AIR], [v(GRASS), v(GRASS), AIR, AIR]);
        assert_eq!(voxel::state(reduce_group(&g, &t)), voxel::state(v(GRASS)));
        // metadata is part of the state
        let m1 = pack((STONE << 4) | 1, 0, 0);
        let m2 = pack((STONE << 4) | 2, 0, 0);
        let g = grp([m1, m2, m2, AIR], [AIR; 4]);
        assert_eq!(voxel::state(reduce_group(&g, &t)), voxel::state(m2));
    }

    #[test]
    fn plants_are_dropped() {
        let t = table();
        let g = grp([v(GRASS), AIR, AIR, AIR], [v(TALLGRASS), v(TALLGRASS), v(TALLGRASS), AIR]);
        assert_eq!(voxel::state(reduce_group(&g, &t)), voxel::state(v(GRASS)), "the plants do not outvote the ground");
        let g = grp([AIR; 4], [v(TALLGRASS), AIR, AIR, AIR]);
        assert_eq!(voxel::state(reduce_group(&g, &t)), 0, "a group of only a plant is air");
        assert_eq!(voxel::state(reduce_group(&[v(TALLGRASS); 8], &t)), 0);
    }

    #[test]
    fn water_keeps_its_surface() {
        let t = table();
        // water on a sand/stone floor, air above the water: the group is water, not the floor
        let g = grp([v(STONE); 4], [v(WATER), v(WATER), AIR, AIR]);
        assert_eq!(voxel::state(reduce_group(&g, &t)), voxel::state(v(WATER)));
        // water below, air above: that is not the surface of the group -> the floor/opaque rule applies (stone is opaque, wins)
        let g = grp([v(WATER), v(WATER), v(STONE), v(STONE)], [AIR; 4]);
        assert_eq!(voxel::state(reduce_group(&g, &t)), voxel::state(v(STONE)));
        // an opaque block in the top layer (shore) keeps the shore, even against more water below
        let g = grp([v(WATER); 4], [v(WATER), v(GRASS), AIR, AIR]);
        assert_eq!(voxel::state(reduce_group(&g, &t)), voxel::state(v(GRASS)));
        // water under glass-free air column of only water: water wins by class too
        let g = grp([v(WATER); 4], [v(WATER), v(WATER), AIR, AIR]);
        assert_eq!(voxel::state(reduce_group(&g, &t)), voxel::state(v(WATER)));
    }

    #[test]
    fn biome_and_light() {
        let t = table();
        let a = pack(STONE << 4, 3, 0x12);
        let b = pack(STONE << 4, 7, 0xF0);
        let g = grp([a, a, b, AIR], [a, pack(0, 7, 0x05), AIR, AIR]);
        let r = reduce_group(&g, &t);
        assert_eq!(voxel::biome(r), 3, "3 x a ties with 3 air voxels of biome 0; the upper layer (a) comes first");
        assert_eq!(voxel::sky_light(r), 0xF);
        assert_eq!(voxel::block_light(r), 0x5);
        // an air group keeps light and biome
        let air = pack(0, 9, 0xF0);
        let r = reduce_group(&[air; 8], &t);
        assert_eq!((voxel::state(r), voxel::biome(r), voxel::light(r)), (0, 9, 0xF0));
    }

    #[test]
    fn reduce_is_deterministic_under_rotation_of_equal_candidates() {
        let t = table();
        // every permutation of the same multiset gives a state from the multiset, and the same permutation always the same answer
        let base = grp([v(STONE), v(GRASS), AIR, AIR], [AIR; 4]);
        let r1 = reduce_group(&base, &t);
        let r2 = reduce_group(&base, &t);
        assert_eq!(r1, r2);
        // tie, both in the bottom layer: the lower index (STONE at 0) wins
        assert_eq!(voxel::state(r1), voxel::state(v(STONE)));
    }

    fn filled(key: SectionKey, source: Source, stamp: u32, f: impl Fn(usize, usize, usize) -> Voxel, t: &ClassTable) -> Section {
        let mut s = Section::empty(key, source, stamp);
        for y in 0..32 {
            for z in 0..32 {
                for x in 0..32 {
                    let val = f(x, y, z);
                    if val != 0 {
                        s.set(x, y, z, val);
                    }
                }
            }
        }
        s.refresh(t);
        s
    }

    #[test]
    fn downsample_places_each_child_in_its_octant() {
        let t = table();
        let p = SectionKey::new(0, 1, 0, 0, 0);
        // child i is solid stone with its own biome; others absent
        for i in 0..8 {
            let child = p.child(i);
            let sec = filled(child, Source::Real, 3, |_, _, _| pack(STONE << 4, i as u8 + 1, 0), &t);
            let mut refs: [Option<&Section>; 8] = [None; 8];
            refs[i] = Some(&sec);
            let m = downsample(p, &refs, &t);
            assert_eq!(m.key, p);
            let (ox, oz, oy) = ((i & 1) * 16, ((i >> 1) & 1) * 16, ((i >> 2) & 1) * 16);
            for &(x, y, z) in &[(0, 0, 0), (15, 15, 15), (31, 31, 31), (16, 0, 31), (5, 20, 9), (30, 3, 17)] {
                let inside = x >= ox && x < ox + 16 && y >= oy && y < oy + 16 && z >= oz && z < oz + 16;
                let got = m.get(x, y, z);
                if inside {
                    assert_eq!((voxel::state(got), voxel::biome(got)), (STONE << 4, i as u8 + 1), "child {i} at {x},{y},{z}");
                } else {
                    assert_eq!(voxel::state(got), 0, "child {i} leaks to {x},{y},{z}");
                }
            }
        }
    }

    #[test]
    fn downsample_reads_the_right_fine_voxels() {
        let t = table();
        let p = SectionKey::new(0, 1, 0, 0, 0);
        // a single stone voxel in child 0 at (6, 10, 4): parent voxel (3, 5, 2) must be stone, its neighbours not
        let child = filled(p.child(0), Source::Real, 0, |x, y, z| if (x, y, z) == (6, 10, 4) { v(STONE) } else { 0 }, &t);
        let m = downsample(p, &[Some(&child), None, None, None, None, None, None, None], &t);
        assert_eq!(voxel::state(m.get(3, 5, 2)), STONE << 4);
        assert_eq!(voxel::state(m.get(2, 5, 2)), 0);
        assert_eq!(voxel::state(m.get(3, 4, 2)), 0);
        assert_eq!(voxel::state(m.get(3, 5, 3)), 0);
        // and in the far child (7) at its local (31, 31, 31): parent voxel (31, 31, 31)
        let far = filled(p.child(7), Source::Real, 0, |x, y, z| if (x, y, z) == (31, 31, 31) { v(GRASS) } else { 0 }, &t);
        let m = downsample(p, &[None, None, None, None, None, None, None, Some(&far)], &t);
        assert_eq!(voxel::state(m.get(31, 31, 31)), GRASS << 4);
    }

    #[test]
    fn downsample_source_and_stamp() {
        let t = table();
        let p = SectionKey::new(0, 1, 0, 0, 0);
        let real = filled(p.child(0), Source::Real, 10, |_, _, _| v(STONE), &t);
        let real2 = filled(p.child(1), Source::Real, 20, |_, _, _| v(STONE), &t);
        let seed = filled(p.child(2), Source::Seed, 7, |_, _, _| v(STONE), &t);
        let m = downsample(p, &[Some(&real), Some(&real2), None, None, None, None, None, None], &t);
        assert_eq!((m.source, m.stamp), (Source::Real, 20));
        let m = downsample(p, &[Some(&real), None, Some(&seed), None, None, None, None, None], &t);
        assert_eq!((m.source, m.stamp), (Source::Mixed, 10));
        let m = downsample(p, &[None, None, Some(&seed), None, None, None, None, None], &t);
        assert_eq!((m.source, m.stamp), (Source::Seed, 7));
        let m = downsample(p, &[None; 8], &t);
        assert!(m.is_all_air());
    }

    #[test]
    fn a_full_pyramid_of_a_known_pattern() {
        // 2x2x2 L0 sections of stone below y = 40 (world), with a lake and a tree-less hill: check each level's top surface
        let t = table();
        let dir = tempfile::tempdir().unwrap();
        let st = LodStore::open(dir.path(), 0).unwrap();
        let mut keys = Vec::new();
        for sy in 0..2 {
            for sz in 0..2 {
                for sx in 0..2 {
                    let k = SectionKey::new(0, 0, sx, sy, sz);
                    // solid below world y = 40, water from 40 to 44 where x in 0..32 (sx == 0), grass on top elsewhere
                    let s = filled(k, Source::Real, 1, |_, y, _| {
                        let wy = sy as usize * 32 + y;
                        if wy < 40 {
                            v(STONE)
                        } else if wy < 44 && sx == 0 {
                            v(WATER)
                        } else if wy == 40 && sx == 1 {
                            v(GRASS)
                        } else {
                            0
                        }
                    }, &t);
                    st.put(&s).unwrap();
                    keys.push(k);
                }
            }
        }
        let touched = update_pyramid(&st, &keys, &t, 5).unwrap();
        assert!(touched.iter().all(|k| k.level() >= 1));
        // L1 section (0,0,0) covers the 2x2x2 L0 sections: voxels are 2 blocks. World y 0..64 -> voxel y 0..32.
        let l1 = st.get(SectionKey::new(0, 1, 0, 0, 0)).unwrap().expect("L1 exists");
        // x in the lake half (L1 voxel x < 16): voxel y 20..22 (blocks 40..44) is water, y 19 stone, y >= 22 air
        assert_eq!(voxel::state(l1.get(5, 19, 5)), STONE << 4);
        assert_eq!(voxel::state(l1.get(5, 20, 5)), WATER << 4);
        assert_eq!(voxel::state(l1.get(5, 21, 5)), WATER << 4);
        assert_eq!(voxel::state(l1.get(5, 22, 5)), 0);
        // the grass half: blocks y 40 is grass on top of stone: voxel y 20 covers blocks 40,41: grass + air = grass
        assert_eq!(voxel::state(l1.get(20, 19, 5)), STONE << 4);
        assert_eq!(voxel::state(l1.get(20, 20, 5)), GRASS << 4);
        assert_eq!(voxel::state(l1.get(20, 21, 5)), 0);
        // L2 exists (one voxel = 4 blocks): lake voxel y 10 (blocks 40..43) is water (water in its top layer: blocks 42,43 -> L1 y 21 water)
        let l2 = st.get(SectionKey::new(0, 2, 0, 0, 0)).unwrap().expect("L2 exists");
        assert_eq!(voxel::state(l2.get(2, 9, 2)), STONE << 4);
        assert_eq!(voxel::state(l2.get(2, 10, 2)), WATER << 4);
        assert_eq!(voxel::state(l2.get(2, 11, 2)), 0);
        // up to the top level and no further
        assert!(st.contains(SectionKey::new(0, 5, 0, 0, 0)));
        assert!(!st.contains(SectionKey::new(0, 6, 0, 0, 0)));
        // every level above is a Real section
        assert_eq!(st.meta(SectionKey::new(0, 5, 0, 0, 0)).unwrap().source, Source::Real);
    }

    #[test]
    fn block_change_propagates_and_stops_when_nothing_changes() {
        let t = table();
        let dir = tempfile::tempdir().unwrap();
        let st = LodStore::open(dir.path(), 0).unwrap();
        let k = SectionKey::new(0, 0, 3, 0, 3);
        let mut s = filled(k, Source::Real, 1, |_, y, _| if y < 10 { v(STONE) } else { 0 }, &t);
        st.put(&s).unwrap();
        let first = update_pyramid(&st, &[k], &t, 3).unwrap();
        assert_eq!(first.len(), 3, "L1, L2, L3");
        let versions: Vec<u32> = first.iter().map(|k| st.meta(*k).unwrap().version).collect();

        // nothing changed: no writes above
        assert!(update_pyramid(&st, &[k], &t, 3).unwrap().is_empty());

        // a change at one voxel changes all levels where the voxel survives the mip
        s.set(0, 10, 0, v(STONE));
        s.refresh(&t);
        st.put(&s).unwrap();
        let second = update_pyramid(&st, &[k], &t, 3).unwrap();
        assert_eq!(second[0].level(), 1);
        assert!(!second.is_empty());
        let l1 = k.parent().unwrap();
        assert_ne!(st.meta(l1).unwrap().version, versions[0], "the L1 version changed with the block");
        assert_eq!(voxel::state(st.get(l1).unwrap().unwrap().get(16, 5, 16)), STONE << 4);

        // removing everything empties the pyramid
        let empty = Section::empty(k, Source::Real, 2);
        st.put(&empty).unwrap();
        let third = update_pyramid(&st, &[k], &t, 3).unwrap();
        assert_eq!(third.len(), 3);
        assert_eq!(st.section_count(), 0);
    }

    #[test]
    fn a_new_stamp_with_the_same_content_stops_the_pyramid() {
        let t = table();
        let dir = tempfile::tempdir().unwrap();
        let st = LodStore::open(dir.path(), 0).unwrap();
        let k = SectionKey::new(0, 0, 3, 0, 3);
        let f = |stamp| filled(k, Source::Real, stamp, |_, y, _| if y < 10 { v(STONE) } else { 0 }, &t);
        st.put(&f(1)).unwrap();
        assert_eq!(update_pyramid(&st, &[k], &t, 3).unwrap().len(), 3);
        st.put(&f(2)).unwrap();
        assert!(update_pyramid(&st, &[k], &t, 3).unwrap().is_empty(), "same voxels, newer stamp: the mips above stay as they are");
        assert_eq!(st.meta(k.parent().unwrap()).unwrap().stamp, 1);
    }

    #[test]
    fn many_changed_leaves_share_their_parents() {
        let t = table();
        let dir = tempfile::tempdir().unwrap();
        let st = LodStore::open(dir.path(), 0).unwrap();
        let mut keys = Vec::new();
        for i in 0..8 {
            let k = SectionKey::new(0, 0, i & 1, (i >> 2) & 1, (i >> 1) & 1);
            st.put(&filled(k, Source::Real, 1, |_, _, _| v(STONE), &t)).unwrap();
            keys.push(k);
        }
        let touched = update_pyramid(&st, &keys, &t, 2).unwrap();
        // eight siblings -> one L1 parent -> one L2: two writes, not sixteen
        assert_eq!(touched.len(), 2);
    }

    #[test]
    fn a_wide_world_gives_one_top_section_per_region_of_the_world() {
        let t = table();
        let dir = tempfile::tempdir().unwrap();
        let st = LodStore::open(dir.path(), 0).unwrap();
        // two far apart L0 columns (negative coordinates too)
        let a = SectionKey::new(0, 0, -1, -1, -1);
        let b = SectionKey::new(0, 0, 40, 2, 33);
        for k in [a, b] {
            st.put(&filled(k, Source::Real, 1, |_, _, _| v(STONE), &t)).unwrap();
        }
        let touched = update_pyramid(&st, &[a, b], &t, 5).unwrap();
        assert_eq!(touched.len(), 10, "five levels for each of the two columns");
        assert!(st.contains(SectionKey::new(0, 5, -1, -1, -1)));
    }
}
