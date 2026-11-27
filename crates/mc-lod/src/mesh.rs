//! LOD slice L3: the mesher. One section (and its six same-level neighbours) in, packed **8-byte quads** out (PLAN section 5).
//!
//! A quad is a w x h rectangle of voxel faces that share state and light (LK-4: not the biome: the tint comes from the client's clipmap), found by a greedy merge per face direction and slice.
//! Pure data (no GPU, no block registry): the renderer decodes the quad in its vertex shader, looks the block's texture up per (state, face) and
//! tiles it once per block over the merged rectangle.
//!
//! ```text
//! word 0: x 0..5 | y 5..10 | z 10..15 | w-1 15..20 | h-1 20..25 | face 25..28 | flags 28..30 (bit 28: [`FLAG_WATER_TOP`], bit 29: [`FLAG_CUT`]) | leaf depth - 1 30..32 (LK-3)
//! word 1: state 0..16 | light 16..24 (sky << 4 | block) | biome 24..32 (the mesher's `tinted` callback decides: the client says no for every face since LK-4, so 0;
//!         `0xF8..=0xFF` marks a skirt (V2-4: the low three bits its drop), `0xF1..=0xF3` a risen column top and `0xE0..=0xEF` a morph wall of the level morph, see
//!         [`crate::morph`]; with bit 30 of word 0 ([`crate::surf::FLAG_SURF`]) an opaque face's byte is `drop << 4 | lift` of the surface-true tops, see [`crate::surf`])
//! ```
//! `x y z` is the voxel that owns the face (0..31); the face of a positive direction lies on the voxel's far side. The rectangle runs `w` voxels
//! along the face's first axis and `h` along its second ([`face_axes`]). Faces: 0 -Y, 1 +Y, 2 -Z, 3 +Z, 4 -X, 5 +X (vanilla's order).
//!
//! Which faces exist: a solid block shows a face to every neighbour that is not opaque; a translucent one (water, leaves, glass) shows it to a
//! neighbour that is not opaque and not the same block (water against water is hidden). Plants and air have no faces: plants are dropped from
//! level 1 up by the mip rule and not drawn at level 0 in this slice. A neighbour section that is absent counts as open sky (the boundary is
//! drawn, never a crack between levels), except for water: an absent neighbour counts as water for a water voxel's side and bottom faces (LK-1: no walls at
//! the edge of what is ingested; its top is always drawn). Water goes to its own list (the blended pass).

use crate::section::Section;
use crate::voxel::{self, Class, ClassTable, Voxel};
use crate::SECTION_DIM;

/// Face indices (vanilla's side order).
pub const FACE_DOWN: u8 = 0;
pub const FACE_UP: u8 = 1;
pub const FACE_NORTH: u8 = 2;
pub const FACE_SOUTH: u8 = 3;
pub const FACE_WEST: u8 = 4;
pub const FACE_EAST: u8 = 5;
/// LK-6: the two crossed cards of a plant (level 0): the diagonal from (0.05, 0.05) to (0.95, 0.95) in x / z, and the one from (0.05, 0.95) to (0.95, 0.05). A card is
/// a 1 x 1 quad of its voxel; they come after the six faces in `SectionMesh::solid` (all of [`FACE_CARD_A`], then all of [`FACE_CARD_B`]).
pub const FACE_CARD_A: u8 = 6;
pub const FACE_CARD_B: u8 = 7;

/// A packed quad (see the module docs).
pub type Quad = [u32; 2];

/// GP-1 R1 / LK-1 (flag, word 0 bit 28): the quad is a face of a water surface voxel (nothing above it): the vertex shader lowers its top edge. At level 0
/// by [`WATER_DROP`] of a block, where vanilla's fluid renderer puts the surface (`1 - 1/9`: `BlockFluid.getFluidHeightPercent(0)`); at level >= 1 to the
/// voxel's fill height ([`water_fill`], in 16ths of the voxel, kept in the water's meta nibble by the mip), so a sea is at 62.89 at every level.
pub const FLAG_WATER_TOP: u32 = 1 << 28;
/// Seam fix (flag, word 0 bit 29): a **cut wall**. The shader draws the LOD per chunk column (the cover mask hides the columns the exact renderer draws), and the
/// cut runs through the middle of a section, along the chunk planes. Where the LOD ground at the plane is higher than the real ground (a mip rounds it up), the cut is
/// an open volume of back faces: the sea floor without its water, a cave floor, the clear colour. So the mesher keeps the walls the voxels hide against each other on
/// every chunk plane ([`cut_walls`]) and flags them; the shader draws such a fragment only where the column in front of it is covered by real terrain.
pub const FLAG_CUT: u32 = 1 << 29;
/// The coarsest level whose voxels are aligned with the chunk planes (a voxel of 2^level blocks divides 16) and that can border real terrain.
pub const CUT_MAX_LEVEL: u8 = 4;
/// V2-1: a level skirt (see [`skirts`]): a wall face the mesher hid against the same-level neighbour, kept for the seam where the neighbour is not drawn at this
/// level. Marked by the biome byte of word 1 ([`SKIRT_BIOME`]; word 0 has no free bit left: bit 29 is the cut wall). The shader draws it without ambient occlusion
/// (its front is the neighbour's solid voxel) and without the cut wall's test.
pub const SKIRT_BIOME: u8 = 0xF8;
/// V2-1: the most skirt quads one side of a section can have (a 32 x 32 border, every cell its own quad; LOD-SEAL: 16 bits a side in the renderer's table).
pub const SKIRT_MAX: usize = SECTION_DIM * SECTION_DIM;
/// True for a skirt quad (see [`SKIRT_BIOME`]: a marker byte of 0xF8 and up, the low three bits the drop of its top edge; not a surface quad, whose byte holds its two edges).
pub fn is_skirt(q: &Quad) -> bool {
    if crate::colmesh::is_column(q) {
        // (LOD F3: a column quad's top byte is a height; its skirt mark is in the light byte)
        return crate::colmesh::is_skirt(q);
    }
    q[1] >> 24 >= SKIRT_BIOME as u32 && q[0] & crate::surf::FLAG_SURF == 0
}
/// LK-3: the quad's leaf depth minus one (word 0, bits 30..32): the leaf voxels behind a leaf face, counted inward from its owner, at most [`LEAF_DEPTH_MAX`]. The
/// shader turns it into the layers of foliage a ray crosses (hashed alpha, the fill behind the holes). It is part of the merge key; 0 on every other face.
pub const LEAF_DEPTH_SHIFT: u32 = 30;
pub const LEAF_DEPTH_MAX: u32 = 4;
/// LOD-PT0718-B (L-g, user 2026-11-21): how many voxel layers of a canopy a section draws as real faces (fancy-leaves style: the faces between leaf voxels that a ray through
/// a hole of the outer leaves can reach), by the section's level: 4 at level 0, then 3, 2 and 1 (the plain shell) from level 3 on. The faces on the last layer carry the leaf depth
/// behind them ([`leaf_depth`]); the faces in front of it carry 0 (the shader counts them as one layer: the geometry behind the hole is there).
pub const fn leaf_layers(level: u8) -> u32 {
    match level {
        0 => 4,
        1 => 3,
        2 => 2,
        _ => 1,
    }
}
/// The still water surface sits this far below the top of its block (1/9, as the `f32` the fluid renderer computes).
pub const WATER_DROP: f32 = 1.0 / 9.0;

/// Seam fix: the world height of a coarse (level >= 2) water surface after the vertex shader's snap to the nearest `block + 8/9`, where real water lies (the mip's 16ths
/// of a voxel of 2^L blocks round the sea up to 63.0). Mirrored by `lod.wgsl` `place`.
pub fn snap_water_top(world_y: f32) -> f32 {
    (world_y - 8.0 / 9.0).round() + 8.0 / 9.0
}

/// LK-1: the fill height of a water voxel of level >= 1, in 16ths of the voxel (1..=16), from its meta nibble (0 = full, 1..=15 = n/16).
#[inline]
pub const fn water_fill(meta: u8) -> u8 {
    if meta & 15 == 0 {
        16
    } else {
        meta & 15
    }
}
/// The meta nibble that stores a fill of `sixteenths` (1..=16) of a water voxel (16 = full = 0).
#[inline]
pub const fn water_fill_meta(sixteenths: u8) -> u8 {
    sixteenths & 15
}

/// The axes of a face's rectangle: (axis along `w`, axis along `h`, normal axis); 0 = x, 1 = y, 2 = z.
pub const fn face_axes(face: u8) -> (usize, usize, usize) {
    match face {
        0 | 1 => (0, 2, 1),
        2 | 3 => (0, 1, 2),
        _ => (2, 1, 0),
    }
}

/// Whether the face points to the positive direction of its normal axis.
pub const fn face_positive(face: u8) -> bool {
    face & 1 == 1
}

/// The six neighbours of a section at its level, indexed by face (the section on that side). `None` is open sky.
#[derive(Clone, Copy, Default)]
pub struct Neighbors<'a> {
    pub sides: [Option<&'a Section>; 6],
}

/// The mesh of one section.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SectionMesh {
    /// Solid and cut-out faces (the opaque pass): the faces sorted by direction, then (V2-1) the level skirts, [`SectionMesh::skirts`] counts of them per side
    /// (-Z, +Z, -X, +X, in that order) at the end, every one marked [`SKIRT_BIOME`].
    pub solid: Vec<Quad>,
    /// V2-1: how many of the last quads of `solid` are skirts of the sides -Z, +Z, -X, +X.
    pub skirts: [u16; 4],
    /// Water faces (the blended pass).
    pub water: Vec<Quad>,
    /// LK-4: the biome of the columns whose surface is in this section (see [`Surface`]); None when no column of it has its top here.
    pub surface: Option<Box<Surface>>,
    /// LK-5: the occupancy of the section and its one-voxel apron (see [`occupancy`]), for the renderer's ambient occlusion. The client's mesh job fills it for the
    /// levels that draw it ([`AO_MAX_LEVEL`]); `None` = no occlusion data (an empty section, nothing opaque in reach, or a level beyond).
    pub occupancy: Option<Box<[u32; OCC_WORDS]>>,
    /// V2-5: the light of the section and its one-voxel apron (see [`light_plane`]), for the renderer's per-vertex smooth light. The client's mesh job fills it for the levels
    /// that smooth their light ([`SMOOTH_LIGHT_MAX_LEVEL`]); `None` = the faces keep the quad's light.
    pub light: Option<Box<[u8; LIGHT_CELLS]>>,
}

/// LK-5: the finest levels (0..=this) whose sections get occupancy data: beyond them one voxel is 8+ blocks and the corner rule would darken whole hills.
pub const AO_MAX_LEVEL: u8 = 2;
/// LK-5: edge of the occupancy cube: the section's 32 voxels and a one-voxel apron on every side.
pub const OCC_DIM: usize = SECTION_DIM + 2;
/// LK-5: words of the occupancy bits (`OCC_DIM`^3 bits).
pub const OCC_WORDS: usize = (OCC_DIM * OCC_DIM * OCC_DIM).div_ceil(32);

/// LK-5: the index of the occupancy bit of the voxel `(x, y, z)` (each -1..=32, relative to the section's minimum corner).
#[inline]
pub const fn occ_index(x: i32, y: i32, z: i32) -> usize {
    (x + 1) as usize + OCC_DIM * ((z + 1) as usize + OCC_DIM * (y + 1) as usize)
}

/// LK-5: bit `occ_index(x, y, z)` of an occupancy block.
#[inline]
pub fn occ_get(words: &[u32; OCC_WORDS], x: i32, y: i32, z: i32) -> bool {
    let i = occ_index(x, y, z);
    words[i >> 5] >> (i & 31) & 1 == 1
}

/// LK-5: which voxels of `s` and its one-voxel apron are opaque (`Class::Opaque`: leaves and glass do not occlude, as `ao_light` of the block renderer counts only
/// solid blocks), for the ambient occlusion of the distant terrain. The apron comes from the six face neighbours the mesher already holds. An apron voxel on an
/// edge or a corner of the cube lies in a diagonal section the mesher does not have: it is opaque only when the nearest voxel of EVERY face neighbour it touches is
/// (LOD-SHADOW-LINES, playtest P19-10: copying one of them, the first axis's, made flat ground whose top is the section's top layer read the ground beside the border as
/// the cell above it, a dark line of occlusion along every section border in x, fanning out across deserts seen from high up; a missed corner shade at a section edge is
/// invisible next to that). An absent neighbour is open (not opaque), as the mesher reads it. `None` when no voxel is opaque.
pub fn occupancy(s: &Section, n: &Neighbors<'_>, table: &ClassTable) -> Option<Box<[u32; OCC_WORDS]>> {
    let mut out = Box::new([0u32; OCC_WORDS]);
    let mut any = false;
    let dim = SECTION_DIM as i32;
    for y in -1..=dim {
        for z in -1..=dim {
            for x in -1..=dim {
                let c = [x, y, z];
                let outside = |a: usize| c[a] < 0 || c[a] >= dim;
                let opaque = if !(0..3).any(outside) {
                    table.class(s.get(x as usize, y as usize, z as usize)) == Class::Opaque
                } else {
                    // (every outside axis names a face neighbour; in it, the other outside axes clamp to its nearest voxel: all of them must be opaque)
                    (0..3).filter(|&a| outside(a)).all(|a| {
                        // (vanilla's face order: 0 -Y, 1 +Y, 2 -Z, 3 +Z, 4 -X, 5 +X)
                        let face = match (a, c[a] < 0) {
                            (1, true) => FACE_DOWN,
                            (1, false) => FACE_UP,
                            (2, true) => FACE_NORTH,
                            (2, false) => FACE_SOUTH,
                            (_, true) => FACE_WEST,
                            (_, false) => FACE_EAST,
                        };
                        let Some(o) = n.sides[face as usize] else { return false };
                        let mut q = [0usize; 3];
                        for (b, qb) in q.iter_mut().enumerate() {
                            *qb = if b == a {
                                if c[a] < 0 {
                                    SECTION_DIM - 1
                                } else {
                                    0
                                }
                            } else {
                                c[b].clamp(0, dim - 1) as usize
                            };
                        }
                        table.class(o.get(q[0], q[1], q[2])) == Class::Opaque
                    })
                };
                if opaque {
                    let i = occ_index(x, y, z);
                    out[i >> 5] |= 1 << (i & 31);
                    any = true;
                }
            }
        }
    }
    any.then_some(out)
}

/// V2-5: cells of the light plane (the occupancy's cube, one byte a cell).
pub const LIGHT_CELLS: usize = OCC_DIM * OCC_DIM * OCC_DIM;
/// V2-5: words of the light plane in the renderer's side data (four cells a word, cell `occ_index` at byte `i & 3` of word `i >> 2`).
pub const LIGHT_WORDS: usize = LIGHT_CELLS.div_ceil(4);
/// V2-5: a light-plane cell that is not a light: a cell that blocks light, or one in a section the mesher does not have (a diagonal one, an absent one). Vanilla's smooth
/// lighting (and [`smooth_light`]) reads such a cell as the cell in front of the face; so does the shader. A real light of 0xFF (sky 15 and block 15 at once, a lit lava
/// cell) is stored as 0xFE.
pub const LIGHT_UNKNOWN: u8 = 0xFF;

/// V2-5 (shading bricks, the near levels): the light (sky << 4 | block) of every cell of the section and its one-voxel apron, [`LIGHT_UNKNOWN`] where there is none to
/// read (see there). With it the fragment shader lights a face the way the real chunks do, per vertex and interpolated over the voxel face ([`plane_face_light`] is the CPU
/// mirror), where the mesher's quad carries one value for the face's middle. `None` when no cell has a light.
pub fn light_plane(s: &Section, n: &Neighbors<'_>, table: &ClassTable) -> Option<Box<[u8; LIGHT_CELLS]>> {
    let mut out = Box::new([LIGHT_UNKNOWN; LIGHT_CELLS]);
    let mut any = false;
    let dim = SECTION_DIM as i32;
    for y in -1..=dim {
        for z in -1..=dim {
            for x in -1..=dim {
                if let Some(v) = crate::morph::get_ext(s, n, x, y, z) {
                    if !table.is_opaque(v) {
                        out[occ_index(x, y, z)] = voxel::light(v).min(LIGHT_UNKNOWN - 1);
                        any = true;
                    }
                }
            }
        }
    }
    any.then_some(out)
}

/// V2-5: the CPU mirror of the shader's per-vertex smooth light: `(sky, block)` (0..15, fractional) at `(fu, fv)` (0..1 along the face's two axes, [`face_axes`]) of the face
/// of the voxel `p`, from the light plane: each corner of the face is the mean of the four cells of the layer in front of it (the cell in front, the two beside the corner, the
/// diagonal one; a cell that is not a light counts as the cell in front, so does the diagonal one when both beside it are not), the face interpolates its corners
/// bilinearly (vanilla's `renderStandardBlockWithAmbientOcclusion`). `None` when the cell in front is not a light.
pub fn plane_face_light(plane: &[u8; LIGHT_CELLS], p: [usize; 3], face: u8, fu: f32, fv: f32) -> Option<(f32, f32)> {
    let (au, av, an) = face_axes(face);
    let mut f = [p[0] as i32, p[1] as i32, p[2] as i32];
    f[an] += if face_positive(face) { 1 } else { -1 };
    let cell = |du: i32, dv: i32| {
        let mut q = f;
        q[au] += du;
        q[av] += dv;
        plane[occ_index(q[0], q[1], q[2])]
    };
    let front = cell(0, 0);
    if front == LIGHT_UNKNOWN {
        return None;
    }
    let or_front = |l: u8| if l == LIGHT_UNKNOWN { front } else { l };
    let corner = |su: i32, sv: i32| -> (f32, f32) {
        let (a, b, d) = (cell(su, 0), cell(0, sv), cell(su, sv));
        let d = if (a == LIGHT_UNKNOWN && b == LIGHT_UNKNOWN) || d == LIGHT_UNKNOWN { front } else { d };
        let ls = [front, or_front(a), or_front(b), d];
        (ls.iter().map(|&l| (l >> 4) as f32).sum::<f32>() / 4.0, ls.iter().map(|&l| (l & 15) as f32).sum::<f32>() / 4.0)
    };
    let (c00, c10, c01, c11) = (corner(-1, -1), corner(1, -1), corner(-1, 1), corner(1, 1));
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    Some((mix(mix(c00.0, c10.0, fu), mix(c01.0, c11.0, fu), fv), mix(mix(c00.1, c10.1, fu), mix(c01.1, c11.1, fu), fv)))
}

/// LK-4: the biome of every column of a section whose highest block lies in it (the column's top: a block with air above it, inside the section or in
/// the section above, whose first layer is air or which is not there). The tint clipmap of the client reads it; the quads carry no biome any more.
/// Column `z * 32 + x`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Surface {
    pub biome: [u8; 1024],
    /// Bit `z * 32 + x`: the column has its top here.
    pub mask: [u32; 32],
}

impl Surface {
    /// Whether column `(x, z)` has its top in the section.
    #[inline]
    pub fn has(&self, x: usize, z: usize) -> bool {
        let i = z * SECTION_DIM + x;
        self.mask[i >> 5] >> (i & 31) & 1 == 1
    }
}

/// The surface map of `s` (None when no column has its top in it).
pub fn surface_of(s: &Section, n: &Neighbors<'_>) -> Option<Box<Surface>> {
    let up = n.sides[FACE_UP as usize];
    let mut out = Box::new(Surface { biome: [0; 1024], mask: [0; 32] });
    let mut any = false;
    for z in 0..SECTION_DIM {
        for x in 0..SECTION_DIM {
            let Some(y) = (0..SECTION_DIM).rev().find(|&y| !voxel::is_air(s.get(x, y, z))) else { continue };
            if y == SECTION_DIM - 1 && up.is_some_and(|u| !voxel::is_air(u.get(x, 0, z))) {
                continue;
            }
            let i = z * SECTION_DIM + x;
            out.biome[i] = voxel::biome(s.get(x, y, z));
            out.mask[i >> 5] |= 1 << (i & 31);
            any = true;
        }
    }
    any.then_some(out)
}

/// How many voxel layers of a section, counted from a face, the same-level neighbour across that face reads when it meshes: its faces look at the layer next to
/// them, the occupancy apron and the skirts at one, a cut wall at the voxels above that layer, a leaf face's depth at most [`LEAF_DEPTH_MAX`] layers in. One more
/// than that is kept as a margin (`neighbor_reach_stays_inside_the_reach` checks the mesher against it).
pub const NEIGHBOR_REACH: usize = LEAF_DEPTH_MAX as usize + 1;

/// Every neighbour of a section (bit `face` for the neighbour on that face, [`FACE_DOWN`] .. [`FACE_EAST`]): what a new or unknown change reaches.
pub const ALL_FACES: u8 = 0x3F;

/// The neighbours whose mesh can differ because the section's voxels went from `old` to `new` (bit `face`, as [`ALL_FACES`]): those across a face that a changed voxel
/// lies within [`NEIGHBOR_REACH`] layers of. A change deeper inside reaches no neighbour, only the section's own mesh. Both slices are dense, `voxel::index` order.
pub fn neighbor_reach(old: &[Voxel], new: &[Voxel]) -> u8 {
    debug_assert!(old.len() == crate::SECTION_VOLUME && new.len() == crate::SECTION_VOLUME);
    const LAST: usize = SECTION_DIM - NEIGHBOR_REACH;
    let mut mask = 0u8;
    for y in 0..SECTION_DIM {
        for z in 0..SECTION_DIM {
            let row = voxel::index(0, y, z)..voxel::index(0, y, z) + SECTION_DIM;
            let (a, b) = (&old[row.clone()], &new[row]);
            if a == b {
                continue;
            }
            // (the first and the last x that differ)
            let lo = a.iter().zip(b).position(|(p, q)| p != q).unwrap_or(0);
            let hi = a.iter().zip(b).rposition(|(p, q)| p != q).unwrap_or(0);
            if y < NEIGHBOR_REACH {
                mask |= 1 << FACE_DOWN;
            }
            if y >= LAST {
                mask |= 1 << FACE_UP;
            }
            if z < NEIGHBOR_REACH {
                mask |= 1 << FACE_NORTH;
            }
            if z >= LAST {
                mask |= 1 << FACE_SOUTH;
            }
            if lo < NEIGHBOR_REACH {
                mask |= 1 << FACE_WEST;
            }
            if hi >= LAST {
                mask |= 1 << FACE_EAST;
            }
            if mask == ALL_FACES {
                return mask;
            }
        }
    }
    mask
}

impl SectionMesh {
    pub fn is_empty(&self) -> bool {
        self.solid.is_empty() && self.water.is_empty()
    }
    pub fn quads(&self) -> usize {
        self.solid.len() + self.water.len()
    }
}

/// Packs a quad. `x y z` 0..31, `w h` 1..32.
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn pack_quad(x: u32, y: u32, z: u32, w: u32, h: u32, face: u8, state: u16, light: u8, biome: u8) -> Quad {
    debug_assert!(x < 32 && y < 32 && z < 32 && (1..=32).contains(&w) && (1..=32).contains(&h) && face < 8);
    [x | y << 5 | z << 10 | (w - 1) << 15 | (h - 1) << 20 | (face as u32) << 25, state as u32 | (light as u32) << 16 | (biome as u32) << 24]
}

/// The fields of a packed quad: `(x, y, z, w, h, face, state, light, biome)`.
#[inline]
#[allow(clippy::type_complexity)]
pub fn unpack_quad(q: Quad) -> (u32, u32, u32, u32, u32, u8, u16, u8, u8) {
    let a = q[0];
    (a & 31, (a >> 5) & 31, (a >> 10) & 31, ((a >> 15) & 31) + 1, ((a >> 20) & 31) + 1, ((a >> 25) & 7) as u8, q[1] as u16, (q[1] >> 16) as u8, (q[1] >> 24) as u8)
}

/// The light a face with nothing beside it (an absent neighbour section, or the world's edge) receives: full sky.
pub(crate) const OPEN_LIGHT: u8 = 0xF0;

#[inline]
fn visible(a: Voxel, b: Voxel, table: &ClassTable) -> bool {
    match table.class(a) {
        Class::Opaque => table.class(b) != Class::Opaque,
        Class::Translucent => {
            if table.class(b) == Class::Opaque {
                return false;
            }
            if table.is_water(a) && table.is_water(b) {
                return false;
            }
            voxel::block_id(a) != voxel::block_id(b)
        }
        Class::Air | Class::Plant => false,
    }
}

/// The voxel beside (x, y, z) in direction `face`, or `None` when it lies in an absent neighbour section.
#[inline]
fn beside(s: &Section, n: &Neighbors<'_>, p: [usize; 3], face: u8) -> Option<Voxel> {
    let (.., axis) = face_axes(face);
    let pos = face_positive(face);
    let mut q = p;
    if pos {
        if p[axis] + 1 < SECTION_DIM {
            q[axis] += 1;
            return Some(s.get(q[0], q[1], q[2]));
        }
        q[axis] = 0;
    } else {
        if p[axis] > 0 {
            q[axis] -= 1;
            return Some(s.get(q[0], q[1], q[2]));
        }
        q[axis] = SECTION_DIM - 1;
    }
    n.sides[face as usize].map(|o| o.get(q[0], q[1], q[2]))
}

/// LOD-RAILS: the levels that draw the rails of fences and walls (a post of a level-2 voxel is already four blocks wide of the real fence).
pub const RAIL_MAX_LEVEL: u8 = 1;
/// LOD-RAILS: the rail bits of the fence / wall voxel `a` at `p`, to go into the meta nibble of its state: 1 west, 2 east, 4 north, 8 south, set where the voxel beside it in
/// that direction is of its own block or one a fence connects to ([`ClassTable::connects`]); a neighbour in a section that is not there does not connect. Always 0 above
/// [`RAIL_MAX_LEVEL`], so the tile of a post carries no rails there (and a wall's own meta, the mossy type, is not read).
fn rail_bits(s: &Section, n: &Neighbors<'_>, table: &ClassTable, p: [usize; 3], a: Voxel) -> u16 {
    if s.key.level() > RAIL_MAX_LEVEL {
        return 0;
    }
    [FACE_WEST, FACE_EAST, FACE_NORTH, FACE_SOUTH]
        .iter()
        .enumerate()
        .filter(|&(_, &f)| beside(s, n, p, f).is_some_and(|b| table.connects(a, b)))
        .fold(0, |acc, (i, _)| acc | 1 << i)
}

/// LK-3: the leaf voxels from the owner `p` of a leaf face inward (against the normal), 1..=[`LEAF_DEPTH_MAX`]; the run goes on into the neighbour section
/// behind the face and ends at one that is not there.
fn leaf_depth(s: &Section, n: &Neighbors<'_>, p: [usize; 3], face: u8, table: &ClassTable) -> u32 {
    let (.., an) = face_axes(face);
    let step = if face_positive(face) { -1i32 } else { 1 };
    let mut cur = Some(s);
    let mut c = p[an] as i32;
    let mut depth = 1;
    while depth < LEAF_DEPTH_MAX {
        c += step;
        if !(0..SECTION_DIM as i32).contains(&c) {
            cur = n.sides[(face ^ 1) as usize];
            c = c.rem_euclid(SECTION_DIM as i32);
        }
        let Some(sec) = cur else { break };
        let mut q = p;
        q[an] = c as usize;
        if !table.is_leaves(sec.get(q[0], q[1], q[2])) {
            break;
        }
        depth += 1;
    }
    depth
}

/// LOD-PT0718-B (L-f): the highest level whose faces take the light vanilla's smooth lighting gives the face's middle (see [`smooth_light`]); the coarser levels' voxels carry a mean already.
pub const SMOOTH_LIGHT_MAX_LEVEL: u8 = 1;

/// LOD-PT0718-B (L-f): the light of the middle of a face of the voxel at `p` as the real chunks' smooth lighting has it. Vanilla (`RenderBlocks.renderStandardBlockWithAmbientOcclusion`) lights each
/// corner of a face with the mean of four cells of the layer in front of it (the cell in front, the two beside the corner and the one diagonal to it; a cell that blocks light counts as the cell in
/// front, `getAoBrightness`; so does the diagonal one when both of its neighbours block) and the middle of the face is the mean of its corners' values: the 3 x 3 cells in front of the face
/// weighted 1 2 1 / 2 4 2 / 1 2 1 over 16, sky and block light apart. A face used to take the light of the one cell in front: the shadow under a canopy or at a cave mouth, smooth in the real
/// chunks, was a patchwork of one-block squares in the LOD. A cell that is not in a section at hand (a diagonal section, an absent one) counts as the cell in front.
fn smooth_light(s: &Section, n: &Neighbors<'_>, table: &ClassTable, p: [usize; 3], face: u8, front: u8) -> u8 {
    let (au, av, an) = face_axes(face);
    let step = if face_positive(face) { 1 } else { -1 };
    let at = |du: i32, dv: i32| -> Option<Voxel> {
        let mut q = [p[0] as i32, p[1] as i32, p[2] as i32];
        q[an] += step;
        q[au] += du;
        q[av] += dv;
        crate::morph::get_ext(s, n, q[0], q[1], q[2])
    };
    // (the light of a cell: the cell in front where it blocks light or is not there)
    let open = |v: Option<Voxel>| v.filter(|&v| !table.is_opaque(v)).map(voxel::light);
    let (mut sky, mut blk) = (0u32, 0u32);
    for dv in -1..=1i32 {
        for du in -1..=1i32 {
            let w = ((2 - du.abs()) * (2 - dv.abs())) as u32;
            let l = if du == 0 && dv == 0 {
                front
            } else if du != 0 && dv != 0 && at(du, 0).is_none_or(|v| table.is_opaque(v)) && at(0, dv).is_none_or(|v| table.is_opaque(v)) {
                // (both cells beside the corner block, or are unknown: the corner takes the front cell's, as vanilla's does)
                front
            } else {
                open(at(du, dv)).unwrap_or(front)
            };
            sky += w * u32::from(l >> 4);
            blk += w * u32::from(l & 15);
        }
    }
    (((sky + 8) / 16) << 4 | ((blk + 8) / 16)) as u8
}

/// LOD-PT0718-B (L-g): from the voxel in front of a face of the leaf voxel at `p` outward: `(run, open)` = the leaf voxels in a row (counted up to `limit`) and whether the row
/// ends in something a ray can pass (air, water, glass, a section that is not there) rather than a solid block. A face between two leaf voxels is drawn when `run < limit` and `open`.
fn leaf_run_ahead(s: &Section, n: &Neighbors<'_>, table: &ClassTable, p: [usize; 3], face: u8, limit: u32) -> (u32, bool) {
    let (.., an) = face_axes(face);
    let step = if face_positive(face) { 1i32 } else { -1 };
    let mut cur = Some(s);
    let mut c = p[an] as i32;
    let mut run = 0;
    loop {
        c += step;
        if !(0..SECTION_DIM as i32).contains(&c) {
            cur = n.sides[face as usize];
            c = c.rem_euclid(SECTION_DIM as i32);
        }
        let Some(sec) = cur else { return (run, true) };
        let mut q = p;
        q[an] = c as usize;
        let v = sec.get(q[0], q[1], q[2]);
        if !table.is_leaves(v) {
            return (run, !table.is_opaque(v));
        }
        if run >= limit {
            return (run, false);
        }
        run += 1;
    }
}

/// Meshes `s`. `tinted(state, face)` says whether a face is coloured by its biome (grass tops, leaves, water): only then does the biome take part
/// in the merge and in the quad.
pub fn mesh_section(s: &Section, n: &Neighbors<'_>, table: &ClassTable, tinted: &dyn Fn(u16, u8) -> bool) -> SectionMesh {
    mesh_impl(s, n, table, tinted, true, false, false, false)
}

/// LOD F3 (PT22-PLAN slice 8): the far levels (>= [`crate::colplane::COLUMN_MIN_LEVEL`]) are meshed from their column plane ([`crate::colmesh`]), DH style, by the three
/// renderer entry points below ([`mesh_section`], the plain voxel mesher the tests and tools use, stays as it was). `MC_LOD_COLUMNS=0` is the A/B switch (voxel quads, as before F3).
pub fn columns_enabled() -> bool {
    #[cfg(test)]
    if let Some(v) = COLUMNS_TEST.with(std::cell::Cell::get) {
        return v;
    }
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var("MC_LOD_COLUMNS").as_deref() != Ok("0"))
}

#[cfg(test)]
thread_local! {
    /// The tests' override of [`columns_enabled`] (a test thread only).
    pub(crate) static COLUMNS_TEST: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

fn columns_for(s: &Section) -> bool {
    s.key.level() >= crate::colplane::COLUMN_MIN_LEVEL && columns_enabled()
}

/// [`mesh_section`] plus the cut walls of the LOD / real seam ([`FLAG_CUT`]): what the renderer draws.
pub fn mesh_section_cut(s: &Section, n: &Neighbors<'_>, table: &ClassTable, tinted: &dyn Fn(u16, u8) -> bool) -> SectionMesh {
    if columns_for(s) {
        return crate::colmesh::mesh_columns(s, n, table, true);
    }
    mesh_impl(s, n, table, tinted, true, true, false, false)
}

/// [`mesh_section_cut`] for a section that gets a [`light_plane`] (the renderer's per-vertex smooth light): the faces that the shader lights from the plane merge whatever
/// their baked light is (the key leaves it out, [`PLANE_LIT`]), so the near levels have fewer quads for the same picture. A section without a plane, a face without a
/// known light in front of it, the walls and every level above [`SMOOTH_LIGHT_MAX_LEVEL`] keep the light in the key.
pub fn mesh_section_cut_plane(s: &Section, n: &Neighbors<'_>, table: &ClassTable, tinted: &dyn Fn(u16, u8) -> bool) -> SectionMesh {
    if columns_for(s) {
        return crate::colmesh::mesh_columns(s, n, table, true);
    }
    mesh_impl(s, n, table, tinted, true, true, false, true)
}

/// [`mesh_section_cut`] plus the level morph's data ([`crate::morph`]): the faces of the column tops carry their rise toward the parent level's top (they merge only
/// with faces of the same rise) and the morph walls follow the quads of each side direction. With the shader's morph weight at 0 the picture is
/// [`mesh_section_cut`]'s. Faces the caller tints by biome keep their biome and do not rise (the client tints none since LK-4).
pub fn mesh_section_morph(s: &Section, n: &Neighbors<'_>, table: &ClassTable, tinted: &dyn Fn(u16, u8) -> bool) -> SectionMesh {
    if columns_for(s) {
        return crate::colmesh::mesh_columns(s, n, table, true);
    }
    mesh_impl(s, n, table, tinted, true, true, true, false)
}

/// The light of the cut wall of voxel `p` on side `face` (horizontal), or `None` when the wall is not kept: the wall is hidden against an opaque neighbour, lies on a
/// chunk plane ([`CUT_MAX_LEVEL`]) and is one of the top two of its column on either side of the plane (the exposed steps).
fn cut_wall(s: &Section, n: &Neighbors<'_>, table: &ClassTable, p: [usize; 3], face: u8, b: Voxel) -> Option<u8> {
    const LAST: usize = SECTION_DIM - 1;
    let level = s.key.level();
    let (.., an) = face_axes(face);
    if level > CUT_MAX_LEVEL || face < FACE_NORTH || table.class(b) != Class::Opaque {
        return None;
    }
    let plane = p[an] + face_positive(face) as usize;
    if !plane.is_multiple_of(16usize >> level) {
        return None;
    }
    // (the voxels above the owner and above the neighbour; beyond the section's top: the owner's section above, the neighbour's are unknown)
    let own_up = |k: usize| -> Option<Voxel> {
        if p[1] + k < SECTION_DIM {
            Some(s.get(p[0], p[1] + k, p[2]))
        } else {
            n.sides[FACE_UP as usize].map(|o| o.get(p[0], p[1] + k - SECTION_DIM, p[2]))
        }
    };
    let nb_up = |k: usize| -> Option<Voxel> {
        if p[1] + k >= SECTION_DIM {
            return None;
        }
        let mut q = p;
        let inside = if face_positive(face) { p[an] < LAST } else { p[an] > 0 };
        if inside {
            q[an] = if face_positive(face) { p[an] + 1 } else { p[an] - 1 };
            Some(s.get(q[0], p[1] + k, q[2]))
        } else {
            q[an] = if face_positive(face) { 0 } else { LAST };
            n.sides[face as usize].map(|o| o.get(q[0], p[1] + k, q[2]))
        }
    };
    let open_own = |x: Option<Voxel>| x.is_none_or(|x| table.class(x) != Class::Opaque);
    let open_nb = |x: Option<Voxel>| x.is_some_and(|x| table.class(x) != Class::Opaque);
    if !(open_own(own_up(1)) || open_own(own_up(2)) || open_nb(nb_up(1)) || open_nb(nb_up(2))) {
        return None;
    }
    Some([nb_up(1), nb_up(2), own_up(1), own_up(2)].into_iter().flatten().find(|&x| table.class(x) != Class::Opaque).map_or(OPEN_LIGHT, voxel::light))
}

/// V2-4: the step wall of voxel `p` on the horizontal side `face`: the face of an opaque voxel against an opaque one that the plain mesher hides, when the tops of the
/// two differ (a lowered top beside a full voxel or a lower top, [`crate::surf`]). The face of the *taller* one is drawn from the lower top (`lift`) to its own (`drop`
/// below its voxel's top when it is a lowered top itself). The cell of the merge, or `None` when the two tops are level (nothing opens between them).
fn step_wall(s: &Section, n: &Neighbors<'_>, table: &ClassTable, p: [usize; 3], face: u8) -> Option<u64> {
    use crate::surf::{locate, surf_byte, top16};
    let (.., an) = face_axes(face);
    let (x, y, z) = (p[0] as i32, p[1] as i32, p[2] as i32);
    let mut b = [x, y, z];
    b[an] += if face_positive(face) { 1 } else { -1 };
    let (own, oi) = locate(s, n, x, y, z)?;
    let (nb, ni) = locate(s, n, b[0], b[1], b[2])?;
    if own.fill_at(oi, table) == 255 && nb.fill_at(ni, table) == 255 {
        return None;
    }
    let (ta, tb) = (top16(s, n, table, x, y, z), top16(s, n, table, b[0], b[1], b[2]));
    if ta <= tb {
        return None;
    }
    // (the light of the open voxel over the lower top, else over the owner's)
    let light = [locate(s, n, b[0], b[1] + 1, b[2]), locate(s, n, x, y + 1, z)]
        .into_iter()
        .flatten()
        .map(|(sec, i)| sec.get_index(i))
        .find(|&v| table.class(v) != Class::Opaque)
        .map_or(OPEN_LIGHT, voxel::light);
    let st = face_state(own.get_index(oi));
    Some(1 << 32 | 1 << 38 | (surf_byte(16 - ta, tb) as u64) << 24 | (light as u64) << 16 | st as u64)
}

/// [`mesh_section`]; `leaf_depths` false leaves the depth out of the quads and the merge key (the test of the quad count); `cut` adds the cut walls.
#[allow(clippy::too_many_arguments)]
fn mesh_impl(s: &Section, n: &Neighbors<'_>, table: &ClassTable, tinted: &dyn Fn(u16, u8) -> bool, leaf_depths: bool, cut: bool, morph: bool, plane_merge: bool) -> SectionMesh {
    let mut out = SectionMesh::default();
    if s.is_all_air() {
        return out;
    }
    // (V2-4: surface-true tops and step walls where a fill plane is in reach; such a section is not morphed, the morph aims at the mip's rounded-up top)
    let surf = crate::surf::enabled(s, n, table);
    // (L-g: the real layers of a canopy at this level; 1 = the plain shell, also without leaf depths in the quads (the quad-count test))
    let leaf_layers = if leaf_depths { leaf_layers(s.key.level()) } else { 1 };
    let smooth = s.key.level() <= SMOOTH_LIGHT_MAX_LEVEL;
    // (the faces the light plane lights leave the baked light out of the merge key; not with the morph's rises, whose biome bytes the shader reads differently)
    let plane_merge = plane_merge && smooth && !morph;
    // (the level morph: the rise of every column top, None when it is off or nothing of the section rises)
    let rises = if morph && !surf { crate::morph::rise_map(s, n, table) } else { None };
    // (cell: 0 = no face, else bit 32 | biome << 24 | light << 16 | state, bit 33 marks water and bit 34 a water surface face, bits 35..37 the leaf depth - 1, bit 37 a cut wall or a skirt,
    // bit 38 a surface quad: the biome byte is `drop << 4 | lift`)
    let mut cells = [0u64; SECTION_DIM * SECTION_DIM];
    for face in 0..6u8 {
        let (au, av, an) = face_axes(face);
        for slice in 0..SECTION_DIM {
            let mut any = false;
            for v in 0..SECTION_DIM {
                for u in 0..SECTION_DIM {
                    let mut p = [0usize; 3];
                    p[au] = u;
                    p[av] = v;
                    p[an] = slice;
                    let a = s.get(p[0], p[1], p[2]);
                    let cell = &mut cells[v * SECTION_DIM + u];
                    *cell = 0;
                    if voxel::is_air(a) {
                        continue;
                    }
                    let mut front_lit = false;
                    let (b, light) = match beside(s, n, p, face) {
                        Some(b) => {
                            front_lit = !table.is_opaque(b);
                            (b, voxel::light(b))
                        }
                        // LK-1: water against a section that is not there (the edge of the ingested world, or nothing but air): no wall (only its top is open)
                        None if face != FACE_UP && table.is_water(a) => continue,
                        None => (0, OPEN_LIGHT),
                    };
                    // (L-g: a face between two leaf voxels of the same block that a ray through the outer leaves reaches: within `leaf_layers` of the canopy's surface, open behind)
                    let mut leaf_run = 0;
                    let mut inner = false;
                    if leaf_layers > 1 && table.is_leaves(a) {
                        let (run, open) = leaf_run_ahead(s, n, table, p, face, leaf_layers);
                        leaf_run = run;
                        // (no inner faces facing down: a canopy's underside is hardly seen from the ground at LOD range, and a sixth of the quads)
                        inner = open && run < leaf_layers && face != FACE_DOWN && table.is_leaves(b) && voxel::block_id(a) == voxel::block_id(b);
                    }
                    if !inner && !visible(a, b, table) {
                        if surf && face >= FACE_NORTH && table.is_opaque(a) && table.is_opaque(b) {
                            if let Some(c) = step_wall(s, n, table, p, face) {
                                *cell = c;
                                any = true;
                                continue;
                            }
                        }
                        if cut {
                            if let Some(cl) = cut_wall(s, n, table, p, face, b) {
                                let st = face_state(a);
                                let mut biome = if tinted(st, face) { voxel::biome(a) } else { 0 };
                                // (V2-4: a cut wall of a lowered top stops at the ground too)
                                let mut surf_bit = 0u64;
                                if surf && biome == 0 && table.is_opaque(a) {
                                    let h = crate::surf::top16(s, n, table, p[0] as i32, p[1] as i32, p[2] as i32);
                                    if h < 16 {
                                        biome = crate::surf::surf_byte(16 - h, 0);
                                        surf_bit = 1 << 38;
                                    }
                                }
                                *cell = 1 << 32 | 1 << 37 | surf_bit | (biome as u64) << 24 | (cl as u64) << 16 | st as u64;
                                any = true;
                            }
                        }
                        continue;
                    }
                    let mut st = face_state(a);
                    // (LOD-RAILS: a fence or wall post carries its connections in the meta nibble, so its faces get the rails between the posts)
                    if table.is_thin(a) {
                        st = (st & !15) | rail_bits(s, n, table, p, a);
                    }
                    let mut biome = if tinted(st, face) { voxel::biome(a) } else { 0 };
                    let water = table.is_water(a);
                    // (the level morph: the up face and the side faces of a column top carry its rise; the map holds opaque tops only, so never water or leaves)
                    if let Some(r) = &rises {
                        if biome == 0 && face != FACE_DOWN {
                            let k = r.get(p);
                            if k != crate::morph::NOT_TOP {
                                biome = crate::morph::top_byte(k);
                            }
                        }
                    }
                    // (V2-4: the top face of a lowered top and the top edge of its side faces)
                    let mut surf_bit = 0u64;
                    if surf && biome == 0 && face != FACE_DOWN && table.is_opaque(a) {
                        let h = crate::surf::top16(s, n, table, p[0] as i32, p[1] as i32, p[2] as i32);
                        if h < 16 {
                            biome = crate::surf::surf_byte(16 - h, 0);
                            surf_bit = 1 << 38;
                        }
                    }
                    // (the voxel above, if it is in a section that is not there, counts as open)
                    let top = water && face != FACE_DOWN && !beside(s, n, p, FACE_UP).is_some_and(|up| table.is_water(up));
                    // (L-f: the smooth lighting of the real chunks, near; water has its own brightness there)
                    let light = if smooth && !water { smooth_light(s, n, table, p, face, light) } else { light };
                    // (L-g: with `leaf_layers` > 1 only the last real layer stands for the leaves behind it; the layers in front of it have the geometry behind their holes)
                    let depth = if leaf_depths && table.is_leaves(a) && !(leaf_layers > 1 && leaf_run + 1 < leaf_layers) { leaf_depth(s, n, p, face, table) - 1 } else { 0 };
                    // (V2-5b: a solid face with a light in front of it is lit from the plane in the shader, so its baked light is no part of the merge key)
                    let plane_lit = plane_merge && front_lit && !water && (surf_bit != 0 || biome < 0xE0);
                    *cell = (plane_lit as u64) << 39 | 1 << 32 | surf_bit | (water as u64) << 33 | (top as u64) << 34 | (depth as u64) << 35 | (biome as u64) << 24 | (light as u64) << 16 | st as u64;
                    any = true;
                }
            }
            if any {
                merge_slice(&mut cells, face, slice, &mut out);
            }
        }
        // (the morph walls of this side direction follow its faces: the list stays sorted by direction, the renderer's face runs hold them)
        if let Some(r) = &rises {
            if face >= FACE_NORTH {
                morph_walls(s, n, table, r, face, &mut cells, &mut out);
            }
        }
    }
    cards(s, n, table, &mut out);
    out.surface = surface_of(s, n);
    skirts(s, n, table, surf, &mut out);
    out
}

/// The level morph's walls of one side direction ([`crate::morph`]). Two column tops of the same height that stand side by side have no face between them. When
/// the owner's top rises more than the neighbour's, a slit opens under the owner's lifted top, seen from the neighbour's side: the wall closes it. It is a
/// side face of the owner's voxel that the shader draws *above* the voxel, from `1 + m * bottom` to `1 + m * top` voxels over its floor (no height without the
/// morph); state = the owner's, light = the open voxel above the neighbour. Equal bytes merge along the border. A neighbour top one voxel lower that would end
/// above the owner's top (its rise greater by two or more) is not covered: the level switch pops there as before.
fn morph_walls(s: &Section, n: &Neighbors<'_>, table: &ClassTable, rises: &crate::morph::RiseMap, face: u8, cells: &mut [u64; SECTION_DIM * SECTION_DIM], out: &mut SectionMesh) {
    use crate::morph::{get_ext, is_top, rise_at, wall_byte, NOT_TOP};
    let (au, av, an) = face_axes(face);
    let step: i32 = if face_positive(face) { 1 } else { -1 };
    for slice in 0..SECTION_DIM {
        let mut any = false;
        for v in 0..SECTION_DIM {
            for u in 0..SECTION_DIM {
                let mut p = [0usize; 3];
                p[au] = u;
                p[av] = v;
                p[an] = slice;
                cells[v * SECTION_DIM + u] = 0;
                let ra = rises.get(p);
                if ra == NOT_TOP || ra == 0 {
                    continue;
                }
                let mut b = [p[0] as i32, p[1] as i32, p[2] as i32];
                b[an] += step;
                // (the neighbour: a column top at the same height; inside the section the map has it, across the border it is worked out from the neighbour section)
                let rb = match rises.at(b[0], b[1], b[2]) {
                    Some(NOT_TOP) => continue,
                    Some(r) => r,
                    None if is_top(s, n, table, b[0], b[1], b[2]) => rise_at(s, n, table, b[0], b[1], b[2]),
                    None => continue,
                };
                if rb >= ra {
                    continue;
                }
                let light = get_ext(s, n, b[0], b[1] + 1, b[2]).map_or(OPEN_LIGHT, voxel::light);
                let st = voxel::state(s.get(p[0], p[1], p[2]));
                cells[v * SECTION_DIM + u] = 1 << 32 | (wall_byte(ra, rb) as u64) << 24 | (light as u64) << 16 | st as u64;
                any = true;
            }
        }
        if any {
            merge_slice(cells, face, slice, out);
        }
    }
}

/// LOD-SEAL: the seal walls (every border wall of a solid voxel next to a solid voxel, not only the exposed top two) are on; `MC_LOD_SEAL=0` turns them off for an A/B.
pub fn seal_enabled() -> bool {
    #[cfg(test)]
    if let Some(v) = SEAL_TEST.with(std::cell::Cell::get) {
        return v;
    }
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var("MC_LOD_SEAL").as_deref() != Ok("0"))
}

#[cfg(test)]
thread_local! {
    /// The tests' override of [`seal_enabled`] (a test thread only).
    static SEAL_TEST: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// V2-1: the level skirts. A solid voxel on a horizontal border of the section whose neighbour across the border is solid too has no face (the wall is
/// inside the ground). When the neighbour is drawn at another level (a finer one whose ground lies below the coarse voxel's rounded-up top, or a coarser one
/// whose ground is higher) that wall is what closes the slit between the two grounds. So the mesher keeps, per side, the hidden wall of every voxel that is
/// one of the top two of its column on either side of the border (the exposed steps), light = the open voxel above the border; the renderer draws a side only
/// where the neighbouring node is not drawn at this level. A side whose neighbour section is absent has its walls already (open sky).
fn skirts(s: &Section, n: &Neighbors<'_>, table: &ClassTable, surf: bool, out: &mut SectionMesh) {
    const LAST: usize = SECTION_DIM - 1;
    let seal = seal_enabled();
    let mut cells = [0u64; SECTION_DIM * SECTION_DIM];
    for (side, face) in [FACE_NORTH, FACE_SOUTH, FACE_WEST, FACE_EAST].into_iter().enumerate() {
        let Some(nb) = n.sides[face as usize] else { continue };
        let (au, av, an) = face_axes(face);
        let slice = if face_positive(face) { LAST } else { 0 };
        let across = if face_positive(face) { 0 } else { LAST };
        let mut any = false;
        cells.fill(0);
        for v in 0..SECTION_DIM {
            for u in 0..SECTION_DIM {
                let mut p = [0usize; 3];
                p[au] = u;
                p[av] = v;
                p[an] = slice;
                let a = s.get(p[0], p[1], p[2]);
                if table.class(a) != Class::Opaque {
                    continue;
                }
                let mut q = p;
                q[an] = across;
                if table.class(nb.get(q[0], q[1], q[2])) != Class::Opaque {
                    continue;
                }
                // (the two voxels above the owner and above the neighbour's; beyond the section's top: the owner's section above, the neighbour's are unknown)
                let own_up = |k: usize| -> Option<Voxel> {
                    if p[1] + k < SECTION_DIM {
                        Some(s.get(p[0], p[1] + k, p[2]))
                    } else {
                        n.sides[FACE_UP as usize].map(|o| o.get(p[0], p[1] + k - SECTION_DIM, p[2]))
                    }
                };
                let nb_up = |k: usize| -> Option<Voxel> { (q[1] + k < SECTION_DIM).then(|| nb.get(q[0], q[1] + k, q[2])) };
                // (what lies beyond the section is unknown for the neighbour: closed; the owner's section above that is not there is open sky)
                let open_own = |x: Option<Voxel>| x.is_none_or(|x| table.class(x) != Class::Opaque);
                let open_nb = |x: Option<Voxel>| x.is_some_and(|x| table.class(x) != Class::Opaque);
                // (LOD-SEAL: a voxel below the exposed two is kept as well, sealed: the wall closes the side down to the lowest solid voxel, so a node that is not
                // drawn shows its neighbours' walls and never their cut-open insides. Its light is the open sky, its biome byte the plain marker: the walls merge)
                let exposed = open_own(own_up(1)) || open_own(own_up(2)) || open_nb(nb_up(1)) || open_nb(nb_up(2));
                if !exposed && !seal {
                    continue;
                }
                let light = [nb_up(1), nb_up(2), own_up(1), own_up(2)].into_iter().flatten().find(|&x| table.class(x) != Class::Opaque).map_or(OPEN_LIGHT, voxel::light);
                let st = face_state(a);
                // (V2-4: a lowered top's skirt stops at the ground)
                let marker = if surf && exposed { crate::surf::skirt_byte(crate::surf::top16(s, n, table, p[0] as i32, p[1] as i32, p[2] as i32)) } else { SKIRT_BIOME };
                cells[v * SECTION_DIM + u] = 1 << 32 | (marker as u64) << 24 | (light as u64) << 16 | st as u64;
                any = true;
            }
        }
        if any {
            let mut part = SectionMesh::default();
            merge_slice(&mut cells, face, slice, &mut part);
            part.solid.truncate(SKIRT_MAX);
            out.skirts[side] = part.solid.len() as u16;
            out.solid.append(&mut part.solid);
        }
    }
}

/// The state a face of the voxel is drawn with: a grass block's meta nibble is a plant mark at the coarse levels ([`crate::mip`] rule 12), no part of the block's look (the
/// faces of marked and plain grass merge).
#[inline]
fn face_state(v: Voxel) -> u16 {
    let st = voxel::state(v);
    if st >> 4 == 2 {
        st & !15
    } else {
        st
    }
}

/// LOD-SNOWGRASS: the card of a coarse level (1 and 2, [`crate::mip::PLANT_MAX_LEVEL`]) over a grass block that carries a plant mark, or a plant voxel (a group of air and
/// the plant): `(state, base)` with the base height of the card in 16ths of the voxel (0 for a plant voxel; the grass block's top height, [`crate::surf::top16`], for a mark).
fn coarse_card(s: &Section, n: &Neighbors<'_>, table: &ClassTable, p: [usize; 3], a: Voxel) -> Option<(u16, u8)> {
    if table.is_card(a) {
        let code = crate::mip::plant_code(a);
        return (code != 0).then(|| (crate::mip::plant_state(code), 0));
    }
    if voxel::block_id(a) != 2 || !table.is_opaque(a) || voxel::meta(a) & 3 == 0 {
        return None;
    }
    let (x, y, z) = (p[0] as i32, p[1] as i32, p[2] as i32);
    // (nothing solid over the grass: a plant under a roof is not seen)
    if crate::surf::locate(s, n, x, y + 1, z).is_some_and(|(o, i)| table.is_opaque(o.get_index(i))) {
        return None;
    }
    Some((crate::mip::plant_state(voxel::meta(a) & 3), crate::surf::top16(s, n, table, x, y, z)))
}

/// LK-6: the cards of the crossed-squares plants of a section: one 1 x 1 quad for each diagonal, with the plant's own
/// state and light, appended after the faces (face 6 first, then face 7, so the quads stay sorted by face). Level 0 holds the plants themselves; LOD-SNOWGRASS: levels 1
/// and 2 hold their marks ([`coarse_card`]), the quad's biome byte then is the card's base height in 16ths of the voxel and the shader scales the card to a tuft of about a
/// block (no jitter).
fn cards(s: &Section, n: &Neighbors<'_>, table: &ClassTable, out: &mut SectionMesh) {
    let mut found: Vec<(u32, u32, u32, u16, u8, u8)> = Vec::new();
    let coarse = (1..=crate::mip::PLANT_MAX_LEVEL).contains(&s.key.level());
    for y in 0..SECTION_DIM {
        for z in 0..SECTION_DIM {
            for x in 0..SECTION_DIM {
                let a = s.get(x, y, z);
                if coarse {
                    if let Some((st, base)) = coarse_card(s, n, table, [x, y, z], a) {
                        found.push((x as u32, y as u32, z as u32, st, voxel::light(a), base));
                    }
                } else if table.is_card(a) {
                    found.push((x as u32, y as u32, z as u32, voxel::state(a), voxel::light(a), 0));
                }
            }
        }
    }
    let o = s.key.origin();
    for face in [FACE_CARD_A, FACE_CARD_B] {
        for &(x, y, z, st, light, base) in &found {
            let mut q = pack_quad(x, y, z, 1, 1, face, st, light, base);
            if !coarse && st >> 4 == TALL_GRASS {
                // the jitter of vanilla's tall grass (`tesselate_cross_world`): three nibbles of the position hash, in the unused w / h fields (x, z) and the biome field (y)
                let [jx, jy, jz] = tall_grass_jitter((o[0] + x as i64) as i32, (o[1] + y as i64) as i32, (o[2] + z as i64) as i32);
                q[0] |= jx << 15 | jz << 20;
                q[1] |= jy << 24;
            }
            out.solid.push(q);
        }
    }
}

/// The block id of tall grass / ferns (the one plant vanilla jitters).
pub const TALL_GRASS: u16 = 31;

/// The nibbles `(x, y, z)` of vanilla's tall grass position hash (`BlockRenderer::tesselate_cross_world`): the card is shifted by `((n / 15) - 0.5) * 0.5` blocks in x and z and
/// `((n / 15) - 1.0) * 0.2` in y. The shader does the shift ([`CARD_JITTER_XZ`], [`CARD_JITTER_Y`] mirror it).
pub fn tall_grass_jitter(x: i32, y: i32, z: i32) -> [u32; 3] {
    let mut l: i64 = (x.wrapping_mul(3129871) as i64) ^ (z as i64).wrapping_mul(116129781) ^ y as i64;
    l = l.wrapping_mul(l).wrapping_mul(42317861).wrapping_add(l.wrapping_mul(11));
    [(l >> 16 & 15) as u32, (l >> 20 & 15) as u32, (l >> 24 & 15) as u32]
}

/// The shift of a jittered card for its nibble `n` (0..=15), in blocks: x / z, and y.
pub fn card_jitter_xz(n: u32) -> f32 {
    ((n as f32 / 15.0) - 0.5) * 0.5
}
pub fn card_jitter_y(n: u32) -> f32 {
    ((n as f32 / 15.0) - 1.0) * 0.2
}

/// V2-5b: bit 39 of a merge cell: the face is lit from the light plane, so its light byte (bits 16..24) is not part of what merges.
const PLANE_LIT: u64 = 1 << 39;

fn merge_key(c: u64) -> u64 {
    if c & PLANE_LIT != 0 {
        c & !(0xFF << 16)
    } else {
        c
    }
}

fn merge_slice(cells: &mut [u64; SECTION_DIM * SECTION_DIM], face: u8, slice: usize, out: &mut SectionMesh) {
    let (au, av, an) = face_axes(face);
    for v in 0..SECTION_DIM {
        let mut u = 0;
        while u < SECTION_DIM {
            let c = cells[v * SECTION_DIM + u];
            if c == 0 {
                u += 1;
                continue;
            }
            let key = merge_key(c);
            let mut w = 1;
            while u + w < SECTION_DIM && merge_key(cells[v * SECTION_DIM + u + w]) == key {
                w += 1;
            }
            let mut h = 1;
            'grow: while v + h < SECTION_DIM {
                for k in 0..w {
                    if merge_key(cells[(v + h) * SECTION_DIM + u + k]) != key {
                        break 'grow;
                    }
                }
                h += 1;
            }
            for dv in 0..h {
                for du in 0..w {
                    cells[(v + dv) * SECTION_DIM + u + du] = 0;
                }
            }
            let mut p = [0u32; 3];
            p[au] = u as u32;
            p[av] = v as u32;
            p[an] = slice as u32;
            let mut q = pack_quad(p[0], p[1], p[2], w as u32, h as u32, face, c as u16, (c >> 16) as u8, (c >> 24) as u8);
            if c >> 34 & 1 == 1 {
                q[0] |= FLAG_WATER_TOP;
            }
            if c >> 37 & 1 == 1 {
                q[0] |= FLAG_CUT;
            }
            if c >> 38 & 1 == 1 {
                q[0] |= crate::surf::FLAG_SURF;
            }
            q[0] |= ((c >> 35) as u32 & 3) << LEAF_DEPTH_SHIFT;
            if c >> 33 & 1 == 1 {
                out.water.push(q);
            } else {
                out.solid.push(q);
            }
            u += w;
        }
    }
}

/// The four corners of a quad in voxel units, counter-clockwise seen from outside in OpenGL's right-handed space (the order the vertex shader
/// builds its two triangles from: 0 1 2, 0 2 3). `(x, y, z)` of the owning voxel, `w h` the rectangle.
pub fn quad_corners(x: u32, y: u32, z: u32, w: u32, h: u32, face: u8) -> [[f32; 3]; 4] {
    let (au, av, an) = face_axes(face);
    let mut base = [x as f32, y as f32, z as f32];
    if face_positive(face) {
        base[an] += 1.0;
    }
    let corner = |cu: f32, cv: f32| {
        let mut p = base;
        p[au] += cu * w as f32;
        p[av] += cv * h as f32;
        p
    };
    if face_flipped(face) {
        [corner(0.0, 0.0), corner(0.0, 1.0), corner(1.0, 1.0), corner(1.0, 0.0)]
    } else {
        [corner(0.0, 0.0), corner(1.0, 0.0), corner(1.0, 1.0), corner(0.0, 1.0)]
    }
}

/// Faces whose (u, v) axes make a left-handed pair with the outward normal: their corner order is mirrored to keep the winding.
pub const fn face_flipped(face: u8) -> bool {
    matches!(face, FACE_UP | FACE_NORTH | FACE_EAST)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::key::SectionKey;
    use crate::section::Source;
    use crate::testutil::{table, v, FLOWER, GLASS, GRASS, ICE, LEAVES, STONE, TALLGRASS, WATER};

    fn key() -> SectionKey {
        SectionKey::new(0, 0, 0, 0, 0)
    }

    fn section(f: impl Fn(usize, usize, usize) -> Voxel) -> Section {
        let mut vox = vec![0u32; crate::SECTION_VOLUME];
        for y in 0..32 {
            for z in 0..32 {
                for x in 0..32 {
                    vox[voxel::index(x, y, z)] = f(x, y, z);
                }
            }
        }
        Section::from_voxels(key(), Source::Real, 1, vox, &table())
    }

    fn mesh(s: &Section) -> SectionMesh {
        mesh_section(s, &Neighbors::default(), &table(), &|_, _| false)
    }

    fn decoded(m: &[Quad]) -> Vec<(u32, u32, u32, u32, u32, u8)> {
        let mut v: Vec<_> = m.iter().map(|&q| unpack_quad(q)).map(|(x, y, z, w, h, f, ..)| (x, y, z, w, h, f)).collect();
        v.sort();
        v
    }

    fn occ(s: &Section, n: &Neighbors<'_>) -> Option<Box<[u32; OCC_WORDS]>> {
        occupancy(s, n, &table())
    }

    fn section_at(level: u8, f: impl Fn(usize, usize, usize) -> Voxel) -> Section {
        let mut vox = vec![0u32; crate::SECTION_VOLUME];
        for y in 0..32 {
            for z in 0..32 {
                for x in 0..32 {
                    vox[voxel::index(x, y, z)] = f(x, y, z);
                }
            }
        }
        Section::from_voxels(SectionKey::new(0, level, 0, 0, 0), Source::Real, 1, vox, &table())
    }

    fn cut_quads(m: &SectionMesh) -> Vec<(u32, u32, u32, u32, u32, u8)> {
        let cuts: Vec<Quad> = m.solid.iter().copied().filter(|q| q[0] & FLAG_CUT != 0).collect();
        decoded(&cuts)
    }

    #[test]
    fn a_ground_section_keeps_its_hidden_walls_on_every_chunk_plane_flagged() {
        // level 1: a voxel is 2 blocks, a chunk plane every 8 voxels; ground = voxels y 0..=1 (blocks up to 4)
        let s = section_at(1, |_, y, _| if y < 2 { v(STONE) } else { 0 });
        let plain = mesh_section(&s, &Neighbors::default(), &table(), &|_, _| false);
        let cut = mesh_section_cut(&s, &Neighbors::default(), &table(), &|_, _| false);
        assert!(plain.solid.iter().all(|q| q[0] & FLAG_CUT == 0), "the plain mesh has none");
        let walls = cut_quads(&cut);
        // inner planes at voxel 8, 16, 24: the east / south face of the voxel before and the west / north face of the one after (the section borders have no neighbour:
        // ordinary faces). An east / west wall runs along z (its owner is the voxel at the plane), a north / south wall along x.
        let mut want = Vec::new();
        for a in [7, 15, 23] {
            want.push((a, 0, 0, 32, 2, FACE_EAST));
            want.push((0, 0, a, 32, 2, FACE_SOUTH));
        }
        for a in [8, 16, 24] {
            want.push((a, 0, 0, 32, 2, FACE_WEST));
            want.push((0, 0, a, 32, 2, FACE_NORTH));
        }
        want.sort();
        assert_eq!(walls, want);
        // everything else is the plain mesh
        let rest: Vec<Quad> = cut.solid.iter().copied().filter(|q| q[0] & FLAG_CUT == 0).collect();
        assert_eq!(rest, plain.solid);
    }

    #[test]
    fn cut_walls_are_left_out_where_they_cannot_show() {
        let ground = |_x: usize, y: usize, _z: usize| if y < 2 { v(STONE) } else { 0 };
        // level 5 is not aligned with the chunk planes (and never borders real terrain); the voxel mesher's (the columns of F3 have their own cut walls)
        COLUMNS_TEST.with(|c| c.set(Some(false)));
        let m = mesh_section_cut(&section_at(5, ground), &Neighbors::default(), &table(), &|_, _| false);
        assert!(cut_quads(&m).is_empty());
        // a solid column deeper than two voxels below the open air: its wall is not exposed at the plane
        let m = mesh_section_cut(&section_at(0, |_, y, _| if y < 20 { v(STONE) } else { 0 }), &Neighbors::default(), &table(), &|_, _| false);
        let walls = cut_quads(&m);
        assert!(!walls.is_empty() && walls.iter().all(|w| w.1 >= 18), "only the top two voxels: {walls:?}");
        // water has no cut walls, an empty or a solid-only section none either
        let m = mesh_section_cut(&section_at(1, |_, y, _| if y < 4 { v(WATER) } else { 0 }), &Neighbors::default(), &table(), &|_, _| false);
        assert!(cut_quads(&m).is_empty());
        assert!(mesh_section_cut(&section_at(1, |_, _, _| 0), &Neighbors::default(), &table(), &|_, _| false).is_empty());
    }

    #[test]
    fn a_coarse_water_surface_snaps_to_the_real_height_at_every_level() {
        // the mip's surface of the sea at L1..L4 (stored in 16ths of a voxel): 62.875, 63.0, 63.0, 63.0 and the 62.889 of level 0
        for stored in [62.875f32, 63.0, 62.889, 62.8, 63.2] {
            let snapped = snap_water_top(stored);
            assert!((snapped - 62.889).abs() < 0.001, "{stored} -> {snapped}");
        }
        assert!((snap_water_top(70.1) - 69.889).abs() < 0.001);
    }

    #[test]
    fn the_occupancy_marks_opaque_voxels_only() {
        let s = section(|x, y, z| match (x, y, z) {
            (3, 4, 5) => v(STONE),
            (4, 4, 5) => v(LEAVES),
            (5, 4, 5) => v(GLASS),
            (6, 4, 5) => v(WATER),
            (7, 4, 5) => v(TALLGRASS),
            _ => 0,
        });
        let o = occ(&s, &Neighbors::default()).unwrap();
        assert!(occ_get(&o, 3, 4, 5));
        for x in 4..8 {
            assert!(!occ_get(&o, x, 4, 5), "x {x}");
        }
        assert_eq!(o.iter().map(|w| w.count_ones()).sum::<u32>(), 1);
        // nothing opaque at all: no data
        assert!(occ(&section(|_, _, _| 0), &Neighbors::default()).is_none());
        assert!(occ(&section(|x, _, _| if x == 0 { v(LEAVES) } else { 0 }), &Neighbors::default()).is_none());
    }

    #[test]
    fn the_occupancy_apron_comes_from_the_six_neighbours() {
        let air = section(|_, _, _| 0);
        // each neighbour holds one stone voxel on the face that touches the section
        let stone_at = |p: (usize, usize, usize)| section(move |x, y, z| if (x, y, z) == p { v(STONE) } else { 0 });
        let n: [Section; 6] = [stone_at((7, 31, 9)), stone_at((7, 0, 9)), stone_at((7, 9, 31)), stone_at((7, 9, 0)), stone_at((31, 9, 7)), stone_at((0, 9, 7))];
        let nb = Neighbors { sides: [Some(&n[0]), Some(&n[1]), Some(&n[2]), Some(&n[3]), Some(&n[4]), Some(&n[5])] };
        let o = occ(&air, &nb).unwrap();
        assert!(occ_get(&o, 7, -1, 9), "-Y");
        assert!(occ_get(&o, 7, 32, 9), "+Y");
        assert!(occ_get(&o, 7, 9, -1), "-Z");
        assert!(occ_get(&o, 7, 9, 32), "+Z");
        assert!(occ_get(&o, -1, 9, 7), "-X");
        assert!(occ_get(&o, 32, 9, 7), "+X");
        // the section's own voxels are air; and the six stones are all there is (edges and corners copy a face voxel, here air)
        assert_eq!(o.iter().map(|w| w.count_ones()).sum::<u32>(), 6);
    }

    #[test]
    fn an_edge_apron_voxel_is_opaque_only_where_every_face_neighbour_it_touches_is() {
        let air = section(|_, _, _| 0);
        // the east neighbour is solid along its whole bottom row (y = 0), the down neighbour along its top row at x = 31
        let east = section(|x, y, _| if x == 0 && y == 0 { v(STONE) } else { 0 });
        let down = section(|x, y, _| if x == 31 && y == 31 { v(STONE) } else { 0 });
        let nb = Neighbors { sides: [None, None, None, None, None, Some(&east)] };
        let o = occ(&air, &nb).unwrap();
        assert!(occ_get(&o, 32, 0, 5), "the face apron voxel");
        // (32, -1, 5) touches the east neighbour (stone at (0, 0, 5)) and the absent down one (open): open
        assert!(!occ_get(&o, 32, -1, 5), "an absent neighbour on one of its axes");
        assert!(!occ_get(&o, 32, -1, -1), "the corner too");
        assert!(!occ_get(&o, 32, 1, 5));
        // with the down neighbour solid under it as well: opaque; the corner also needs the north neighbour
        let nb = Neighbors { sides: [Some(&down), None, None, None, None, Some(&east)] };
        let o = occ(&air, &nb).unwrap();
        assert!(occ_get(&o, 32, -1, 5), "both face neighbours are opaque");
        assert!(!occ_get(&o, 32, -1, -1), "no north neighbour");
        // an absent neighbour is open
        assert!(!occ_get(&o, -1, 0, 5));
    }

    #[test]
    fn flat_ground_on_the_top_layer_casts_no_occlusion_line_on_a_section_border() {
        // P19-10 (LOD-SHADOW-LINES): ground (desert sand) whose top is the section's top layer (y = 31), the same in the four sections beside it, air above (a section of air, or none):
        // the cells in front of the top faces along a border (y = 32, beyond the border) are air, else every border in x got a dark line of occlusion
        let ground = section(|_, _, _| v(STONE));
        let air = section(|_, _, _| 0);
        for up in [Some(&air), None] {
            let nb = Neighbors { sides: [Some(&ground), up, Some(&ground), Some(&ground), Some(&ground), Some(&ground)] };
            let o = occ(&ground, &nb).unwrap();
            for z in -1..=32 {
                for x in -1..=32 {
                    assert!(!occ_get(&o, x, 32, z), "the layer in front of the tops at ({x}, {z}), up {:?}", up.is_some());
                    // (the ground beside the border, corners included, stays ground)
                    assert!(occ_get(&o, x, 31, z), "the ground at ({x}, {z})");
                }
            }
        }
    }

    #[test]
    fn a_flat_plane_across_two_sections_has_the_same_occupancy_at_the_seam() {
        // a plane of stone at y = 10 across the whole of two sections side by side in x: the apron of the left one on its +X side is stone at y = 10 too
        let plane = section(|_, y, _| if y <= 10 { v(STONE) } else { 0 });
        let nb = Neighbors { sides: [None, None, None, None, Some(&plane), Some(&plane)] };
        let o = occ(&plane, &nb).unwrap();
        for z in -1..=32 {
            for y in -1..=32 {
                // (an edge voxel at y = -1 or z = -1 / 32 also touches the absent down / north / south neighbour: open)
                let want = (0..=10).contains(&y) && (0..32).contains(&z);
                assert_eq!(occ_get(&o, 32, y, z), want, "y {y} z {z}");
                assert_eq!(occ_get(&o, -1, y, z), want, "y {y} z {z}");
            }
        }
    }

    #[test]
    fn a_quad_packs_and_unpacks() {
        let q = pack_quad(31, 0, 17, 32, 1, 5, 0xABCD, 0xF3, 200);
        assert_eq!(unpack_quad(q), (31, 0, 17, 32, 1, 5, 0xABCD, 0xF3, 200));
        assert_eq!(q[0] >> 28, 0, "the spare bits stay clear");
        // the water flag does not disturb the fields
        let f = [q[0] | FLAG_WATER_TOP, q[1]];
        assert_eq!(unpack_quad(f), unpack_quad(q));
    }

    #[test]
    fn a_single_voxel_has_six_faces_at_the_right_places() {
        let s = section(|x, y, z| if (x, y, z) == (3, 4, 5) { v(STONE) } else { 0 });
        let m = mesh(&s);
        assert!(m.water.is_empty());
        assert_eq!(decoded(&m.solid), vec![(3, 4, 5, 1, 1, 0), (3, 4, 5, 1, 1, 1), (3, 4, 5, 1, 1, 2), (3, 4, 5, 1, 1, 3), (3, 4, 5, 1, 1, 4), (3, 4, 5, 1, 1, 5)]);
    }

    #[test]
    fn a_flat_slab_merges_into_one_top_quad() {
        let s = section(|x, y, z| if y == 0 && x < 2 && z < 3 { v(STONE) } else { 0 });
        let m = mesh(&s);
        let up: Vec<_> = decoded(&m.solid).into_iter().filter(|q| q.5 == FACE_UP).collect();
        // the top is x (w = 2) by z (h = 3)
        assert_eq!(up, vec![(0, 0, 0, 2, 3, FACE_UP)]);
        // and the whole slab is six quads, one per direction
        assert_eq!(m.solid.len(), 6);
    }

    #[test]
    fn a_different_light_or_state_stops_the_merge() {
        // the face takes the light of the voxel in front of it (level 3: the near levels smooth it, L-f)
        let s = section_at(3, |x, y, z| match (x, y, z) {
            (0..=3, 0, 0) => v(STONE),
            (2, 1, 0) => voxel::pack(0, 1, 0x30),
            (0..=3, 1, 0) => voxel::pack(0, 1, 0xF0),
            _ => 0,
        });
        let up: Vec<_> = decoded(&mesh(&s).solid).into_iter().filter(|q| q.5 == FACE_UP).collect();
        assert_eq!(up, vec![(0, 0, 0, 2, 1, FACE_UP), (2, 0, 0, 1, 1, FACE_UP), (3, 0, 0, 1, 1, FACE_UP)]);
        let s = section(|x, y, z| if y == 0 && z == 0 && x < 4 { v(if x < 2 { STONE } else { GRASS }) } else { 0 });
        let up: Vec<_> = decoded(&mesh(&s).solid).into_iter().filter(|q| q.5 == FACE_UP).collect();
        assert_eq!(up.len(), 2, "two blocks, two quads");
    }

    #[test]
    fn faces_between_solid_neighbours_are_hidden_inside_and_across_sections() {
        let s = section(|x, y, z| if y == 0 && z == 0 && x < 2 { v(STONE) } else { 0 });
        let m = mesh(&s);
        // two stones side by side: the +X face of the first and the -X face of the second are hidden
        assert_eq!(m.solid.len(), 6);
        // a section whose +X boundary column is stone, with a stone section beside it: no +X faces there
        let a = section(|x, _, _| if x == 31 { v(STONE) } else { 0 });
        let b = section(|_, _, _| v(STONE));
        let open = mesh_section(&a, &Neighbors::default(), &table(), &|_, _| false);
        let mut sides = [None; 6];
        sides[FACE_EAST as usize] = Some(&b);
        let closed = mesh_section(&a, &Neighbors { sides }, &table(), &|_, _| false);
        let east = |m: &SectionMesh| m.solid.iter().filter(|&&q| unpack_quad(q).5 == FACE_EAST && !is_skirt(&q)).count();
        assert_eq!((east(&open), east(&closed)), (1, 0), "an absent neighbour is open air, a stone one hides the face");
        assert_eq!(closed.skirts[3], 1, "(its wall is kept as a skirt, one quad: the whole column is exposed)");
    }

    #[test]
    fn a_skirt_never_stands_above_the_neighbours_water_or_ice() {
        // PT22-WATER: the owner's ground is higher (up to y 6) than the neighbour's lake floor (y 3, water or ice at y 4..5 above it): the wall the mesher keeps for a level seam
        // closes the slit down there, never up past the lake's surface (a floor-coloured line across the frozen lake)
        for lake in [WATER, ICE] {
            let own = section(|_, y, _| if y <= 6 { v(STONE) } else { 0 });
            let east = section(|_, y, _| if y <= 3 { v(STONE) } else if y <= 5 { v(lake) } else { 0 });
            let mut sides = [None; 6];
            sides[FACE_EAST as usize] = Some(&east);
            let m = mesh_section(&own, &Neighbors { sides }, &table(), &|_, _| false);
            let n = m.skirts[3] as usize;
            assert!(n > 0, "the seal wall under the lake exists");
            let tops: Vec<u32> = m.solid[m.solid.len() - n..].iter().map(|&q| unpack_quad(q)).map(|(_, y, _, _, h, ..)| y + h).collect();
            assert!(tops.iter().all(|&t| t <= 4), "lake {lake}: skirt tops {tops:?} must not pass the water / ice surface (y 4)");
        }
    }

    /// The states of the faces of one direction (sorted).
    fn states_of(m: &SectionMesh, face: u8) -> Vec<u16> {
        let mut v: Vec<u16> = m.solid.iter().map(|&q| unpack_quad(q)).filter(|q| q.5 == face).map(|q| q.6).collect();
        v.sort();
        v
    }

    #[test]
    fn a_fence_voxel_carries_its_connections_in_the_meta_nibble() {
        use crate::testutil::{FENCE, GATE};
        // a lone post: no rails; a line of three along x: the ends have one rail each, the middle both; the faces between the posts are hidden
        let alone = section_at(0, |x, y, z| if (x, y, z) == (5, 0, 5) { v(FENCE) } else { 0 });
        assert_eq!(states_of(&mesh(&alone), FACE_NORTH), vec![FENCE << 4]);
        let line = section_at(0, |x, y, z| if y == 0 && z == 5 && (5..8).contains(&x) { v(FENCE) } else { 0 });
        let m = mesh(&line);
        // (the north faces: the west post links east, the middle both, the east one west; one state each, so no merge)
        assert_eq!(states_of(&m, FACE_NORTH), vec![FENCE << 4 | 1, FENCE << 4 | 2, FENCE << 4 | 3]);
        assert_eq!(states_of(&m, FACE_WEST), vec![FENCE << 4 | 2], "the west end shows its west face with the rail it has to the east");
        assert_eq!(states_of(&m, FACE_EAST), vec![FENCE << 4 | 1]);
        // north / south links
        let ns = section_at(0, |x, y, z| if y == 0 && x == 5 && (5..7).contains(&z) { v(FENCE) } else { 0 });
        assert_eq!(states_of(&mesh(&ns), FACE_UP), vec![FENCE << 4 | 4, FENCE << 4 | 8]);
        // a stone block and a gate connect, a plain different block (glass) does not
        let next_to = |id: u16| section_at(0, move |x, y, z| match (x, y, z) { (5, 0, 5) => v(FENCE), (6, 0, 5) => v(id), _ => 0 });
        assert_eq!(states_of(&mesh(&next_to(STONE)), FACE_NORTH), vec![STONE << 4, FENCE << 4 | 2]);
        assert!(states_of(&mesh(&next_to(GATE)), FACE_NORTH).contains(&(FENCE << 4 | 2)));
        assert!(states_of(&mesh(&next_to(GLASS)), FACE_NORTH).contains(&(FENCE << 4)));
        // the world's own meta is not read (a wall's mossy type): the nibble is only the connections
        let meta = section_at(0, |x, y, z| if (x, y, z) == (5, 0, 5) { crate::voxel::pack(FENCE << 4 | 1, 1, 0) } else { 0 });
        assert_eq!(states_of(&mesh(&meta), FACE_NORTH), vec![FENCE << 4]);
        // level 2 and up: no rails, whatever stands beside
        let far = section_at(2, |x, y, z| if y == 0 && z == 5 && (5..8).contains(&x) { v(FENCE) } else { 0 });
        assert_eq!(states_of(&mesh(&far), FACE_NORTH), vec![FENCE << 4], "one merged quad");
        // level 1 draws them
        let one = section_at(1, |x, y, z| if y == 0 && z == 5 && (5..7).contains(&x) { v(FENCE) } else { 0 });
        assert_eq!(states_of(&mesh(&one), FACE_NORTH), vec![FENCE << 4 | 1, FENCE << 4 | 2]);
    }

    #[test]
    fn a_fence_line_costs_a_handful_of_quads_and_a_lone_post_none() {
        use crate::testutil::FENCE;
        let count = |f: &dyn Fn(usize, usize, usize) -> Voxel| mesh(&section_at(0, f)).quads();
        // a lone post: its six faces, as before the rails
        assert_eq!(count(&|x, y, z| if (x, y, z) == (5, 0, 5) { v(FENCE) } else { 0 }), 6);
        // a line of six: the two long sides, the top and the bottom each split into end / middle / end (3 quads), plus the two end faces: 14 (a bare run was 6)
        assert_eq!(count(&|x, y, z| if y == 0 && z == 5 && (5..11).contains(&x) { v(FENCE) } else { 0 }), 14);
        // a line of two: both are ends, no middle: 2 per long face (4 x 2 + the two end faces)
        assert_eq!(count(&|x, y, z| if y == 0 && z == 5 && (5..7).contains(&x) { v(FENCE) } else { 0 }), 10);
    }

    #[test]
    fn a_fence_links_across_a_section_border_and_not_to_an_absent_section() {
        use crate::testutil::FENCE;
        let a = section(|x, y, z| if (x, y, z) == (31, 0, 3) { v(FENCE) } else { 0 });
        let b = section(|x, y, z| if (x, y, z) == (0, 0, 3) { v(FENCE) } else { 0 });
        let alone = mesh_section(&a, &Neighbors::default(), &table(), &|_, _| false);
        let mut sides = [None; 6];
        sides[FACE_EAST as usize] = Some(&b);
        let linked = mesh_section(&a, &Neighbors { sides }, &table(), &|_, _| false);
        assert_eq!(states_of(&alone, FACE_NORTH), vec![FENCE << 4]);
        assert_eq!(states_of(&linked, FACE_NORTH), vec![FENCE << 4 | 2]);
    }

    #[test]
    fn translucent_blocks_hide_faces_to_their_own_kind_only() {
        // leaves in a 2x1x1 row: the shared faces go, the others stay
        let s = section_at(3, |x, y, z| if y == 0 && z == 0 && x < 2 { v(LEAVES) } else { 0 });
        assert_eq!(mesh(&s).solid.len(), 6);
        // (a level-0 pair shows the shared faces too: a ray through a hole of one leaf reaches the other, L-g)
        let s = section(|x, y, z| if y == 0 && z == 0 && x < 2 { v(LEAVES) } else { 0 });
        assert_eq!(mesh(&s).solid.len(), 8);
        // glass against stone: the glass face towards the stone is hidden, the stone face towards the glass is drawn
        let s = section(|x, y, z| match (x, y, z) {
            (0, 0, 0) => v(GLASS),
            (1, 0, 0) => v(STONE),
            _ => 0,
        });
        let m = decoded(&mesh(&s).solid);
        assert!(!m.contains(&(0, 0, 0, 1, 1, FACE_EAST)), "glass towards stone");
        assert!(m.contains(&(1, 0, 0, 1, 1, FACE_WEST)), "stone towards glass");
    }

    #[test]
    fn water_goes_to_its_own_list_and_is_hidden_by_water_and_stone() {
        let s = section(|x, y, z| match (x, y, z) {
            (_, 0, _) => v(STONE),
            (1..=4, 1, 1..=2) => v(WATER),
            _ => 0,
        });
        let m = mesh(&s);
        let water = decoded(&m.water);
        // a 4 x 2 patch: one top quad, the four sides (the bottom is stone)
        assert!(water.contains(&(1, 1, 1, 4, 2, FACE_UP)));
        assert!(!water.iter().any(|q| q.5 == FACE_DOWN), "water on stone has no bottom");
        assert_eq!(water.len(), 5);
        // the stone floor keeps its whole top (water is see-through)
        let up: Vec<_> = decoded(&m.solid).into_iter().filter(|q| q.5 == FACE_UP && q.1 == 0).collect();
        assert_eq!(up, vec![(0, 0, 0, 32, 32, FACE_UP)], "the floor shows through the water");
    }

    #[test]
    fn a_still_water_surface_is_flagged_so_the_shader_can_lower_it_to_vanillas_height() {
        // a pool two blocks deep on a stone floor: only the top voxel row has the surface flag, on its top and its sides
        let s = section(|x, y, z| match (x, y, z) {
            (_, 0, _) => v(STONE),
            (1..=4, 1..=2, 1..=2) => v(WATER),
            _ => 0,
        });
        let m = mesh(&s);
        let flagged: Vec<_> = m.water.iter().filter(|q| q[0] & FLAG_WATER_TOP != 0).map(|&q| unpack_quad(q)).collect();
        let plain: Vec<_> = m.water.iter().filter(|q| q[0] & FLAG_WATER_TOP == 0).map(|&q| unpack_quad(q)).collect();
        assert!(flagged.iter().any(|q| q.5 == FACE_UP && (q.0, q.1, q.2) == (1, 2, 1)), "the top of the surface");
        assert!(flagged.iter().all(|q| q.1 == 2), "only the voxel row with air above");
        assert_eq!(flagged.len(), 5, "top and four sides of the upper row");
        assert!(plain.iter().all(|q| q.1 == 1 && q.5 != FACE_UP), "the lower row's sides keep the full block (water stands above them)");
        assert_eq!(plain.len(), 4);
        // a coarser level has the flag too (LK-1: its top goes to the voxel's fill height)
        let mut vox = vec![0u32; crate::SECTION_VOLUME];
        vox[voxel::index(1, 1, 1)] = v(WATER);
        let coarse = Section::from_voxels(SectionKey::new(0, 1, 0, 0, 0), Source::Real, 1, vox, &table());
        let m = mesh(&coarse);
        assert!(m.water.iter().any(|&q| unpack_quad(q).5 == FACE_UP && q[0] & FLAG_WATER_TOP != 0), "the surface of a coarse voxel is flagged");
    }

    #[test]
    fn water_has_no_walls_where_the_neighbour_section_is_absent_but_keeps_its_top() {
        // a water layer over the whole section floor: every side face of the rim borders an absent section
        let s = section(|_, y, _| if y == 0 { v(STONE) } else if y == 1 { v(WATER) } else { 0 });
        let m = mesh(&s);
        let w = decoded(&m.water);
        assert_eq!(w, vec![(0, 1, 0, 32, 32, FACE_UP)], "only the surface: {w:?}");
        // a stone neighbour above/below and air beside: a real section with air next to the water still gets its wall
        let air = section(|_, _, _| 0);
        let mut sides = [None; 6];
        sides[FACE_EAST as usize] = Some(&air);
        let m = mesh_section(&s, &Neighbors { sides }, &table(), &|_, _| false);
        assert!(decoded(&m.water).iter().any(|q| q.5 == FACE_EAST), "air beside the water is a real drop");
        // solids stay open towards an absent neighbour
        assert!(decoded(&mesh(&s).solid).iter().any(|q| q.5 == FACE_EAST));
    }

    fn depth_of(q: Quad) -> u32 {
        (q[0] >> LEAF_DEPTH_SHIFT) + 1
    }

    #[test]
    fn a_leaf_face_stores_the_leaves_behind_it_up_to_four_and_other_faces_none() {
        // a 3-deep canopy slab over stone: the top sees 3, a side sees the width (capped at 4), the underside 3 as well
        let s = section_at(3, |x, y, z| match (x, y, z) {
            (_, 0, _) => v(STONE),
            (4..=9, 1..=3, 4..=5) => v(LEAVES),
            _ => 0,
        });
        let m = mesh(&s);
        let leaf_quads: Vec<_> = m.solid.iter().filter(|q| (q[1] as u16 >> 4) == LEAVES).copied().collect();
        let top: Vec<_> = leaf_quads.iter().filter(|&&q| unpack_quad(q).5 == FACE_UP).collect();
        assert_eq!(top.len(), 1);
        assert_eq!(depth_of(*top[0]), 3, "the top of a 3-deep canopy");
        let east: Vec<_> = leaf_quads.iter().filter(|&&q| unpack_quad(q).5 == FACE_EAST).collect();
        assert_eq!(east.len(), 1);
        assert_eq!(depth_of(*east[0]), 4, "the side is six blocks deep: capped at 4");
        let south: Vec<_> = leaf_quads.iter().filter(|&&q| unpack_quad(q).5 == FACE_SOUTH).collect();
        assert_eq!(depth_of(*south[0]), 2, "two blocks across");
        // stone and every other face carry no depth, the other flag bits stay clear
        assert!(m.solid.iter().filter(|q| (q[1] as u16 >> 4) == STONE).all(|q| q[0] >> 28 == 0));
        // a single leaf: depth 1
        let one = mesh(&section_at(3, |x, y, z| if (x, y, z) == (3, 3, 3) { v(LEAVES) } else { 0 }));
        let one0 = mesh(&section(|x, y, z| if (x, y, z) == (3, 3, 3) { v(LEAVES) } else { 0 }));
        assert!(one0.solid.iter().all(|&q| depth_of(q) == 1), "level 0: a lone leaf has nothing behind it either");
        assert!(one.solid.iter().all(|&q| depth_of(q) == 1));
    }

    #[test]
    fn the_leaf_depth_runs_on_into_the_neighbour_section_and_stops_at_an_absent_one() {
        // leaves in the two west-most columns of a section: the east face of x = 1 sees x = 1 and 0 inside, and then the neighbour behind the section
        let a = section_at(3, |x, _, _| if x <= 1 { v(LEAVES) } else { 0 });
        let east = |m: &SectionMesh| m.solid.iter().filter(|&&q| unpack_quad(q).5 == FACE_EAST).map(|&q| depth_of(q)).collect::<Vec<_>>();
        assert_eq!(east(&mesh(&a)), vec![2], "no section behind: the run ends at the edge");
        let c = section(|x, _, _| if x >= 28 { v(LEAVES) } else { 0 });
        let mut sides = [None; 6];
        sides[FACE_WEST as usize] = Some(&c);
        let m = mesh_section(&a, &Neighbors { sides }, &table(), &|_, _| false);
        assert_eq!(east(&m), vec![4], "x = 1, 0, then 31 and 30 of the west neighbour (capped at 4)");
        assert!(m.solid.iter().all(|&q| unpack_quad(q).5 != FACE_WEST), "the leaves beside the west face hide it");
        // air behind: the run ends there
        let air = section(|_, _, _| 0);
        sides[FACE_WEST as usize] = Some(&air);
        assert_eq!(east(&mesh_section(&a, &Neighbors { sides }, &table(), &|_, _| false)), vec![2]);
    }

    #[test]
    fn leaf_depth_adds_few_quads_to_a_canopy() {
        // blobs of leaves of radius 3..5 on trunks (a stand of trees): the depth in the merge key may add at most 10 % quads
        let blob = |x: usize, y: usize, z: usize| {
            let centres: [(i32, i32, i32, i32); 5] = [(8, 14, 8, 5), (22, 16, 9, 4), (10, 15, 23, 4), (24, 14, 24, 5), (16, 19, 16, 4)];
            centres.iter().any(|&(cx, cy, cz, r)| {
                let (dx, dy, dz) = (x as i32 - cx, y as i32 - cy, z as i32 - cz);
                dx * dx + dy * dy + dz * dz <= r * r
            })
        };
        let s = section_at(3, |x, y, z| if y == 0 { v(STONE) } else if blob(x, y, z) { v(LEAVES) } else if x % 16 == 8 && z % 16 == 8 && y < 12 { v(STONE) } else { 0 });
        let (with, without) = (mesh_impl(&s, &Neighbors::default(), &table(), &|_, _| false, true, false, false, false), mesh_impl(&s, &Neighbors::default(), &table(), &|_, _| false, false, false, false, false));
        assert!(with.solid.len() >= without.solid.len());
        assert!(with.solid.len() * 100 <= without.solid.len() * 110, "{} quads with the depth, {} without", with.solid.len(), without.solid.len());
    }

    /// The quads of leaves (state id LEAVES) of one face of a mesh: (voxel y or x of the plane along the face's axis, depth field + 1).
    fn leaf_planes(m: &SectionMesh, face: u8) -> Vec<(u32, u32)> {
        let mut v: Vec<_> = m.solid.iter().filter(|&&q| (q[1] as u16 >> 4) == LEAVES && unpack_quad(q).5 == face).map(|&q| {
            let (x, y, z, ..) = unpack_quad(q);
            (match face { FACE_UP | FACE_DOWN => y, FACE_NORTH | FACE_SOUTH => z, _ => x }, depth_of(q))
        }).collect();
        v.sort();
        v
    }

    #[test]
    fn a_canopy_draws_four_three_two_one_layers_of_real_faces_by_level() {
        // L-g (user 2026-11-21): an 8 x 8 x 8 block of leaves in the open (stone floor far below): the faces between leaf voxels that a hole of the outer leaves shows
        let canopy = |x: usize, y: usize, z: usize| if (8..16).contains(&x) && (8..16).contains(&y) && (8..16).contains(&z) { v(LEAVES) } else if y == 0 { v(STONE) } else { 0 };
        for (level, layers) in [(0u8, 4usize), (1, 3), (2, 2), (3, 1), (5, 1)] {
            let m = mesh(&section_at(level, canopy));
            let up = leaf_planes(&m, FACE_UP);
            assert_eq!(up.len(), layers, "level {level}: the top faces {up:?}");
            // (the outer layer first: y = 15, 14, ...; only the last drawn layer carries the leaves behind it: capped at 4 here, 1 where the shell is plain)
            let ys: Vec<u32> = up.iter().map(|p| p.0).collect();
            assert_eq!(ys, (16 - layers as u32..16).collect::<Vec<_>>(), "level {level}");
            for &(y, d) in &up {
                let last = y == 16 - layers as u32;
                let expect = if layers == 1 || last { 4 } else { 1 };
                assert_eq!(d, expect, "level {level}, plane {y}: depth + 1");
            }
            for face in [FACE_NORTH, FACE_SOUTH, FACE_WEST, FACE_EAST] {
                assert_eq!(leaf_planes(&m, face).len(), layers, "level {level}, face {face}");
            }
            assert_eq!(leaf_planes(&m, FACE_DOWN).len(), 1, "level {level}: the underside is the outer face only");
        }
    }

    #[test]
    fn a_thin_canopy_and_one_against_the_ground_draw_only_what_a_ray_can_reach() {
        // a 2-thick slab in the air: both layers show their top (level 0), the bottom only the lower one, the depth field is 0 on both (neither is the last of four layers)
        let slab = section(|x, y, z| if (8..16).contains(&x) && (4..6).contains(&y) && (8..16).contains(&z) { v(LEAVES) } else if y == 0 { v(STONE) } else { 0 });
        let m = mesh(&slab);
        assert_eq!(leaf_planes(&m, FACE_UP), vec![(4, 1), (5, 1)]);
        assert_eq!(leaf_planes(&m, FACE_DOWN), vec![(4, 1)], "the underside: the outer face only");
        // 3 thick on the stone floor: no down faces (the stone hides the lowest, and a ray cannot reach the ones above it)
        let low = section(|x, y, z| if (8..16).contains(&x) && (1..4).contains(&y) && (8..16).contains(&z) { v(LEAVES) } else if y == 0 { v(STONE) } else { 0 });
        let m = mesh(&low);
        assert!(leaf_planes(&m, FACE_DOWN).is_empty(), "{:?}", leaf_planes(&m, FACE_DOWN));
        assert_eq!(leaf_planes(&m, FACE_UP).len(), 3);
        // a leaf row two blocks wide against a wall of stone: the face toward the wall is hidden all the way
        let wall = section(|x, y, z| if x == 12 && y >= 1 { v(STONE) } else if (10..12).contains(&x) && (1..5).contains(&y) && (8..16).contains(&z) { v(LEAVES) } else if y == 0 { v(STONE) } else { 0 });
        assert!(leaf_planes(&mesh(&wall), FACE_EAST).is_empty());
    }

    #[test]
    fn the_real_layers_read_into_the_neighbour_section_and_treat_an_absent_one_as_open() {
        // leaves fill x = 28..31 and the east neighbour holds more leaves in x = 0..1: the east faces of x = 28..30 are inside, they show (layers 4 at level 0) up to the run's end
        let a = section(|x, y, z| if x >= 28 && (8..12).contains(&y) && (8..12).contains(&z) { v(LEAVES) } else { 0 });
        let east_of = section(|x, y, z| if x <= 1 && (8..12).contains(&y) && (8..12).contains(&z) { v(LEAVES) } else { 0 });
        let mut sides = [None; 6];
        sides[FACE_EAST as usize] = Some(&east_of);
        let m = mesh_section(&a, &Neighbors { sides }, &table(), &|_, _| false);
        let east = leaf_planes(&m, FACE_EAST);
        // (x = 31 sees the 2 leaves of the neighbour then air: drawn; x = 30 has 3 ahead: drawn; x = 29 has 4: too deep; the outer face, x = 1, is the neighbour's)
        assert_eq!(east.iter().map(|p| p.0).collect::<Vec<_>>(), vec![30, 31]);
        // the neighbour is not there: the run ends in the open
        let m = mesh(&a);
        assert_eq!(leaf_planes(&m, FACE_EAST).iter().map(|p| p.0).collect::<Vec<_>>(), vec![28, 29, 30, 31]);
    }

    /// The real chunks' smooth lighting of the middle of one face, written out corner by corner with explicit axes (`renderStandardBlockWithAmbientOcclusion` and
    /// `getAoBrightness`): the mirror [`smooth_light`] is checked against.
    fn vanilla_face_light(s: &Section, face: u8, p: [i32; 3]) -> u8 {
        let (n, u, w): ([i32; 3], [i32; 3], [i32; 3]) = match face {
            FACE_DOWN => ([0, -1, 0], [1, 0, 0], [0, 0, 1]),
            FACE_UP => ([0, 1, 0], [1, 0, 0], [0, 0, 1]),
            FACE_NORTH => ([0, 0, -1], [1, 0, 0], [0, 1, 0]),
            FACE_SOUTH => ([0, 0, 1], [1, 0, 0], [0, 1, 0]),
            FACE_WEST => ([-1, 0, 0], [0, 0, 1], [0, 1, 0]),
            _ => ([1, 0, 0], [0, 0, 1], [0, 1, 0]),
        };
        let t = table();
        let cell = |a: i32, b: i32| {
            let q: Vec<usize> = (0..3).map(|i| (p[i] + n[i] + u[i] * a + w[i] * b) as usize).collect();
            s.get(q[0], q[1], q[2])
        };
        let front = cell(0, 0);
        let (mut sky, mut blk) = (0u32, 0u32);
        for (a, b) in [(-1, -1), (1, -1), (-1, 1), (1, 1)] {
            let (side1, side2) = (cell(a, 0), cell(0, b));
            // (a corner whose two sides both block light is the side's own cell: zero, so the front cell's)
            let corner = if t.is_opaque(side1) && t.is_opaque(side2) { side1 } else { cell(a, b) };
            for c in [front, side1, side2, corner] {
                let l = voxel::light(if t.is_opaque(c) { front } else { c });
                sky += u32::from(l >> 4);
                blk += u32::from(l & 15);
            }
        }
        // (each corner is the mean of its four cells, the middle of the face the mean of the corners)
        (((sky + 8) / 16) << 4 | ((blk + 8) / 16)) as u8
    }

    fn hash3(x: usize, y: usize, z: usize, k: u64) -> u64 {
        let mut h = ((x as u64) * 0x9E37_79B9) ^ ((y as u64) * 0x85EB_CA6B) ^ ((z as u64) * 0xC2B2_AE35) ^ k.wrapping_mul(0x27D4_EB2F);
        h ^= h >> 15;
        h = h.wrapping_mul(0x2C1B_3C6D);
        h ^ (h >> 13)
    }

    #[test]
    fn a_face_takes_the_light_vanillas_smooth_lighting_gives_its_middle() {
        // L-f: random blocks that block light in a random light field: every face of every exposed voxel, the CPU mirror of the real chunks' corner rule
        let blocks = |x: usize, y: usize, z: usize| hash3(x, y, z, 1).is_multiple_of(5);
        let s = section(|x, y, z| {
            let l = (hash3(x, y, z, 2) % 16) as u8;
            let b = (hash3(x, y, z, 3) % 16) as u8;
            if blocks(x, y, z) { v(STONE) } else { voxel::pack(0, 0, l << 4 | b) }
        });
        let t = table();
        let mut checked = 0;
        let mut differs = 0;
        for x in 2..30usize {
            for y in 2..30usize {
                for z in 2..30usize {
                    if !blocks(x, y, z) {
                        continue;
                    }
                    for face in 0..6u8 {
                        let (au, av, an) = face_axes(face);
                        let _ = (au, av);
                        let mut q = [x, y, z];
                        q[an] = (q[an] as i32 + if face_positive(face) { 1 } else { -1 }) as usize;
                        let front = s.get(q[0], q[1], q[2]);
                        if t.is_opaque(front) {
                            continue;
                        }
                        let want = vanilla_face_light(&s, face, [x as i32, y as i32, z as i32]);
                        let got = smooth_light(&s, &Neighbors::default(), &t, [x, y, z], face, voxel::light(front));
                        assert_eq!(got, want, "face {face} of ({x},{y},{z}): sky {} / block {} against vanilla's {} / {}", got >> 4, got & 15, want >> 4, want & 15);
                        checked += 1;
                        differs += usize::from(got != voxel::light(front));
                    }
                }
            }
        }
        assert!(checked > 5000, "{checked} faces");
        assert!(differs > checked / 2, "the smoothing changes most faces of a random field: {differs} of {checked}");
    }

    /// V2-5: the light plane's CPU mirror of the shader: the middle of every face is the value the mesher's [`smooth_light`] bakes (the mean of the four corners), a corner
    /// is vanilla's corner rule, and the face is the bilinear mix of its corners.
    #[test]
    fn the_light_plane_gives_the_faces_their_vanilla_corners_and_the_baked_middle() {
        let blocks = |x: usize, y: usize, z: usize| hash3(x, y, z, 1).is_multiple_of(5);
        let s = section(|x, y, z| {
            let l = (hash3(x, y, z, 2) % 16) as u8;
            // (block light 0..14: a cell of sky 15 and block 15 is kept apart from the marker as 0xFE, see `LIGHT_UNKNOWN`)
            let b = (hash3(x, y, z, 3) % 15) as u8;
            if blocks(x, y, z) { v(STONE) } else { voxel::pack(0, 0, l << 4 | b) }
        });
        let t = table();
        let plane = light_plane(&s, &Neighbors::default(), &t).expect("a plane");
        let (mut checked, mut varies) = (0, 0);
        for x in 2..30usize {
            for y in 2..30usize {
                for z in 2..30usize {
                    if !blocks(x, y, z) {
                        continue;
                    }
                    for face in 0..6u8 {
                        let (_, _, an) = face_axes(face);
                        let mut q = [x, y, z];
                        q[an] = (q[an] as i32 + if face_positive(face) { 1 } else { -1 }) as usize;
                        let front = s.get(q[0], q[1], q[2]);
                        if t.is_opaque(front) {
                            assert_eq!(plane_face_light(&plane, [x, y, z], face, 0.5, 0.5), None, "a face with a blocked front has no field");
                            continue;
                        }
                        let (sky, blk) = plane_face_light(&plane, [x, y, z], face, 0.5, 0.5).unwrap();
                        let want = vanilla_face_light(&s, face, [x as i32, y as i32, z as i32]);
                        assert_eq!(((sky + 0.5).floor() as u8) << 4 | (blk + 0.5).floor() as u8, want, "face {face} of ({x},{y},{z})");
                        // (the middle is the mean of the four corners, each corner a vanilla value, the edges of the face between)
                        let c = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)].map(|(u, w)| plane_face_light(&plane, [x, y, z], face, u, w).unwrap());
                        assert!((c.iter().map(|c| c.0).sum::<f32>() / 4.0 - sky).abs() < 1e-4 && (c.iter().map(|c| c.1).sum::<f32>() / 4.0 - blk).abs() < 1e-4);
                        let (es, _) = plane_face_light(&plane, [x, y, z], face, 0.5, 0.0).unwrap();
                        assert!((es - (c[0].0 + c[1].0) / 2.0).abs() < 1e-4, "the edge is the mean of its two corners");
                        varies += usize::from((c[0].0 - c[3].0).abs() > 0.5);
                        checked += 1;
                    }
                }
            }
        }
        assert!(checked > 5000, "{checked} faces");
        assert!(varies > checked / 4, "the corners of a random field differ: {varies} of {checked}");
    }

    #[test]
    fn the_light_plane_marks_what_is_no_light_and_reads_the_face_neighbours() {
        let t = table();
        // flat ground at y < 8, light sky 15 above; the section beside it (+X) is darker
        let ground = |x: usize, y: usize, z: usize| if y < 8 { v(STONE) } else { voxel::pack(0, 0, (15 - (x / 16) as u8) << 4 | (z % 3) as u8) };
        let s = section(ground);
        let east = section(|_, y, _| if y < 8 { v(STONE) } else { voxel::pack(0, 0, 0x20) });
        let mut sides = [None; 6];
        sides[FACE_EAST as usize] = Some(&east);
        let plane = light_plane(&s, &Neighbors { sides }, &t).unwrap();
        assert_eq!(plane[occ_index(3, 2, 3)], LIGHT_UNKNOWN, "stone is no light");
        assert_eq!(plane[occ_index(3, 9, 3)], voxel::light(s.get(3, 9, 3)));
        assert_eq!(plane[occ_index(32, 9, 3)], 0x20, "the +X apron reads the neighbour");
        assert_eq!(plane[occ_index(-1, 9, 3)], LIGHT_UNKNOWN, "an absent neighbour");
        assert_eq!(plane[occ_index(32, 32, 3)], LIGHT_UNKNOWN, "an edge cell lies in a section the mesher does not have");
        assert_eq!(plane[occ_index(0, 32, 0)], LIGHT_UNKNOWN);
        // (a real light of 0xFF is kept apart from the marker)
        let bright = section(|_, y, _| if y < 8 { v(STONE) } else { voxel::pack(0, 0, 0xFF) });
        let p = light_plane(&bright, &Neighbors::default(), &t).unwrap();
        assert_eq!(p[occ_index(5, 9, 5)], 0xFE);
        // a section of rock only has no plane
        assert!(light_plane(&section(|_, _, _| v(STONE)), &Neighbors::default(), &t).is_none());
        // the top face of ground at the section's east edge interpolates toward the darker neighbour
        let mut sides = [None; 6];
        sides[FACE_EAST as usize] = Some(&east);
        let plane = light_plane(&s, &Neighbors { sides }, &t).unwrap();
        let (a, _) = plane_face_light(&plane, [31, 7, 5], FACE_UP, 0.0, 0.5).unwrap();
        let (b, _) = plane_face_light(&plane, [31, 7, 5], FACE_UP, 1.0, 0.5).unwrap();
        assert!(a > b, "sky {a} at the west edge, {b} at the east edge");
    }

    #[test]
    fn smooth_light_leaves_a_uniform_field_alone_and_only_the_two_nearest_levels_take_it() {
        let uniform = |x: usize, y: usize, z: usize| {
            if y < 8 || (hash3(x, y, z, 9).is_multiple_of(9) && y < 14) { v(STONE) } else { voxel::pack(0, 0, 0xA7) }
        };
        let m = mesh(&section(uniform));
        assert!(m.solid.iter().map(|&q| unpack_quad(q)).filter(|q| q.5 == FACE_UP).all(|q| q.7 == 0xA7), "a uniform light field has nothing to smooth");
        // a step in the sky light across x = 16 over flat ground: the face at x = 15 (sky 4) takes a share of the 15 beside it at level 0 and 1, not at level 2
        let step = |x: usize, y: usize, _z: usize| if y < 8 { v(STONE) } else { voxel::pack(0, 0, (if x >= 16 { 15 } else { 4 }) << 4) };
        // (the top face of the column x: sky of the quad that holds (x, 10); the rows at the section's border have unknown cells beside them: not looked at)
        let sky_of = |level: u8, x: u32| {
            let m = mesh_section(&section_at(level, step), &Neighbors::default(), &table(), &|_, _| false);
            let q: Vec<_> = m.solid.iter().map(|&q| unpack_quad(q)).filter(|&(qx, qy, qz, w, h, f, ..)| f == FACE_UP && qy == 7 && (qx..qx + w).contains(&x) && (qz..qz + h).contains(&10)).collect();
            assert_eq!(q.len(), 1);
            q[0].7 >> 4
        };
        // (x = 14: 4 4 4; x = 15: (1 * 4 + 2 * 4 + 1 * 15) / 4 = 6.75; x = 16: (4 + 2 * 15 + 15) / 4 = 12.25; x = 17: 15)
        assert_eq!([sky_of(0, 14), sky_of(0, 15), sky_of(0, 16), sky_of(0, 17)], [4, 7, 12, 15]);
        assert_eq!([sky_of(1, 14), sky_of(1, 15), sky_of(1, 16), sky_of(1, 17)], [4, 7, 12, 15], "level 1 as well");
        assert_eq!([sky_of(2, 14), sky_of(2, 15), sky_of(2, 16), sky_of(2, 17)], [4, 4, 15, 15], "level 2 keeps the one cell in front");
    }

    /// V2-5b: every voxel face of a mesh with the light of the quad that holds it, `(face, x, y, z) -> (state, light)`.
    fn face_cells(m: &SectionMesh) -> std::collections::BTreeMap<(u8, u32, u32, u32), (u16, u8)> {
        let mut out = std::collections::BTreeMap::new();
        for &q in &m.solid {
            let (x, y, z, w, h, f, st, light, _) = unpack_quad(q);
            let (au, av, _) = face_axes(f);
            for dv in 0..h {
                for du in 0..w {
                    let mut p = [x, y, z];
                    p[au] += du;
                    p[av] += dv;
                    assert!(out.insert((f, p[0], p[1], p[2]), (st, light)).is_none(), "a face in two quads");
                }
            }
        }
        out
    }

    #[test]
    fn a_plane_section_merges_its_lit_faces_without_the_baked_light_and_covers_the_same_faces() {
        let t = table();
        let tint = |_: u16, _: u8| false;
        // rolling ground with a random light field over it, some stone pillars and a roof of leaves: faces whose front is a light, faces against absent sections
        let ground = |x: usize, y: usize, z: usize| {
            let top = 8 + (hash3(x / 4, 0, z / 4, 3) % 3) as usize;
            if y < top || (y < top + 3 && hash3(x, y, z, 5).is_multiple_of(23)) {
                v(STONE)
            } else if y == 20 && hash3(x, y, z, 7).is_multiple_of(3) {
                v(LEAVES)
            } else {
                voxel::pack(0, 0, (hash3(x, y, z, 11) % 16) as u8 | ((hash3(x, y, z, 13) % 16) as u8) << 4)
            }
        };
        for level in [0u8, 1] {
            let s = section_at(level, ground);
            let plain = mesh_section_cut(&s, &Neighbors::default(), &t, &tint);
            let relaxed = mesh_section_cut_plane(&s, &Neighbors::default(), &t, &tint);
            assert!(relaxed.solid.len() < plain.solid.len(), "level {level}: {} quads against {}", relaxed.solid.len(), plain.solid.len());
            assert_eq!(relaxed.water, plain.water);
            let (a, b) = (face_cells(&plain), face_cells(&relaxed));
            assert_eq!(a.len(), b.len(), "the same faces");
            let plane = light_plane(&s, &Neighbors::default(), &t).unwrap();
            let mut moved = 0;
            for (k, (st, light)) in &a {
                let (st2, light2) = b[k];
                assert_eq!(*st, st2);
                if *light != light2 {
                    // (only a face with a light in front of it may take another baked light: the plane gives it its own)
                    let (f, x, y, z) = *k;
                    let mut p = [x as i32, y as i32, z as i32];
                    p[face_axes(f).2] += if face_positive(f) { 1 } else { -1 };
                    assert_ne!(plane[occ_index(p[0], p[1], p[2])], LIGHT_UNKNOWN, "face {k:?} lost its light without a plane cell in front");
                    moved += 1;
                }
            }
            assert!(moved > 0, "the field makes some quads differ");
        }
        // (a level above the smoothed ones, and a section the plane's switch leaves out, keep the plain mesh)
        let far = section_at(2, ground);
        assert_eq!(mesh_section_cut_plane(&far, &Neighbors::default(), &t, &tint).solid, mesh_section_cut(&far, &Neighbors::default(), &t, &tint).solid);
    }

    #[test]
    fn random_sections_with_random_neighbours_mesh_at_every_level_without_a_panic() {
        // L-f / L-g reach into the neighbours (the light's 3 x 3, the canopy's four layers): every level, every mix of present and absent sides
        let palette = [0, STONE, LEAVES, LEAVES, WATER, GLASS, GRASS, TALLGRASS];
        let make = |level: u8, k: u64| {
            section_at(level, |x, y, z| {
                let h = hash3(x, y, z, k);
                let id = palette[(h % 8) as usize];
                let l = ((h >> 8) % 256) as u8;
                if id == 0 { voxel::pack(0, 0, l) } else { (v(id) & 0x00FF_FFFF) | u32::from(l) << 24 }
            })
        };
        for level in 0..5u8 {
            for round in 0..3u64 {
                let a = make(level, 100 + round);
                let sides_owned: Vec<Section> = (0..6).map(|i| make(level, 200 + i)).collect();
                let mut sides = [None; 6];
                for (i, s) in sides_owned.iter().enumerate() {
                    if !(round + i as u64).is_multiple_of(3) {
                        sides[i] = Some(s);
                    }
                }
                let n = Neighbors { sides };
                for m in [mesh_section(&a, &n, &table(), &|_, _| false), mesh_section_cut(&a, &n, &table(), &|_, _| false), mesh_section_morph(&a, &n, &table(), &|_, _| false)] {
                    assert!(!m.solid.is_empty());
                }
            }
        }
    }

    #[test]
    fn the_fill_meta_round_trips() {
        for n in 1..=16u8 {
            assert_eq!(water_fill(water_fill_meta(n)), n);
        }
        assert_eq!(water_fill(0), 16, "an untouched meta is a full voxel");
    }

    #[test]
    fn plants_and_air_have_no_faces_and_an_empty_section_is_empty() {
        let s = section(|x, y, z| if (x, y, z) == (1, 1, 1) { v(TALLGRASS) } else { 0 });
        assert!(mesh(&s).is_empty());
        let s = Section::empty(key(), Source::Real, 0);
        assert!(mesh(&s).is_empty());
    }

    #[test]
    fn a_card_plant_gets_two_unmerged_cards_after_the_faces_and_other_plants_none() {
        // stone floor with three flowers (two neighbours), one tall grass (no cards: not a crossed-squares plant in this table)
        let s = section(|x, y, z| match (x, y, z) {
            (_, 0, _) => v(STONE),
            (3, 1, 3) | (4, 1, 3) => voxel::pack(FLOWER << 4 | 2, 7, 0xA5),
            (9, 1, 9) => voxel::pack(FLOWER << 4, 7, 0x3C),
            (6, 1, 6) => v(TALLGRASS),
            _ => 0,
        });
        let m = mesh(&s);
        let faces: Vec<u8> = m.solid.iter().map(|&q| unpack_quad(q).5).collect();
        assert!(faces.windows(2).all(|w| w[0] <= w[1]), "sorted by face: {faces:?}");
        assert_eq!(faces.iter().filter(|&&f| f == FACE_CARD_A).count(), 3);
        assert_eq!(faces.iter().filter(|&&f| f == FACE_CARD_B).count(), 3);
        // (the flowers add no faces of their own; the floor's top splits where the light above it differs, so only the cards and the sort are exact)
        assert!(faces.iter().filter(|&&f| f < 6).count() >= 6);
        let cards: Vec<_> = m.solid.iter().map(|&q| unpack_quad(q)).filter(|q| q.5 >= 6).collect();
        for c in &cards {
            assert_eq!((c.3, c.4), (1, 1), "cards are 1 x 1");
        }
        let a: Vec<_> = cards.iter().filter(|c| c.5 == FACE_CARD_A).map(|c| (c.0, c.1, c.2, c.6, c.7, c.8)).collect();
        assert!(a.contains(&(3, 1, 3, FLOWER << 4 | 2, 0xA5, 0)) && a.contains(&(4, 1, 3, FLOWER << 4 | 2, 0xA5, 0)) && a.contains(&(9, 1, 9, FLOWER << 4, 0x3C, 0)), "{a:?}");
    }

    /// LOD-SNOWGRASS: a level-1 section with a plant-marked grass block and a plant voxel gets two cards each, with the base height in the biome byte; the marks do not split
    /// the grass faces; level 3 draws no cards.
    #[test]
    fn coarse_levels_draw_cards_for_plant_marks_and_plain_grass_faces_still_merge() {
        let mut t = table();
        t.set_card(TALLGRASS, true);
        let floor = |x: usize, y: usize, z: usize| match (x, y, z) {
            (5, 0, 5) => voxel::pack(GRASS << 4 | 1, 1, 0xF0),
            (12, 0, 12) => voxel::pack(GRASS << 4 | 2, 1, 0xF0),
            (8, 2, 8) => voxel::pack(31 << 4 | 1, 1, 0xA0),
            (_, 0, _) => v(GRASS),
            _ => 0,
        };
        let build = |level: u8, f: &dyn Fn(usize, usize, usize) -> Voxel| {
            let mut vox = vec![0u32; crate::SECTION_VOLUME];
            for y in 0..32 {
                for z in 0..32 {
                    for x in 0..32 {
                        vox[voxel::index(x, y, z)] = f(x, y, z);
                    }
                }
            }
            let s = Section::from_voxels(SectionKey::new(0, level, 0, 0, 0), Source::Real, 1, vox, &t);
            mesh_section(&s, &Neighbors::default(), &t, &|_, _| false)
        };
        let m = build(1, &floor);
        let cards: Vec<_> = m.solid.iter().map(|&q| unpack_quad(q)).filter(|q| q.5 >= 6).collect();
        let a: Vec<_> = cards.iter().filter(|c| c.5 == FACE_CARD_A).map(|c| (c.0, c.1, c.2, c.6, c.7, c.8)).collect();
        assert_eq!(cards.len(), 2 * a.len());
        assert!(a.contains(&(5, 0, 5, 31 << 4 | 1, 0xF0, 16)), "a marked block: tall grass at the top of its voxel: {a:?}");
        assert!(a.contains(&(12, 0, 12, 37 << 4, 0xF0, 16)), "code 2 is a dandelion: {a:?}");
        assert!(a.contains(&(8, 2, 8, 31 << 4 | 1, 0xA0, 0)), "a plant voxel: base 0: {a:?}");
        assert_eq!(a.len(), 3);
        // (a mark is no part of the face: the top of the floor is the same quads with and without marks)
        let plain = build(1, &|_, y, _| if y == 0 { v(GRASS) } else { 0 });
        let marked = build(1, &|x, y, z| match (x, y, z) {
            (_, 0, _) if x % 5 == 0 => voxel::pack(GRASS << 4 | 1, 1, 0),
            (_, 0, _) => v(GRASS),
            _ => 0,
        });
        let faces = |m: &SectionMesh| m.solid.iter().map(|&q| unpack_quad(q)).filter(|q| q.5 < 6).count();
        assert_eq!(faces(&plain), faces(&marked), "marked and plain grass merge");
        // (level 3: no cards even when the voxels carry marks)
        let far = build(3, &|x, y, z| if y == 2 { 0 } else { floor(x, y, z) });
        assert!(far.solid.iter().all(|&q| unpack_quad(q).5 < 6));
        // (a mark under a roof is not seen)
        let roofed = build(1, &|x, y, z| match (x, y, z) {
            (5, 0, 5) => voxel::pack(GRASS << 4 | 1, 1, 0),
            (5, 1, 5) => v(STONE),
            _ => 0,
        });
        assert!(roofed.solid.iter().all(|&q| unpack_quad(q).5 < 6));
    }

    #[test]
    fn tall_grass_cards_carry_vanillas_position_jitter_and_other_plants_none() {
        // tall grass (31) is a card plant here, in a section at (1, 0, 2): world blocks x 32.., z 64..
        let mut t = table();
        t.set(31, Class::Plant, false);
        t.set_card(31, true);
        let k = SectionKey::new(0, 0, 1, 0, 2);
        let mut vox = vec![0u32; crate::SECTION_VOLUME];
        vox[voxel::index(3, 1, 5)] = voxel::pack(31 << 4 | 1, 7, 0xF0);
        vox[voxel::index(8, 2, 9)] = voxel::pack(FLOWER << 4, 7, 0xF0);
        let s = Section::from_voxels(k, Source::Real, 1, vox, &t);
        let mut t2 = t.clone();
        t2.set_card(FLOWER, true);
        let m = mesh_section(&s, &Neighbors::default(), &t2, &|_, _| false);
        assert_eq!(m.solid.len(), 4, "two cards each");
        let [jx, jy, jz] = tall_grass_jitter(32 + 3, 1, 64 + 5);
        for q in &m.solid {
            let (x, y, z, w, h, face, st, _, biome) = unpack_quad(q.to_owned());
            assert!(face == FACE_CARD_A || face == FACE_CARD_B);
            if (x, y, z) == (3, 1, 5) {
                assert_eq!(st >> 4, 31);
                // (the nibbles ride in the w, h and biome fields)
                assert_eq!(((w - 1) & 15, (h - 1) & 15, biome as u32 & 15), (jx, jz, jy));
                assert_eq!(q[0] >> 15 & 15, jx);
                assert_eq!(q[0] >> 20 & 15, jz);
                assert_eq!(q[1] >> 24, jy);
            } else {
                assert_eq!((w, h, biome), (1, 1, 0), "a flower is not jittered");
            }
        }
        // the hash is vanilla's: three nibbles of l = x * 3129871 ^ z * 116129781 ^ y, l = l * l * 42317861 + l * 11
        let l0 = (35i32.wrapping_mul(3129871) as i64) ^ 69i64.wrapping_mul(116129781) ^ 1;
        let l = l0.wrapping_mul(l0).wrapping_mul(42317861).wrapping_add(l0.wrapping_mul(11));
        assert_eq!([jx, jy, jz], [(l >> 16 & 15) as u32, (l >> 20 & 15) as u32, (l >> 24 & 15) as u32]);
        // negative coordinates hash too (no panic, nibbles stay 0..=15)
        for (x, y, z) in [(-1, 0, -1), (i32::MIN / 2, 255, i32::MAX / 2), (0, 0, 0)] {
            assert!(tall_grass_jitter(x, y, z).iter().all(|&n| n < 16));
        }
        // the shift in blocks: x / z within +-0.25, y within -0.2..0
        for n in 0..16 {
            assert!(card_jitter_xz(n).abs() <= 0.25 + 1e-6 && card_jitter_y(n) <= 1e-6 && card_jitter_y(n) >= -0.2 - 1e-6);
        }
    }

    #[test]
    fn a_section_without_card_plants_meshes_as_before() {
        let s = section(|x, y, z| if y < 9 { v(STONE) } else if (x, y, z) == (6, 9, 6) { v(TALLGRASS) } else { 0 });
        assert_eq!(mesh(&s).solid.len(), 6);
        let s = section(|x, y, z| if (x, y, z) == (1, 1, 1) { v(FLOWER) } else { 0 });
        let m = mesh(&s);
        assert_eq!(m.solid.len(), 2, "a lone flower: two cards, nothing else");
        assert!(m.water.is_empty());
    }

    #[test]
    fn a_full_ground_layer_is_six_quads() {
        let s = section(|_, y, _| if y < 9 { v(STONE) } else { 0 });
        let m = mesh(&s);
        assert_eq!(m.solid.len(), 6);
        assert_eq!(decoded(&m.solid).into_iter().find(|q| q.5 == FACE_UP), Some((0, 8, 0, 32, 32, FACE_UP)));
        assert_eq!(decoded(&m.solid).into_iter().find(|q| q.5 == FACE_EAST), Some((31, 0, 0, 32, 9, FACE_EAST)), "h runs along y for a side face");
    }

    /// Runs `f` with the LOD-SEAL walls on or off (this thread only).
    fn sealed<R>(on: bool, f: impl FnOnce() -> R) -> R {
        SEAL_TEST.with(|c| c.set(Some(on)));
        let r = f();
        SEAL_TEST.with(|c| c.set(None));
        r
    }

    fn ground(top: usize) -> Section {
        section(move |_, y, _| if y <= top { v(STONE) } else { 0 })
    }

    fn morph(s: &Section, n: &Neighbors<'_>) -> SectionMesh {
        mesh_section_morph(s, n, &table(), &|_, _| false)
    }

    fn cut(s: &Section, n: &Neighbors<'_>) -> SectionMesh {
        mesh_section_cut(s, n, &table(), &|_, _| false)
    }

    #[test]
    fn a_section_whose_tops_do_not_rise_meshes_as_before() {
        // ground to y = 11: every top is the upper voxel of its group, the parent's top is the same
        let s = ground(11);
        assert_eq!(morph(&s, &Neighbors::default()), cut(&s, &Neighbors::default()));
        // and the plain entry points never carry morph bytes
        let low = ground(10);
        assert!(cut(&low, &Neighbors::default()).solid.iter().all(|q| q[1] >> 24 == 0));
        assert!(mesh(&low).solid.iter().all(|q| q[1] >> 24 == 0));
    }

    #[test]
    fn a_ground_in_the_lower_half_of_its_groups_rises_one_as_one_quad_with_its_rim() {
        let s = ground(10);
        let m = morph(&s, &Neighbors::default());
        let ups: Vec<&Quad> = m.solid.iter().filter(|q| unpack_quad(**q).5 == FACE_UP).collect();
        assert_eq!(ups.len(), 1, "the same rise everywhere: one merged top");
        assert_eq!(crate::morph::quad_rise(ups[0]), 1);
        assert_eq!(unpack_quad(*ups[0]).8, crate::morph::top_byte(1));
        // a side of the section (no neighbour: open): the top row of voxels is its own quad that carries the rise, the rows below one plain quad
        let east: Vec<_> = m.solid.iter().filter(|q| unpack_quad(**q).5 == FACE_EAST && unpack_quad(**q).0 == 31).map(|q| (unpack_quad(*q), crate::morph::quad_rise(q))).collect();
        assert_eq!(east.len(), 2, "{east:?}"); // (the cut wall of the cover mask, in the middle of the section, is not a side)
        assert!(east.iter().any(|(q, r)| (q.1, q.4, *r) == (10, 1, 1)), "the top voxel's side face rises with the top");
        assert!(east.iter().any(|(q, r)| (q.1, q.4, *r) == (0, 10, 0)), "the wall below does not move");
        assert!(m.solid.iter().all(|q| unpack_quad(*q).5 != FACE_DOWN || q[1] >> 24 == 0), "a bottom face never moves");
        assert!(m.solid.iter().all(|q| crate::morph::quad_wall(q).is_none()), "equal rises: no morph wall");
        assert_eq!(m.solid.len(), cut(&s, &Neighbors::default()).solid.len() + 4, "four more quads: the rim");
    }

    #[test]
    fn tops_of_one_height_with_different_rises_get_a_morph_wall_on_the_higher_riser() {
        // ground to 11 and one block at (4, 12, 4): the three other columns of its group rise 2, the columns around rise 0
        let s = section(|x, y, z| if y <= 11 || (x, y, z) == (4, 12, 4) { v(STONE) } else { 0 });
        let m = morph(&s, &Neighbors::default());
        let walls: Vec<_> = m.solid.iter().filter_map(|q| crate::morph::quad_wall(q).map(|w| (unpack_quad(*q), w))).collect();
        assert!(!walls.is_empty());
        let mut cells = 0;
        for (q, w) in &walls {
            assert_eq!(*w, (2, 0), "top edge rises 2, bottom edge 0");
            assert_eq!((q.1, q.4), (11, 1), "owned by the top voxel, one voxel row");
            assert!((FACE_NORTH..=FACE_EAST).contains(&q.5));
            assert!((4..6).contains(&q.0) && (4..6).contains(&q.2), "on the group's columns, facing out");
            cells += q.3;
        }
        // (5, 4): east and north; (4, 5): west and south; (5, 5): east and south. The block's own column is no top at 11.
        assert_eq!(cells, 6);
        // the walls sit inside their direction's run: the solid list is still sorted by face
        let faces: Vec<u8> = m.solid.iter().map(|q| unpack_quad(*q).5).collect();
        assert!(faces.windows(2).all(|w| w[0] <= w[1]));
        // the block: its top rises 1 (13 -> 14), the tops beside it in the group rise 2 (12 -> 14): they meet the parent's top
        assert!(m.solid.iter().any(|q| {
            let u = unpack_quad(*q);
            (u.0, u.1, u.2, u.5) == (4, 12, 4, FACE_UP) && crate::morph::quad_rise(q) == 1
        }));
        assert!(m.solid.iter().any(|q| {
            let u = unpack_quad(*q);
            u.1 == 11 && u.5 == FACE_UP && crate::morph::quad_rise(q) == 2
        }));
    }

    #[test]
    fn a_morph_wall_across_a_section_border_uses_the_neighbours_rise() {
        // this section: ground to 10 (rise 1); the east neighbour: ground to 10 with a block at (0, 12, 0), whose group makes its columns x 0..1, z 0..1 rise 3 (capped)
        let s = ground(10);
        let e = section(|x, y, z| if y <= 10 || (x, y, z) == (0, 12, 0) { v(STONE) } else { 0 });
        let nb = Neighbors { sides: [None, None, None, None, None, Some(&e)] };
        let m = morph(&s, &nb);
        // our tops rise less than or as much as the neighbour's everywhere: no wall of ours on the border
        assert!(m.solid.iter().all(|q| crate::morph::quad_wall(q).is_none()));
        // seen from the neighbour, its border columns z 0..1 rise 3 against our 1: its wall, on its west side
        let w = Neighbors { sides: [None, None, None, None, Some(&s), None] };
        let me = morph(&e, &w);
        let walls: Vec<_> = me.solid.iter().filter_map(|q| crate::morph::quad_wall(q).map(|x| (unpack_quad(*q), x))).filter(|(q, _)| q.5 == FACE_WEST && q.0 == 0).collect();
        assert_eq!(walls.iter().map(|(q, _)| q.3).sum::<u32>(), 2, "the two columns of the group on the border");
        assert!(walls.iter().all(|(_, x)| *x == (3, 1)));
    }

    #[test]
    fn water_and_leaves_never_rise() {
        let s = section(|_, y, _| if y < 10 { v(STONE) } else if y == 10 { v(WATER) } else { 0 });
        let m = morph(&s, &Neighbors::default());
        assert!(m.water.iter().all(|q| q[1] >> 24 == 0));
        let l = section(|_, y, _| if y <= 10 { v(LEAVES) } else { 0 });
        assert!(morph(&l, &Neighbors::default()).solid.iter().all(|q| q[1] >> 24 == 0));
    }

    #[test]
    fn a_skirt_keeps_the_hidden_wall_of_the_exposed_top_two_voxels_per_side() {
        sealed(false, exposed_two_skirts);
    }

    fn exposed_two_skirts() {
        let (a, b, c, d) = (ground(8), ground(8), ground(8), ground(8));
        // (north, south, west, east neighbours: faces 2, 3, 4, 5; none above or below)
        let nb = Neighbors { sides: [None, None, Some(&a), Some(&b), Some(&c), Some(&d)] };
        let m = mesh_section(&ground(8), &nb, &table(), &|_, _| false);
        assert_eq!(m.skirts, [1, 1, 1, 1], "a flat ground: one merged wall a side");
        let n = m.solid.len();
        let tail: Vec<_> = m.solid[n - 4..].iter().map(|&q| unpack_quad(q)).collect();
        for (i, face) in [FACE_NORTH, FACE_SOUTH, FACE_WEST, FACE_EAST].into_iter().enumerate() {
            let q = tail[i];
            assert_eq!((q.1, q.3, q.4, q.5), (7, 32, 2, face), "side {i}: voxel rows 7 and 8, the whole border");
            assert!(is_skirt(&m.solid[n - 4 + i]));
            assert_eq!(q.7, 0, "the light of the open voxel above the border (the test's air is dark; see the light test)");
        }
        assert!(m.solid[..n - 4].iter().all(|q| !is_skirt(q)), "the faces before the skirts are the ordinary ones");
        // the ordinary quads are those of the same section without neighbours, less the walls the neighbours now hide
        let alone = mesh_section(&ground(8), &Neighbors::default(), &table(), &|_, _| false);
        assert_eq!(alone.skirts, [0; 4]);
        assert!(alone.solid.iter().all(|q| !is_skirt(q)));
    }

    #[test]
    fn a_side_without_a_neighbour_section_has_no_skirt_and_a_step_has_its_wall_skirted_at_the_neighbours_top() {
        sealed(false, step_skirt);
    }

    fn step_skirt() {
        let low = ground(4);
        let nb = Neighbors { sides: [None, None, None, None, None, Some(&low)] };
        let m = mesh_section(&ground(8), &nb, &table(), &|_, _| false);
        assert_eq!(m.skirts, [0, 0, 0, 1], "only the east side has a neighbour; the step's wall is an ordinary face");
        let sk = unpack_quad(*m.solid.last().unwrap());
        assert_eq!((sk.1, sk.4), (3, 2), "the hidden wall of voxels 3 and 4: the neighbour's top (4) and the one below it");
        let wall = decoded(&m.solid).into_iter().filter(|q| q.5 == FACE_EAST && q.1 >= 5).count();
        assert_eq!(wall, 1, "the visible step wall (voxels 5..8) is there as before");
    }

    #[test]
    fn the_skirt_light_is_the_open_voxel_above_the_neighbour() {
        let lit = |sky: u8, blk: u8| move |_: usize, y: usize, _: usize| if y <= 8 { v(STONE) } else { voxel::with_light(0, sky, blk) };
        let nbr = section(lit(3, 5));
        let nb = Neighbors { sides: [None, None, None, None, None, Some(&nbr)] };
        let m = sealed(false, || mesh_section(&section(lit(15, 0)), &nb, &table(), &|_, _| false));
        assert_eq!(m.skirts[3], 1);
        assert_eq!(unpack_quad(*m.solid.last().unwrap()).7, 0x35);
    }

    #[test]
    fn a_skirt_side_can_hold_more_than_255_quads() {
        // a checkerboard of two states over a full-height wall: no merge at all along the border, every one of the 1024 cells is its own quad (LOD-SEAL lifted the 255 cap)
        let comb = |x: usize, y: usize, z: usize| v(if (x + z + y).is_multiple_of(2) { STONE } else { GRASS });
        let a = section(comb);
        let nb = Neighbors { sides: [None, None, None, None, None, Some(&a)] };
        let m = sealed(true, || mesh_section(&section(comb), &nb, &table(), &|_, _| false));
        assert_eq!(m.skirts[3] as usize, SKIRT_MAX, "every border cell of the +X side is one");
        let capped = sealed(false, || mesh_section(&section(comb), &nb, &table(), &|_, _| false));
        assert!(capped.skirts[3] <= 64, "without the seal: the two exposed rows only (the top of the section is open: no section above)");
    }

    #[test]
    fn a_stone_section_enclosed_by_stone_has_no_faces() {
        let c = section(|_, _, _| v(STONE));
        let sides = [Some(&c); 6];
        assert!(sealed(false, || mesh_section(&c, &Neighbors { sides }, &table(), &|_, _| false)).is_empty());
        let m = sealed(true, || mesh_section(&c, &Neighbors { sides }, &table(), &|_, _| false));
        assert_eq!((m.solid.len(), m.skirts), (4, [1; 4]), "LOD-SEAL: only the four seal walls, one quad a side (none up or down: no skirt there)");
        assert_eq!(mesh_section(&c, &Neighbors::default(), &table(), &|_, _| false).solid.len(), 6);
    }

    #[test]
    fn the_biome_only_matters_for_tinted_faces() {
        let s = section(|x, y, z| if y == 0 && z == 0 && x < 2 { voxel::pack(GRASS << 4, if x == 0 { 4 } else { 9 }, 0) } else { 0 });
        let plain = mesh(&s);
        assert_eq!(decoded(&plain.solid).iter().filter(|q| q.5 == FACE_UP).count(), 1, "untinted: biome ignored, one quad");
        let tinted = mesh_section(&s, &Neighbors::default(), &table(), &|st, f| (st >> 4) == GRASS && f == FACE_UP);
        let tops: Vec<_> = tinted.solid.iter().map(|&q| unpack_quad(q)).filter(|q| q.5 == FACE_UP).collect();
        assert_eq!(tops.len(), 2, "two biomes, two quads");
        assert!(tops.iter().any(|q| q.8 == 4) && tops.iter().any(|q| q.8 == 9));
        assert!(tinted.solid.iter().map(|&q| unpack_quad(q)).filter(|q| q.5 != FACE_UP).all(|q| q.8 == 0), "the sides stay untinted");
    }

    #[test]
    fn the_surface_map_has_the_biome_of_each_column_that_has_its_top_in_the_section() {
        // a stepped section: columns x < 16 have grass up to y 8 in biome 4, the others up to y 20 in biome 9; one column (0, 0) is empty
        let s = section(|x, y, z| {
            let top = if x < 16 { 8 } else { 20 };
            if y < top && (x, z) != (0, 0) { voxel::pack(GRASS << 4, if x < 16 { 4 } else { 9 }, 0) } else { 0 }
        });
        let m = mesh(&s);
        let surf = m.surface.expect("a surface");
        assert!(!surf.has(0, 0), "an empty column has none");
        assert!(surf.has(1, 0) && surf.has(31, 31));
        assert_eq!((surf.biome[1], surf.biome[16], surf.biome[31 * 32 + 31]), (4, 9, 9));
        assert_eq!(surf.mask.iter().map(|w| w.count_ones()).sum::<u32>(), 1023);
        // a full column whose section above has a block at its bottom is not a top; the same with air above is
        let full = section(|_, _, _| v(STONE));
        let cover = section(|x, y, _| if y == 0 && x == 0 { v(STONE) } else { 0 });
        let mut sides = [None; 6];
        sides[FACE_UP as usize] = Some(&cover);
        let under = mesh_section(&full, &Neighbors { sides }, &table(), &|_, _| false).surface.unwrap();
        assert_eq!(under.mask.iter().map(|w| w.count_ones()).sum::<u32>(), 1024 - 32, "the 32 columns with x = 0 are covered");
        assert!(!under.has(0, 5) && under.has(1, 5));
        let open = mesh(&full).surface.unwrap();
        assert!(open.has(0, 0), "no section above: the top is here");
        assert!(mesh(&Section::empty(key(), Source::Real, 0)).surface.is_none());
    }

    #[test]
    fn the_biome_is_out_of_the_quads_when_the_caller_says_the_face_is_not_tinted() {
        // 16 columns of biome 4 beside 16 of biome 9, grass tops: one top quad when the biome is not in the key, two when it is
        let s = section(|x, y, _| if y == 0 { voxel::pack(GRASS << 4, if x < 16 { 4 } else { 9 }, 0) } else { 0 });
        let top_quads = |m: &SectionMesh| decoded(&m.solid).iter().filter(|q| q.5 == FACE_UP).count();
        let out = mesh_section(&s, &Neighbors::default(), &table(), &|_, _| false);
        let keyed = mesh_section(&s, &Neighbors::default(), &table(), &|st, f| (st >> 4) == GRASS && f == FACE_UP);
        assert_eq!((top_quads(&out), top_quads(&keyed)), (1, 2));
        assert!(out.quads() < keyed.quads());
    }

    #[test]
    fn the_corners_wind_counter_clockwise_seen_from_outside() {
        let normals = [[0.0, -1.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0], [0.0, 0.0, 1.0], [-1.0, 0.0, 0.0], [1.0, 0.0, 0.0]];
        for face in 0..6u8 {
            let c = quad_corners(2, 3, 4, 5, 6, face);
            let e1 = [c[1][0] - c[0][0], c[1][1] - c[0][1], c[1][2] - c[0][2]];
            let e2 = [c[2][0] - c[0][0], c[2][1] - c[0][1], c[2][2] - c[0][2]];
            let n = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
            let d = n[0] * normals[face as usize][0] + n[1] * normals[face as usize][1] + n[2] * normals[face as usize][2];
            assert!(d > 0.0, "face {face}: {n:?}");
            // the second triangle (0 2 3) winds the same way
            let e3 = [c[3][0] - c[0][0], c[3][1] - c[0][1], c[3][2] - c[0][2]];
            let n2 = [e2[1] * e3[2] - e2[2] * e3[1], e2[2] * e3[0] - e2[0] * e3[2], e2[0] * e3[1] - e2[1] * e3[0]];
            assert!(n2[0] * normals[face as usize][0] + n2[1] * normals[face as usize][1] + n2[2] * normals[face as usize][2] > 0.0, "face {face} second triangle");
        }
    }

    #[test]
    fn the_positive_faces_lie_on_the_far_side() {
        assert!(face_positive(FACE_UP) && face_positive(FACE_SOUTH) && face_positive(FACE_EAST));
        assert!(!face_positive(FACE_DOWN) && !face_positive(FACE_NORTH) && !face_positive(FACE_WEST));
        let c = quad_corners(1, 1, 1, 1, 1, FACE_UP);
        assert!(c.iter().all(|p| p[1] == 2.0));
        let c = quad_corners(1, 1, 1, 1, 1, FACE_DOWN);
        assert!(c.iter().all(|p| p[1] == 1.0));
    }

    /// A small deterministic generator for the property tests below.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
    }

    fn random_voxel(r: &mut Rng) -> Voxel {
        let id = match r.below(20) {
            0..=8 => STONE,
            9..=11 => LEAVES,
            12..=13 => WATER,
            14 => GLASS,
            15 => TALLGRASS,
            _ => 0,
        };
        voxel::pack(if id == 0 { 0 } else { id << 4 }, 1, r.below(256) as u8)
    }

    /// Noise (`terrain` false) or a rough ground with foliage and water above it.
    fn random_section(r: &mut Rng, terrain: bool) -> Section {
        let heights: Vec<usize> = (0..1024).map(|_| 6 + r.below(22) as usize).collect();
        let mut vox = vec![0u32; crate::SECTION_VOLUME];
        for y in 0..32 {
            for z in 0..32 {
                for x in 0..32 {
                    vox[voxel::index(x, y, z)] = if !terrain {
                        random_voxel(r)
                    } else if y < heights[z * 32 + x] {
                        voxel::pack(STONE << 4, 1, 0xF0)
                    } else if y < heights[z * 32 + x] + 5 && r.below(3) == 0 {
                        voxel::pack(if r.below(2) == 0 { LEAVES << 4 } else { WATER << 4 }, 1, r.below(256) as u8)
                    } else {
                        voxel::pack(0, 1, r.below(256) as u8)
                    };
                }
            }
        }
        Section::from_voxels(key(), Source::Real, 1, vox, &table())
    }

    /// Everything the client's mesh job makes of `n` whose neighbour on side `face` is `s` (the other sides absent).
    fn mesh_with(n: &Section, face: usize, s: &Section) -> (SectionMesh, Option<Box<[u32; OCC_WORDS]>>) {
        let mut sides = [None; 6];
        sides[face] = Some(s);
        let nb = Neighbors { sides };
        let t = table();
        let mut m = mesh_section_cut(n, &nb, &t, &|_, _| false);
        let o = occupancy(n, &nb, &t);
        m.occupancy = o.clone();
        (m, o)
    }

    #[test]
    fn neighbor_reach_names_the_faces_a_change_is_near() {
        let a = vec![0u32; crate::SECTION_VOLUME];
        assert_eq!(neighbor_reach(&a, &a), 0);
        let at = |x: usize, y: usize, z: usize| {
            let mut b = a.clone();
            b[voxel::index(x, y, z)] = 1;
            neighbor_reach(&a, &b)
        };
        let n = NEIGHBOR_REACH;
        assert_eq!(at(16, 16, 16), 0, "deep inside: no neighbour");
        assert_eq!(at(16, n, 16), 0);
        assert_eq!(at(16, n - 1, 16), 1 << FACE_DOWN);
        assert_eq!(at(16, 31 - n, 16), 0);
        assert_eq!(at(16, 32 - n, 16), 1 << FACE_UP);
        assert_eq!(at(16, 16, 0), 1 << FACE_NORTH);
        assert_eq!(at(16, 16, 31), 1 << FACE_SOUTH);
        assert_eq!(at(0, 16, 16), 1 << FACE_WEST);
        assert_eq!(at(31, 16, 16), 1 << FACE_EAST);
        assert_eq!(at(0, 0, 31), (1 << FACE_WEST) | (1 << FACE_DOWN) | (1 << FACE_SOUTH));
        // two changes far apart in one row reach both ends
        let mut b = a.clone();
        b[voxel::index(0, 16, 16)] = 1;
        b[voxel::index(31, 16, 16)] = 1;
        assert_eq!(neighbor_reach(&a, &b), (1 << FACE_WEST) | (1 << FACE_EAST));
    }

    #[test]
    fn a_neighbour_mesh_stays_the_same_when_the_change_is_outside_the_reach() {
        let mut r = Rng(0x9E37_79B9_7F4A_7C15);
        let (mut checked, mut skipped) = (0, 0);
        for round in 0..40 {
            let terrain = round % 2 == 1;
            let s0 = random_section(&mut r, terrain);
            let nbs: Vec<Section> = (0..6).map(|_| random_section(&mut r, terrain)).collect();
            let before: Vec<_> = (0..6).map(|f| mesh_with(&nbs[f], f ^ 1, &s0)).collect();
            for _ in 0..6 {
                // a few changes, near the borders more often than not
                let mut vox = s0.to_dense();
                for _ in 0..1 + r.below(3) {
                    let pick = |r: &mut Rng| if r.below(2) == 0 { r.below(32) as usize } else { [0, 1, 2, 3, 4, 27, 28, 29, 30, 31][r.below(10) as usize] };
                    let (x, y, z) = (pick(&mut r), pick(&mut r), pick(&mut r));
                    vox[voxel::index(x, y, z)] = random_voxel(&mut r);
                }
                let mask = neighbor_reach(&s0.to_dense(), &vox);
                let s1 = Section::from_voxels(key(), Source::Real, 1, vox, &table());
                for f in 0..6usize {
                    if mask >> f & 1 == 1 {
                        continue;
                    }
                    skipped += 1;
                    // (the neighbour on side f has `s` on its opposite side)
                    let after = mesh_with(&nbs[f], f ^ 1, &s1);
                    assert!(after == before[f], "the mesh of the neighbour on face {f} changed, mask {mask:#08b}, round {round}");
                    checked += 1;
                }
            }
        }
        assert!(skipped > 200 && checked == skipped, "the test checks something: {checked}");
    }

    /// The test terrain: hills, grass over three dirt over stone with sparse coal, and caves; (x, y, z) are world voxels.
    fn terrain(x: i64, y: i64, z: i64) -> Voxel {
        const DIRT: u16 = 3;
        const COAL: u16 = 16;
        let h = 64.0 + 12.0 * (x as f64 * 0.045).sin() + 9.0 * (z as f64 * 0.06 + 1.0).sin() + 5.0 * ((x + z) as f64 * 0.11).sin();
        let top = h as i64;
        if y > top {
            return 0;
        }
        let cave = (x as f64 * 0.09).sin() * (y as f64 * 0.13).sin() * (z as f64 * 0.08 + 2.0).sin();
        if y < top - 3 && cave > 0.55 {
            return 0;
        }
        let hash = (x.wrapping_mul(73_856_093) ^ y.wrapping_mul(19_349_663) ^ z.wrapping_mul(83_492_791)).rem_euclid(1000);
        v(if y == top { GRASS } else if y >= top - 3 { DIRT } else if hash < 15 { COAL } else { STONE })
    }

    fn terrain_table() -> ClassTable {
        let mut t = table();
        t.set(3, Class::Opaque, false);
        t.set(16, Class::Opaque, false);
        t
    }

    /// The sections (sx, sy, sz) of a `3 x ny x 3` block of the terrain, `sy` from 0; index `(sz * ny + sy) * 3 + sx`.
    fn terrain_grid(ny: i32) -> Vec<Section> {
        let t = terrain_table();
        let mut out = Vec::new();
        for sz in 0..3 {
            for sy in 0..ny {
                for sx in 0..3 {
                    let mut vox = vec![0u32; crate::SECTION_VOLUME];
                    for y in 0..32 {
                        for z in 0..32 {
                            for x in 0..32 {
                                vox[voxel::index(x, y, z)] = terrain(sx as i64 * 32 + x as i64, sy as i64 * 32 + y as i64, sz as i64 * 32 + z as i64);
                            }
                        }
                    }
                    out.push(Section::from_voxels(SectionKey::new(0, 0, sx, sy, sz), Source::Real, 1, vox, &t));
                }
            }
        }
        out
    }

    fn grid_at(grid: &[Section], ny: i32, x: i32, y: i32, z: i32) -> Option<&Section> {
        (y >= 0 && y < ny).then(|| &grid[((z * ny + y) * 3 + x) as usize])
    }

    /// The section (1, sy, 1) of the grid meshed with its six neighbours.
    fn centre_mesh(grid: &[Section], ny: i32, sy: i32) -> SectionMesh {
        let at = |x: i32, y: i32, z: i32| grid_at(grid, ny, x, y, z);
        let n = Neighbors { sides: [at(1, sy - 1, 1), at(1, sy + 1, 1), at(1, sy, 0), at(1, sy, 2), at(0, sy, 1), at(2, sy, 1)] };
        mesh_section_cut(at(1, sy, 1).unwrap(), &n, &terrain_table(), &|_, _| false)
    }

    #[test]
    fn the_seal_closes_every_border_wall_down_to_the_lowest_solid_voxel() {
        // a node next to an undrawn neighbour shows its sides: every border voxel that is solid with a solid voxel across the border has a wall quad (the faces beside air
        // are the ordinary ones), so no cave or sky shows through the side
        let ny = 4;
        let grid = terrain_grid(ny);
        let t = terrain_table();
        let mut solid_cells = 0;
        for sy in 0..ny {
            let m = sealed(true, || centre_mesh(&grid, ny, sy));
            let s = grid_at(&grid, ny, 1, sy, 1).unwrap();
            let east = grid_at(&grid, ny, 2, sy, 1).unwrap();
            let main = m.solid.len() - m.skirts.iter().map(|&c| c as usize).sum::<usize>();
            // (the +X side: face 5, the last of the skirt runs)
            let first = main + m.skirts[..3].iter().map(|&c| c as usize).sum::<usize>();
            let mut covered = [[0u8; 32]; 32];
            for &q in &m.solid[first..first + m.skirts[3] as usize] {
                let (_, y, z, w, h, f, ..) = unpack_quad(q);
                assert_eq!(f, FACE_EAST);
                assert!(is_skirt(&q));
                for yy in y..y + h {
                    for zz in z..z + w {
                        covered[yy as usize][zz as usize] += 1;
                    }
                }
            }
            for (y, row) in covered.iter().enumerate() {
                for (z, &c) in row.iter().enumerate() {
                    let both = t.class(s.get(31, y, z)) == Class::Opaque && t.class(east.get(0, y, z)) == Class::Opaque;
                    assert_eq!(c, u8::from(both), "section {sy}: border cell y {y} z {z}");
                    solid_cells += both as usize;
                }
            }
        }
        assert!(solid_cells > 1500, "the terrain has a real wall to check: {solid_cells}");
    }

    #[test]
    fn what_the_seal_costs_on_hilly_terrain_with_caves() {
        let ny = 5;
        let grid = terrain_grid(ny);
        let (mut on, mut off, mut on_sections, mut off_sections, mut worst) = (0usize, 0usize, 0, 0, 0u16);
        let mut table = String::from("sy | quads off | quads on | seal quads per side\n");
        for sy in 0..ny {
            let a = sealed(false, || centre_mesh(&grid, ny, sy));
            let b = sealed(true, || centre_mesh(&grid, ny, sy));
            table += &format!("{sy:>2} | {:>9} | {:>8} | {:?}\n", a.solid.len(), b.solid.len(), b.skirts);
            on += b.solid.len();
            off += a.solid.len();
            on_sections += usize::from(!b.is_empty());
            off_sections += usize::from(!a.is_empty());
            worst = worst.max(*b.skirts.iter().max().unwrap());
            assert!(b.solid.len() >= a.solid.len(), "the seal only adds");
        }
        table += &format!("sections with quads: off {off_sections}, on {on_sections}; quads off {off}, on {on}; worst side {worst}\n");
        assert!(on > off && on_sections >= off_sections, "the seal adds quads\n{table}");
        assert!(worst < 200, "a side of this terrain fits in 255, the old count\n{table}");
        // (`LODSEAL_PRINT=1` makes this test fail with the table: a job's summary shows failures only)
        assert!(std::env::var_os("LODSEAL_PRINT").is_none(), "{table}");
    }
}
