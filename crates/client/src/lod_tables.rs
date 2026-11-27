//! LOD slice L3 (`docs/extensions/lod/PLAN.md` section 5, "Look"; **not vanilla**, an extension): what the distant-terrain shader needs to know about
//! blocks. For every (block state, face) the tile of the game's atlas that block shows on that face (`getSprite(face, metadata)`, the block render table),
//! for every tile where it lies in the atlas and its average colour, for every (biome, kind) the tint colour. Plain data (no Vulkan): the Vulkan glue
//! (`lod_vk`) hands it to the renderer. Rebuilt when the atlas changes (a resource reload).

use std::collections::HashMap;

use crate::atlas::Atlas;
use crate::render_world::Colormaps;

/// Tint kinds in a face-table entry (bits 16..19).
pub const TINT_NONE: u32 = 0;
pub const TINT_GRASS: u32 = 1;
pub const TINT_FOLIAGE: u32 = 2;
pub const TINT_WATER: u32 = 3;
/// Spruce leaves (fixed colour 0x619961).
pub const TINT_SPRUCE: u32 = 4;
/// Birch leaves (fixed colour 0x80A755).
pub const TINT_BIRCH: u32 = 5;
/// A grass block's side with fancy graphics (lod-colours): the face's tile is `grass_side`, the high 16 bits of the tile's word 1 name the tile of the
/// `grass_side_overlay` sprite, which the shader draws over it tinted by the column's grass colour, as the real renderer's second quad does.
pub const TINT_GRASS_SIDE: u32 = 6;

/// The shader's tables (`render_vk::lod::Tables` has the same fields).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LodTables {
    pub faces: Vec<u32>,
    /// Per tile `[layer, edge in texels (0: only the mean), mean RGBA8, flags]`; flags bit 0 holes (cut-out), bit 1 animated, bit 2 leaves (LK-3).
    pub tiles: Vec<[u32; 4]>,
    pub tints: Vec<u32>,
    /// LK-2: per tile (= layer) the mip chain of its texture, level 0 first, RGBA8 at `edge >> level` squared; empty for tile 0 and for a mean-only tile.
    pub images: Vec<Vec<Vec<u8>>>,
    /// The edge of every layer (a power of two, at most [`MAX_LAYER_EDGE`]).
    pub tile_edge: u32,
    /// The animated tiles: (layer, index of the sprite in the atlas). `LodDraw` rebuilds the layer when the sprite's frame changes.
    pub animated: Vec<(u32, usize)>,
}

/// The largest layer edge (bigger sprites of a resource pack are scaled down to it).
pub const MAX_LAYER_EDGE: usize = 64;
/// Alpha under which a texel counts as a hole (the terrain's `ALPHA_PASS_MIN`: vanilla's alpha test `a > 0.1`).
const HOLE_BELOW: u32 = crate::atlas_mip::ALPHA_PASS_MIN;

/// Tile flags (word 3 of a tile entry).
pub const FLAG_HOLES: u32 = 1;
pub const FLAG_ANIMATED: u32 = 2;
/// LK-3: a sprite of a leaves block (the foliage path of the shader: hashed alpha by the layers behind a face, the leaves behind a hole).
pub const FLAG_LEAVES: u32 = 4;
/// PT22-WATER: a sprite of water or ice: the shader tiles it once per block at every level (never stretched over a voxel, never the flat mean).
pub const FLAG_WORLD_TILE: u32 = 8;
/// PT22-WATER: the bits of a tile's flags that name its still copy (the layer + 1; 0 = none): the frozen first frame the shader samples for the levels from 3 up, so far water
/// does not move (user 2026-11-26). Only an animated world tile has one.
pub const STILL_SHIFT: u32 = 8;

/// LOD-PT0718-B (L-e): the blocks of the LOD that are a thin post in the real world (fences, walls) are drawn as a cube, so a well's corner posts were fat planks blocks (dark under
/// the roof: the "soul sand" corners of the user's shot). Their tiles carry a mask instead: a post of `lo..hi` sixteenths in the middle of every face (a strip on the sides, a square on
/// the top and bottom), the rest a hole; the cut-out path of the shader does the rest. LOD-RAILS: the meta nibble of a fence / wall state is its connections (`mc-lod` mesh.rs
/// `rail_bits`: 1 west, 2 east, 4 north, 8 south), and the tile of a state adds the rails toward them (`thin_frame`).
fn thin_post(id: i32) -> Option<(usize, usize)> {
    match mc_core::block::by_id(id)?.render_type {
        // fences (also the nether brick fence and the backports' wooden ones): a post 4 / 16 wide
        11 => Some((6, 10)),
        // walls: a post 8 / 16 wide
        32 => Some((4, 12)),
        _ => None,
    }
}

/// `frame` (a square ARGB sprite frame) with everything outside the post `lo..hi` (sixteenths) cleared: the column on every side face (`square` false), the middle square on a top or bottom.
fn post_frame(frame: &[u32], lo: usize, hi: usize, square: bool) -> Vec<u32> {
    let Some(e) = frame_edge(frame) else { return frame.to_vec() };
    let (a, b) = (lo * e / 16, (hi * e / 16).max(lo * e / 16 + 1));
    frame
        .iter()
        .enumerate()
        .map(|(i, &p)| {
            let (x, y) = (i % e, i / e);
            let keep = (a..b).contains(&x) && (!square || (a..b).contains(&y));
            if keep { p } else { 0 }
        })
        .collect()
}

/// LOD-RAILS: the bits of the connection nibble that a face's tile shows: the top and bottom all four, a side face the two along its own horizontal axis (west / east for the north and
/// south faces, north / south for the west and east ones, as its left and right); a rail toward the viewer lies inside the post's own width and one away from him behind it.
fn rail_code(face: i32, meta: i32) -> u32 {
    (match face {
        0 | 1 => meta & 15,
        2 | 3 => meta & 3,
        _ => (meta >> 2) & 3,
    }) as u32
}

/// `frame` as a thin post with the rails of `code` ([`rail_code`]): the post `lo..hi` plus, toward each connected side, a fence's two rails (2 / 16 wide, rows 1..4 and 7..10 of a
/// side face) or a wall's section (6 / 16 wide, 13 / 16 high), out to the face's edge. A top or bottom (`square`) shows the rails as strips between the post and the edge.
/// With no rails it is [`post_frame`].
fn thin_frame(frame: &[u32], lo: usize, hi: usize, square: bool, code: u32) -> Vec<u32> {
    if code == 0 {
        return post_frame(frame, lo, hi, square);
    }
    let Some(e) = frame_edge(frame) else { return frame.to_vec() };
    let wall = lo == 4;
    let range = |a: usize, b: usize| (a * e / 16, (b * e / 16).max(a * e / 16 + 1));
    let post = range(lo, hi);
    let strip = if wall { range(5, 11) } else { range(7, 9) };
    // (the extent along a rail's axis: out to the edge on a connected side, the post's edge on the other)
    let span = |near: bool, far: bool| (if near { 0 } else { post.0 }, if far { e } else { post.1 });
    let inr = |v: usize, (a, b): (usize, usize)| (a..b).contains(&v);
    let (west, east, north, south) = (code & 1 != 0, code & 2 != 0, code & 4 != 0, code & 8 != 0);
    let rows = |y: usize| if wall { y >= 3 * e / 16 } else { inr(y, range(1, 4)) || inr(y, range(7, 10)) };
    frame
        .iter()
        .enumerate()
        .map(|(i, &p)| {
            let (x, y) = (i % e, i / e);
            let keep = if square {
                (inr(x, post) && inr(y, post)) || ((west || east) && inr(x, span(west, east)) && inr(y, strip)) || ((north || south) && inr(y, span(north, south)) && inr(x, strip))
            } else {
                inr(x, post) || ((west || east) && inr(x, span(west, east)) && rows(y))
            };
            if keep { p } else { 0 }
        })
        .collect()
}

/// The edge of a sprite frame (None when it is not square).
fn frame_edge(frame: &[u32]) -> Option<usize> {
    let e = (frame.len() as f64).sqrt().round() as usize;
    (e > 0 && e * e == frame.len()).then_some(e)
}

/// One texel of the scaled frame: r, g, b, a (0..255).
type Texel = [u32; 4];

/// The frame scaled to `edge` (up: nearest, so point sampling stays exact; down by a whole factor: the alpha-weighted box average; else nearest).
fn scale_frame(frame: &[u32], src: usize, edge: usize) -> Vec<Texel> {
    let nearest = |x: usize, y: usize| {
        let p = frame[(y * src / edge) * src + x * src / edge];
        [p >> 16 & 255, p >> 8 & 255, p & 255, p >> 24]
    };
    let mut px = vec![[0u32; 4]; edge * edge];
    for y in 0..edge {
        for x in 0..edge {
            px[y * edge + x] = if src > edge && src.is_multiple_of(edge) {
                let k = src / edge;
                let mut acc = [0u32; 4];
                for dy in 0..k {
                    for dx in 0..k {
                        let p = frame[(y * k + dy) * src + x * k + dx];
                        let a = p >> 24;
                        acc[0] += (p >> 16 & 255) * a;
                        acc[1] += (p >> 8 & 255) * a;
                        acc[2] += (p & 255) * a;
                        acc[3] += a;
                    }
                }
                match acc[0].checked_div(acc[3]) {
                    None => [0; 4],
                    Some(r) => [r, acc[1] / acc[3], acc[2] / acc[3], acc[3] / (k * k) as u32],
                }
            } else {
                nearest(x, y)
            };
        }
    }
    px
}

/// The mip chain of a sprite frame at layer edge `edge` (a power of two): level 0 is the frame scaled to `edge`, the colour of a hole texel is the mean of the
/// rest (no dark fringes in the mips), the alpha is the **coverage** (255 where the texel passes vanilla's alpha test, so the mean alpha of any footprint is its
/// true coverage and the cut-out test of a coarse level thins leaves like the real ones); a tile of partly transparent texels (water, ice: none under the pass
/// limit) keeps its alpha. Each level is the alpha-weighted box average of the four texels above it.
pub fn mip_chain(frame: &[u32], edge: usize) -> Vec<Vec<u8>> {
    let Some(src) = frame_edge(frame) else { return Vec::new() };
    let edge = edge.max(1);
    let mut px = scale_frame(frame, src, edge);
    let translucent = px.iter().all(|p| p[3] >= HOLE_BELOW) && px.iter().any(|p| p[3] < 255);
    if !translucent {
        for p in px.iter_mut() {
            p[3] = if p[3] >= HOLE_BELOW { 255 } else { 0 };
        }
    }
    let (mut sum, mut n) = ([0u64; 3], 0u64);
    for p in px.iter().filter(|p| p[3] > 0) {
        for (c, s) in sum.iter_mut().enumerate() {
            *s += p[c] as u64;
        }
        n += 1;
    }
    if let Some(m0) = sum[0].checked_div(n) {
        let mean = [m0 as u32, (sum[1] / n) as u32, (sum[2] / n) as u32];
        for p in px.iter_mut().filter(|p| p[3] == 0) {
            p[..3].copy_from_slice(&mean);
        }
    }
    let bytes = |px: &[Texel]| px.iter().flat_map(|p| p.map(|c| c as u8)).collect::<Vec<u8>>();
    let mut chain = vec![bytes(&px)];
    let mut e = edge;
    while e > 1 {
        let h = e / 2;
        let mut next = vec![[0u32; 4]; h * h];
        for y in 0..h {
            for x in 0..h {
                let q = [px[2 * y * e + 2 * x], px[2 * y * e + 2 * x + 1], px[(2 * y + 1) * e + 2 * x], px[(2 * y + 1) * e + 2 * x + 1]];
                let w: u32 = q.iter().map(|p| p[3]).sum();
                let mut o = [0u32; 4];
                for (c, v) in o.iter_mut().enumerate().take(3) {
                    // (no covered texel: the plain mean of the four)
                    let weighted = q.iter().map(|p| p[c] * p[3]).sum::<u32>() + w / 2;
                    *v = weighted.checked_div(w).unwrap_or_else(|| q.iter().map(|p| p[c]).sum::<u32>() / 4);
                }
                o[3] = (w + 2) / 4;
                next[y * h + x] = o;
            }
        }
        px = next;
        e = h;
        chain.push(bytes(&px));
    }
    chain
}

/// The tint kind of a block face (0: none). Faces: 0 bottom, 1 top, 2..5 sides.
pub fn tint_kind(id: u16, meta: u8, face: u8) -> u32 {
    match id {
        // grass: only the top takes the biome colour (the side's overlay is not drawn from far away)
        2 if face == 1 => TINT_GRASS,
        // leaves
        18 => match meta & 3 {
            1 => TINT_SPRUCE,
            2 => TINT_BIRCH,
            _ => TINT_FOLIAGE,
        },
        // water, still and flowing
        8 | 9 => TINT_WATER,
        // LK-6: tall grass and ferns (not the dead bush, meta 0) take the biome's grass colour, as `color_tint` has it (the plant cards)
        31 if meta != 0 => TINT_GRASS,
        _ => TINT_NONE,
    }
}

/// Whether the mesher must keep the biome of this face. LK-4: never. The grass, foliage and water tints come from the clipmap (`lod_tint.rs`, per world
/// column, blended like the real chunks), so the biome is out of the merge key and a section across a biome edge makes the quads of one biome. The fixed
/// kinds (spruce, birch) never depended on it.
pub fn tinted(_state: u16, _face: u8) -> bool {
    false
}

/// Whether a face's tint kind reads the clipmap (the shader's `kind` 1..3).
#[cfg(test)]
pub fn clip_tinted(state: u16, face: u8) -> bool {
    matches!(tint_kind(state >> 4, (state & 15) as u8, face), TINT_GRASS | TINT_FOLIAGE | TINT_WATER)
}

/// Slice 5: the share of a biome's grass ground the tall grass covers, 0..=255, from the vanilla decorator's tall grass attempts per chunk (`DECORATORS.grass_attempts`; each
/// attempt scatters up to 128 plants over about 15 x 15 blocks): 10 attempts (plains) cover about 30 %, a forest's 2 about 6 %, capped at 45 % (jungle). A biome that is not a
/// vanilla one (a custom band) gets the plains' share.
pub fn plant_cover(biome: i32) -> u32 {
    let attempts = mc_core::decorator_table::DECORATORS.iter().find(|d| d.biome == biome).map_or(10, |d| d.grass_attempts.max(0));
    ((attempts as f32 * 0.03).min(0.45) * 255.0).round() as u32
}

/// The temperature at or under which the population lays snow (`BiomeGenBase.getFloatTemperature <= 0.15`): the far canopies' snow.
const SNOW_TEMPERATURE: f32 = 0.15;
/// Slot 7's value of a cold biome (the shader's `SNOW_BIOME`).
pub const SNOW_BIOME: u32 = 0x53_4E4F;

/// The tint colour of a kind in a biome (`0x00RRGGBB`).
fn tint_color(colors: &Colormaps, biome: i32, kind: u32) -> u32 {
    // LOD data audit M5: a custom surface biome (an id past the vanilla 22) tints with the colours its definition carries, as the real chunks' renderer does
    if biome > 22 {
        if let Some(band) = u8::try_from(biome).ok().and_then(mc_core::client_bands::get) {
            match kind {
                TINT_GRASS => return band.grass & 0xFF_FFFF,
                TINT_FOLIAGE => return band.foliage & 0xFF_FFFF,
                TINT_WATER => return band.water & 0xFF_FFFF,
                _ => {}
            }
        }
    }
    let b = mc_core::biome::Biome::by_id(biome).or_else(|| mc_core::biome::Biome::by_id(1));
    match (kind, b) {
        (TINT_GRASS, Some(b)) => colors.grass_color(b) as u32 & 0xFF_FFFF,
        (TINT_FOLIAGE, Some(b)) => colors.foliage_color(b) as u32 & 0xFF_FFFF,
        // (1.6.4's water texture is already blue: the multiplier is white except in the swamp)
        (TINT_WATER, _) if biome == 6 => 0xE0FFAE,
        (TINT_SPRUCE, _) => 0x619961,
        (TINT_BIRCH, _) => 0x80A755,
        _ => 0xFF_FFFF,
    }
}

/// The average colour of a sprite's first frame over its pixels that are at least half opaque, `r | g << 8 | b << 16 | alpha << 24`, and whether it has
/// holes. The alpha is the sprite's mean alpha over **all** its pixels (LK-1: water's is 0.70 and stays 0.70 when the shader goes from the texel to the
/// average; it used to be 255 for every tile, which made far water more opaque and darker than the near one). A tile of opaque pixels is 255.
fn average(argb: &[u32]) -> (u32, bool) {
    let (mut r, mut g, mut b, mut n, mut holes, mut alpha) = (0u64, 0u64, 0u64, 0u64, false, 0u64);
    for &p in argb {
        let a = p >> 24;
        alpha += a as u64;
        if a < 128 {
            holes = true;
            continue;
        }
        r += ((p >> 16) & 255) as u64;
        g += ((p >> 8) & 255) as u64;
        b += (p & 255) as u64;
        n += 1;
    }
    if n == 0 {
        return (0, true);
    }
    ((r / n) as u32 | ((g / n) as u32) << 8 | ((b / n) as u32) << 16 | ((alpha / argb.len() as u64) as u32) << 24, holes)
}

/// LK-2: the animation of the animated tiles of a set of tables. It is made from, and advanced on, ONE atlas (the one the tables were built from, kept
/// here): the game swaps its own atlas on a resource reload while the new tables are still being built, and an animator advanced on another atlas
/// indexes sprites that are not there (out of range, or a sprite without an animation).
pub struct TableAnim {
    atlas: std::sync::Arc<Atlas>,
    animator: crate::atlas::AtlasAnimator,
    tiles: Vec<(u32, usize)>,
    edge: usize,
}

impl TableAnim {
    /// `None` when the tables have no animated tile.
    pub fn new(atlas: std::sync::Arc<Atlas>, tables: &LodTables) -> Option<TableAnim> {
        if tables.animated.is_empty() {
            return None;
        }
        let animator = crate::atlas::AtlasAnimator::new(&atlas);
        Some(TableAnim { atlas, animator, tiles: tables.animated.clone(), edge: tables.tile_edge as usize })
    }

    /// One tick: the layers whose sprite shows another frame now, with the new mip chain of each.
    pub fn advance(&mut self) -> Vec<(u32, Vec<Vec<u8>>)> {
        let mut out = Vec::new();
        for (si, frame) in self.animator.advance(&self.atlas) {
            let Some(f) = self.atlas.sprites.get(si).and_then(|s| s.frames.get(frame)) else { continue };
            for &(layer, _) in self.tiles.iter().filter(|(_, s)| *s == si) {
                out.push((layer, mip_chain(f, self.edge)));
            }
        }
        out
    }
}

/// The tables for an atlas and the colour maps. The most tiles are `render_vk::lod::MAX_TILES`; more sprites than that fall back to tile 0.
/// `fancy` is the game's graphics setting: with fast graphics the real leaves are the opaque sprites (no holes, and the LOD's are the same).
pub fn build(atlas: &Atlas, colors: &Colormaps, max_tiles: usize, fancy: bool) -> LodTables {
    let mut faces = vec![0u32; 65536 * 6];
    // tile 0: nothing (an unknown face draws nothing)
    let mut tiles: Vec<[u32; 4]> = vec![[0, 0, 0, 0]];
    // (sprite position and the post mask of the face: 0 = none, else `1 + square | lo << 4 | hi << 12`)
    let mut slot_of: HashMap<(i32, i32, u32), u32> = HashMap::new();
    // (the thin posts' own frames, by tile)
    let mut tile_frame: HashMap<usize, Vec<u32>> = HashMap::new();
    // (atlas position -> index of the sprite, for the animated tiles and the images)
    let sprite_at: HashMap<(i32, i32), usize> = atlas.sprites.iter().enumerate().map(|(i, s)| ((s.x, s.y), i)).collect();
    let mut tile_sprite: Vec<Option<usize>> = vec![None];
    for id in 1..4096i32 {
        // (FALLBACKS F4: an unknown block draws in the mesh only; the LOD keeps drawing nothing for it, its tiles stay where they were)
        if mc_core::fallback::is_placeholder_block(id) {
            continue;
        }
        let Some(br) = crate::backport_blocks::render(id) else { continue };
        for meta in 0..16i32 {
            for face in 0..6i32 {
                // (a thin post's meta nibble is its connections, not a type: the sprite is the plain one, a wall's mossy type is not told apart)
                let thin = thin_post(id);
                let idx = br.sprite_index(face, if thin.is_some() { 0 } else { meta });
                if idx == 0 {
                    continue;
                }
                let spr = match (id, fancy) {
                    // (LeavesBlock.getSprite: the opaque set when culling is off, as `BlockRenderer::sprite` does)
                    (18, false) => atlas.try_sprite(["leaves_oak_opaque", "leaves_spruce_opaque", "leaves_birch_opaque", "leaves_jungle_opaque"][(meta & 3) as usize]).unwrap_or_else(|| atlas.table_sprite(idx)),
                    _ => atlas.table_sprite(idx),
                };
                let post = thin;
                let code = rail_code(face, meta);
                let mask = post.map_or(0, |(lo, hi)| (1 + u32::from(face < 2)) | ((lo as u32) << 4) | ((hi as u32) << 12) | code << 20);
                let slot = *slot_of.entry((spr.x, spr.y, mask)).or_insert_with(|| {
                    if tiles.len() >= max_tiles {
                        return 0;
                    }
                    let own = post.and_then(|(lo, hi)| spr.frames.first().map(|f| thin_frame(f, lo, hi, face < 2, code)));
                    if let Some(f) = &own {
                        tile_frame.insert(tiles.len(), f.clone());
                    }
                    let (avg, holes) = own.as_ref().or(spr.frames.first()).map_or((0xFF80_8080, false), |f| average(f));
                    let animated = spr.frames.len() > 1 && spr.anim.is_some();
                    let edge = spr.frames.first().and_then(|f| frame_edge(f)).unwrap_or(0) as u32;
                    // [layer (the tile's own index), edge, mean, flags]
                    tiles.push([tiles.len() as u32, edge, avg, (u32::from(holes) * FLAG_HOLES) | (u32::from(animated) * FLAG_ANIMATED)]);
                    tile_sprite.push(sprite_at.get(&(spr.x, spr.y)).copied());
                    (tiles.len() - 1) as u32
                });
                if slot == 0 {
                    continue;
                }
                if id == 18 {
                    tiles[slot as usize][3] |= FLAG_LEAVES;
                }
                // (water, flowing water and ice)
                if matches!(id, 8 | 9 | 79) {
                    tiles[slot as usize][3] |= FLAG_WORLD_TILE;
                }
                let kind = tint_kind(id as u16, meta as u8, face as u8);
                faces[((id as usize) << 4 | meta as usize) * 6 + face as usize] = slot | kind << 16;
            }
        }
    }
    // lod-colours: the overlay tile of a grass block's sides (fancy graphics only: with fast graphics the real renderer draws no overlay either)
    if fancy {
        if let Some(ov) = atlas.try_sprite("grass_side_overlay").filter(|_| tiles.len() < max_tiles) {
            let (avg, holes) = ov.frames.first().map_or((0xFF80_8080, false), |f| average(f));
            let edge = ov.frames.first().and_then(|f| frame_edge(f)).unwrap_or(0) as u32;
            let ov_tile = tiles.len() as u32;
            tiles.push([ov_tile, edge, avg, u32::from(holes) * FLAG_HOLES]);
            tile_sprite.push(sprite_at.get(&(ov.x, ov.y)).copied());
            let mut linked = false;
            for meta in 0..16usize {
                for face in 2..6usize {
                    let i = (2usize << 4 | meta) * 6 + face;
                    let base = faces[i] & 65535;
                    if base == 0 || faces[i] >> 16 != TINT_NONE {
                        continue;
                    }
                    if tiles[base as usize][3] & FLAG_LEAVES == 0 && tiles[base as usize][1] >> 16 == 0 {
                        tiles[base as usize][1] |= ov_tile << 16;
                    }
                    if tiles[base as usize][1] >> 16 == ov_tile {
                        faces[i] |= TINT_GRASS_SIDE << 16;
                        linked = true;
                    }
                }
            }
            if !linked {
                tiles.pop();
                tile_sprite.pop();
            }
        }
    }
    // PT22-WATER: the still copy of every animated water tile (its first frame, never rewritten)
    for i in 1..tiles.len() {
        if tiles[i][3] & (FLAG_WORLD_TILE | FLAG_ANIMATED) != FLAG_WORLD_TILE | FLAG_ANIMATED || tiles.len() >= max_tiles {
            continue;
        }
        let Some(first) = tile_sprite[i].and_then(|si| atlas.sprites[si].frames.first()) else { continue };
        let n = tiles.len();
        tile_frame.insert(n, first.clone());
        tiles.push([n as u32, tiles[i][1], tiles[i][2], tiles[i][3] & !FLAG_ANIMATED & 0xFF]);
        tile_sprite.push(None);
        tiles[i][3] |= (n as u32 + 1) << STILL_SHIFT;
    }
    let mut tints = vec![0xFF_FFFFu32; 256 * 8];
    for biome in 0..256i32 {
        for kind in 1..6u32 {
            tints[biome as usize * 8 + kind as usize] = tint_color(colors, biome, kind);
        }
        tints[biome as usize * 8 + crate::lod_tint::COVER_SLOT] = plant_cover(biome);
        // slot 7: the cold biomes' marker, the shader's snow on the tops of far leaf voxels (the near chunks' snow layers on the leaves, which the mips drop)
        if mc_core::biome::Biome::by_id(biome).is_some_and(|b| b.temperature <= SNOW_TEMPERATURE) {
            tints[biome as usize * 8 + crate::lod_tint::SNOW_SLOT] = SNOW_BIOME;
        }
    }
    // the layers: the largest sprite edge among the tiles (a power of two, at most MAX_LAYER_EDGE), every tile's chain at that edge
    let widest = tiles.iter().skip(1).map(|t| t[1] as usize).max().unwrap_or(16).max(1);
    let tile_edge = widest.next_power_of_two().min(MAX_LAYER_EDGE);
    let mut images: Vec<Vec<Vec<u8>>> = vec![Vec::new()];
    let mut animated = Vec::new();
    for i in 1..tiles.len() {
        let chain = tile_frame.get(&i).or_else(|| tile_sprite[i].and_then(|si| atlas.sprites[si].frames.first())).map_or_else(Vec::new, |f| mip_chain(f, tile_edge));
        if chain.is_empty() {
            tiles[i][1] = 0;
        }
        if tiles[i][3] & FLAG_ANIMATED != 0 {
            if let Some(si) = tile_sprite[i] {
                animated.push((i as u32, si));
            }
        }
        images.push(chain);
    }
    LodTables { faces, tiles, tints, images, tile_edge: tile_edge as u32, animated }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::atlas::{Atlas, Sprite};

    fn colors() -> Colormaps {
        Colormaps { grass: vec![0xFF30_8040; 256 * 256], foliage: vec![0xFF20_6030; 256 * 256] }
    }

    #[test]
    fn a_two_biome_grass_section_makes_fewer_quads_than_before_lk4() {
        use mc_lod::mesh::{mesh_section, Neighbors};
        use mc_lod::section::{Section, Source};
        use mc_lod::{voxel, SectionKey};
        let mut v = vec![0u32; mc_lod::SECTION_VOLUME];
        for z in 0..32 {
            for x in 0..32 {
                // (a checker of four biomes, 8 columns each way: the worst case for a merge keyed by biome)
                v[voxel::index(x, 0, z)] = voxel::pack(2 << 4, ((x / 8 + z / 8) % 4) as u8, 0xF0);
            }
        }
        let table = mc_core::lod_vox::class_table();
        let s = Section::from_voxels(SectionKey::new(0, 0, 0, 0, 0), Source::Real, 1, v, table);
        let now = mesh_section(&s, &Neighbors::default(), table, &|st, f| tinted(st, f));
        let before = mesh_section(&s, &Neighbors::default(), table, &|st, f| clip_tinted(st, f));
        assert!(now.quads() < before.quads(), "{} quads now, {} with the biome in the key", now.quads(), before.quads());
        assert_eq!(now.solid.iter().filter(|q| (q[0] >> 25) & 7 == 1).count(), 1, "one top quad for the whole section");
        assert!(now.surface.is_some_and(|s| s.biome[0] == 0 && s.biome[8] == 1 && s.biome[8 * 32 + 8] == 2));
    }

    #[test]
    fn grass_tops_leaves_and_water_are_tinted_and_the_rest_is_not() {
        assert_eq!(tint_kind(2, 0, 1), TINT_GRASS);
        assert_eq!(tint_kind(2, 0, 2), TINT_NONE, "the side's overlay is dropped");
        assert_eq!(tint_kind(18, 0, 1), TINT_FOLIAGE);
        assert_eq!(tint_kind(18, 1, 3), TINT_SPRUCE);
        assert_eq!(tint_kind(18, 2 | 4, 3), TINT_BIRCH, "the decay bit does not matter");
        assert_eq!(tint_kind(9, 0, 1), TINT_WATER);
        assert_eq!(tint_kind(1, 0, 1), TINT_NONE);
        // LK-6: tall grass and ferns take the grass colour on every face (the cards), the dead bush does not
        assert_eq!((tint_kind(31, 1, 2), tint_kind(31, 2, 3), tint_kind(31, 0, 2)), (TINT_GRASS, TINT_GRASS, TINT_NONE));
        assert!(clip_tinted(2 << 4, 1) && clip_tinted(18 << 4, 0) && clip_tinted(8 << 4, 4));
        assert!(!clip_tinted(2 << 4, 4), "the side of grass is not tinted");
        assert!(!clip_tinted(18 << 4 | 1, 0), "spruce leaves have a fixed colour");
        assert!(!tinted(2 << 4, 1) && !tinted(18 << 4, 0) && !tinted(8 << 4, 4), "LK-4: the biome is out of the merge key");
    }

    #[test]
    fn the_plant_cover_follows_the_decorators_tall_grass_attempts() {
        // slice 5: plains (biome 1: 10 attempts) about 30 %, forest (4: 2) about 6 %, desert (2: 1), jungle capped at 45 %
        let pct = |b: i32| plant_cover(b) as f32 / 255.0;
        assert!((pct(1) - 0.30).abs() < 0.01, "{}", pct(1));
        assert!((pct(4) - 0.06).abs() < 0.01);
        assert!(pct(2) < 0.05);
        for b in 0..23 {
            assert!(pct(b) <= 0.451, "biome {b}");
        }
        // a custom biome (an id past the vanilla ones) gets plains' share, never panics
        assert_eq!(plant_cover(200), plant_cover(1));
        assert_eq!(plant_cover(-5), plant_cover(1));
        // the table row: slot 6 holds it for every biome
        let mut sprites = vec![Sprite::test_sprite("stone", 32, 16, 16)];
        sprites.push(Sprite::test_sprite("missingno", 0, 0, 16));
        let t = build(&Atlas::test_atlas(64, 64, sprites), &colors(), 8, true);
        assert_eq!(t.tints[8 + crate::lod_tint::COVER_SLOT], plant_cover(1));
        assert_eq!(t.tints[7], 0xFF_FFFF, "the ocean's slot 7 is untouched");
        assert_eq!(t.tints[5 * 8 + 7], SNOW_BIOME, "the taiga is marked cold");
        assert_eq!(t.tints[4 * 8 + 7], 0xFF_FFFF, "the forest is not");
    }

    #[test]
    fn an_average_skips_the_holes() {
        let (c, holes) = average(&[0xFF10_2030, 0xFF30_4050, 0x0000_0000, 0x00FF_FFFF]);
        assert!(holes);
        assert_eq!(c & 255, 0x20, "red");
        assert_eq!((c >> 8) & 255, 0x30, "green");
        assert_eq!((c >> 16) & 255, 0x40, "blue");
        assert_eq!(c >> 24, 127, "the alpha is the mean over all pixels, holes included");
        // water: 0.70 alpha everywhere stays 0.70, and it is not a hole
        let (c, holes) = average(&[0xB210_2030; 16]);
        assert!(!holes);
        assert_eq!(c >> 24, 0xB2);
        let (c, holes) = average(&[0xFF00_0000; 4]);
        assert!(!holes);
        assert_eq!(c, 0xFF00_0000);
        assert_eq!(average(&[0; 3]), (0, true));
    }

    #[test]
    fn water_looks_the_same_whatever_its_meta_so_the_fill_height_can_live_there() {
        // LK-1: the mip stores a coarse water voxel's fill height (1..=16 sixteenths) in the meta nibble of its state
        for id in [8, 9] {
            let br = crate::backport_blocks::render(id).expect("water has a render row");
            for face in 0..6 {
                let s0 = br.sprite_index(face, 0);
                assert_ne!(s0, 0);
                for meta in 1..16 {
                    assert_eq!(br.sprite_index(face, meta), s0, "water {id} face {face} meta {meta}");
                }
            }
        }
    }

    #[test]
    fn the_tints_follow_the_colour_maps_and_the_swamp() {
        let c = colors();
        assert_eq!(tint_color(&c, 1, TINT_GRASS), 0x30_8040);
        assert_eq!(tint_color(&c, 4, TINT_FOLIAGE), 0x20_6030);
        assert_eq!(tint_color(&c, 6, TINT_WATER), 0xE0FFAE);
        assert_eq!(tint_color(&c, 1, TINT_WATER), 0xFF_FFFF);
        assert_eq!(tint_color(&c, 1, TINT_SPRUCE), 0x619961);
        assert_eq!(tint_color(&c, 200, TINT_GRASS), 0x30_8040, "an unknown biome reads as plains");
        // M5: a custom biome's own colours
        let _g = mc_core::client_bands::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let band = mc_core::client_bands::ClientBand { biome: mc_core::biome::Biome::by_id(1).unwrap(), grass: 0x11_2233, foliage: 0x44_5566, water: 0x77_8899, sky: 0, fog: 0 };
        mc_core::client_bands::set(vec![(200, band)]);
        assert_eq!(tint_color(&c, 200, TINT_GRASS), 0x11_2233);
        assert_eq!(tint_color(&c, 200, TINT_FOLIAGE), 0x44_5566);
        assert_eq!(tint_color(&c, 200, TINT_WATER), 0x77_8899);
        assert_eq!(tint_color(&c, 200, TINT_SPRUCE), 0x619961);
        mc_core::client_bands::clear();
        assert_eq!(tint_color(&c, 200, TINT_GRASS), 0x30_8040, "cleared: plains again");
    }

    #[test]
    fn stone_gets_a_tile_whose_place_and_average_come_from_its_sprite() {
        // an atlas with just the sprites the table names: every face of stone (id 1) is "stone"
        let mut sprites = vec![Sprite::test_sprite("stone", 32, 16, 16)];
        sprites.push(Sprite::test_sprite("missingno", 0, 0, 16));
        let atlas = Atlas::test_atlas(64, 64, sprites);
        let t = build(&atlas, &colors(), 4096, true);
        let e = t.faces[(1 << 4) * 6 + 1];
        let tile = t.tiles[(e & 0xFFFF) as usize];
        assert_eq!(e >> 16, TINT_NONE);
        assert_eq!(tile[0], e & 0xFFFF, "the layer is the tile's own index");
        assert_eq!(t.images.len(), t.tiles.len());
        assert_eq!(t.images[(e & 0xFFFF) as usize].len(), 5, "16 -> 1: five levels");
        assert_eq!(tile[1], 16, "edge");
        // all six faces of stone share the tile
        let tiles: std::collections::HashSet<u32> = (0..6).map(|f| t.faces[(1 << 4) * 6 + f] & 0xFFFF).collect();
        assert_eq!(tiles.len(), 1);
        // air has no entry
        assert_eq!(t.faces[0], 0);
        // grass's top is tinted
        assert_eq!(t.faces[(2 << 4) * 6 + 1] >> 16, TINT_GRASS);
        assert_eq!(t.tints.len(), 2048);
    }

    #[test]
    fn fancy_grass_sides_carry_the_overlay_tile_and_fast_ones_do_not() {
        let mut overlay = Sprite::test_sprite("grass_side_overlay", 48, 0, 16);
        overlay.frames[0] = vec![0x80A0_A0A0; 256];
        let sprites = vec![Sprite::test_sprite("grass_side", 0, 0, 16), Sprite::test_sprite("grass_top", 16, 0, 16), Sprite::test_sprite("dirt", 32, 0, 16), overlay, Sprite::test_sprite("missingno", 0, 16, 16)];
        let atlas = Atlas::test_atlas(64, 64, sprites);
        let fancy = build(&atlas, &colors(), 4096, true);
        for face in 2..6usize {
            let e = fancy.faces[(2 << 4) * 6 + face];
            assert_eq!(e >> 16, TINT_GRASS_SIDE, "face {face}");
            let ov = fancy.tiles[(e & 0xFFFF) as usize][1] >> 16;
            assert!(ov > 0 && (ov as usize) < fancy.tiles.len() && ov != e & 0xFFFF, "the overlay is its own tile");
            assert_eq!(fancy.tiles[ov as usize][0], ov, "the layer is the tile's own index");
            assert_eq!(fancy.images.len(), fancy.tiles.len());
            assert!(!fancy.images[ov as usize].is_empty());
        }
        assert_eq!(fancy.faces[(2 << 4) * 6 + 1] >> 16, TINT_GRASS, "the top keeps the grass tint");
        assert_eq!(fancy.faces[(2 << 4) * 6] >> 16, TINT_NONE, "the dirt bottom has none");
        let fast = build(&atlas, &colors(), 4096, false);
        assert_eq!(fast.faces[(2 << 4) * 6 + 2] >> 16, TINT_NONE, "fast graphics: no overlay, as the real renderer");
        // a full tile table: no overlay, no crash
        let full = build(&atlas, &colors(), 3, true);
        assert!(full.faces.iter().all(|&e| e >> 16 != TINT_GRASS_SIDE));
    }

    #[test]
    fn leaves_get_the_foliage_flag_and_fast_graphics_the_opaque_sprites() {
        // the fancy sprite has holes (all texels clear), the opaque one none
        let mut opaque = Sprite::test_sprite("leaves_oak_opaque", 16, 0, 16);
        opaque.frames[0] = vec![0xFF3C_8C28; 256];
        let sprites = vec![Sprite::test_sprite("leaves_oak", 0, 0, 16), opaque, Sprite::test_sprite("stone", 32, 0, 16), Sprite::test_sprite("missingno", 48, 0, 16)];
        let atlas = Atlas::test_atlas(64, 64, sprites);
        let leaf_tile = |t: &LodTables| t.tiles[(t.faces[(18 << 4) * 6 + 1] & 0xFFFF) as usize];
        let fancy = build(&atlas, &colors(), 4096, true);
        assert_eq!(leaf_tile(&fancy)[3], FLAG_HOLES | FLAG_LEAVES, "fancy leaves: holes, and the foliage flag");
        let fast = build(&atlas, &colors(), 4096, false);
        assert_eq!(leaf_tile(&fast)[3], FLAG_LEAVES, "fast leaves are the opaque sprite: no holes");
        // other blocks do not carry the flag
        let stone = fast.tiles[(fast.faces[(1 << 4) * 6 + 1] & 0xFFFF) as usize];
        assert_eq!(stone[3] & FLAG_LEAVES, 0);
        // every leaf state has its tile (the fill code lives in the meta bits 2..3 of the coarse levels)
        for meta in 0..16usize {
            assert_ne!(fancy.faces[((18 << 4) | meta) * 6 + 1] & 0xFFFF, 0, "leaf meta {meta}");
        }
    }

    #[test]
    fn a_fence_is_a_post_with_a_mask_on_every_face_and_the_rest_of_the_blocks_keep_their_sprite() {
        // the post of a 16 x 16 frame: columns 6..10 of every side face, the middle 4 x 4 of the top; the rest cleared
        let frame = vec![0xFF80_4020u32; 256];
        let side = post_frame(&frame, 6, 10, false);
        assert_eq!(side.iter().filter(|&&p| p != 0).count(), 4 * 16);
        assert!((0..16).all(|y| side[y * 16 + 6] != 0 && side[y * 16 + 9] != 0 && side[y * 16 + 5] == 0 && side[y * 16 + 10] == 0));
        let top = post_frame(&frame, 6, 10, true);
        assert_eq!(top.iter().filter(|&&p| p != 0).count(), 16);
        assert_ne!(top[8 * 16 + 8], 0);
        assert_eq!(top[8 * 16 + 4], 0);
        // a 32 x 32 sprite of a resource pack: the same sixteenths
        assert_eq!(post_frame(&vec![1u32; 1024], 4, 12, false).iter().filter(|&&p| p != 0).count(), 16 * 32);
        // (a non-square frame is left as it is)
        assert_eq!(post_frame(&[1, 2, 3], 6, 10, false), vec![1, 2, 3]);
        // the tables: fences (85) and walls (139) are thin posts, stone is not
        assert_eq!(thin_post(85), Some((6, 10)));
        assert_eq!(thin_post(139), Some((4, 12)));
        assert_eq!(thin_post(113), Some((6, 10)));
        assert_eq!(thin_post(1), None);
        // (opaque sprites: `Sprite::test_sprite` is all transparent, which `average` reads as a cut-out tile)
        let opaque = |name: &str, x: i32, y: i32| {
            let mut s = Sprite::test_sprite(name, x, y, 16);
            s.frames[0] = vec![0xFF80_8080; 256];
            s
        };
        let sprites = vec![opaque("stone", 32, 16), opaque("missingno", 0, 0)];
        let atlas = Atlas::test_atlas(64, 64, sprites);
        let t = build(&atlas, &colors(), 4096, true);
        let tile = |id: usize, face: usize| t.faces[(id << 4) * 6 + face] & 0xFFFF;
        assert_ne!(tile(85, 1), 0);
        assert_eq!(t.tiles[tile(85, 1) as usize][3] & FLAG_HOLES, FLAG_HOLES, "the post's mask makes it a cut-out tile");
        assert_ne!(tile(85, 1), tile(85, 2), "the top and the sides have their own masks");
        assert_eq!(tile(85, 2), tile(85, 3));
        assert_eq!(t.tiles[tile(1, 2) as usize][3] & FLAG_HOLES, 0, "stone has no holes");
    }

    #[test]
    fn a_fence_tile_adds_its_rails_toward_the_connected_sides() {
        let frame = vec![0xFF80_4020u32; 256];
        let px = |f: &[u32], x: usize, y: usize| f[y * 16 + x] != 0;
        // no connections: the post alone
        assert_eq!(thin_frame(&frame, 6, 10, false, 0), post_frame(&frame, 6, 10, false));
        // a side face with a rail to the west: two rails (rows 1..4 and 7..10) from the left edge to the post, nothing in between and above
        let w = thin_frame(&frame, 6, 10, false, 1);
        assert!(px(&w, 0, 2) && px(&w, 5, 8) && px(&w, 6, 0) && px(&w, 9, 15), "rails and the whole post");
        assert!(!px(&w, 0, 5) && !px(&w, 0, 12) && !px(&w, 0, 0) && !px(&w, 12, 2), "between the rails, and nothing east of the post");
        // both sides: the rails cross the face
        let both = thin_frame(&frame, 6, 10, false, 3);
        assert!(px(&both, 15, 8) && px(&both, 0, 8) && !px(&both, 15, 5));
        assert_eq!(both.iter().filter(|&&p| p != 0).count(), 4 * 16 + 2 * 3 * 12, "the post plus the rail rows left of / right of it: 2 rails x 3 rows x 12 columns");
        // a top: the post's square plus strips 2 wide along the connected sides; north is the top rows
        let top = thin_frame(&frame, 6, 10, true, 1 | 4);
        assert!(px(&top, 2, 7) && px(&top, 7, 2) && px(&top, 8, 8));
        assert!(!px(&top, 12, 7) && !px(&top, 7, 12) && !px(&top, 2, 2));
        // a wall: a 6 / 16 section 13 / 16 high beside the 8 / 16 post
        let wall = thin_frame(&frame, 4, 12, false, 2);
        assert!(px(&wall, 15, 3) && px(&wall, 15, 15) && !px(&wall, 15, 2) && px(&wall, 5, 0), "the post is full height, the section starts 3 down");
        // the codes: a top sees all four bits, a north / south face west and east, a west / east face north and south
        assert_eq!((rail_code(1, 0b1010), rail_code(0, 0b1010), rail_code(2, 0b1010), rail_code(3, 0b0110), rail_code(4, 0b1110), rail_code(5, 0b0011)), (10, 10, 2, 2, 3, 0));
    }

    #[test]
    fn the_fence_states_with_connections_get_tiles_and_equal_looks_share_one() {
        let opaque = |name: &str, x: i32, y: i32| {
            let mut s = Sprite::test_sprite(name, x, y, 16);
            s.frames[0] = vec![0xFF80_8080; 256];
            s
        };
        let atlas = Atlas::test_atlas(64, 64, vec![opaque("stone", 32, 16), opaque("missingno", 0, 0)]);
        let t = build(&atlas, &colors(), 4096, true);
        let tile = |id: usize, meta: usize, face: usize| t.faces[((id << 4) | meta) * 6 + face] & 0xFFFF;
        assert_ne!(tile(85, 1, 2), tile(85, 0, 2), "a rail to the west changes the north face");
        assert_eq!(tile(85, 4, 2), tile(85, 0, 2), "a rail to the north is behind the post of the north face");
        assert_eq!(tile(85, 1, 2), tile(85, 4, 4), "the same rails on another face share the tile");
        assert_ne!(tile(85, 5, 1), tile(85, 1, 1), "the top sees all four");
        assert_eq!(tile(85, 5, 0), tile(85, 5, 1), "the bottom is the top's mask");
        assert!(tile(85, 15, 1) != 0 && tile(85, 15, 3) != 0);
        // (the stone block keeps one tile for every meta)
        assert_eq!(tile(1, 0, 2), tile(1, 7, 2));
    }

    fn argb(a: u32, r: u32, g: u32, b: u32) -> u32 {
        a << 24 | r << 16 | g << 8 | b
    }

    /// The mean alpha and the mean colour of the covered texels of one level.
    fn level_stats(level: &[u8]) -> (f64, [f64; 3]) {
        let n = level.len() / 4;
        let mut cov = 0.0;
        let mut w = 0.0;
        let mut c = [0.0; 3];
        for p in level.chunks(4) {
            let a = p[3] as f64 / 255.0;
            cov += a;
            w += a;
            for i in 0..3 {
                c[i] += p[i] as f64 * a;
            }
        }
        (cov / n as f64, if w > 0.0 { c.map(|v| v / w) } else { [0.0; 3] })
    }

    #[test]
    fn the_coverage_alpha_of_a_half_hole_tile_is_one_half_at_every_level_and_the_colour_ignores_the_holes() {
        // a 16 x 16 tile: the left half red and opaque, the right half a hole
        let mut f = vec![0u32; 256];
        for y in 0..16 {
            for x in 0..8 {
                f[y * 16 + x] = argb(255, 200, 40, 40);
            }
        }
        let chain = mip_chain(&f, 16);
        assert_eq!(chain.len(), 5);
        for (l, level) in chain.iter().enumerate() {
            assert_eq!(level.len(), (16usize >> l).pow(2) * 4, "level {l}");
            let (cov, col) = level_stats(level);
            assert!((cov - 0.5).abs() < 0.02, "level {l}: coverage {cov}");
            assert!((col[0] - 200.0).abs() < 1.5 && (col[1] - 40.0).abs() < 1.5, "level {l}: the colour is the covered texels': {col:?}");
        }
        // the top level's texel is the coverage and the mean colour, the hole's colour is the mean too (no dark fringe)
        assert_eq!(&chain[4][..3], &[200, 40, 40]);
        assert_eq!(&chain[0][15 * 4..15 * 4 + 3], &[200, 40, 40], "a hole texel carries the mean colour");
        // vanilla's alpha test `a > 0.1`: 26 of 255 passes, 25 does not
        let mut g = vec![argb(26, 1, 2, 3), argb(25, 1, 2, 3), 0xFF00_0000, 0xFF00_0000];
        g.resize(4, 0);
        let c = mip_chain(&g, 2);
        assert_eq!((c[0][3], c[0][7]), (255, 0));
    }

    #[test]
    fn water_keeps_its_alpha_and_an_upscaled_8px_sprite_point_samples_like_the_original() {
        // water: every texel alpha 178 (0.70): no coverage test, the alpha is the texture's at every level
        let chain = mip_chain(&[argb(178, 30, 60, 200); 256], 16);
        for level in &chain {
            assert!(level.chunks(4).all(|p| p[3] == 178), "water's alpha stays 0.70");
        }
        // an 8 px sprite in a 16 px layer: each texel is a 2 x 2 block of the original
        let mut s = vec![0u32; 64];
        for (i, v) in s.iter_mut().enumerate() {
            *v = argb(255, (i * 3) as u32, i as u32, 7);
        }
        let chain = mip_chain(&s, 16);
        for y in 0..16usize {
            for x in 0..16usize {
                let o = s[(y / 2) * 8 + x / 2];
                assert_eq!(&chain[0][(y * 16 + x) * 4..][..3], &[(o >> 16 & 255) as u8, (o >> 8 & 255) as u8, (o & 255) as u8], "({x}, {y})");
            }
        }
        // a 32 px sprite in a 16 px layer is box filtered: a 2 x 2 checker of black / white is mid grey
        let mut big = vec![0u32; 1024];
        for (i, v) in big.iter_mut().enumerate() {
            *v = if (i % 32 + i / 32) % 2 == 0 { 0xFFFF_FFFF } else { 0xFF00_0000 };
        }
        let chain = mip_chain(&big, 16);
        assert!(chain[0][..3].iter().all(|&c| (126..=129).contains(&c)), "{:?}", &chain[0][..4]);
        // a sprite that is not square has no image
        assert!(mip_chain(&[0; 10], 16).is_empty());
    }

    #[test]
    fn animated_sprites_get_a_layer_and_a_flag() {
        let anim = |name: &str, x: i32| {
            let mut w = Sprite::test_sprite(name, x, 0, 16);
            w.frames = vec![vec![argb(178, 0, 0, 255); 256], vec![argb(178, 0, 0, 200); 256]];
            w.anim = Some(crate::atlas::SpriteAnim { index: vec![0, 1], time: vec![-1, -1], default_time: 2, explicit: false });
            w
        };
        let atlas = Atlas::test_atlas(
            80,
            16,
            vec![anim("water_still", 0), anim("water_flow", 16), Sprite::test_sprite("stone", 32, 0, 16), Sprite::test_sprite("missingno", 48, 0, 16)],
        );
        let t = build(&atlas, &colors(), 4096, true);
        assert!(!t.animated.is_empty(), "water is animated");
        for &(layer, si) in &t.animated {
            assert_eq!(t.tiles[layer as usize][3] & FLAG_ANIMATED, FLAG_ANIMATED);
            assert!(atlas.sprites[si].name.starts_with("water"));
        }
        let s = t.faces[(1 << 4) * 6 + 1] as usize & 0xFFFF;
        assert_eq!(t.tiles[s][3] & FLAG_ANIMATED, 0);
        assert_eq!(t.tile_edge, 16);
    }

    #[test]
    fn water_and_ice_are_world_tiles_and_animated_water_has_a_still_copy() {
        // PT22-WATER: the shader tiles them once per block at every level; from level 3 up it samples the still copy (the frozen first frame), so far water does not move
        let anim = |name: &str, x: i32| {
            let mut w = Sprite::test_sprite(name, x, 0, 16);
            w.frames = vec![vec![argb(178, 0, 0, 255); 256], vec![argb(178, 0, 0, 200); 256]];
            w.anim = Some(crate::atlas::SpriteAnim { index: vec![0, 1], time: vec![-1, -1], default_time: 2, explicit: false });
            w
        };
        let atlas = Atlas::test_atlas(
            96,
            16,
            vec![anim("water_still", 0), anim("water_flow", 16), Sprite::test_sprite("stone", 32, 0, 16), Sprite::test_sprite("ice", 48, 0, 16), Sprite::test_sprite("missingno", 64, 0, 16)],
        );
        let t = build(&atlas, &colors(), 4096, true);
        let tile_of = |id: usize, face: usize| t.faces[(id << 4) * 6 + face] as usize & 0xFFFF;
        for (id, face) in [(9, 1), (9, 2), (8, 1), (79, 1)] {
            let tile = tile_of(id, face);
            assert_ne!(tile, 0, "block {id} face {face} has a tile");
            assert_eq!(t.tiles[tile][3] & FLAG_WORLD_TILE, FLAG_WORLD_TILE, "block {id} face {face} is a world tile");
        }
        assert_eq!(t.tiles[tile_of(1, 1)][3] & FLAG_WORLD_TILE, 0, "stone is not");
        // the animated water has a still copy: same edge and mean, not animated, the first frame's chain, never rewritten
        let water = tile_of(9, 1);
        let still = (t.tiles[water][3] >> STILL_SHIFT) as usize;
        assert!(still >= 1, "the still copy's layer + 1");
        let copy = &t.tiles[still - 1];
        assert_eq!((copy[1], copy[2]), (t.tiles[water][1], t.tiles[water][2]));
        assert_eq!(copy[3] & (FLAG_ANIMATED | FLAG_WORLD_TILE), FLAG_WORLD_TILE);
        assert_eq!(copy[3] >> STILL_SHIFT, 0, "a still copy has none of its own");
        assert!(t.animated.iter().all(|&(l, _)| l as usize != still - 1), "the copy is never rewritten");
        assert_eq!(t.images[still - 1], mip_chain(&atlas.sprites.iter().find(|s| s.name == "water_still").unwrap().frames[0], t.tile_edge as usize));
        // ice does not animate: no copy
        assert_eq!(t.tiles[tile_of(79, 1)][3] >> STILL_SHIFT, 0);
    }

    #[test]
    fn the_animation_stays_on_the_atlas_its_tables_were_built_from() {
        let anim = |name: &str, x: i32| {
            let mut w = Sprite::test_sprite(name, x, 0, 16);
            w.frames = vec![vec![argb(178, 0, 0, 255); 256], vec![argb(178, 0, 0, 200); 256]];
            w.anim = Some(crate::atlas::SpriteAnim { index: vec![0, 1], time: vec![-1, -1], default_time: 1, explicit: false });
            w
        };
        let a = std::sync::Arc::new(Atlas::test_atlas(
            80,
            16,
            vec![anim("water_still", 0), anim("water_flow", 16), Sprite::test_sprite("stone", 32, 0, 16), Sprite::test_sprite("missingno", 48, 0, 16)],
        ));
        let tables = build(&a, &colors(), 4096, true);
        let mut an = TableAnim::new(a.clone(), &tables).expect("water is animated");
        // the game's own atlas becomes a smaller one with no animation (a texture pack reload) while the tables of the first are still the pass's:
        // the animation goes on without a panic and keeps naming the layers of the first tables
        let _b = std::sync::Arc::new(Atlas::test_atlas(16, 16, vec![Sprite::test_sprite("missingno", 0, 0, 16)]));
        let mut layers = Vec::new();
        for _ in 0..4 {
            layers.extend(an.advance().into_iter().map(|(l, chain)| {
                assert!(!chain.is_empty());
                l
            }));
        }
        assert!(!layers.is_empty(), "the frames changed");
        assert!(layers.iter().all(|l| tables.animated.iter().any(|(t, _)| t == l)));
        // tables without an animated tile have no animator
        assert!(TableAnim::new(a, &LodTables::default()).is_none());
    }

    #[test]
    fn a_full_tile_table_falls_back_to_nothing() {
        let sprites = vec![Sprite::test_sprite("stone", 16, 0, 16), Sprite::test_sprite("dirt", 32, 0, 16), Sprite::test_sprite("missingno", 0, 0, 16)];
        let atlas = Atlas::test_atlas(64, 64, sprites);
        let t = build(&atlas, &colors(), 2, true);
        assert!(t.tiles.len() <= 2);
        assert!(t.faces.iter().all(|&e| (e & 0xFFFF) < 2));
    }
}
