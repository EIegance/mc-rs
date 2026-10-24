//! EXT-CTM: the mesher with a resource pack's connected-texture rules (`testdata/ctm_pack`): which sprite each kind of rule gives a face.

use super::*;
use crate::block_render_table::ATLAS_SPRITES;
use crate::ctm_pack::{self, CTM_INDEX};
use std::collections::{BTreeSet, HashMap};

/// A world of a few cells (block ids and metadata); every other cell is air.
#[derive(Default)]
struct Cells(HashMap<(i32, i32, i32), (i32, i32)>);

impl Cells {
    fn of(id: i32, cells: &[(i32, i32, i32)]) -> Cells {
        Cells(cells.iter().map(|&c| (c, (id, 0))).collect())
    }
}

impl BlockView for Cells {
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

fn colors() -> Colormaps {
    Colormaps { grass: vec![0xFFFFFF; 65536], foliage: vec![0xFFFFFF; 65536] }
}

/// The atlas of the test pack: every sprite of the blocks' atlas (4 x 4 cells) and the pack's tiles, as stitched with `level`.
fn atlas(level: crate::ctm::CtmLevel) -> Atlas {
    atlas_with(level, Vec::new())
}

/// [`atlas`] with more rules (their tiles are named by the rule: the sprites of the pack must have them).
fn atlas_with(level: crate::ctm::CtmLevel, extra: Vec<ctm_pack::Rule>) -> Atlas {
    let dir = tempfile::tempdir().unwrap();
    let mut res = crate::ctm_pack_load::tests::resources(dir.path());
    let (mut loaded, _) = crate::ctm_pack_load::load(&mut res);
    if !extra.is_empty() {
        let mut rules = loaded.pack.rules.clone();
        rules.extend(extra);
        loaded.pack = ctm_pack::PackCtm::new(rules);
    }
    let mut names: Vec<String> = ATLAS_SPRITES.iter().map(|n| n.to_string()).collect();
    names.extend(loaded.sprites.iter().map(|(n, _)| n.clone()));
    names.push("missingno".into());
    let sprites = names.iter().enumerate().map(|(i, n)| Sprite::test_sprite_uv(n, (i as i32 % 256) * 4, (i as i32 / 256) * 4, 4, 1024, 1024)).collect();
    let mut a = Atlas::test_atlas(1024, 1024, sprites);
    a.ctm = level;
    a.pack_ctm = Some(std::sync::Arc::new(loaded.pack));
    a
}

/// The name of the sprite of face `face` of the block `id` at (x, y, z).
fn name(w: &Cells, a: &Atlas, id: i32, x: i32, y: i32, z: i32, face: i32) -> String {
    let c = colors();
    BlockRenderer::new(w, a, &c, true, 0).sprite_world(id, x, y, z, face).name.clone()
}

fn tile(group: &str, i: usize) -> String {
    format!("ctm:optifine/ctm/{group}/{i}")
}

/// Cells (a, b) of the plane of a north face (z = 0): the texture's left is +x, its top +y.
fn plane(id: i32, cells: &[(i32, i32)]) -> Cells {
    Cells::of(id, &cells.iter().map(|&(a, b)| (a, b, 0)).collect::<Vec<_>>())
}

#[test]
fn ctm_glass_takes_the_47_tiles_by_its_neighbours_in_the_face_plane() {
    let a = atlas(crate::ctm::CtmLevel::Pack);
    // a row of three along x, seen from the north: the middle has both sides, the ends one
    let w = plane(20, &[(0, 0), (1, 0), (2, 0)]);
    assert_eq!(name(&w, &a, 20, 1, 0, 0, 2), tile("glass", CTM_INDEX[1 | 16] as usize));
    assert_eq!(name(&w, &a, 20, 0, 0, 0, 2), tile("glass", CTM_INDEX[1] as usize), "joined on the left");
    assert_eq!(name(&w, &a, 20, 2, 0, 0, 2), tile("glass", CTM_INDEX[16] as usize), "joined on the right");
    // the south face is the mirror image
    assert_eq!(name(&w, &a, 20, 0, 0, 0, 3), tile("glass", CTM_INDEX[16] as usize));
    // the top face of the row: the neighbours along x, with u along +x
    assert_eq!(name(&w, &a, 20, 1, 0, 0, 1), tile("glass", CTM_INDEX[1 | 16] as usize));
    // a lone block: tile 0
    let lone = plane(20, &[(0, 0)]);
    assert_eq!(name(&lone, &a, 20, 0, 0, 0, 2), tile("glass", 0));
    // a 3 x 3 wall: its middle is the fully connected tile 26, its corner an L
    let wall: Vec<(i32, i32)> = (0..3).flat_map(|x| (0..3).map(move |y| (x, y))).collect();
    let w = plane(20, &wall);
    assert_eq!(name(&w, &a, 20, 1, 1, 0, 2), tile("glass", 26));
    assert_eq!(name(&w, &a, 20, 2, 2, 0, 2), tile("glass", CTM_INDEX[16 | 4 | 8] as usize), "the top right block (the texture's left is +x): joined right and below, with the corner");
    // a pack rule wins over the built-in glass look even at level Glass
    let a = atlas(crate::ctm::CtmLevel::Glass);
    assert_eq!(name(&lone, &a, 20, 0, 0, 0, 2), tile("glass", 0));
}

#[test]
fn a_rule_is_for_its_blocks_only_and_a_pack_without_it_changes_nothing() {
    let a = atlas(crate::ctm::CtmLevel::Pack);
    // stone has only the fixed rule, for the top face
    let w = plane(1, &[(0, 0), (1, 0)]);
    assert_eq!(name(&w, &a, 1, 0, 0, 0, 2), "stone", "a side of stone is the original's");
    assert_eq!(name(&w, &a, 1, 0, 0, 0, 1), tile("fixedtop", 0), "the top of stone: the fixed tile");
    // dirt has no rule
    let w = plane(3, &[(0, 0)]);
    assert_eq!(name(&w, &a, 3, 0, 0, 0, 2), "dirt");
    // the same atlas without the rules' set: the vanilla sprite
    let mut b = atlas(crate::ctm::CtmLevel::Pack);
    b.pack_ctm = None;
    assert_eq!(name(&Cells::of(20, &[(0, 0, 0)]), &b, 20, 0, 0, 0, 2), "glass");
}

#[test]
fn horizontal_bookshelves_connect_on_the_sides_only() {
    let a = atlas(crate::ctm::CtmLevel::Pack);
    let w = plane(47, &[(0, 0), (1, 0), (2, 0)]);
    // seen from the north the texture's left is +x: the middle shelf is the middle tile, the west end joins on its left
    assert_eq!(name(&w, &a, 47, 1, 0, 0, 2), tile("shelf", 1));
    assert_eq!(name(&w, &a, 47, 0, 0, 0, 2), tile("shelf", 2), "joined on the left: the right end piece");
    assert_eq!(name(&w, &a, 47, 2, 0, 0, 2), tile("shelf", 0), "joined on the right: the left end piece");
    assert_eq!(name(&Cells::of(47, &[(0, 0, 0)]), &a, 47, 0, 0, 0, 2), tile("shelf", 3));
    // the top: the rule does not list it, the vertical+horizontal rule of the top and the bottom (no vertical neighbour: horizontal pieces 4 5 6)
    assert_eq!(name(&w, &a, 47, 1, 0, 0, 1), tile("vh", 5));
    // (on the top face the texture's left is -x)
    assert_eq!(name(&w, &a, 47, 0, 0, 0, 1), tile("vh", 4));
    assert_eq!(name(&w, &a, 47, 2, 0, 0, 1), tile("vh", 6));
}

#[test]
fn vertical_bricks_connect_up_and_down() {
    let a = atlas(crate::ctm::CtmLevel::Pack);
    let w = Cells::of(45, &[(0, 0, 0), (0, 1, 0), (0, 2, 0)]);
    assert_eq!(name(&w, &a, 45, 0, 1, 0, 2), tile("brick", 1));
    assert_eq!(name(&w, &a, 45, 0, 0, 0, 2), tile("brick", 0), "joined above: the bottom piece");
    assert_eq!(name(&w, &a, 45, 0, 2, 0, 2), tile("brick", 2));
    assert_eq!(name(&Cells::of(45, &[(0, 0, 0)]), &a, 45, 0, 0, 0, 5), tile("brick", 3));
}

#[test]
fn horizontal_plus_vertical_stone_bricks() {
    let a = atlas(crate::ctm::CtmLevel::Pack);
    let w = Cells::of(98, &[(0, 0, 0), (0, 1, 0)]);
    assert_eq!(name(&w, &a, 98, 0, 0, 0, 2), tile("hv", 4), "a column: the bottom block joins above");
    assert_eq!(name(&w, &a, 98, 0, 1, 0, 2), tile("hv", 6));
    let w = Cells::of(98, &[(0, 0, 0), (1, 0, 0)]);
    assert_eq!(name(&w, &a, 98, 0, 0, 0, 2), tile("hv", 2), "a row: horizontal first");
}

#[test]
fn top_sandstone_changes_the_sides_under_another_block_only() {
    let a = atlas(crate::ctm::CtmLevel::Pack);
    let w = Cells::of(24, &[(0, 0, 0), (0, 1, 0)]);
    assert_eq!(name(&w, &a, 24, 0, 0, 0, 2), tile("sandstone", 0), "a block above");
    assert_ne!(name(&w, &a, 24, 0, 1, 0, 2), tile("sandstone", 0), "nothing above: the original's side");
    assert_ne!(name(&w, &a, 24, 0, 0, 0, 1), tile("sandstone", 0), "the top face is not a side");
}

#[test]
fn repeat_planks_cycle_over_a_two_by_two_pattern() {
    let a = atlas(crate::ctm::CtmLevel::Pack);
    let w = Cells::of(5, &(0..4).flat_map(|x| (0..2).map(move |z| (x, 0, z))).collect::<Vec<_>>());
    let top = |x: i32, z: i32| name(&w, &a, 5, x, 0, z, 1);
    assert_eq!([top(0, 0), top(1, 0), top(2, 0), top(3, 0)], [tile("planks", 0), tile("planks", 1), tile("planks", 0), tile("planks", 1)]);
    assert_eq!([top(0, 1), top(1, 1)], [tile("planks", 2), tile("planks", 3)]);
    // (metadata 1 of planks is not listed: spruce planks keep their sprite)
    let mut spruce = Cells::of(5, &[(0, 0, 0)]);
    spruce.0.insert((0, 0, 0), (5, 1));
    assert_ne!(name(&spruce, &a, 5, 0, 0, 0, 1), tile("planks", 0));
}

#[test]
fn random_sand_follows_the_weights_and_does_not_change_between_calls() {
    let a = atlas(crate::ctm::CtmLevel::Pack);
    let cells: Vec<(i32, i32, i32)> = (0..40).flat_map(|x| (0..40).map(move |z| (x, 0, z))).collect();
    let w = Cells::of(12, &cells);
    let mut used = BTreeSet::new();
    for &(x, y, z) in &cells {
        let n = name(&w, &a, 12, x, y, z, 1);
        assert_eq!(n, name(&w, &a, 12, x, y, z, 1));
        used.insert(n);
    }
    assert_eq!(used, [tile("sand", 0), tile("sand", 2), tile("sand", 3)].into_iter().collect::<BTreeSet<_>>(), "weight 0 is never used");
}

#[test]
fn compact_cobblestone_uses_the_47_tiles_made_of_the_five() {
    let a = atlas(crate::ctm::CtmLevel::Pack);
    let w = plane(4, &[(0, 0), (1, 0)]);
    assert_eq!(name(&w, &a, 4, 0, 0, 0, 2), format!("ctm:optifine/ctm/cobble/cobble.properties#{}", CTM_INDEX[1]));
}

#[test]
fn a_pack_tile_is_not_used_for_a_forced_sprite() {
    // a piston's moving block draws with a forced sprite: no rule applies
    let a = atlas(crate::ctm::CtmLevel::Pack);
    let c = colors();
    let w = Cells::of(20, &[(0, 0, 0)]);
    let mut r = BlockRenderer::new(&w, &a, &c, true, 0);
    r.set_forced_sprite(Some(a.sprite("missingno")));
    // (`sprite_world` names the block's own sprite; the forced one is applied by the face tesselators, and no rule's tile is looked for)
    assert_eq!(r.sprite_world(20, 0, 0, 0, 2).name, "glass");
}

/// The sprites the wall quads of a pane at (x, 0, 0) use (all but the pane's own top sprite), with how many vertices each has.
fn pane_sprites(a: &Atlas, w: &Cells, x: i32) -> std::collections::BTreeMap<String, usize> {
    let c = colors();
    let mut r = BlockRenderer::new(w, a, &c, true, 0);
    r.tess.begin();
    assert!(r.tesselate_in_world(102, x, 0, 0));
    let data = r.tess.take().data;
    let mut m = std::collections::BTreeMap::new();
    for v in data.chunks(8) {
        let (u, vv) = (f32::from_bits(v[3]), f32::from_bits(v[4]));
        let s = a.sprites.iter().find(|s| s.u_min() <= u && u <= s.u_max() && s.v_min() <= vv && vv <= s.v_max()).unwrap();
        if s.name.starts_with("ctm:") || s.name == "glass" {
            *m.entry(s.name.clone()).or_insert(0) += 1;
        }
    }
    m
}

#[test]
fn a_pane_takes_the_rules_for_its_block_on_the_quads_of_its_plane() {
    let w = Cells::of(102, &[(0, 0, 0), (1, 0, 0), (2, 0, 0)]);
    // the pack has no rule for panes: a row of panes keeps the glass sprite
    let a = atlas(crate::ctm::CtmLevel::Pack);
    assert_eq!(pane_sprites(&a, &w, 1), [("glass".to_string(), 8)].into_iter().collect());
    // a rule for the pane block with the glass tiles: the quads take the tile of their own left and right
    let mut rule = ctm_pack::parse_rule("optifine/ctm/glass/pane.properties", "method=ctm\ntiles=0-46\nmatchBlocks=102\n").unwrap();
    rule.tiles = (0..47).map(|i| Some(tile("glass", i))).collect();
    let a = atlas_with(crate::ctm::CtmLevel::Pack, vec![rule]);
    assert_eq!(pane_sprites(&a, &w, 1), [(tile("glass", 2), 8)].into_iter().collect(), "both sides joined");
    // the west end has an east arm only: the front quad (left edge west) is joined on its right (tile 1), the back quad on its left (tile 3)
    assert_eq!(pane_sprites(&a, &w, 0), [(tile("glass", 1), 4), (tile("glass", 3), 4)].into_iter().collect());
    // a lone pane has nothing joined: the pack's tile 0
    let lone = Cells::of(102, &[(5, 0, 0)]);
    assert_eq!(pane_sprites(&a, &lone, 5), [(tile("glass", 0), 16)].into_iter().collect());
}

/// The directions of a face's texture (`ctm_face_axes`) are those the mesher lays the texture out with: on every face of a cube, the vertices on
/// the side `left` have the sprite's left edge, those on the side `up` its top edge.
#[test]
fn the_texture_axes_of_every_face_are_those_of_the_meshed_quads() {
    let a = atlas(crate::ctm::CtmLevel::Off);
    let c = colors();
    // (dirt: no rule of the pack is for it)
    let w = Cells::of(3, &[(0, 0, 0)]);
    let normals = ctm_pack::FACE_NORMALS;
    for face in 0..6usize {
        let mut r = BlockRenderer::new(&w, &a, &c, true, 0);
        r.tess.begin();
        assert!(r.tesselate_in_world(3, 0, 0, 0));
        let data = r.tess.take().data;
        let (left, up) = BlockRenderer::<Cells>::ctm_face_axes(face as i32);
        let n = normals[face];
        let mut seen = 0;
        // (the quads of 4 vertices: the one whose four vertices all lie in the face's plane is the face)
        for quad in data.chunks(8 * 4) {
            let pos = |v: &[u32]| [f32::from_bits(v[0]) - 0.5, f32::from_bits(v[1]) - 0.5, f32::from_bits(v[2]) - 0.5];
            let dot = |p: [f32; 3], d: (i32, i32, i32)| p[0] * d.0 as f32 + p[1] * d.1 as f32 + p[2] * d.2 as f32;
            if !quad.chunks(8).all(|v| (dot(pos(v), n) - 0.5).abs() < 1e-4) {
                continue;
            }
            for v in quad.chunks(8) {
                let p = pos(v);
                let s = a.sprites.iter().find(|s| s.name == "dirt").unwrap();
                let (u, vv) = ((f32::from_bits(v[3]) - s.u_min()) / (s.u_max() - s.u_min()), (f32::from_bits(v[4]) - s.v_min()) / (s.v_max() - s.v_min()));
                // (the half of the texture a vertex is on: 0 left / top, 1 right / bottom)
                assert!((dot(p, left) > 0.0) == (u < 0.5), "face {face}: vertex {p:?} u {u}");
                assert!((dot(p, up) > 0.0) == (vv < 0.5), "face {face}: vertex {p:?} v {vv}");
                seen += 1;
            }
        }
        assert_eq!(seen, 4, "face {face}");
    }
}
