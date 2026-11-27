//! Mips: level L+1 from the eight children of level L, and the incremental pyramid update over a [`LodStore`].
//!
//! **The rule** (PLAN section 3, Voxy's idea of a representative block instead of an average): a 2x2x2 group of voxels becomes one voxel.
//! 1. Plants count as air (dropped from level 1 up, except the plant marks of levels 1 and 2: see rule 12).
//! 2. *Water keeps its surface:* if at least half of the group's top layer is water and it outnumbers the opaque ones, the group is water (a sea does not
//!    sink into its floor at distance, and one shore column no longer turns a whole group into land: the shore and the floor depth stay unbiased).
//! 3. Otherwise the highest [`Class`] present wins: opaque, then translucent.
//! 4. Among the candidates of that class the most frequent state wins; ties go to the upper layer first, then to the lower index in the
//!    order x, z (deterministic).
//! 5. Biome = the most frequent biome of the group's blocks (of its water children for a water group; of all eight for a group of air; same tie order); light (V2-4, the LK-5 rule of f8153b77c) = the **mean** sky and block light of the group's
//!    non-opaque children (air, plants, water, leaves; rounded half up), so a forest floor or an overhang's underside keeps its shade at distance instead of taking
//!    the brightest child's light; a group of nothing but opaque voxels (the interior, never seen) takes the maximum.
//! 6. (LK-1) A water group stores its fill height in its meta nibble ([`crate::mesh::water_fill`]: n/16 of the voxel, 0 = full), from the highest water
//!    child (a level-0 child stands at 8/9 of its block, a coarser one at its own fill), so the mesher's surface voxels reach vanilla's 62.89 at every level.
//!
//! 7. (LK-3) A leaves group stores how full of leaves it is in meta bits 2..3 (see [`leaf_fill_code`]): the sum of the leaf children's fill over eight, in
//!    quartiles (`00` full, `01` 3/4, `10` 1/2, `11` 1/4 and less). A level-0 child counts 1 (its meta bits are the decay flags, ignored). The shader thins
//!    the foliage with it; "one leaf beats air" still decides the shape.
//!
//! 8. (seam fix) A group with leaves is leaves unless four or more of its children are opaque (one log child does not turn a canopy into a trunk blob).
//! 9. (seam fix) Water takes the sky light of its bottom layer (the light that reaches the floor under it), not the brightest child's.
//! 10. (seam fix, section level, [`seal_caves`]) From level 2 up an air voxel with no sky and no block light (a cave or the inside of an overhang) takes the state of the
//!     rock beside it: far away it is rock, not a black hole.
//!
//! 11. (V2-4) The **fill plane** ([`reduce_fill`], `Section::fill`): the fraction of a voxel's volume that is opaque, in 255ths, is the mean of its eight children's
//!     fills (a child without a stored plane stands for 255 when opaque, else 0). The mesher draws the top face of a column's topmost opaque voxel at that height, so
//!     the coarse ground lies where the mean ground is, not up to a whole voxel above it.
//!
//! 12. (LOD-SNOWGRASS) **Plant marks** at levels 1 and 2 ([`PLANT_MAX_LEVEL`]), so the near LOD shows tall grass and flowers as coarse cards: a group that holds a card plant
//!     (tall grass / fern, dandelion, poppy; [`plant_code`]) and whose winner is a grass block stores the plant's code in the grass state's meta nibble (1 tall grass,
//!     2 dandelion, 3 poppy: the most frequent code of the group's eight children, ties to the lower code); a group of nothing but air and plants is the plant's own
//!     state. A parent of level 2 reads the marks of its children the same way; from level 3 up they are dropped (grass is plain grass again).
//!
//! 13. (LOD F1) From level 3 up a section also gets the **column plane** ([`crate::colplane`]): per column the exact top heights of the children (the highest top wins),
//!     not quantised to the level's voxel size; level 3 reads the level-2 children's fill planes.
//!
//! A group with nothing but air/plants is air (state 0) but keeps its biome and light (at levels 1 and 2: the plant, when it holds one).

use std::collections::BTreeSet;
use std::io;

use crate::key::SectionKey;
use crate::mesh::{neighbor_reach, ALL_FACES};
use crate::section::{Section, Source};
use crate::store::LodStore;
use crate::voxel::{self, Class, ClassTable, Voxel};
use crate::SECTION_VOLUME;

/// Group index = dx | dz << 1 | dy << 2. The upper layer first, so ties prefer what is seen from above.
const ORDER: [usize; 8] = [4, 5, 6, 7, 0, 1, 2, 3];

/// The highest level that keeps plants (rule 12).
pub const PLANT_MAX_LEVEL: u8 = 2;
/// The grass block (`Block.grass`): the only block whose meta nibble carries a plant mark.
const GRASS_BLOCK: u16 = 2;

/// The plant code of a card plant: 1 tall grass / fern (any meta: the dead bush too, in a biome whose grass is tan), 2 dandelion, 3 poppy; 0 for any other plant.
#[inline]
pub fn plant_code(v: Voxel) -> u8 {
    match voxel::block_id(v) {
        31 => 1,
        37 => 2,
        38 => 3,
        _ => 0,
    }
}

/// The state a plant code is drawn with (tall grass with the grass tint: meta 1).
#[inline]
pub fn plant_state(code: u8) -> u16 {
    match code {
        1 => 31 << 4 | 1,
        2 => 37 << 4,
        3 => 38 << 4,
        _ => 0,
    }
}

/// The plant mark a voxel of a coarse level carries (0 = none): a plant voxel's code, or the meta code of a grass block.
#[inline]
pub fn plant_mark(v: Voxel, table: &ClassTable) -> u8 {
    if table.is_card(v) {
        plant_code(v)
    } else if voxel::block_id(v) == GRASS_BLOCK && table.is_opaque(v) {
        voxel::meta(v) & 3
    } else {
        0
    }
}

/// The mip of one 2x2x2 group (index order above) whose children are level-0 voxels.
pub fn reduce_group(g: &[Voxel; 8], table: &ClassTable) -> Voxel {
    reduce_group_level(g, table, 0)
}

/// The fill of a water child in units of the child voxel (0..1): a block at level 0 (its still surface is 1/9 low), its fill nibble above.
fn child_water_height(v: Voxel, child_level: u8) -> f32 {
    if child_level == 0 {
        1.0 - crate::mesh::WATER_DROP
    } else {
        crate::mesh::water_fill(voxel::meta(v)) as f32 / 16.0
    }
}

/// LK-3: the fill (0..1) a leaves voxel of `level` stands for: 1 at level 0 (the meta bits there are vanilla's decay flags), else its quartile code.
pub fn leaf_fill(v: Voxel, level: u8) -> f32 {
    if level == 0 {
        1.0
    } else {
        1.0 - ((voxel::meta(v) >> 2) & 3) as f32 / 4.0
    }
}

/// LK-3: the quartile code (0..=3) of a leaves voxel's fill: `round((1 - fill) * 4)` clamped to 3, with a fill of 7/8 and more full (0).
pub fn leaf_fill_code(fill: f32) -> u8 {
    if fill >= 0.875 {
        0
    } else {
        (((1.0 - fill) * 4.0).round() as i32).clamp(0, 3) as u8
    }
}

/// V2-4: the fill of a parent voxel: the mean of its eight children's fills, rounded half up (255 stays 255, 0 stays 0).
#[inline]
pub fn reduce_fill(f: &[u8; 8]) -> u8 {
    ((f.iter().map(|&x| x as u32).sum::<u32>() + 4) / 8) as u8
}

/// [`reduce_group`] for children of `child_level` (the water's meta means a fill above level 0).
pub fn reduce_group_level(g: &[Voxel; 8], table: &ClassTable, child_level: u8) -> Voxel {
    // (rule 12: the plant mark of the group, the most frequent code of its children; ties to the lower code)
    let mut mark = 0u8;
    if child_level < PLANT_MAX_LEVEL {
        let mut votes = [0u8; 4];
        for &gv in g {
            votes[plant_mark(gv, table) as usize] += 1;
        }
        for c in 1..4u8 {
            if votes[c as usize] > 0 && (mark == 0 || votes[c as usize] > votes[mark as usize]) {
                mark = c;
            }
        }
    }
    // (a grass block's meta is its plant mark and no vote of its own: the groups below compare the blocks, not the marks)
    let mut plain = *g;
    for gv in plain.iter_mut() {
        if voxel::block_id(*gv) == GRASS_BLOCK && table.is_opaque(*gv) {
            *gv &= !15;
        }
    }
    let g = &plain;
    let first = g[0];
    if g.iter().all(|&x| x == first) && !table.is_water(first) {
        return match table.class(first) {
            Class::Plant if mark != 0 && table.is_card(first) => (first & 0xFFFF_0000) | plant_state(mark) as u32,
            Class::Plant => first & 0xFFFF_0000,
            // (rule 12: eight grass blocks, with the plant they carry)
            Class::Opaque if voxel::block_id(first) == GRASS_BLOCK => first | mark as u32,
            // (LK-3: eight level-0 leaves are a full group: the decay flags are not a fill code)
            _ if child_level == 0 && table.is_leaves(first) => first & !0xC,
            _ => first,
        };
    }
    let mut cls = [Class::Air; 8];
    let mut water = [false; 8];
    // (PT22-WATER: a frozen surface keeps its place like a water one, rule 2)
    let mut ice = [false; 8];
    // (V2-4: the light sums of the non-opaque children and their number, and the maxima of all eight for a group that has none)
    let (mut sky_max, mut blk_max) = (0u8, 0u8);
    let (mut sky_sum, mut blk_sum, mut open) = (0u32, 0u32, 0u32);
    for (i, &gv) in g.iter().enumerate() {
        let mut c = table.class(gv);
        if c == Class::Plant {
            c = Class::Air;
        }
        cls[i] = c;
        water[i] = c != Class::Air && table.is_water(gv);
        ice[i] = c != Class::Air && table.is_ice(gv);
        sky_max = sky_max.max(voxel::sky_light(gv));
        blk_max = blk_max.max(voxel::block_light(gv));
        if c != Class::Opaque {
            sky_sum += voxel::sky_light(gv) as u32;
            blk_sum += voxel::block_light(gv) as u32;
            open += 1;
        }
    }
    let (mut sky, blk) = if open == 0 { (sky_max, blk_max) } else { (((2 * sky_sum + open) / (2 * open)) as u8, ((2 * blk_sum + open) / (2 * open)) as u8) };
    let best = *cls.iter().max().unwrap();
    let mut st = 0u16;
    // lod-colours: the children that vote for the group's biome. A group that holds a block (or water) takes the biome of the blocks, not of the air above them: the
    // surface map's biome is the one the distant terrain's tint reads, and with 3D biome cells the air over a lake can be another biome than the water (a tie
    // between four water and four air voxels went to the upper layer: a stripe of the wrong water colour). A group of air votes with all its voxels.
    let mut voters = [true; 8];
    if best != Class::Air {
        // (PT22-WATER: water and ice are one "surface" for the rule: a frozen lake's top layer is ice over water over the floor, and the opaque floor of a shallow edge
        // must not win the group: it stood a floor-coloured wall (and a voxel top rounded up) over the ice beside a finer level)
        let wet: [bool; 8] = std::array::from_fn(|i| water[i] || ice[i]);
        let wet_top = (4..8).filter(|&i| wet[i]).count();
        let dry_top = (4..8).filter(|&i| cls[i] == Class::Opaque).count();
        let use_water = wet_top >= 2 && wet_top > dry_top;
        voters = if use_water { wet } else { cls.map(|c| c != Class::Air) };
        // (seam fix) leaves over trunk: a group with leaves is leaves unless four of its children are opaque
        let leaf_mode = !use_water && cls.iter().filter(|&&c| c == Class::Opaque).count() < 4 && (0..8).any(|i| cls[i] == Class::Translucent && table.is_leaves(g[i]));
        let eligible = |i: usize| if use_water { wet[i] } else if leaf_mode { cls[i] == Class::Translucent && table.is_leaves(g[i]) } else { cls[i] == best };
        let mut best_count = 0;
        let mut winner = 0;
        for &i in &ORDER {
            if !eligible(i) {
                continue;
            }
            let s = voxel::state(g[i]);
            // (water children of different fill or flow level are one candidate: the fill is made below)
            // (LK-3: leaves of one block and type are one candidate whatever their decay flags or fill code)
            let same = |j: usize| {
                voxel::state(g[j]) == s
                    || (water[i] && water[j] && voxel::block_id(g[j]) == voxel::block_id(g[i]))
                    || (table.is_leaves(g[i]) && table.is_leaves(g[j]) && voxel::block_id(g[j]) == voxel::block_id(g[i]) && voxel::meta(g[j]) & 3 == voxel::meta(g[i]) & 3)
            };
            let count = (0..8).filter(|&j| eligible(j) && same(j)).count();
            if count > best_count {
                best_count = count;
                st = s;
                winner = i;
            }
        }
        if !use_water && !leaf_mode && best == Class::Opaque && voxel::block_id(g[winner]) == GRASS_BLOCK {
            st = (st & !15) | mark as u16;
        }
        if !use_water && (best == Class::Translucent || leaf_mode) && table.is_leaves(g[winner]) {
            let sum: f32 = (0..8).filter(|&i| cls[i] == Class::Translucent && table.is_leaves(g[i])).map(|i| leaf_fill(g[i], child_level)).sum();
            st = (st & !0xC) | (leaf_fill_code(sum / 8.0) as u16) << 2;
        }
        if water[winner] && eligible(winner) {
            let mut top = 0.0f32;
            for i in 0..8 {
                if water[i] {
                    top = top.max((i >> 2) as f32 + child_water_height(g[i], child_level));
                }
            }
            let fill = ((top / 2.0 * 16.0).round() as i32).clamp(1, 16) as u8;
            st = (st & !15) | crate::mesh::water_fill_meta(fill) as u16;
            // seam fix: the light of a water voxel is the light that reaches its bottom (a sea floor's top face takes the voxel's light: the brightest child, the one
            // under the surface, made the floor under shallow water too bright and the LOD water pale); no water in the bottom layer: all the water children
            let bottom = (0..4).filter(|&i| water[i]).map(|i| voxel::sky_light(g[i])).max();
            sky = bottom.unwrap_or_else(|| (0..8).filter(|&i| water[i]).map(|i| voxel::sky_light(g[i])).max().unwrap_or(sky));
        }
    }
    // (rule 12: a group of nothing but air and plants is the plant)
    if best == Class::Air && mark != 0 {
        st = plant_state(mark);
    }
    let mut bio = 0u8;
    let mut best_count = 0;
    // (the "no data" biome 255 of `voxel::OPEN_AIR` casts no vote when any voxel of the group has a real biome; a group of nothing else stays "no data")
    let known = (0..8).any(|i| voters[i] && voxel::biome(g[i]) != voxel::NO_DATA_BIOME);
    for &i in &ORDER {
        let b = voxel::biome(g[i]);
        if !voters[i] || (known && b == voxel::NO_DATA_BIOME) {
            continue;
        }
        let count = (0..8).filter(|&j| voters[j] && voxel::biome(g[j]) == b && !(known && b == voxel::NO_DATA_BIOME)).count();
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
    downsample_over(parent, kids, table, None)
}

/// [`downsample`] over what the parent held before (SEEDGEN-LOD, `base`): a voxel the children leave as "no data" ([`voxel::OPEN_AIR`]: a child that
/// is not stored, or the part of one that was never filled; real air a chunk reported is [`voxel::KNOWN_AIR`] and wins over the base: LOD data audit H1) keeps the base's voxel when the base is not `Real` and holds a block there (distant terrain
/// made from the seed at this level stays where the children have no data yet). A parent that took anything from the base is `Mixed`.
pub fn downsample_over(parent: SectionKey, kids: &[Option<&Section>; 8], table: &ClassTable, base: Option<&Section>) -> Section {
    let source = kids.iter().flatten().map(|s| Some(s.source)).fold(None, Source::combine).unwrap_or(Source::Real);
    let stamp = kids.iter().flatten().map(|s| s.stamp).max().unwrap_or(0);
    let base = base.filter(|b| b.source != Source::Real && !b.is_all_air());
    if kids.iter().all(|k| k.is_none()) {
        return match base {
            // (no child at all: the base stays as it is)
            Some(b) => Section::from_parts_copy(parent, b),
            None => Section::empty(parent, source, stamp),
        };
    }
    let child_level = parent.level().saturating_sub(1);
    // (an octant whose child is not stored is air under the open sky, not light 0: see `voxel::OPEN_AIR`)
    let mut out = vec![voxel::OPEN_AIR; SECTION_VOLUME];
    let mut fill = vec![0u8; SECTION_VOLUME];
    let mut g = [0 as Voxel; 8];
    let mut gf = [0u8; 8];
    for y in 0..32usize {
        for z in 0..32usize {
            for x in 0..32usize {
                let c = (x >> 4) | (z >> 4) << 1 | (y >> 4) << 2;
                if let Some(k) = kids[c] {
                    let (bx, by, bz) = ((x & 15) * 2, (y & 15) * 2, (z & 15) * 2);
                    for (i, slot) in g.iter_mut().enumerate() {
                        let ci = voxel::index(bx + (i & 1), by + (i >> 2), bz + ((i >> 1) & 1));
                        *slot = k.get_index(ci);
                        gf[i] = k.fill_at(ci, table);
                    }
                    // (the voxel under a child of the bottom layer: this child's row below, or at its bottom row the top row of the lower child of the same octant column)
                    let lower = if c >= 4 { kids[c - 4] } else { None };
                    drop_snow_on_leaves(
                        &mut g,
                        |i| match (by, lower) {
                            (0, Some(l)) => l.get(bx + (i & 1), 31, bz + ((i >> 1) & 1)),
                            (0, None) => 0,
                            _ => k.get(bx + (i & 1), by - 1, bz + ((i >> 1) & 1)),
                        },
                        table,
                    );
                    out[voxel::index(x, y, z)] = reduce_group_level(&g, table, child_level);
                    fill[voxel::index(x, y, z)] = reduce_fill(&gf);
                }
            }
        }
    }
    if parent.level() >= SEAL_FROM_LEVEL {
        let before = out.clone();
        seal_caves(&mut out, table);
        // (a sealed voxel is rock: full)
        for (i, o) in out.iter().enumerate() {
            if *o != before[i] {
                fill[i] = crate::section::FILL_FULL;
            }
        }
    }
    let mut source = source;
    if let Some(b) = base {
        let mut took = false;
        for (i, o) in out.iter_mut().enumerate() {
            if *o == voxel::OPEN_AIR {
                let bv = b.get_index(i);
                if voxel::block_id(bv) != 0 {
                    *o = bv;
                    fill[i] = b.fill_at(i, table);
                    took = true;
                }
            }
        }
        if took {
            source = Source::combine(Some(source), Some(b.source)).unwrap_or(Source::Mixed);
        }
    }
    let sec = Section::from_voxels_fill(parent, source, stamp, out, fill, table);
    // (LOD F1: from level 3 the exact heights of the children, as the column plane)
    if parent.level() >= crate::colplane::COLUMN_MIN_LEVEL {
        let plane = crate::colplane::mip(parent, kids, table, base);
        return sec.with_columns(plane, table);
    }
    sec
}

/// The snow layer block.
const SNOW_LAYER: u16 = 78;

/// A snow layer on leaves is not a block of the mip: it would be a snow cube a voxel high on the canopy (the layer sits in the group's top layer over the
/// leaves of its bottom layer and wins as a flat of four, or it is alone in the group over the leaves of the group below: `below(i)` is the voxel under child
/// `i` of the bottom layer). The renderer whitens the top of far leaf voxels in cold biomes instead (`lod.wgsl`, snow on far canopies).
fn drop_snow_on_leaves(g: &mut [Voxel; 8], below: impl Fn(usize) -> Voxel, table: &ClassTable) {
    if !g.iter().any(|&v| voxel::block_id(v) == SNOW_LAYER) {
        return;
    }
    let bare = |v: Voxel| voxel::pack(0, voxel::biome(v), voxel::light(v));
    for i in 0..4 {
        if voxel::block_id(g[i + 4]) == SNOW_LAYER && table.is_leaves(g[i]) {
            g[i + 4] = bare(g[i + 4]);
        }
        if voxel::block_id(g[i]) == SNOW_LAYER && table.is_leaves(below(i)) {
            g[i] = bare(g[i]);
        }
    }
}

/// The first level whose air voxels are sealed ([`seal_caves`]).
pub const SEAL_FROM_LEVEL: u8 = 2;

/// Seam fix, rule 10: an air voxel with no sky light and no block light (the inside of a cave or of an overhang; "no data" air is lit) next to rock takes the
/// state of that rock (the most frequent opaque state of its six neighbours in the section, ties to the first of -x +x -y +y -z +z). Seen from far away a cave mouth is
/// then rock lit from outside, not a black hole. Only the voxels that touch rock are sealed (one step, read from the voxels as they were), so a wide cave keeps its
/// inside, which no ray reaches. Voxels on a section's border look at their neighbours inside the section only.
pub fn seal_caves(vox: &mut [Voxel], table: &ClassTable) {
    let before = vox.to_vec();
    let at = |x: usize, y: usize, z: usize| before[voxel::index(x, y, z)];
    for y in 0..32usize {
        for z in 0..32usize {
            for x in 0..32usize {
                let v = at(x, y, z);
                if !voxel::is_air(v) || voxel::sky_light(v) != 0 || voxel::block_light(v) != 0 {
                    continue;
                }
                let mut seen: [(u16, u8); 6] = [(0, 0); 6];
                let mut n = 0;
                for (dx, dy, dz) in [(-1i32, 0i32, 0i32), (1, 0, 0), (0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1)] {
                    let (nx, ny, nz) = (x as i32 + dx, y as i32 + dy, z as i32 + dz);
                    if !(0..32).contains(&nx) || !(0..32).contains(&ny) || !(0..32).contains(&nz) {
                        continue;
                    }
                    let w = at(nx as usize, ny as usize, nz as usize);
                    if table.class(w) != Class::Opaque {
                        continue;
                    }
                    // (a grass block's meta is a plant mark: a sealed voxel is plain rock)
                    let st = if voxel::block_id(w) == GRASS_BLOCK { voxel::state(w) & !15 } else { voxel::state(w) };
                    match seen[..n].iter_mut().find(|e| e.0 == st) {
                        Some(e) => e.1 += 1,
                        None => {
                            seen[n] = (st, 1);
                            n += 1;
                        }
                    }
                }
                let mut best: Option<(u16, u8)> = None;
                for &e in &seen[..n] {
                    if best.is_none_or(|b| e.1 > b.1) {
                        best = Some(e);
                    }
                }
                if let Some((st, _)) = best {
                    vox[voxel::index(x, y, z)] = voxel::pack(st, voxel::biome(v), voxel::light(v));
                }
            }
        }
    }
}

/// Rebuilds the mips above `changed` sections (already in `store`) up to `top_level`, level by level: a parent is recomputed from its
/// eight children, stored (or removed when it came out empty), and only parents whose stored copy actually changed are carried up, so
/// an edit that does not alter the coarse view stops early. Returns every key written or removed above the changed ones.
pub fn update_pyramid(store: &LodStore, changed: &[SectionKey], table: &ClassTable, top_level: u8) -> io::Result<Vec<SectionKey>> {
    Ok(update_pyramid_reach(store, changed, table, top_level)?.into_iter().map(|e| e.0).collect())
}

/// The neighbours (bit per face, [`ALL_FACES`] = all) of a mip section whose mesh its rewrite from `old` (what the store held) to `new` can alter: the faces a
/// changed voxel or fill byte lies within `NEIGHBOR_REACH` layers of (`neighbor_reach`, the rule the level-0 commit uses). A section that was not there, or that
/// is gone, reaches every neighbour (an absent section reads as open sky, an air one does not). A rewrite that only moved the source or the stamp reaches none.
fn pyramid_reach(old: Option<&Section>, new: &Section, table: &ClassTable) -> u8 {
    let Some(old) = old else { return ALL_FACES };
    if new.is_no_data() || old.is_no_data() {
        return ALL_FACES;
    }
    let mut faces = neighbor_reach(&old.to_dense(), &new.to_dense());
    // (the mesher reads the fill plane of a neighbour too: a plane that moved reaches like a voxel that did)
    if faces != ALL_FACES && (old.fill().is_some() || new.fill().is_some()) {
        let widen = |s: &Section| -> Vec<Voxel> { s.fill_dense(table).into_iter().map(Voxel::from).collect() };
        faces |= neighbor_reach(&widen(old), &widen(new));
    }
    // (LOD F3: the column mesher of a far level reads the border columns of its neighbours: a plane that moved at a border reaches that neighbour)
    if faces != ALL_FACES && new.key.level() >= crate::colplane::COLUMN_MIN_LEVEL {
        faces |= plane_reach(old, new, table);
    }
    faces
}

/// The neighbours (bit per face) whose column mesh can differ because the column plane of a far section went from `old` to `new`: the neighbour across a side whose border
/// row of columns changed, and the section below when a changed column reaches the section's bottom (it meshes its tops against the column above).
pub(crate) fn plane_reach(old: &Section, new: &Section, table: &ClassTable) -> u8 {
    use crate::colplane::plane_of;
    use crate::mesh::{FACE_DOWN, FACE_EAST, FACE_NORTH, FACE_SOUTH, FACE_WEST};
    let (a, b) = (plane_of(old, table), plane_of(new, table));
    if a == b {
        return 0;
    }
    let mut faces = 0u8;
    for i in 0..32 {
        for (x, z, face) in [(i, 0, FACE_NORTH), (i, 31, FACE_SOUTH), (0, i, FACE_WEST), (31, i, FACE_EAST)] {
            if a.column(x, z) != b.column(x, z) {
                faces |= 1 << face;
            }
        }
    }
    let low = |p: &crate::colplane::ColumnPlane, x: usize, z: usize| p.column(x, z).last().is_some_and(|s| s.bottom == 0);
    if (0..32).any(|i| (0..32).any(|j| (a.column(i, j) != b.column(i, j)) && (low(&a, i, j) || low(&b, i, j)))) {
        faces |= 1 << FACE_DOWN;
    }
    faces
}

/// [`update_pyramid`] with, for each key written or removed, the neighbours of the same level whose mesh the rewrite can alter ([`pyramid_reach`]): the caller
/// meshes the key again and only those neighbours (LOD-MEM-D: an ancestor used to queue itself and all six).
pub fn update_pyramid_reach(store: &LodStore, changed: &[SectionKey], table: &ClassTable, top_level: u8) -> io::Result<Vec<(SectionKey, u8)>> {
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
            let base = store.get(p)?;
            let m = downsample_over(p, &refs, table, base.as_ref());
            let old = store.meta(p);
            // (L2: a changed stamp alone is not a change: re-ingesting identical blocks must stop here, not rewrite every level above)
            let write_needed = if m.is_no_data() {
                old.is_some()
            } else {
                old.is_none_or(|o| o.version != m.version() || o.source != m.source || o.edges != m.edges())
            };
            if write_needed {
                let reach = pyramid_reach(base.as_ref(), &m, table);
                store.put(&m)?;
                touched.push((p, reach));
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
    use crate::mesh;
    use crate::testutil::{table, v, FLOWER, GLASS, GRASS, ICE, LEAVES, STONE, TALLGRASS, WATER};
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
        assert_eq!(voxel::block_id(reduce_group(&[v(WATER); 8], &t)), WATER);
    }

    #[test]
    fn a_snow_layer_over_leaves_is_not_a_snow_cube_in_the_mip() {
        let mut t = table();
        t.set(78, crate::voxel::Class::Opaque, false);
        // leaves at row 1, the snow on them at row 2 (the parity that splits them into two groups): the mip has no snow cube; on stone the snow stays
        for (under, want_snow) in [(LEAVES, false), (STONE, true)] {
            let child = filled(SectionKey::new(0, 0, 0, 0, 0), Source::Real, 1, |x, y, z| if x < 2 && z < 2 && y == 1 { v(under) } else if x < 2 && z < 2 && y == 2 { v(78) } else { 0 }, &t);
            let p = downsample(SectionKey::new(0, 1, 0, 0, 0), &[Some(&child), None, None, None, None, None, None, None], &t);
            assert_eq!(voxel::block_id(p.get(0, 1, 0)) == 78, want_snow, "over {under}");
            assert_eq!(voxel::block_id(p.get(0, 0, 0)), under, "the group of the leaves / the stone is itself");
        }
        // the same in one group (leaves at row 0, snow on them at row 1): the leaves, as the stone keeps its snow cube
        for (under, want_snow) in [(LEAVES, false), (STONE, true)] {
            let child = filled(SectionKey::new(0, 0, 0, 0, 0), Source::Real, 1, |x, y, z| if x < 2 && z < 2 && y == 0 { v(under) } else if x < 2 && z < 2 && y == 1 { v(78) } else { 0 }, &t);
            let p = downsample(SectionKey::new(0, 1, 0, 0, 0), &[Some(&child), None, None, None, None, None, None, None], &t);
            assert_eq!(voxel::block_id(p.get(0, 0, 0)) == 78, want_snow, "in one group over {under}");
        }
    }

    /// LOD-SHAPES: a coarse voxel over a lower slab is as high as the mean of its blocks (the level 1 parent of a slab roof lies lower than a cube).
    #[test]
    fn the_parent_of_a_slab_over_stone_has_the_mean_fill() {
        let mut t = table();
        t.set(44, crate::voxel::Class::Opaque, false);
        t.set_shape(44, crate::voxel::Shape::Slab);
        let child = filled(SectionKey::new(0, 0, 0, 0, 0), Source::Real, 1, |x, y, z| if x < 2 && z < 2 && y == 0 { v(STONE) } else if x < 2 && z < 2 && y == 1 { pack(44 << 4, 1, 0xF0) } else { 0 }, &t);
        let p = downsample(SectionKey::new(0, 1, 0, 0, 0), &[Some(&child), None, None, None, None, None, None, None], &t);
        assert!(t.is_opaque(p.get(0, 0, 0)));
        assert_eq!(p.fill_at(crate::voxel::index(0, 0, 0), &t), ((4 * 255 + 4 * 128 + 4) / 8) as u8);
        // without the shape the same blocks are a cube
        let mut plain = table();
        plain.set(44, crate::voxel::Class::Opaque, false);
        let child = filled(SectionKey::new(0, 0, 0, 0, 0), Source::Real, 1, |x, y, z| if x < 2 && z < 2 && y <= 1 { if y == 0 { v(STONE) } else { pack(44 << 4, 1, 0xF0) } } else { 0 }, &plain);
        let p = downsample(SectionKey::new(0, 1, 0, 0, 0), &[Some(&child), None, None, None, None, None, None, None], &plain);
        assert_eq!(p.fill_at(crate::voxel::index(0, 0, 0), &plain), 255);
    }

    /// lod-fix3 L7: the snow at the bottom row of an upper child sits on the top row of the lower child (a canopy that crosses the child boundary).
    #[test]
    fn a_snow_layer_at_the_bottom_row_of_a_child_over_leaves_in_the_lower_child_is_dropped_too() {
        let mut t = table();
        t.set(78, crate::voxel::Class::Opaque, false);
        for (under, want_snow) in [(LEAVES, false), (STONE, true)] {
            let lower = filled(SectionKey::new(0, 0, 0, 0, 0), Source::Real, 1, |x, y, z| if x < 2 && z < 2 && y == 31 { v(under) } else { 0 }, &t);
            let upper = filled(SectionKey::new(0, 0, 0, 1, 0), Source::Real, 1, |x, y, z| if x < 2 && z < 2 && y == 0 { v(78) } else { 0 }, &t);
            let kids = [Some(&lower), None, None, None, Some(&upper), None, None, None];
            let p = downsample(SectionKey::new(0, 1, 0, 0, 0), &kids, &t);
            assert_eq!(voxel::block_id(p.get(0, 16, 0)) == 78, want_snow, "over {under}");
            // (no lower child: nothing under the snow to say it is a canopy: it stays)
            let alone = downsample(SectionKey::new(0, 1, 0, 0, 0), &[None, None, None, None, Some(&upper), None, None, None], &t);
            assert_eq!(voxel::block_id(alone.get(0, 16, 0)), 78, "no lower child");
        }
    }

    #[test]
    fn opaque_beats_translucent_beats_air() {
        let t = table();
        let g = grp([v(STONE), AIR, AIR, AIR], [v(GLASS), v(GLASS), v(GLASS), v(GLASS)]);
        assert_eq!(voxel::state(reduce_group(&g, &t)), voxel::state(v(STONE)), "one opaque beats four glass");
        let g = grp([AIR; 4], [v(LEAVES), AIR, AIR, AIR]);
        // (LK-3: the voxel keeps the leaves and says how thin it is: a quarter or less, code 3)
        assert_eq!(voxel::state(reduce_group(&g, &t)), voxel::state(v(LEAVES)) | 3 << 2, "one leaf beats air");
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

    /// A table whose tall grass (31) is a card plant, as the game's is.
    fn card_table() -> ClassTable {
        let mut t = table();
        t.set_card(TALLGRASS, true);
        t
    }

    fn grass_marked(code: u16) -> Voxel {
        pack(GRASS << 4 | code, 1, 0)
    }

    /// LOD-SNOWGRASS: a plant over grass in one group marks the grass (the mark is the plant's code), whatever the parity of the ground's height.
    #[test]
    fn a_plant_over_grass_marks_the_grass_block_of_the_mip_at_levels_1_and_2() {
        let t = card_table();
        let g = grp([v(GRASS); 4], [v(TALLGRASS), AIR, AIR, AIR]);
        let m = reduce_group(&g, &t);
        assert_eq!(voxel::state(m), GRASS << 4 | 1, "tall grass: code 1");
        assert!(t.is_opaque(m) && !t.is_card(m));
        let g = grp([v(GRASS); 4], [v(FLOWER), AIR, AIR, AIR]);
        assert_eq!(voxel::state(reduce_group(&g, &t)), GRASS << 4 | 2, "a dandelion: code 2");
        let g = grp([v(GRASS); 4], [AIR; 4]);
        assert_eq!(voxel::state(reduce_group(&g, &t)), GRASS << 4, "no plant, no mark");
        // (a plant over stone has no grass to mark: it is dropped as before)
        let g = grp([v(STONE); 4], [v(TALLGRASS), AIR, AIR, AIR]);
        assert_eq!(voxel::state(reduce_group(&g, &t)), STONE << 4);
        // (the most frequent plant wins, ties to the lower code)
        let g = grp([v(GRASS); 4], [v(FLOWER), v(FLOWER), v(TALLGRASS), AIR]);
        assert_eq!(voxel::state(reduce_group(&g, &t)), GRASS << 4 | 2);
        let g = grp([v(GRASS); 4], [v(FLOWER), v(TALLGRASS), AIR, AIR]);
        assert_eq!(voxel::state(reduce_group(&g, &t)), GRASS << 4 | 1);
    }

    #[test]
    fn a_group_of_air_and_plants_is_the_plant_at_levels_1_and_2() {
        let t = card_table();
        let g = grp([AIR; 4], [v(TALLGRASS), AIR, AIR, AIR]);
        let m = reduce_group(&g, &t);
        assert_eq!(voxel::state(m), 31 << 4 | 1);
        assert!(t.is_card(m) && !t.is_opaque(m));
        let g = grp([AIR; 4], [v(FLOWER), AIR, AIR, AIR]);
        assert_eq!(voxel::state(reduce_group(&g, &t)), 37 << 4);
        // (a sapling or a mushroom is no plant mark: dropped)
        let mut t2 = card_table();
        t2.set(6, Class::Plant, false);
        t2.set_card(6, true);
        let g = grp([AIR; 4], [v(6), AIR, AIR, AIR]);
        assert_eq!(voxel::state(reduce_group(&g, &t2)), 0);
        // (eight tall grass: a group of the plant)
        assert_eq!(voxel::state(reduce_group(&[v(TALLGRASS); 8], &t)), 31 << 4 | 1);
    }

    /// Level 2 reads the marks of level 1 (child level 1); level 3 drops them (child level 2).
    #[test]
    fn the_marks_ride_up_to_level_2_and_are_gone_from_level_3() {
        let t = card_table();
        let plant1 = pack(31 << 4 | 1, 1, 0);
        // level 1 -> 2: a marked grass voxel under a plant voxel and a plain neighbour
        let g = grp([grass_marked(1), v(GRASS), v(GRASS), v(GRASS)], [AIR; 4]);
        assert_eq!(voxel::state(reduce_group_level(&g, &t, 1)), GRASS << 4 | 1, "the mark rides up");
        let g = grp([v(GRASS); 4], [plant1, AIR, AIR, AIR]);
        assert_eq!(voxel::state(reduce_group_level(&g, &t, 1)), GRASS << 4 | 1, "a plant voxel over grass marks it");
        let g = grp([AIR; 4], [plant1, plant1, AIR, AIR]);
        assert_eq!(voxel::state(reduce_group_level(&g, &t, 1)), 31 << 4 | 1);
        assert_eq!(voxel::state(reduce_group_level(&[grass_marked(2); 8], &t, 1)), GRASS << 4 | 2, "eight marked blocks");
        // level 2 -> 3: plain grass, no plant
        let g = grp([grass_marked(1), grass_marked(1), v(GRASS), v(GRASS)], [AIR; 4]);
        assert_eq!(voxel::state(reduce_group_level(&g, &t, 2)), GRASS << 4);
        assert_eq!(voxel::state(reduce_group_level(&[grass_marked(1); 8], &t, 2)), GRASS << 4);
        let g = grp([AIR; 4], [plant1, plant1, AIR, AIR]);
        assert_eq!(voxel::state(reduce_group_level(&g, &t, 2)), 0);
        assert_eq!(voxel::state(reduce_group_level(&[plant1; 8], &t, 2)), 0);
    }

    #[test]
    fn marked_and_plain_grass_are_one_candidate_so_a_mark_never_loses_the_vote() {
        let t = card_table();
        // (two marked, two plain, four dirt: grass is four of eight, dirt four; the upper layer wins ties, and the mark is the group's)
        let dirt = pack(3 << 4, 1, 0);
        let mut tt = t.clone();
        tt.set(3, Class::Opaque, false);
        let g = grp([dirt; 4], [grass_marked(1), v(GRASS), grass_marked(1), v(GRASS)]);
        assert_eq!(voxel::state(reduce_group_level(&g, &tt, 1)), GRASS << 4 | 1);
    }

    fn leaf(meta: u16) -> Voxel {
        pack(LEAVES << 4 | meta, 1, 0)
    }

    fn code_of(v: Voxel) -> u16 {
        (voxel::meta(v) as u16 >> 2) & 3
    }

    #[test]
    fn leaf_groups_store_their_fill_in_quartiles() {
        let t = table();
        // 8 leaves: full (also when the level-0 decay flags differ); 4: half; 1: a quarter or less; the shape rule keeps one leaf over air
        let full = [leaf(0), leaf(4), leaf(8), leaf(12), leaf(0), leaf(0), leaf(4), leaf(0)];
        let r = reduce_group(&full, &t);
        assert_eq!((voxel::block_id(r), code_of(r), voxel::meta(r) & 3), (LEAVES, 0, 0), "the decay flags are not a fill code");
        assert_eq!(code_of(reduce_group(&grp([leaf(0), leaf(0), leaf(0), leaf(0)], [AIR; 4]), &t)), 2);
        assert_eq!(code_of(reduce_group(&grp([leaf(0), AIR, AIR, AIR], [AIR; 4]), &t)), 3);
        assert_eq!(code_of(reduce_group(&grp([leaf(0), leaf(0), leaf(0), AIR], [leaf(0), leaf(0), leaf(0), leaf(0)]), &t)), 0, "7 of 8 is full");
        assert_eq!(code_of(reduce_group(&grp([leaf(0), leaf(0), leaf(0), leaf(0)], [leaf(0), leaf(0), AIR, AIR]), &t)), 1, "6 of 8");
        // a uniform group of eight level-0 leaves with decay flags is full too
        assert_eq!(code_of(reduce_group(&[leaf(12); 8], &t)), 0);
        // the leaf type survives, the flags do not split the vote
        let r = reduce_group(&grp([leaf(1), leaf(5), leaf(9), leaf(0)], [AIR; 4]), &t);
        assert_eq!(voxel::meta(r) & 3, 1);
    }

    #[test]
    fn the_fill_of_coarser_levels_averages_the_codes_of_their_children() {
        let t = table();
        // level-1 children: two full (code 0), two at 3/4 (code 1), the rest air: (2 + 1.5) / 8 = 0.4375 -> code 2
        let g = grp([leaf(0), leaf(0), leaf(4), leaf(4)], [AIR; 4]);
        assert_eq!(code_of(reduce_group_level(&g, &t, 1)), 2);
        // the same children read as level 0 are all full: 4 / 8
        assert_eq!(code_of(reduce_group_level(&g, &t, 0)), 2);
        // eight children of 3/4 give 3/4, and 1/4s stay at 1/4
        assert_eq!(code_of(reduce_group_level(&[leaf(4); 8], &t, 1)), 1);
        assert_eq!(code_of(reduce_group_level(&[leaf(12); 8], &t, 1)), 3);
        // children with a fill of 1/2 and 1/4 over air (8 leaves of mixed codes): (4 * .5 + 4 * .25) / 8 = 0.375 -> 2.5 -> round = 3
        let g = grp([leaf(8), leaf(8), leaf(8), leaf(8)], [leaf(12), leaf(12), leaf(12), leaf(12)]);
        assert_eq!(code_of(reduce_group_level(&g, &t, 1)), 3);
        // fill code thresholds
        assert_eq!([leaf_fill_code(1.0), leaf_fill_code(0.875), leaf_fill_code(0.86), leaf_fill_code(0.5), leaf_fill_code(0.125), leaf_fill_code(0.0)], [0, 0, 1, 2, 3, 3]);
        assert_eq!([leaf_fill(leaf(12), 0), leaf_fill(leaf(12), 1), leaf_fill(leaf(8), 2)], [1.0, 0.25, 0.5]);
    }

    #[test]
    fn ice_keeps_its_surface_like_water() {
        // PT22-WATER: ice over a (shallow) lake floor: the group is ice, not the floor (the floor-coloured voxel top and wall stood above a frozen lake beside a finer level)
        let t = table();
        let g = grp([v(STONE); 4], [v(ICE), v(ICE), AIR, AIR]);
        assert_eq!(voxel::block_id(reduce_group(&g, &t)), ICE);
        let g = grp([v(STONE); 4], [v(ICE); 4]);
        assert_eq!(voxel::block_id(reduce_group(&g, &t)), ICE);
        // ice over water over the floor
        let g = grp([v(STONE), v(WATER), v(WATER), v(WATER)], [v(ICE), v(ICE), v(ICE), v(ICE)]);
        assert_eq!(voxel::block_id(reduce_group(&g, &t)), ICE);
        // the shore keeps its rule: one ice child against more opaque ones in the top layer is the shore
        let g = grp([v(STONE); 4], [v(ICE), v(STONE), v(STONE), AIR]);
        assert_eq!(voxel::state(reduce_group(&g, &t)), voxel::state(v(STONE)));
        // ice below, air above (not the surface): the opaque rule as before
        let g = grp([v(ICE), v(ICE), v(STONE), v(STONE)], [AIR; 4]);
        assert_eq!(voxel::state(reduce_group(&g, &t)), voxel::state(v(STONE)));
        // and it holds on up: a level-2 group of level-1 ice voxels over a level-1 floor voxel is ice again
        let g = grp([v(STONE); 4], [reduce_group(&grp([v(ICE); 4], [AIR; 4]), &t); 4]);
        assert_eq!(voxel::block_id(reduce_group_level(&g, &t, 1)), ICE);
        // plain water is unchanged
        let g = grp([v(STONE); 4], [v(WATER), v(WATER), AIR, AIR]);
        assert_eq!(voxel::block_id(reduce_group(&g, &t)), WATER);
    }

    #[test]
    fn water_keeps_its_surface() {
        let t = table();
        // water on a sand/stone floor, air above the water: the group is water, not the floor
        let g = grp([v(STONE); 4], [v(WATER), v(WATER), AIR, AIR]);
        assert_eq!(voxel::block_id(reduce_group(&g, &t)), WATER);
        // water below, air above: that is not the surface of the group -> the floor/opaque rule applies (stone is opaque, wins)
        let g = grp([v(WATER), v(WATER), v(STONE), v(STONE)], [AIR; 4]);
        assert_eq!(voxel::state(reduce_group(&g, &t)), voxel::state(v(STONE)));
        // an opaque block in the top layer (shore) keeps the shore, even against more water below
        let g = grp([v(WATER); 4], [v(WATER), v(GRASS), AIR, AIR]);
        assert_eq!(voxel::state(reduce_group(&g, &t)), voxel::state(v(GRASS)));
        // water under glass-free air column of only water: water wins by class too
        let g = grp([v(WATER); 4], [v(WATER), v(WATER), AIR, AIR]);
        assert_eq!(voxel::block_id(reduce_group(&g, &t)), WATER);
    }

    #[test]
    fn a_water_surface_keeps_vanillas_height_at_every_level() {
        let t = table();
        // level 0 -> 1: the sea block at y = 62 (the group covers 62..64): top 62.889
        let g = grp([v(WATER); 4], [AIR; 4]);
        let l1 = reduce_group_level(&g, &t, 0);
        assert_eq!(voxel::block_id(l1), WATER);
        assert_eq!(crate::mesh::water_fill(voxel::meta(l1)), 7, "(8/9) / 2 of 16 = 7.1");
        // and up: the group below the surface group is full water, the upper one is the surface of the level below
        let mut top = l1;
        // (levels 2 to 4: the 16ths of a coarser voxel are wider than the error; at level 5 a 32-block voxel rounds the sea to full)
        for level in 1..4u8 {
            let size = (1u32 << (level + 1)) as f32;
            // the group covers [base, base + size): the surface child is the upper one, the lower one is full water
            let base = (62.889f32 / size).floor() * size;
            assert!(base + size / 2.0 <= 62.889, "the sea surface lies in the upper child at level {level}");
            let g = grp([v(WATER); 4], [top, top, top, top]);
            top = reduce_group_level(&g, &t, level);
            let fill = crate::mesh::water_fill(voxel::meta(top)) as f32;
            let height = base + size * fill / 16.0;
            assert!((height - 62.889).abs() < 0.2, "level {}: the surface is at {height}", level + 1);
        }
        // a deep interior is stable (the same value every time)
        let g = grp([v(WATER); 4], [v(WATER); 4]);
        assert_eq!(reduce_group_level(&g, &t, 0), reduce_group_level(&g, &t, 0));
    }

    #[test]
    fn a_water_voxel_takes_the_sky_light_of_its_bottom_layer() {
        let t = table();
        // the floor under shallow water: the surface child is bright (12), the child above the floor dark (6): the voxel's light is what reaches the bottom
        let dim = pack(WATER << 4, 0, 0x60);
        let bright = pack(WATER << 4, 0, 0xC0);
        let g = grp([dim; 4], [bright; 4]);
        assert_eq!(voxel::sky_light(reduce_group_level(&g, &t, 0)), 6);
        // no water in the bottom layer: the brightest water child
        let g = grp([AIR; 4], [dim, bright, dim, dim]);
        assert_eq!(voxel::sky_light(reduce_group_level(&g, &t, 0)), 12);
        // block light is the mean of the open children (V2-4: 5 over eight children, rounded half up)
        let lit = pack(WATER << 4, 0, 0x65);
        let g = grp([lit, dim, dim, dim], [bright; 4]);
        let r = reduce_group_level(&g, &t, 0);
        assert_eq!((voxel::sky_light(r), voxel::block_light(r)), (6, 1));
    }

    #[test]
    fn a_wet_group_is_water_by_majority_of_its_top_layer_and_dry_land_keeps_opaque_wins() {
        let t = table();
        // one shore column no longer turns a group of open water into land
        let g = grp([v(WATER); 4], [v(WATER), v(WATER), v(WATER), v(STONE)]);
        assert_eq!(voxel::block_id(reduce_group_level(&g, &t, 1)), WATER, "3 water over 1 stone");
        // two water over one sand column: water; one water column (a beach), a tie and a majority of land stay land; a group without water is untouched
        let g = grp([v(STONE); 4], [v(WATER), v(WATER), v(STONE), AIR]);
        assert_eq!(voxel::block_id(reduce_group_level(&g, &t, 1)), WATER);
        let g = grp([v(STONE); 4], [v(WATER), AIR, AIR, AIR]);
        assert_eq!(voxel::block_id(reduce_group_level(&g, &t, 1)), STONE);
        let g = grp([v(WATER); 4], [v(WATER), v(STONE), AIR, AIR]);
        assert_eq!(voxel::block_id(reduce_group_level(&g, &t, 1)), STONE);
        let g = grp([v(STONE); 4], [v(WATER), v(STONE), v(STONE), v(STONE)]);
        assert_eq!(voxel::block_id(reduce_group_level(&g, &t, 1)), STONE);
        let g = grp([v(STONE); 4], [v(STONE), v(STONE), AIR, AIR]);
        assert_eq!(voxel::block_id(reduce_group_level(&g, &t, 1)), STONE);
        // no group that was all opaque becomes water, whatever its children are
        for k in 0..16u32 {
            let pick = |i: u32| if (k >> i) & 1 == 1 { v(STONE) } else { v(GRASS) };
            let g = grp([pick(0), pick(1), pick(2), pick(3)], [pick(0), pick(1), pick(2), pick(3)]);
            assert_ne!(voxel::block_id(reduce_group_level(&g, &t, 1)), WATER);
        }
    }

    #[test]
    fn one_log_child_does_not_turn_a_canopy_into_a_trunk() {
        const LOG: u16 = 17;
        let mut t = table();
        t.set(LOG, Class::Opaque, false);
        let leaf = v(LEAVES);
        // a trunk child among leaves: leaves
        let g = grp([v(LOG), leaf, leaf, AIR], [leaf, leaf, AIR, AIR]);
        assert_eq!(voxel::block_id(reduce_group_level(&g, &t, 1)), LEAVES);
        // three opaque children still leave leaves, four make it wood
        let g = grp([v(LOG), v(LOG), v(LOG), leaf], [AIR; 4]);
        assert_eq!(voxel::block_id(reduce_group_level(&g, &t, 1)), LEAVES);
        let g = grp([v(LOG), v(LOG), v(LOG), v(LOG)], [leaf, leaf, AIR, AIR]);
        assert_eq!(voxel::block_id(reduce_group_level(&g, &t, 1)), LOG);
        // a bare trunk column stays log
        let g = grp([v(LOG), AIR, AIR, AIR], [v(LOG), AIR, AIR, AIR]);
        assert_eq!(voxel::block_id(reduce_group_level(&g, &t, 1)), LOG);
        // stone under a leaf stays stone when it fills the bottom layer
        let g = grp([v(STONE); 4], [leaf, AIR, AIR, AIR]);
        assert_eq!(voxel::block_id(reduce_group_level(&g, &t, 1)), STONE);
    }

    #[test]
    fn unlit_cave_air_next_to_rock_is_sealed_from_level_two() {
        let t = table();
        let rock = pack(STONE << 4, 4, 0x00);
        let dark = pack(0, 4, 0x00);
        let lit = pack(0, 4, 0xF0);
        let torch = pack(0, 4, 0x05);
        // a section of rock with a dark pocket 3 x 3 x 3, one lit air voxel and one torch-lit one
        let mut vox = vec![rock; SECTION_VOLUME];
        for y in 10..13 {
            for z in 10..13 {
                for x in 10..13 {
                    vox[voxel::index(x, y, z)] = dark;
                }
            }
        }
        vox[voxel::index(20, 20, 20)] = lit;
        vox[voxel::index(5, 5, 5)] = torch;
        vox[voxel::index(0, 0, 0)] = dark;
        let mut sealed = vox.clone();
        seal_caves(&mut sealed, &t);
        let idx = voxel::index;
        // the shell of the pocket is rock now, its middle voxel (no rock beside it) is still dark air
        assert_eq!(voxel::state(sealed[idx(10, 10, 10)]), STONE << 4);
        assert_eq!(voxel::state(sealed[idx(11, 10, 11)]), STONE << 4);
        assert!(voxel::is_air(sealed[idx(11, 11, 11)]), "the inside stays");
        assert_eq!(voxel::state(sealed[idx(0, 0, 0)]), STONE << 4);
        // lit air and torch-lit air are never sealed; the rock is untouched and the sealed voxel keeps its biome
        assert_eq!(sealed[idx(20, 20, 20)], lit);
        assert_eq!(sealed[idx(5, 5, 5)], torch);
        assert_eq!(sealed[idx(0, 5, 0)], rock);
        assert_eq!(voxel::biome(sealed[idx(10, 10, 10)]), 4);
        // "no data" air has sky light: never sealed
        let mut open = vec![voxel::OPEN_AIR; SECTION_VOLUME];
        open[0] = rock;
        let want = open.clone();
        seal_caves(&mut open, &t);
        assert_eq!(open, want);
        // dark air with no rock to take a state from is untouched
        let mut none = vec![dark; SECTION_VOLUME];
        seal_caves(&mut none, &t);
        assert!(none.iter().all(|&x| x == dark));
    }

    #[test]
    fn an_absent_child_is_open_air_so_the_faces_beside_it_are_not_black() {
        // one stone child in octant 0, the other seven are not stored: their octants are air under the open sky (sky light 15), not light 0
        let t = table();
        let stone = filled(SectionKey::new(0, 0, 0, 0, 0), Source::Real, 1, |_, _, _| v(STONE), &t);
        let mut kids: [Option<&Section>; 8] = [None; 8];
        kids[0] = Some(&stone);
        let p = downsample(SectionKey::new(0, 1, 0, 0, 0), &kids, &t);
        assert_eq!(voxel::block_id(p.get(3, 3, 3)), STONE);
        let air = p.get(20, 20, 20);
        assert!(voxel::is_air(air) && voxel::sky_light(air) == 15 && voxel::block_light(air) == 0, "{air:#x}");
        assert_eq!(p.get(20, 3, 3), voxel::OPEN_AIR);
    }

    /// LOD data audit H1 / M3: a child that holds real air (a chunk row without a block, over an ocean column too: biome 0) beats the seed terrain the base has
    /// there; only the octants whose child holds no data take the base.
    #[test]
    fn known_air_wins_over_the_seed_base_and_no_data_takes_it() {
        let t = table();
        let p = SectionKey::new(0, 1, 0, 0, 0);
        let stone = filled(p.child(0), Source::Real, 1, |_, _, _| v(STONE), &t);
        // child 4 (above child 0) is real and empty: all air, biome 0 (an ocean column), sky 15
        let mut air = Section::empty(p.child(4), Source::Real, 1);
        for i in 0..SECTION_VOLUME {
            air.set(i & 31, (i >> 10) & 31, (i >> 5) & 31, voxel::KNOWN_AIR);
        }
        air.refresh(&t);
        assert!(air.is_all_air() && !air.is_no_data());
        // the base: seed stone everywhere above the first layer
        let base = filled(p, Source::Seed, 9, |_, y, _| if y >= 1 { v(STONE) } else { 0 }, &t);
        let mut kids: [Option<&Section>; 8] = [None; 8];
        kids[0] = Some(&stone);
        kids[4] = Some(&air);
        let m = downsample_over(p, &kids, &t, Some(&base));
        // octant 4 (x, z < 16, y >= 16): real air, the seed stone is gone
        assert!(voxel::is_air(m.get(3, 20, 3)), "real air over the seed hill: {:#x}", m.get(3, 20, 3));
        assert_ne!(m.get(3, 20, 3), voxel::OPEN_AIR);
        // octant 1 (x >= 16): no child, the seed base fills it
        assert_eq!(voxel::block_id(m.get(20, 3, 3)), STONE);
        assert_eq!(m.source, Source::Mixed);
        // and a real-air voxel is not the "no data" value, an ocean column's included
        assert_ne!(voxel::KNOWN_AIR, voxel::OPEN_AIR);
        assert_ne!(voxel::biome(voxel::OPEN_AIR), 0);
    }

    /// LOD data audit H1: the biome 255 of "no data" casts no vote against a real biome.
    #[test]
    fn no_data_air_does_not_vote_for_the_biome() {
        let t = table();
        let st = pack(STONE << 4, 4, 0xF0);
        let g = grp([st, voxel::OPEN_AIR, voxel::OPEN_AIR, voxel::OPEN_AIR], [voxel::OPEN_AIR; 4]);
        assert_eq!(voxel::biome(reduce_group(&g, &t)), 4);
        assert_eq!(reduce_group(&[voxel::OPEN_AIR; 8], &t), voxel::OPEN_AIR, "a group of nothing is still no data");
    }

    #[test]
    fn biome_and_light() {
        let t = table();
        let a = pack(STONE << 4, 3, 0x12);
        let b = pack(STONE << 4, 7, 0xF0);
        let g = grp([a, a, b, AIR], [a, pack(0, 7, 0x05), AIR, AIR]);
        let r = reduce_group(&g, &t);
        assert_eq!(voxel::biome(r), 3, "3 x a beats the one b (the air votes for nothing in a group with blocks)");
        // (V2-4: the mean of the four air children: sky 0 everywhere, block light 5 over four rounded)
        assert_eq!(voxel::sky_light(r), 0);
        assert_eq!(voxel::block_light(r), 1);
        // lod-colours: the air above votes for nothing when the group holds a block: 1 stone of biome 3 and seven air voxels of biome 7 are biome 3
        let g = grp([a, AIR, AIR, AIR], [pack(0, 7, 0xF0), pack(0, 7, 0xF0), pack(0, 7, 0xF0), pack(0, 7, 0xF0)]);
        assert_eq!(voxel::biome(reduce_group(&g, &t)), 3, "the block's biome, not the air's");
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
        assert_eq!(voxel::block_id(l1.get(5, 20, 5)), WATER);
        assert_eq!(voxel::block_id(l1.get(5, 21, 5)), WATER);
        assert_eq!(voxel::state(l1.get(5, 22, 5)), 0);
        // the grass half: blocks y 40 is grass on top of stone: voxel y 20 covers blocks 40,41: grass + air = grass
        assert_eq!(voxel::state(l1.get(20, 19, 5)), STONE << 4);
        assert_eq!(voxel::state(l1.get(20, 20, 5)), GRASS << 4);
        assert_eq!(voxel::state(l1.get(20, 21, 5)), 0);
        // L2 exists (one voxel = 4 blocks): lake voxel y 10 (blocks 40..43) is water (water in its top layer: blocks 42,43 -> L1 y 21 water)
        let l2 = st.get(SectionKey::new(0, 2, 0, 0, 0)).unwrap().expect("L2 exists");
        assert_eq!(voxel::state(l2.get(2, 9, 2)), STONE << 4);
        assert_eq!(voxel::block_id(l2.get(2, 10, 2)), WATER);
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

    /// LOD-MEM-D: the stone floor of the tests below, an L0 section whose parent is the L1 section (1, 0, 1) (its octant x 1, y 0, z 1).
    fn floor_pair(st: &LodStore, t: &ClassTable) -> (Section, Section) {
        let k = SectionKey::new(0, 0, 3, 0, 3);
        // (its east neighbour at level 1 comes from the L0 section next to it)
        let e = SectionKey::new(0, 0, 4, 0, 3);
        let f = |key| filled(key, Source::Real, 1, |_, y, _| if y < 10 { v(STONE) } else { 0 }, t);
        let (a, b) = (f(k), f(e));
        st.put(&a).unwrap();
        st.put(&b).unwrap();
        (a, b)
    }

    #[test]
    fn a_new_or_removed_mip_reaches_every_neighbour_and_a_deep_edit_none() {
        let t = table();
        let dir = tempfile::tempdir().unwrap();
        let st = LodStore::open(dir.path(), 0).unwrap();
        let (mut a, _) = floor_pair(&st, &t);
        let k = a.key;
        let first = update_pyramid_reach(&st, &[k, SectionKey::new(0, 0, 4, 0, 3)], &t, 3).unwrap();
        assert!(!first.is_empty() && first.iter().all(|e| e.1 == ALL_FACES), "sections that were not there reach every neighbour: {first:?}");

        // one voxel above the floor, deep inside the L1 section it lands in (L1 voxel 16, 5, 16): no neighbour is told, at any level
        a.set(0, 10, 0, v(STONE));
        a.refresh(&t);
        st.put(&a).unwrap();
        let deep = update_pyramid_reach(&st, &[k], &t, 3).unwrap();
        assert!(!deep.is_empty());
        assert_eq!(deep[0].0.level(), 1);
        assert_eq!(deep[0].1, 0, "a change away from every border of the L1 section reaches no neighbour: {deep:?}");
        assert!(deep.iter().all(|e| e.1 != ALL_FACES), "{deep:?}");

        // the same at the east border of the L1 section (L1 voxel 31): only the east neighbour
        a.set(31, 10, 10, v(STONE));
        a.refresh(&t);
        st.put(&a).unwrap();
        let edge = update_pyramid_reach(&st, &[k], &t, 3).unwrap();
        assert_eq!(edge[0].1, 1 << mesh::FACE_EAST, "{edge:?}");

        // removing everything: the mips are gone, every neighbour looks again
        st.put(&Section::empty(k, Source::Real, 2)).unwrap();
        let gone = update_pyramid_reach(&st, &[k], &t, 3).unwrap();
        assert_eq!(gone.len(), 3);
        // (L3 above the neighbour pair keeps the other half: it is rewritten, not removed)
        assert!(gone.iter().filter(|e| e.0.level() < 3).all(|e| e.1 == ALL_FACES), "{gone:?}");

        // nothing changed: nothing is noted at all
        assert!(update_pyramid_reach(&st, &[k], &t, 3).unwrap().is_empty());
    }

    #[test]
    fn the_keys_of_the_reach_path_are_the_keys_of_the_plain_path() {
        let t = table();
        let (d1, d2) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (s1, s2) = (LodStore::open(d1.path(), 0).unwrap(), LodStore::open(d2.path(), 0).unwrap());
        let (mut a1, _) = floor_pair(&s1, &t);
        let (mut a2, _) = floor_pair(&s2, &t);
        let keys = [a1.key, SectionKey::new(0, 0, 4, 0, 3)];
        assert_eq!(update_pyramid(&s1, &keys, &t, 4).unwrap(), update_pyramid_reach(&s2, &keys, &t, 4).unwrap().into_iter().map(|e| e.0).collect::<Vec<_>>());
        for a in [&mut a1, &mut a2] {
            a.set(5, 10, 5, v(STONE));
            a.refresh(&t);
        }
        s1.put(&a1).unwrap();
        s2.put(&a2).unwrap();
        let plain = update_pyramid(&s1, &[a1.key], &t, 4).unwrap();
        let reach = update_pyramid_reach(&s2, &[a2.key], &t, 4).unwrap();
        assert_eq!(plain, reach.iter().map(|e| e.0).collect::<Vec<_>>());
        // (and the stores end up the same)
        for k in &plain {
            assert_eq!(s1.meta(*k).unwrap().version, s2.meta(*k).unwrap().version);
        }
    }

    /// The mesh of `n` with `s` on its west side (the other sides absent), as the client's mesh job makes it.
    fn mesh_west(n: &Section, s: &Section, t: &ClassTable) -> mesh::SectionMesh {
        let mut sides = [None; 6];
        sides[mesh::FACE_WEST as usize] = Some(s);
        mesh::mesh_section_cut(n, &mesh::Neighbors { sides }, t, &|_, _| false)
    }

    #[test]
    fn a_neighbour_the_reach_skips_meshes_the_same() {
        let t = table();
        let dir = tempfile::tempdir().unwrap();
        let st = LodStore::open(dir.path(), 0).unwrap();
        let (mut a, _) = floor_pair(&st, &t);
        let (k, ke) = (a.key, SectionKey::new(0, 0, 4, 0, 3));
        update_pyramid_reach(&st, &[k, ke], &t, 3).unwrap();
        // L1: the section holding `a` and the one east of it
        let (p, pe) = (k.parent().unwrap(), ke.parent().unwrap());
        let east = st.get(pe).unwrap().unwrap();
        let before = mesh_west(&east, &st.get(p).unwrap().unwrap(), &t);
        assert!(!before.is_empty());
        // deep edit: the reach says the east neighbour (which has `p` on its west) is not touched; and its mesh agrees
        a.set(0, 10, 0, v(STONE));
        a.refresh(&t);
        st.put(&a).unwrap();
        let r = update_pyramid_reach(&st, &[k], &t, 3).unwrap();
        let reach = r.iter().find(|e| e.0 == p).expect("the L1 section changed").1;
        assert_eq!(reach & (1 << mesh::FACE_EAST), 0);
        assert!(mesh_west(&east, &st.get(p).unwrap().unwrap(), &t) == before, "the east neighbour's mesh did not move");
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

    #[test]
    fn a_group_takes_the_mean_light_of_its_open_children_so_a_shaded_floor_stays_dark() {
        let t = table();
        let lit = pack(0, 0, 0xF0);
        let dark = pack(0, 0, 0x00);
        // a forest floor: the ground (stone, lit 0) below, above it two lit air voxels and two shaded ones under the canopy: the mean (7.5 -> 8), not the maximum 15
        let g = grp([v(STONE); 4], [lit, lit, dark, dark]);
        assert_eq!(voxel::sky_light(reduce_group(&g, &t)), 8, "half up");
        // the opaque children do not drag it down: stone with sky light 0 is not counted
        let g = grp([v(STONE); 4], [lit, lit, lit, dark]);
        assert_eq!(voxel::sky_light(reduce_group(&g, &t)), 11, "11.25 rounds to 11");
        // nothing open: the interior keeps the brightest
        let g = grp([pack(STONE << 4, 0, 0x30), pack(STONE << 4, 0, 0x90), v(STONE), v(STONE)], [v(STONE); 4]);
        assert_eq!(voxel::sky_light(reduce_group(&g, &t)), 9);
        // block light is averaged the same way
        let torch = pack(0, 0, 0x0F);
        let g = grp([v(STONE); 4], [torch, torch, dark, dark]);
        assert_eq!(voxel::block_light(reduce_group(&g, &t)), 8);
    }

    #[test]
    fn the_fill_of_a_parent_is_the_mean_of_its_children() {
        assert_eq!(reduce_fill(&[255; 8]), 255);
        assert_eq!(reduce_fill(&[0; 8]), 0);
        assert_eq!(reduce_fill(&[255, 255, 255, 255, 0, 0, 0, 0]), 128, "127.5 rounds half up");
        assert_eq!(reduce_fill(&[255, 0, 0, 0, 0, 0, 0, 0]), 32);
        assert_eq!(reduce_fill(&[10, 20, 30, 40, 50, 60, 70, 80]), 45);
    }

    /// Ground of `h` solid blocks at column `(x, z)` as a level-0 section's voxels (stone, light 15 above).
    fn ground_section(key: SectionKey, h: impl Fn(usize, usize) -> usize, t: &ClassTable) -> Section {
        filled(key, Source::Real, 1, |x, y, z| if y < h(x, z) { v(STONE) } else { pack(0, 1, 0xF0) }, t)
    }

    #[test]
    fn the_top_voxel_of_a_slope_holds_the_mean_ground_in_its_fill() {
        let t = table();
        let p = SectionKey::new(0, 1, 0, 0, 0);
        // a slope: the 2 x 2 columns of the group at (0, 0) are 10, 10, 12, 12 blocks high (x, z order of the group: dx | dz << 1)
        let h = |_x: usize, z: usize| 10 + 2 * (z & 1);
        let child = ground_section(p.child(0), h, &t);
        let m = downsample(p, &[Some(&child), None, None, None, None, None, None, None], &t);
        // the voxels (blocks 8..9, 10..11, 12..13) of the group at (0, 5, 0): full below, half in the top one, none above
        let at = |y: usize| m.fill_at(crate::voxel::index(0, y, 0), &t);
        assert_eq!(at(4), 255);
        assert_eq!(at(5), 128, "half of the top voxel's volume is ground: 4 of its 8 child blocks");
        assert_eq!(at(6), 0);
        // the mean ground height in blocks: 2 * (5 + fill / 255) = 11 = (10 + 10 + 12 + 12) / 4
        let height = 2.0 * (5.0 + at(5) as f32 / 255.0);
        assert!((height - 11.0).abs() < 0.01, "{height}");
        // the stored plane differs from the derived one here, so it is kept
        assert!(m.fill().is_some());
        // a flat group: the top voxel is full or empty, the plane is derived (not stored)
        let flat = ground_section(p.child(0), |_, _| 10, &t);
        let m = downsample(p, &[Some(&flat), None, None, None, None, None, None, None], &t);
        assert_eq!(m.fill_at(crate::voxel::index(0, 4, 0), &t), 255);
        assert_eq!(m.fill_at(crate::voxel::index(0, 5, 0), &t), 0);
        assert!(m.fill().is_none(), "no partial voxel: nothing to store");
    }

    #[test]
    fn the_fill_averages_again_at_every_level() {
        let t = table();
        // a level-1 child whose voxel row 2 is stone filled to 100/255 (the ground ends inside it) and whose rows below are full
        let p2 = SectionKey::new(0, 2, 0, 0, 0);
        let p1 = p2.child(0);
        let vox: Vec<Voxel> = (0..crate::SECTION_VOLUME).map(|i| if (i >> 10) <= 2 { v(STONE) } else { pack(0, 1, 0xF0) }).collect();
        let fill: Vec<u8> = (0..crate::SECTION_VOLUME).map(|i| match i >> 10 { 0 | 1 => 255, 2 => 100, _ => 0 }).collect();
        let c = Section::from_voxels_fill(p1, Source::Real, 1, vox, fill, &t);
        assert_eq!(c.fill_at(crate::voxel::index(5, 2, 5), &t), 100);
        let m = downsample(p2, &[Some(&c), None, None, None, None, None, None, None], &t);
        // level 2: the voxel row 1 covers the child rows 2 (100) and 3 (0): (4 * 100 + 4 * 0) / 8 = 50; row 0 (rows 0 and 1) is full
        assert_eq!(m.fill_at(crate::voxel::index(2, 1, 2), &t), 50);
        assert_eq!(m.fill_at(crate::voxel::index(2, 0, 2), &t), 255);
        assert_eq!(m.fill_at(crate::voxel::index(2, 2, 2), &t), 0);
        assert!(t.is_opaque(m.get(2, 1, 2)), "opaque wins: the voxel is solid, its fill says how high");
    }

    #[test]
    fn a_sealed_cave_voxel_is_full() {
        let t = table();
        // a hollow of dark air (level-1 voxels 2..3 on every axis) inside stone: the level-2 voxel (1, 1, 1) is dark air, sealing makes it rock, and rock is full
        let p1 = SectionKey::new(0, 1, 0, 0, 0);
        let c = filled(p1.child(0), Source::Real, 1, |x, y, z| if (x / 4, y / 4, z / 4) == (1, 1, 1) { 0 } else { v(STONE) }, &t);
        let m1 = downsample(p1, &[Some(&c), None, None, None, None, None, None, None], &t);
        assert!(voxel::is_air(m1.get(2, 2, 2)));
        let p2 = SectionKey::new(0, 2, 0, 0, 0);
        let m2 = downsample(p2, &[Some(&m1), None, None, None, None, None, None, None], &t);
        assert!(t.is_opaque(m2.get(1, 1, 1)), "the sealed voxel is rock");
        assert_eq!(m2.fill_at(crate::voxel::index(1, 1, 1), &t), 255);
    }
}
