//! EXT-CTM (not vanilla): the tile of a glass, pane or bar face under connected textures (`ctm.rs`). The mesher asks only when the atlas it draws
//! with holds the variants (`Atlas::ctm`, set when the `connected_textures` option was on at the stitch), so with the option off nothing here runs.

use super::*;

impl<'a, V: BlockView> BlockRenderer<'a, V> {
    /// The directions of a face's texture as the vanilla face tesselators lay it out (rotation 0): where the texture's left edge and its top edge
    /// are in the world, as unit steps. Seen from outside every side face is unmirrored; the top and bottom faces map u to +x and v to +z.
    pub(super) fn ctm_face_axes(face: i32) -> ((i32, i32, i32), (i32, i32, i32)) {
        match face {
            0 | 1 => ((-1, 0, 0), (0, 0, -1)),
            2 => ((1, 0, 0), (0, 1, 0)),
            3 => ((-1, 0, 0), (0, 1, 0)),
            4 => ((0, 0, -1), (0, 1, 0)),
            _ => ((0, 0, 1), (0, 1, 0)),
        }
    }

    /// The tile of `base` for a face of the block `id` at (x, y, z) whose texture has its left edge on the `left` side and its top on the `up`
    /// side: a side is connected when the cell there holds the same block, a corner dot stays where two connected sides meet at a cell that is
    /// not. `base` itself where there is no variant (nothing connected, or the atlas has none for it).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn ctm_tile<'s>(&self, base: &'s Sprite, id: i32, x: i32, y: i32, z: i32, left: (i32, i32, i32), up: (i32, i32, i32)) -> &'s Sprite
    where
        'a: 's,
    {
        // (`a` steps to the left, `b` up)
        // (stained glass and its pane join their own colour only: the same id and metadata)
        let meta = (id == 201 || id == 202).then(|| self.world.get_metadata(x, y, z));
        let same = |a: i32, b: i32| {
            let (nx, ny, nz) = (x + a * left.0 + b * up.0, y + a * left.1 + b * up.1, z + a * left.2 + b * up.2);
            self.world.get_block(nx, ny, nz) == id && meta.is_none_or(|m| self.world.get_metadata(nx, ny, nz) == m)
        };
        let k = crate::ctm::key(same(1, 0), same(-1, 0), same(0, 1), same(0, -1), same(1, 1), same(-1, 1), same(1, -1), same(-1, -1));
        if k == 0 {
            return base;
        }
        self.atlas.try_sprite(&crate::ctm::variant_name(&base.name, k)).unwrap_or(base)
    }

    /// The tile a resource pack's CTM rule (`ctm_pack.rs`) gives the face `face` of the block `id` at (x, y, z) whose sprite is `base`, if a rule
    /// matches and has a tile for it. The rules are tried in their order (those for the sprite first, then those for the block); the first that
    /// gives a tile wins.
    pub(super) fn pack_tile(&self, base: &'a Sprite, id: i32, x: i32, y: i32, z: i32, face: i32) -> Option<&'a Sprite> {
        let pack = self.atlas.pack_ctm.as_deref()?;
        let meta = self.world.get_metadata(x, y, z);
        let mut cands = pack.candidates(id, meta, &base.name).peekable();
        cands.peek()?;
        let (left, up) = Self::ctm_face_axes(face);
        let frame = crate::ctm_pack::Frame { x, y, z, face: face as usize, left, up };
        for rule in cands {
            let biome = if rule.biomes.is_some() { self.world.biome(x, z).name } else { "" };
            if !rule.applies(face as usize, meta, y, biome) {
                continue;
            }
            let env = PackEnv { r: self, rule, id, meta, face, base, x, y, z };
            let drop = || {
                // (`linked`: how many of the up to 2 cells below are the same block)
                let mut n = 0;
                while n < 2 && self.world.get_block(x, y - 1 - n, z) == id && self.world.get_metadata(x, y - 1 - n, z) == meta {
                    n += 1;
                }
                n
            };
            let Some(i) = crate::ctm_pack::pick(rule, &frame, &env, &drop) else { continue };
            if let Some(Some(name)) = rule.tiles.get(i) {
                if let Some(s) = self.atlas.try_sprite(name) {
                    return Some(s);
                }
            }
        }
        None
    }

    /// The sprite of the glass block's face `face` (0 down, 1 up, 2 north, 3 south, 4 west, 5 east) with the connected texture.
    pub(super) fn ctm_glass_face(&self, base: &'a Sprite, id: i32, x: i32, y: i32, z: i32, face: i32) -> &'a Sprite {
        let (left, up) = Self::ctm_face_axes(face);
        self.ctm_tile(base, id, x, y, z, left, up)
    }
}

/// What a CTM rule asks of the world: whether the cell at an offset from the block joins it.
struct PackEnv<'r, 'a, V: BlockView> {
    r: &'r BlockRenderer<'a, V>,
    rule: &'r crate::ctm_pack::Rule,
    id: i32,
    meta: i32,
    face: i32,
    base: &'r Sprite,
    x: i32,
    y: i32,
    z: i32,
}

impl<V: BlockView> crate::ctm_pack::Env for PackEnv<'_, '_, V> {
    fn joins(&self, dx: i32, dy: i32, dz: i32) -> bool {
        use crate::ctm_pack::Connect;
        let (x, y, z) = (self.x + dx, self.y + dy, self.z + dz);
        let nid = self.r.world.get_block(x, y, z);
        match self.rule.connect {
            Connect::Block => nid == self.id && self.r.world.get_metadata(x, y, z) == self.meta,
            Connect::Material => nid != 0 && material(nid) == material(self.id),
            // (a block whose face shows the same sprite)
            Connect::Tile => nid != 0 && self.r.sprite(nid, self.face, self.r.world.get_metadata(x, y, z)).name == self.base.name,
        }
    }
}

#[cfg(test)]
mod pack_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ctm::{self, CtmLevel};
    use std::collections::HashMap;

    /// A world of a few cells (block ids only); every other cell is air.
    #[derive(Default)]
    struct Cells(HashMap<(i32, i32, i32), i32>);

    impl BlockView for Cells {
        fn get_block(&self, x: i32, y: i32, z: i32) -> i32 {
            self.0.get(&(x, y, z)).copied().unwrap_or(0)
        }
        fn get_metadata(&self, _: i32, _: i32, _: i32) -> i32 {
            0
        }
        fn comparator_output(&self, _: i32, _: i32, _: i32) -> i32 {
            0
        }
        fn light_color(&self, _: i32, _: i32, _: i32, _: i32) -> i32 {
            15 << 20
        }
        fn biome(&self, _: i32, _: i32) -> &'static Biome {
            Biome::get(1)
        }
        fn raw_brightness(&self, _: i32, _: i32, _: i32) -> i32 {
            15
        }
    }

    fn colors() -> Colormaps {
        Colormaps { grass: vec![0xFFFFFF; 65536], foliage: vec![0xFFFFFF; 65536] }
    }

    /// An atlas with `glass`, its 47 tiles, `glass_pane_top` and `missingno`, each a 4 x 4 cell of its own, as stitched with `level`.
    fn atlas(level: CtmLevel) -> Atlas {
        let mut names = vec!["glass".to_string()];
        names.extend(ctm::valid_keys().into_iter().map(|k| ctm::variant_name("glass", k)));
        names.push("glass_pane_top".into());
        names.push("missingno".into());
        let sprites = names.iter().enumerate().map(|(i, n)| Sprite::test_sprite_uv(n, (i as i32 % 16) * 4, (i as i32 / 16) * 4, 4, 64, 64)).collect();
        let mut a = Atlas::test_atlas(64, 64, sprites);
        a.ctm = level;
        a
    }

    fn row_of(id: i32, n: i32) -> Cells {
        Cells((0..n).map(|x| ((x, 0, 0), id)).collect())
    }

    /// The name of the sprite whose texture rectangle holds the (u, v) of a vertex.
    fn sprite_at(a: &Atlas, u: f32, v: f32) -> String {
        let s = a.sprites.iter().find(|s| s.u_min() <= u && u <= s.u_max() && s.v_min() <= v && v <= s.v_max()).expect("a sprite holds it");
        s.name.clone()
    }

    /// The sprites the vertices of a mesh name, with how many vertices each has.
    fn used(a: &Atlas, data: &[u32]) -> std::collections::BTreeMap<String, usize> {
        let mut m = std::collections::BTreeMap::new();
        for v in data.chunks(8) {
            *m.entry(sprite_at(a, f32::from_bits(v[3]), f32::from_bits(v[4]))).or_insert(0) += 1;
        }
        m
    }

    #[test]
    fn a_glass_face_takes_the_tile_of_the_sides_where_glass_continues() {
        let (a, c) = (atlas(CtmLevel::Glass), colors());
        let w = row_of(20, 3);
        let r = BlockRenderer::new(&w, &a, &c, true, 0);
        let name = |x: i32, face: i32| r.sprite_world(20, x, 0, 0, face).name.clone();
        // a row along x: seen from the north the texture's left is +x (the vanilla north face is unmirrored from outside), from the south -x
        assert_eq!(name(1, 2), "glass_ctm_03", "the middle: both sides");
        assert_eq!(name(0, 2), "glass_ctm_01", "the west end, seen from the north: the glass is on its left");
        assert_eq!(name(0, 3), "glass_ctm_02", "the same block seen from the south: on its right");
        assert_eq!(name(2, 2), "glass_ctm_02");
        assert_eq!(name(1, 1), "glass_ctm_03", "the top: u runs along +x");
        assert_eq!(name(1, 0), "glass_ctm_03", "the bottom too");
        // the faces at the end of the row look along it: no neighbour in their plane
        assert_eq!(name(0, 4), "glass", "the west face of the end block: nothing connected, the vanilla sprite");
    }

    #[test]
    fn a_corner_dot_stays_where_two_connected_sides_meet_at_an_empty_diagonal() {
        let (a, c) = (atlas(CtmLevel::Glass), colors());
        // an L in the z = 0 plane: (0,0) (1,0) (0,1); the cell (1,1) is empty
        let w = Cells([((0, 0, 0), 20), ((1, 0, 0), 20), ((0, 1, 0), 20)].into_iter().collect());
        let r = BlockRenderer::new(&w, &a, &c, true, 0);
        // seen from the north: left +x, up +y: (1, 0) is on the left, (0, 1) above, the diagonal (1, 1) empty: the upper left corner keeps its dot
        assert_eq!(r.sprite_world(20, 0, 0, 0, 2).name, ctm::variant_name("glass", ctm::LEFT | ctm::UP | ctm::DOT_UL));
        // with the diagonal there too: no dot
        let mut w2 = w;
        w2.0.insert((1, 1, 0), 20);
        let r = BlockRenderer::new(&w2, &a, &c, true, 0);
        assert_eq!(r.sprite_world(20, 0, 0, 0, 2).name, ctm::variant_name("glass", ctm::LEFT | ctm::UP));
    }

    #[test]
    fn with_the_option_off_or_for_another_block_nothing_changes() {
        let c = colors();
        let w = row_of(20, 3);
        let a = atlas(CtmLevel::Off);
        assert_eq!(BlockRenderer::new(&w, &a, &c, true, 0).sprite_world(20, 1, 0, 0, 2).name, "glass", "an atlas without the tiles");
        // (a mesher given a forced sprite - a piston's moving block - keeps it too)
        let a = atlas(CtmLevel::Glass);
        let mut r = BlockRenderer::new(&w, &a, &c, true, 0);
        r.set_forced_sprite(Some(a.sprite("missingno")));
        assert_eq!(r.sprite_world(20, 1, 0, 0, 2).name, "glass");
        // another block of the row is not glass: stone is not drawn with the glass tiles
        let w = Cells([((0, 0, 0), 20), ((1, 0, 0), 1), ((2, 0, 0), 20)].into_iter().collect());
        let r = BlockRenderer::new(&w, &a, &c, true, 0);
        assert_eq!(r.sprite_world(20, 0, 0, 0, 2).name, "glass");
    }

    /// The glass tiles the wall quads of a pane at (x, 0, 0) of a row of panes use.
    fn pane_tiles(level: CtmLevel, panes: i32, x: i32) -> std::collections::BTreeMap<String, usize> {
        let (a, c) = (atlas(level), colors());
        let w = row_of(102, panes);
        let mut r = BlockRenderer::new(&w, &a, &c, true, 0);
        r.tess.begin();
        assert!(r.tesselate_in_world(102, x, 0, 0));
        let mut m = used(&a, &r.tess.take().data);
        // (the pane's top and bottom strips and its end caps use the pane's own top sprite, `missingno` here: not wall quads)
        m.retain(|k, _| k.starts_with("glass") && k != "glass_pane_top");
        m
    }

    #[test]
    fn the_wall_quads_of_a_pane_use_the_tile_whose_left_edge_is_where_the_quads_u_min_is() {
        let tile = |k: u8| ctm::variant_name("glass", k);
        // the middle pane of three along x: the front and the back quad are both joined on both sides
        let m = pane_tiles(CtmLevel::GlassPanes, 3, 1);
        assert_eq!(m, [(tile(3), 8)].into_iter().collect(), "{m:?}");
        // the west end: it has only an east arm. The front quad (left = west) is joined on its right, the back quad (left = east) on its left
        let m = pane_tiles(CtmLevel::GlassPanes, 3, 0);
        assert_eq!(m, [(tile(ctm::RIGHT), 4), (tile(ctm::LEFT), 4)].into_iter().collect(), "{m:?}");
        // the east end: the mirror image
        let m = pane_tiles(CtmLevel::GlassPanes, 3, 2);
        assert_eq!(m, [(tile(ctm::LEFT), 4), (tile(ctm::RIGHT), 4)].into_iter().collect(), "{m:?}");
        // a lone pane has nothing joined: the vanilla sprite
        let m = pane_tiles(CtmLevel::GlassPanes, 1, 0);
        assert_eq!(m, [("glass".to_string(), 16)].into_iter().collect(), "{m:?}");
    }

    #[test]
    fn panes_keep_the_vanilla_sprite_at_level_glass() {
        let m = pane_tiles(CtmLevel::Glass, 3, 1);
        assert_eq!(m, [("glass".to_string(), 8)].into_iter().collect(), "{m:?}");
    }

    #[test]
    fn a_pane_in_a_z_run_pairs_its_quads_the_other_way_round() {
        // the arms of the z plane: the front quad's left edge is the north end, the back quad's the south end
        let (a, c) = (atlas(CtmLevel::GlassPanes), colors());
        let w = Cells((0..3).map(|z| ((0, 0, z), 102)).collect());
        let mut r = BlockRenderer::new(&w, &a, &c, true, 0);
        r.tess.begin();
        assert!(r.tesselate_in_world(102, 0, 0, 0));
        let mut m = used(&a, &r.tess.take().data);
        m.retain(|k, _| k.starts_with("glass") && k != "glass_pane_top");
        // the north end has a south arm: front quad (left = north) is joined on its right = south, the back quad (left = south) on its left
        let tile = |k: u8| ctm::variant_name("glass", k);
        assert_eq!(m, [(tile(ctm::RIGHT), 4), (tile(ctm::LEFT), 4)].into_iter().collect(), "{m:?}");
    }

    /// The x and z extent of the vertices of a lone pane (id 102) drawn with the backports `b`, and how many vertices it has.
    fn lone_pane_extent(b: mc_backports::Backports) -> ((f32, f32), (f32, f32), usize) {
        let (a, c) = (atlas(CtmLevel::GlassPanes), colors());
        let w = row_of(102, 1);
        let mut r = BlockRenderer::new(&w, &a, &c, true, 0);
        r.tess.begin();
        mc_core::bp_ext::render::scoped(b, || assert!(r.tesselate_in_world(102, 0, 0, 0)));
        let data = r.tess.take().data;
        let (mut x, mut z) = ((f32::MAX, f32::MIN), (f32::MAX, f32::MIN));
        for v in data.chunks(8) {
            let (vx, vz) = (f32::from_bits(v[0]), f32::from_bits(v[2]));
            x = (x.0.min(vx), x.1.max(vx));
            z = (z.0.min(vz), z.1.max(vz));
        }
        (x, z, data.len() / 8)
    }

    #[test]
    fn a_lone_pane_is_a_post_only_with_the_backport() {
        let on = mc_backports::Backports::none().with(mc_backports::Feature::PanePost, true);
        let (x, z, n) = lone_pane_extent(on);
        assert_eq!((x, z), ((0.4375, 0.5625), (0.4375, 0.5625)), "a 2 x 2 pixel post");
        assert_eq!(n, 24, "four sides, a top and a bottom");
        // off (or another switch): the cross of 1.6.4 reaches the block's edges
        for b in [mc_backports::Backports::none(), mc_backports::Backports::none().with(mc_backports::Feature::FloorButtons, true)] {
            let (x, z, _) = lone_pane_extent(b);
            assert_eq!((x, z), ((0.0, 1.0), (0.0, 1.0)));
        }
    }

    /// Like [`Cells`], with a metadata (the colour of stained glass) for each cell: `(block id, metadata)`.
    #[derive(Default)]
    struct Coloured(HashMap<(i32, i32, i32), (i32, i32)>);

    impl BlockView for Coloured {
        fn get_block(&self, x: i32, y: i32, z: i32) -> i32 {
            self.0.get(&(x, y, z)).map_or(0, |c| c.0)
        }
        fn get_metadata(&self, x: i32, y: i32, z: i32) -> i32 {
            self.0.get(&(x, y, z)).map_or(0, |c| c.1)
        }
        fn comparator_output(&self, _: i32, _: i32, _: i32) -> i32 {
            0
        }
        fn light_color(&self, _: i32, _: i32, _: i32, _: i32) -> i32 {
            15 << 20
        }
        fn biome(&self, _: i32, _: i32) -> &'static Biome {
            Biome::get(1)
        }
        fn raw_brightness(&self, _: i32, _: i32, _: i32) -> i32 {
            15
        }
    }

    /// The vertices of block `id` at (0, 0, 0) of `w`: the x and z extent and the count.
    fn mesh_of(w: &Coloured, id: i32, b: mc_backports::Backports) -> ((f32, f32), (f32, f32), usize) {
        let (a, c) = (atlas(CtmLevel::Off), colors());
        let mut r = BlockRenderer::new(w, &a, &c, true, 0);
        r.tess.begin();
        mc_core::bp_ext::render::scoped(b, || assert!(r.tesselate_in_world(id, 0, 0, 0)));
        let data = r.tess.take().data;
        let (mut x, mut z) = ((f32::MAX, f32::MIN), (f32::MAX, f32::MIN));
        for v in data.chunks(8) {
            let (vx, vz) = (f32::from_bits(v[0]), f32::from_bits(v[2]));
            x = (x.0.min(vx), x.1.max(vx));
            z = (z.0.min(vz), z.1.max(vz));
        }
        (x, z, data.len() / 8)
    }

    fn world_of(cells: &[((i32, i32, i32), i32, i32)]) -> Coloured {
        Coloured(cells.iter().map(|&(p, id, meta)| (p, (id, meta))).collect())
    }

    #[test]
    fn a_stained_pane_joins_stained_glass_and_is_a_post_alone_with_the_pane_post_switch() {
        let none = mc_backports::Backports::none();
        let post = none.with(mc_backports::Feature::PanePost, true);
        // alone: the cross of 1.6.4, or the post
        let lone = world_of(&[((0, 0, 0), 202, 5)]);
        assert_eq!(mesh_of(&lone, 202, none).0, (0.0, 1.0));
        let (x, z, n) = mesh_of(&lone, 202, post);
        assert_eq!((x, z, n), ((0.4375, 0.5625), (0.4375, 0.5625), 24));
        // stained glass to the east: the arm towards it (and not the full cross), with either setting
        let joined = world_of(&[((0, 0, 0), 202, 5), ((1, 0, 0), 201, 5)]);
        for b in [none, post] {
            let (x, z, _) = mesh_of(&joined, 202, b);
            assert_eq!(x.1, 1.0, "reaches the glass");
            assert!(x.0 >= 0.4375 && z.0 >= 0.4375 && z.1 <= 0.5625, "{x:?} {z:?}: an arm, not the cross");
        }
        // a glass pane next to a stained pane joins it too
        let beside = world_of(&[((0, 0, 0), 102, 0), ((1, 0, 0), 202, 5)]);
        assert_eq!(mesh_of(&beside, 102, none).0 .1, 1.0);
        // and a 1.6.4 lone glass pane is unchanged by it all
        assert_eq!(mesh_of(&world_of(&[((0, 0, 0), 102, 0)]), 102, none).0, (0.0, 1.0));
    }

    /// The quads of block `id` at (0, 0, 0) of `w`, each as its four corner positions.
    fn quads_of(w: &Coloured, id: i32, b: mc_backports::Backports) -> Vec<[[f64; 3]; 4]> {
        let (a, c) = (atlas(CtmLevel::Off), colors());
        let mut r = BlockRenderer::new(w, &a, &c, true, 0);
        r.tess.begin();
        mc_core::bp_ext::render::scoped(b, || assert!(r.tesselate_in_world(id, 0, 0, 0)));
        let data = r.tess.take().data;
        let p = |v: &[u32]| [f32::from_bits(v[0]) as f64, f32::from_bits(v[1]) as f64, f32::from_bits(v[2]) as f64];
        data.chunks(32).map(|q| [p(&q[0..8]), p(&q[8..16]), p(&q[16..24]), p(&q[24..32])]).collect()
    }

    /// The axis a quad is flat on, its coordinate there, the sign of its normal and its extent on the other two axes.
    fn flat(q: &[[f64; 3]; 4]) -> (usize, f64, f64, [(f64, f64); 2]) {
        let axis = (0..3).find(|&a| q.iter().all(|v| (v[a] - q[0][a]).abs() < 1e-6)).expect("an axis-aligned flat quad");
        let (e1, e2) = ([q[1][0] - q[0][0], q[1][1] - q[0][1], q[1][2] - q[0][2]], [q[2][0] - q[1][0], q[2][1] - q[1][1], q[2][2] - q[1][2]]);
        let n = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]][axis];
        let others: Vec<usize> = (0..3).filter(|&a| a != axis).collect();
        let ext = |a: usize| (q.iter().map(|v| v[a]).fold(f64::MAX, f64::min), q.iter().map(|v| v[a]).fold(f64::MIN, f64::max));
        (axis, q[0][axis], n, [ext(others[0]), ext(others[1])])
    }

    #[test]
    fn a_stained_pane_has_no_two_quads_in_one_plane_over_the_same_area() {
        let none = mc_backports::Backports::none();
        let post = none.with(mc_backports::Feature::PanePost, true);
        let pane = |at: &[(i32, i32, i32)]| {
            let mut cells = vec![((0, 0, 0), 202, 5)];
            cells.extend(at.iter().map(|&p| (p, 202, 5)));
            world_of(&cells)
        };
        let shapes: [(&str, Coloured); 8] = [
            ("single", pane(&[])),
            ("row", pane(&[(1, 0, 0), (-1, 0, 0)])),
            ("end", pane(&[(1, 0, 0)])),
            ("corner", pane(&[(1, 0, 0), (0, 0, 1)])),
            ("T", pane(&[(1, 0, 0), (-1, 0, 0), (0, 0, -1)])),
            ("cross", pane(&[(1, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 0, -1)])),
            ("beside glass", world_of(&[((0, 0, 0), 202, 5), ((0, 0, 1), 201, 5)])),
            ("pane above", world_of(&[((0, 0, 0), 202, 5), ((0, 1, 0), 202, 5), ((1, 0, 0), 202, 5)])),
        ];
        for (name, w) in &shapes {
            for b in [none, post] {
                let qs = quads_of(w, 202, b);
                assert!(!qs.is_empty(), "{name}");
                let fl: Vec<_> = qs.iter().map(flat).collect();
                for (i, a) in fl.iter().enumerate() {
                    for c in &fl[i + 1..] {
                        if a.0 != c.0 || (a.1 - c.1).abs() > 1e-6 {
                            continue;
                        }
                        let overlap = |k: usize| (a.3[k].1.min(c.3[k].1) - a.3[k].0.max(c.3[k].0)).max(0.0);
                        assert!(overlap(0) * overlap(1) < 1e-9, "{name}: two quads share the plane {} = {} and overlap: {a:?} {c:?}", a.0, a.1);
                    }
                    // every quad faces away from the pane's middle (the walls) or up / down (the strips), never inwards
                    let (axis, at, n, ext) = *a;
                    if axis == 1 {
                        assert!(if at > 0.5 { n > 0.0 } else { n < 0.0 }, "{name}: a strip at y = {at} faces the wrong way");
                    } else {
                        assert!(if at > 0.5 { n > 0.0 } else { n < 0.0 }, "{name}: a wall at {axis} = {at} (normal {n}, extent {ext:?}) faces inwards");
                    }
                }
            }
        }
        // a row is two walls (a quad each) and a strip for each of its three cells, on the top and the bottom
        assert_eq!(quads_of(&shapes[1].1, 202, none).len(), 2 + 6);
        // a lone post: four sides, a top and a bottom
        assert_eq!(quads_of(&shapes[0].1, 202, post).len(), 6);
        // the clear pane keeps the 1.6.4 mesh: its two sides share the plane
        let clear = quads_of(&world_of(&[((0, 0, 0), 102, 0), ((1, 0, 0), 102, 0)]), 102, none);
        let fl: Vec<_> = clear.iter().map(flat).collect();
        assert!(fl.iter().any(|a| fl.iter().filter(|c| c.0 == a.0 && (c.1 - a.1).abs() < 1e-6).count() > 1), "vanilla panes are planes");
    }

    /// PANE-TOP-SEAM: the top (and bottom) strip of a pane, a bar or a post has the same edges as the walls under it: the walls reach up to the strip's
    /// height, and every corner of a strip lies on the top edge of a wall (the post: it is a vertex of two walls), so no gap shows between them.
    #[test]
    fn the_top_strip_of_a_lone_pane_meets_its_walls_exactly() {
        let none = mc_backports::Backports::none();
        let post = none.with(mc_backports::Feature::PanePost, true);
        // (id, switches): the glass pane, the iron bars and the stained pane as posts, and the stained pane's cross with the post switch off
        for (id, b) in [(102, post), (101, post), (202, post), (202, none)] {
            let w = world_of(&[((0, 0, 0), id, 5)]);
            let qs = quads_of(&w, id, b);
            let flats: Vec<_> = qs.iter().map(flat).collect();
            let strips: Vec<usize> = (0..qs.len()).filter(|&i| flats[i].0 == 1).collect();
            let walls: Vec<usize> = (0..qs.len()).filter(|&i| flats[i].0 != 1).collect();
            assert!(!walls.is_empty() && strips.len() >= 2, "id {id}: walls and strips");
            for (name, up) in [("top", true), ("bottom", false)] {
                let ys: Vec<f64> = strips.iter().map(|&i| flats[i].1).filter(|&y| (y > 0.5) == up).collect();
                assert!(!ys.is_empty(), "id {id}: a {name} strip");
                let want = if up { ys.iter().cloned().fold(f64::MIN, f64::max) } else { ys.iter().cloned().fold(f64::MAX, f64::min) };
                // all the strips of a side are at one height ...
                assert!(ys.iter().all(|&y| y == want), "id {id}: {name} strips at {ys:?}");
                // ... which is the height the walls reach
                let reach = |i: usize| qs[i].iter().map(|v| v[1]).fold(if up { f64::MIN } else { f64::MAX }, |a, y| if up { a.max(y) } else { a.min(y) });
                for &i in &walls {
                    assert_eq!(reach(i), want, "id {id}: a wall reaches {} but the {name} strip is at {want}", reach(i));
                }
                // every corner of a strip is on the edge of a wall at that height (for the post: the same vertex)
                for &i in strips.iter().filter(|&&i| (flats[i].1 > 0.5) == up) {
                    for c in &qs[i] {
                        let on_edge = walls.iter().any(|&j| {
                            let top: Vec<&[f64; 3]> = qs[j].iter().filter(|v| v[1] == want).collect();
                            top.len() == 2 && {
                                let (a, e) = (top[0], top[1]);
                                let (dx, dz) = (e[0] - a[0], e[2] - a[2]);
                                let t = ((c[0] - a[0]) * dx + (c[2] - a[2]) * dz) / (dx * dx + dz * dz);
                                let (px, pz) = (a[0] + t * dx, a[2] + t * dz);
                                (0.0..=1.0).contains(&t) && (px - c[0]).abs() < 1e-9 && (pz - c[2]).abs() < 1e-9
                            }
                        });
                        assert!(on_edge, "id {id}: the {name} strip's corner {c:?} is not on a wall's edge");
                        if b == post && id != 202 || (b == post && id == 202) {
                            let shared = walls.iter().filter(|&&j| qs[j].iter().any(|v| v == c)).count();
                            assert!(shared >= 2, "id {id}: the post's corner {c:?} is a vertex of {shared} walls");
                        }
                    }
                }
            }
        }
        // with a pane above (which hides the strip) the walls end at the block's top
        let w = world_of(&[((0, 0, 0), 102, 0), ((0, 1, 0), 102, 0)]);
        let qs = quads_of(&w, 102, post);
        assert!(qs.iter().map(flat).all(|f| f.0 != 1 || f.1 < 0.5), "no top strip against the pane above");
        let top = qs.iter().flat_map(|q| q.iter().map(|v| v[1])).fold(f64::MIN, f64::max);
        assert_eq!(top, 1.0);
    }

    #[test]
    fn stained_glass_hides_its_face_against_the_same_colour_only() {
        let none = mc_backports::Backports::none();
        let (_, _, one) = mesh_of(&world_of(&[((0, 0, 0), 201, 3)]), 201, none);
        assert_eq!(one, 24, "six faces");
        let (_, _, same) = mesh_of(&world_of(&[((0, 0, 0), 201, 3), ((1, 0, 0), 201, 3)]), 201, none);
        assert_eq!(same, 20, "the side facing the same colour is not drawn");
        let (_, _, other) = mesh_of(&world_of(&[((0, 0, 0), 201, 3), ((1, 0, 0), 201, 4)]), 201, none);
        assert_eq!(other, 24, "another colour shows it");
        let (_, _, glass) = mesh_of(&world_of(&[((0, 0, 0), 201, 3), ((1, 0, 0), 20, 0)]), 201, none);
        assert_eq!(glass, 24, "plain glass is another block");
        // the translucent pass is the render row's: the chunk mesher takes the layer from it
        assert_eq!(crate::backport_blocks::render(201).map(|r| r.render_layer), Some(1));
        assert_eq!(crate::backport_blocks::render(202).map(|r| r.render_layer), Some(1));
        assert_eq!(crate::backport_blocks::render(20).map(|r| r.render_layer), Some(0), "glass keeps pass 0");
    }

    /// Every face of a lone glass block is laid out as `ctm_face_axes` says: the texture's left edge (u_min) is on the `left` side and its top (v_min)
    /// on the `up` side, so a tile's LEFT / RIGHT / UP / DOWN bits land on the right edges of the face (no border left on the joined side).
    #[test]
    fn every_glass_face_runs_its_texture_the_way_the_connected_tile_assumes() {
        let (a, c) = (atlas(CtmLevel::Glass), colors());
        let w = Cells([((0, 0, 0), 20)].into_iter().collect());
        let mut r = BlockRenderer::new(&w, &a, &c, true, 0);
        r.tess.begin();
        assert!(r.tesselate_in_world(20, 0, 0, 0));
        let data = r.tess.take().data;
        let s = a.sprite("glass");
        assert_eq!(data.len() / 8, 24);
        for (qi, q) in data.chunks(32).enumerate() {
            let vs: Vec<([f64; 3], f32, f32)> = q.chunks(8).map(|v| ([f32::from_bits(v[0]) as f64, f32::from_bits(v[1]) as f64, f32::from_bits(v[2]) as f64], f32::from_bits(v[3]), f32::from_bits(v[4]))).collect();
            // the face: the axis the quad is flat on and which side of the block
            let axis = (0..3).find(|&k| vs.iter().all(|v| (v.0[k] - vs[0].0[k]).abs() < 1e-6)).unwrap();
            let face = match (axis, vs[0].0[axis] > 0.5) {
                (1, false) => 0,
                (1, true) => 1,
                (2, false) => 2,
                (2, true) => 3,
                (0, false) => 4,
                _ => 5,
            };
            let (left, up) = BlockRenderer::<Cells>::ctm_face_axes(face);
            let dot = |v: &[f64; 3], d: (i32, i32, i32)| (v[0] - 0.5) * d.0 as f64 + (v[1] - 0.5) * d.1 as f64 + (v[2] - 0.5) * d.2 as f64;
            for v in &vs {
                // u_min is on the left edge, u_max on the right; v_min is the top
                assert_eq!(dot(&v.0, left) > 0.0, (v.1 - s.u_min()).abs() < 1e-6, "quad {qi} (face {face}): u runs the wrong way");
                assert!((v.1 - s.u_min()).abs() < 1e-6 || (v.1 - s.u_max()).abs() < 1e-6);
                assert_eq!(dot(&v.0, up) > 0.0, (v.2 - s.v_min()).abs() < 1e-6, "quad {qi} (face {face}): v runs the wrong way");
            }
        }
    }

    /// An atlas with `glass`, the red and blue stained glass sprites and their tiles, as stitched with `level` and `bp_stained_glass` on.
    fn stained_atlas(level: CtmLevel) -> Atlas {
        let mut names = vec!["glass".to_string(), "bp_glass_red".to_string(), "bp_glass_blue".to_string()];
        for base in ["glass", "bp_glass_red", "bp_glass_blue"] {
            names.extend(ctm::valid_keys().into_iter().map(|k| ctm::variant_name(base, k)));
        }
        names.push("glass_pane_top".into());
        names.push("missingno".into());
        let sprites = names.iter().enumerate().map(|(i, n)| Sprite::test_sprite_uv(n, (i as i32 % 21) * 3, (i as i32 / 21) * 3, 2, 64, 64)).collect();
        let mut a = Atlas::test_atlas(64, 64, sprites);
        a.ctm = level;
        a
    }

    fn stained_on() -> mc_backports::Backports {
        mc_backports::Backports::none().with(mc_backports::Feature::StainedGlass, true)
    }

    /// The sprite name of the face `face` of the block `id` at (x, 0, 0..) of `w`.
    fn face_name(w: &Coloured, a: &Atlas, b: mc_backports::Backports, id: i32, (x, y, z): (i32, i32, i32), face: i32) -> String {
        let c = colors();
        let r = BlockRenderer::new(w, a, &c, true, 0);
        mc_core::bp_ext::render::scoped(b, || r.sprite_world(id, x, y, z, face).name.clone())
    }

    #[test]
    fn a_wall_of_stained_glass_gets_the_joined_tiles_of_its_colour() {
        let a = stained_atlas(CtmLevel::Glass);
        // a 2 x 2 wall of red in the z = 0 plane, seen from the north: left +x, up +y
        let red = |x, y| ((x, y, 0), 201, 14);
        let w = world_of(&[red(0, 0), red(1, 0), red(0, 1), red(1, 1)]);
        let tile = |k: u8| ctm::variant_name("bp_glass_red", k);
        assert_eq!(face_name(&w, &a, stained_on(), 201, (0, 0, 0), 2), tile(ctm::LEFT | ctm::UP));
        assert_eq!(face_name(&w, &a, stained_on(), 201, (1, 1, 0), 2), tile(ctm::RIGHT | ctm::DOWN));
        // the west face of the wall's lower block: only the block above joins it in its plane
        assert_eq!(face_name(&w, &a, stained_on(), 201, (0, 0, 0), 4), tile(ctm::UP));
        // red next to blue does not join
        let w = world_of(&[((0, 0, 0), 201, 14), ((1, 0, 0), 201, 11)]);
        assert_eq!(face_name(&w, &a, stained_on(), 201, (0, 0, 0), 2), "bp_glass_red");
        assert_eq!(face_name(&w, &a, stained_on(), 201, (1, 0, 0), 2), "bp_glass_blue");
        // clear glass next to red does not join, either way round
        let w = world_of(&[((0, 0, 0), 201, 14), ((1, 0, 0), 20, 0)]);
        assert_eq!(face_name(&w, &a, stained_on(), 201, (0, 0, 0), 2), "bp_glass_red");
        assert_eq!(face_name(&w, &a, stained_on(), 20, (1, 0, 0), 2), "glass");
        // a stained pane in the same cell is not stained glass
        let w = world_of(&[((0, 0, 0), 201, 14), ((1, 0, 0), 202, 14)]);
        assert_eq!(face_name(&w, &a, stained_on(), 201, (0, 0, 0), 2), "bp_glass_red");
    }

    #[test]
    fn stained_glass_keeps_the_old_look_with_either_switch_off() {
        let w = world_of(&[((0, 0, 0), 201, 14), ((1, 0, 0), 201, 14)]);
        // connected textures off (an atlas without the tiles)
        let a = stained_atlas(CtmLevel::Off);
        assert_eq!(face_name(&w, &a, stained_on(), 201, (0, 0, 0), 2), "bp_glass_red");
        // connected textures on, bp_stained_glass off
        let a = stained_atlas(CtmLevel::GlassPanes);
        assert_eq!(face_name(&w, &a, mc_backports::Backports::none(), 201, (0, 0, 0), 2), "bp_glass_red");
        // both on
        assert_eq!(face_name(&w, &a, stained_on(), 201, (0, 0, 0), 2), ctm::variant_name("bp_glass_red", ctm::LEFT));
    }

    #[test]
    fn the_wall_quads_of_a_stained_pane_join_their_own_colour_only() {
        let a = stained_atlas(CtmLevel::GlassPanes);
        let c = colors();
        let quads = |w: &Coloured, x: i32| {
            let mut r = BlockRenderer::new(w, &a, &c, true, 0);
            r.tess.begin();
            mc_core::bp_ext::render::scoped(stained_on(), || assert!(r.tesselate_in_world(202, x, 0, 0)));
            let mut m = used(&a, &r.tess.take().data);
            m.retain(|k, _| k.starts_with("bp_glass_red") || k.starts_with("bp_glass_blue"));
            m
        };
        let tile = |k: u8| ctm::variant_name("bp_glass_red", k);
        // three red panes: the middle one is joined on both sides
        let w = world_of(&[((0, 0, 0), 202, 14), ((1, 0, 0), 202, 14), ((2, 0, 0), 202, 14)]);
        assert_eq!(quads(&w, 1), [(tile(3), 8)].into_iter().collect(), "{:?}", quads(&w, 1));
        // red, blue, red: nothing joins
        let w = world_of(&[((0, 0, 0), 202, 14), ((1, 0, 0), 202, 11), ((2, 0, 0), 202, 14)]);
        assert_eq!(quads(&w, 0), [("bp_glass_red".to_string(), 12)].into_iter().collect(), "{:?}", quads(&w, 0));
        // a red pane beside a clear one: nothing joins
        let w = world_of(&[((0, 0, 0), 202, 14), ((1, 0, 0), 102, 0)]);
        assert_eq!(quads(&w, 0), [("bp_glass_red".to_string(), 12)].into_iter().collect(), "{:?}", quads(&w, 0));
    }

    /// The vertices the water cell at the origin draws with `neighbour` east of it (`clear`: the option `clear_glass_water`).
    fn water_vertices(neighbour: i32, clear: bool) -> i32 {
        let (a, c) = (atlas(CtmLevel::Off), colors());
        let w = Cells([((0, 0, 0), 9), ((1, 0, 0), neighbour)].into_iter().filter(|&(_, id)| id != 0).collect());
        let mut r = BlockRenderer::new(&w, &a, &c, true, 0);
        r.clear_glass = clear;
        r.tess.begin();
        r.tesselate_in_world(9, 0, 0, 0);
        r.tess.take().vertex_count
    }

    #[test]
    fn water_draws_no_face_against_glass_with_clear_glass_water_and_all_of_them_without() {
        let air = water_vertices(0, true);
        // (a water cell beside air: its six faces less none the other water cell hides)
        assert!(air > 0);
        // the option on: the face towards a glass cube or a stained glass cube is left out (four vertices)
        assert_eq!(water_vertices(20, true), air - 4, "glass");
        assert_eq!(water_vertices(201, true), air - 4, "stained glass");
        // off is 1.6.4's: the water draws against the glass as against air
        assert_eq!(water_vertices(20, false), air);
        assert_eq!(water_vertices(201, false), air);
        // other neighbours are as before with the option on: stone hides the face, ice hides the side, a pane does not (it is no cube), water hides it
        assert_eq!(water_vertices(1, true), air - 4, "stone");
        assert_eq!(water_vertices(79, true), air - 4, "ice: 1.6.4 hides the water's side against it");
        assert_eq!(water_vertices(102, true), air, "a pane");
        assert_eq!(water_vertices(202, true), air, "a stained pane");
        assert_eq!(water_vertices(9, true), air - 4, "water");
    }

    #[test]
    fn the_connected_textures_switch_on_joins_stained_glass_and_panes_too() {
        // "on" (the default of `connected_textures`, and what every old value but off reads as) is the level of glass, stained glass, panes and bars
        let on = crate::gfx_options::GfxOptions::default().connected_textures;
        assert_eq!(on, CtmLevel::GlassPanes);
        let a = stained_atlas(on);
        let w = world_of(&[((0, 0, 0), 201, 14), ((1, 0, 0), 201, 14)]);
        let tile = |k: u8| ctm::variant_name("bp_glass_red", k);
        assert_eq!(face_name(&w, &a, stained_on(), 201, (0, 0, 0), 2), tile(ctm::LEFT));
        // the pane's walls take the tiles at this level as well (see the_wall_quads_of_a_stained_pane_join_their_own_colour_only)
        assert!(on >= CtmLevel::GlassPanes && on >= CtmLevel::Glass);
    }

    #[test]
    fn the_atlas_makes_tiles_for_each_stained_colour() {
        let bases = ctm::bases();
        assert_eq!(bases.len(), 18);
        assert!(bases.contains(&("bp_glass_red", CtmLevel::Glass)) && bases.contains(&("bp_glass_white", CtmLevel::Glass)));
        assert_eq!(bases.iter().filter(|b| b.0.starts_with("bp_glass_")).count(), 16);
    }

    #[test]
    fn a_wither_rose_in_a_flower_pot_draws_its_cross_with_the_backport() {
        // the pot (140) with an empty pot (meta 0) and with a wither rose (meta 12): the rose's cross is 16 vertices more, with the switch on
        let none = mc_backports::Backports::none();
        let rose_on = none.with(mc_backports::Feature::WitherRose, true);
        let (_, _, empty) = mesh_of(&world_of(&[((0, 0, 0), 140, 0)]), 140, rose_on);
        let (_, _, rose) = mesh_of(&world_of(&[((0, 0, 0), 140, 12)]), 140, rose_on);
        assert_eq!(rose, empty + 16, "the cross of the rose in the pot ({empty} empty, {rose} with the rose)");
        // with the switch off, metadata 12 is an empty pot as in 1.6.4: the same quads as metadata 0
        let (_, _, off) = mesh_of(&world_of(&[((0, 0, 0), 140, 12)]), 140, none);
        assert_eq!(off, empty, "no rose with the switch off");
    }

    /// The face culling of the translucent sort's fix: stained glass and stained panes hide the faces between two of one colour only.
    #[test]
    fn stained_glass_and_panes_hide_faces_against_their_own_colour_only() {
        let stained = stained_on();
        let count = |w: &Coloured, id: i32| quads_of(w, id, stained).len();
        assert_eq!(count(&world_of(&[((0, 0, 0), 201, 14)]), 201), 6);
        // red beside red: the face between them is not drawn; red beside blue: it is
        assert_eq!(count(&world_of(&[((0, 0, 0), 201, 14), ((1, 0, 0), 201, 14)]), 201), 5);
        assert_eq!(count(&world_of(&[((0, 0, 0), 201, 14), ((1, 0, 0), 201, 11)]), 201), 6);
        assert_eq!(count(&world_of(&[((0, 0, 0), 201, 14), ((0, 1, 0), 201, 14), ((0, 0, 1), 201, 14)]), 201), 4);
        // clear glass keeps 1.6.4's rule: any glass hides the face
        let clear = |w: &Coloured| quads_of(w, 20, stained).len();
        assert_eq!(clear(&world_of(&[((0, 0, 0), 20, 0), ((1, 0, 0), 20, 0)])), 5);
        // panes stacked: the strips between two of one colour are left out, between two colours they are drawn
        let pane = count(&world_of(&[((0, 0, 0), 202, 14)]), 202);
        let same = count(&world_of(&[((0, 0, 0), 202, 14), ((0, 1, 0), 202, 14)]), 202);
        let other = count(&world_of(&[((0, 0, 0), 202, 14), ((0, 1, 0), 202, 11)]), 202);
        assert!(same < pane, "{same} {pane}");
        assert_eq!(other, pane);
    }

    /// The translucent sort culls the back faces of the translucent layer: every quad of a lone stained glass block, stained pane, ice block and water
    /// cell must face away from the block's middle (counter-clockwise seen from outside, as the opaque cubes' quads).
    #[test]
    fn translucent_blocks_wind_their_quads_to_face_outwards() {
        let stained = stained_on();
        let outwards = |qs: Vec<[[f64; 3]; 4]>, what: &str| {
            assert!(!qs.is_empty(), "{what}");
            for q in qs {
                let (e1, e2) = ([q[1][0] - q[0][0], q[1][1] - q[0][1], q[1][2] - q[0][2]], [q[2][0] - q[0][0], q[2][1] - q[0][1], q[2][2] - q[0][2]]);
                let n = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
                let c = [0, 1, 2].map(|a| q.iter().map(|v| v[a]).sum::<f64>() / 4.0 - 0.5);
                assert!(n[0] * c[0] + n[1] * c[1] + n[2] * c[2] > 0.0, "{what}: the quad {q:?} faces inwards");
            }
        };
        for id in [201, 202, 79] {
            outwards(quads_of(&world_of(&[((0, 0, 0), id, 3)]), id, stained), &format!("block {id}"));
        }
        let (a, c) = (atlas(CtmLevel::Off), colors());
        let w = Cells([((0, 0, 0), 9)].into_iter().collect());
        let mut r = BlockRenderer::new(&w, &a, &c, true, 0);
        r.tess.begin();
        assert!(r.tesselate_in_world(9, 0, 0, 0));
        let data = r.tess.take().data;
        let p = |v: &[u32]| [f32::from_bits(v[0]) as f64, f32::from_bits(v[1]) as f64, f32::from_bits(v[2]) as f64];
        outwards(data.chunks(32).map(|q| [p(&q[0..8]), p(&q[8..16]), p(&q[16..24]), p(&q[24..32])]).collect(), "water");
    }

    /// An atlas with `iron_bars`, its 47 tiles, `glass_pane_top` and `missingno`, as stitched with `level`.
    fn bars_atlas(level: CtmLevel) -> Atlas {
        let mut names = vec!["iron_bars".to_string()];
        names.extend(ctm::valid_keys().into_iter().map(|k| ctm::variant_name("iron_bars", k)));
        names.push("glass_pane_top".into());
        names.push("missingno".into());
        let sprites = names.iter().enumerate().map(|(i, n)| Sprite::test_sprite_uv(n, (i as i32 % 16) * 4, (i as i32 / 16) * 4, 4, 64, 64)).collect();
        let mut a = Atlas::test_atlas(64, 64, sprites);
        a.ctm = level;
        a
    }

    /// The iron bars tiles the wall quads of the bars (id 101) of `cells` ((x, y, z), id) at `at` use, with the vertices each has (the top and bottom
    /// strips use the plain `iron_bars` sprite and are left out), meshed with the pane post switch `post`.
    fn bars_tiles(level: CtmLevel, cells: &[((i32, i32, i32), i32)], at: (i32, i32, i32), post: bool) -> std::collections::BTreeMap<String, usize> {
        let (a, c) = (bars_atlas(level), colors());
        let w = world_of(&cells.iter().map(|&(p, id)| (p, id, 0)).collect::<Vec<_>>());
        let mut r = BlockRenderer::new(&w, &a, &c, true, 0);
        r.tess.begin();
        let b = mc_backports::Backports::none().with(mc_backports::Feature::PanePost, post);
        mc_core::bp_ext::render::scoped(b, || assert!(r.tesselate_in_world(101, at.0, at.1, at.2)));
        let mut m = used(&a, &r.tess.take().data);
        m.retain(|k, _| k.contains("_ctm_"));
        m
    }

    fn tile(k: u8) -> String {
        ctm::variant_name("iron_bars", k)
    }

    /// CTM-BARS: a column of iron bars standing free (posts) is one column: each block's four sides take the tile with its up / down sides joined.
    #[test]
    fn a_column_of_bar_posts_is_joined_up_and_down() {
        let col: Vec<_> = (0..3).map(|y| ((0, y, 0), 101)).collect();
        assert_eq!(bars_tiles(CtmLevel::GlassPanes, &col, (0, 1, 0), true), [(tile(ctm::UP | ctm::DOWN), 16)].into_iter().collect());
        assert_eq!(bars_tiles(CtmLevel::GlassPanes, &col, (0, 0, 0), true), [(tile(ctm::UP), 16)].into_iter().collect());
        assert_eq!(bars_tiles(CtmLevel::GlassPanes, &col, (0, 2, 0), true), [(tile(ctm::DOWN), 16)].into_iter().collect());
        // a lone post, or the option off: the plain sprite
        assert!(bars_tiles(CtmLevel::GlassPanes, &col[..1], (0, 0, 0), true).is_empty());
        assert!(bars_tiles(CtmLevel::Off, &col, (0, 1, 0), true).is_empty());
    }

    /// CTM-BARS: a column of bars in the gap of a stone wall (arms to both sides) is joined up and down on both of its wall quads' faces.
    #[test]
    fn a_column_of_bars_in_a_wall_gap_is_joined_up_and_down() {
        let mut cells: Vec<((i32, i32, i32), i32)> = (0..3).map(|y| ((0, y, 0), 101)).collect();
        cells.extend((0..3).flat_map(|y| [((-1, y, 0), 1), ((1, y, 0), 1)]));
        for post in [false, true] {
            assert_eq!(bars_tiles(CtmLevel::GlassPanes, &cells, (0, 1, 0), post), [(tile(ctm::UP | ctm::DOWN), 8)].into_iter().collect(), "post {post}");
            assert_eq!(bars_tiles(CtmLevel::GlassPanes, &cells, (0, 2, 0), post), [(tile(ctm::DOWN), 8)].into_iter().collect(), "post {post}");
        }
    }

    /// CTM-BARS: a run of bars along x is joined left and right (the tile's left edge is where the quad's u_min is), a run of two high up and down too,
    /// and the corner of an L joins each plane's arm.
    #[test]
    fn a_run_of_bars_and_its_corner_are_joined_along_the_run() {
        let run: Vec<_> = (0..3).map(|x| ((x, 0, 0), 101)).collect();
        assert_eq!(bars_tiles(CtmLevel::GlassPanes, &run, (1, 0, 0), true), [(tile(ctm::LEFT | ctm::RIGHT), 8)].into_iter().collect());
        assert_eq!(bars_tiles(CtmLevel::GlassPanes, &run, (0, 0, 0), true), [(tile(ctm::RIGHT), 4), (tile(ctm::LEFT), 4)].into_iter().collect());
        // two rows: the middle of the lower row joins on three sides
        let wall: Vec<_> = (0..3).flat_map(|x| (0..2).map(move |y| ((x, y, 0), 101))).collect();
        assert_eq!(bars_tiles(CtmLevel::GlassPanes, &wall, (1, 0, 0), true), [(tile(ctm::LEFT | ctm::RIGHT | ctm::UP), 8)].into_iter().collect());
        // the L: bars at (0,0,0), (1,0,0) and (0,0,1): the corner has an east arm and a south arm, each joined along its run
        let l = [((0, 0, 0), 101), ((1, 0, 0), 101), ((0, 0, 1), 101)];
        assert_eq!(bars_tiles(CtmLevel::GlassPanes, &l, (0, 0, 0), true), [(tile(ctm::RIGHT), 8), (tile(ctm::LEFT), 8)].into_iter().collect());
    }

    /// CTM-BARS: clear glass panes in a column are joined too (the post), and the pane's tiles are the glass tiles.
    #[test]
    fn a_column_of_glass_pane_posts_takes_the_glass_tiles() {
        let (a, c) = (atlas(CtmLevel::GlassPanes), colors());
        let w = world_of(&(0..3).map(|y| ((0, y, 0), 102, 0)).collect::<Vec<_>>());
        let mut r = BlockRenderer::new(&w, &a, &c, true, 0);
        r.tess.begin();
        let b = mc_backports::Backports::none().with(mc_backports::Feature::PanePost, true);
        mc_core::bp_ext::render::scoped(b, || assert!(r.tesselate_in_world(102, 0, 1, 0)));
        let mut m = used(&a, &r.tess.take().data);
        m.retain(|k, _| k.starts_with("glass") && k != "glass_pane_top");
        assert_eq!(m, [(ctm::variant_name("glass", ctm::UP | ctm::DOWN), 16)].into_iter().collect());
    }

    /// The highest y of the vertices of the button (`id` 143) of metadata `meta`, with the backports `b` and the world's mounts flag.
    fn button_top(meta: i32, b: mc_backports::Backports, mounts: bool) -> f64 {
        let w = world_of(&[((0, 0, 0), 143, meta)]);
        let q = mc_core::bp_ext::render::scoped_mounts_used(mounts, || quads_of(&w, 143, b));
        q.iter().flat_map(|q| q.iter().map(|v| v[1])).fold(f64::MIN, f64::max)
    }

    #[test]
    fn a_floor_button_of_a_world_that_had_one_stays_flat_with_the_switch_off() {
        let none = mc_backports::Backports::none();
        let on = none.with(mc_backports::Feature::FloorButtons, true);
        // metadata 5: a button on the floor, 0.125 high; with no floor buttons in the world and the switch off it is 1.6.4's default box (0.625 high)
        assert!((button_top(5, on, false) - 0.125).abs() < 1e-6);
        assert!((button_top(5, none, true) - 0.125).abs() < 1e-6, "the world has floor buttons: drawn flat, switch off");
        assert!((button_top(5, none, false) - 0.625).abs() < 1e-6, "no floor buttons in the world: 1.6.4's");
        // a ceiling button (metadata 7) hangs from the top; a wall button (1) does not care
        assert!((button_top(7, none, true) - 1.0).abs() < 1e-6);
        assert!((button_top(1, none, true) - 0.625).abs() < 1e-6 && (button_top(1, none, false) - 0.625).abs() < 1e-6);
    }
}
