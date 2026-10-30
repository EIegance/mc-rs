//! The new-block base of the backports on the client (BP-10; the game side is `mc_core::bp_ext::blocks`): how a backport block is drawn (its render row,
//! its sprites), how its item looks in a slot and in the 3D hand, where the creative inventory lists it and what it is called.
//!
//! **Textures**: a block's sprites are atlas names `bp_<...>` (the manifest's `textures/blocks/bp_<...>.png`). While the block's switch is on, the block atlas
//! holds each one - the file of the backports' folder (`vendor-private/backports`), or else the manifest's fallback made of a vanilla sprite
//! ([`crate::backport::block_sprites`]). With the switch off the atlas is the vanilla one and the name is an *alias* of the fallback's vanilla sprite
//! ([`aliases`]: no new pixels, the same index), so a block a world already has still draws, in its vanilla look. The renderers (OpenGL and Vulkan) both
//! take the atlas image and the meshes from this one atlas and mesher, so a texture lands in both.
//!
//! Adding a block: its render row in [`SPECS`] (copy a vanilla row, replace the faces that differ), its sprites in [`SPRITES`] (and the manifest row), its
//! item and 3D item in [`item_gui`] / [`block_gui`], its creative place in [`creative_after`], its name in [`lang_default`].

use crate::block_render_table::{self as table, BlockRender};
use crate::item_gui_table::{BlockGui, Entry, ItemGui};
use mc_backports::Backports;
use std::sync::OnceLock;

/// A sprite index of a [`BlockRender`] at or above this names a backport sprite ([`SPRITES`]), below it the vanilla `SPRITE_NAMES`.
pub const SPRITE_BASE: u16 = 0x8000;

/// The backport sprites a block draws with: the atlas name, which is also the manifest file `textures/blocks/<name>.png`.
pub static SPRITES: [&str; 1] = ["bp_daylight_detector_inverted_top"];

/// The name of the backport sprite behind a [`BlockRender`] sprite index (`SPRITE_BASE + n`).
pub fn sprite_name(i: u16) -> Option<&'static str> {
    SPRITES.get(usize::from(i.checked_sub(SPRITE_BASE)?)).copied()
}

/// The index that names the backport sprite `name` in a [`BlockRender`].
fn sprite_index(name: &str) -> u16 {
    SPRITE_BASE + SPRITES.iter().position(|s| *s == name).expect("a name of SPRITES") as u16
}

/// One block's render row: the vanilla row it copies and the faces (0 bottom, 1 top, 2..5 sides) it draws with another sprite.
struct Spec {
    id: i32,
    like: i32,
    faces: &'static [(usize, &'static str)],
}

static SPECS: [Spec; 1] = [Spec { id: 205, like: 151, faces: &[(1, "bp_daylight_detector_inverted_top")] }];

fn rows() -> &'static [(i32, BlockRender)] {
    static R: OnceLock<Vec<(i32, BlockRender)>> = OnceLock::new();
    R.get_or_init(|| {
        SPECS
            .iter()
            .map(|s| {
                let base = table::by_id(s.like).expect("the vanilla row a backport block copies");
                let mut sprites = base.sprites;
                for (face, name) in s.faces {
                    for meta in sprites.iter_mut() {
                        meta[*face] = sprite_index(name);
                    }
                }
                (s.id, BlockRender { render_type: base.render_type, render_layer: base.render_layer, is_cube: base.is_cube, solid_render: base.solid_render, shape: base.shape, sprites })
            })
            .collect()
    })
}

/// The render row of a block id: the original's table, else a backport block's. (Every caller that used `block_render_table::by_id` asks this.)
#[inline]
pub fn render(id: i32) -> Option<&'static BlockRender> {
    table::by_id(id).or_else(|| if mc_core::bp_ext::blocks::in_range(id) { rows().iter().find(|r| r.0 == id).map(|r| &r.1) } else { None })
}

/// `(name, vanilla sprite)` of every backport sprite that has no file or switch behind it: the atlas indexes the name as the vanilla sprite of the
/// manifest's fallback, so a block of a world whose switch is off draws as its vanilla look (and a missing file never reaches `missingno`).
pub fn aliases() -> Vec<(&'static str, String)> {
    SPRITES
        .iter()
        .filter_map(|name| {
            let dest = format!("textures/blocks/{name}.png");
            let e = mc_backports::assets::manifest().iter().find(|e| e.dest == dest)?;
            match &e.fallback {
                mc_backports::assets::Fallback::Sprite(s) | mc_backports::assets::Fallback::Tint { sprite: s, .. } => Some((*name, s.clone())),
                _ => None,
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------------------------- items

const TINT: [i32; 2] = [0xffffffu32 as i32, 0x0u32 as i32];

/// The inverted daylight detector as an item (the daylight detector's, with another name and its top).
pub static INVERTED_DETECTOR_GUI: ItemGui = ItemGui {
    id: 205,
    meta: 0,
    ench: None,
    rarity: 15,
    glint: false,
    atlas: 0,
    is_3d: true,
    layered: false,
    sprite: [Some("bp_daylight_detector_inverted_top"), None],
    tint: TINT,
    max_size: 64,
    max_damage: 0,
    tooltip: &["\u{e000}tile.bp.invertedDaylightDetector.name\u{e001}\u{e004}"],
};

/// ... and as a 3D block in the hand and in a slot.
pub static INVERTED_DETECTOR_BLOCK_GUI: BlockGui = BlockGui {
    id: 205,
    meta: 0,
    render_type: 0,
    color: 0xffffffu32 as i32,
    bounds: [0.0, 0.0, 0.0, 1.0, 0.375, 1.0],
    sprites_meta: [Some("daylight_detector_side"), Some("bp_daylight_detector_inverted_top"), Some("daylight_detector_side"), Some("daylight_detector_side"), Some("daylight_detector_side"), Some("daylight_detector_side")],
    sprites: [Some("daylight_detector_side"), Some("bp_daylight_detector_inverted_top"), Some("daylight_detector_side"), Some("daylight_detector_side"), Some("daylight_detector_side"), Some("daylight_detector_side")],
};

/// The item entry of a backport block id (always: an item in an inventory outlives its switch).
pub fn item_gui(id: i32) -> Option<&'static ItemGui> {
    (id == 205).then_some(&INVERTED_DETECTOR_GUI)
}

/// The 3D block entry of a backport block id.
pub fn block_gui(id: i32) -> Option<&'static BlockGui> {
    (id == 205).then_some(&INVERTED_DETECTOR_BLOCK_GUI)
}

/// English text for the keys of the backport blocks (1.6.4's language file has none).
pub fn lang_default(key: &str) -> Option<&'static str> {
    match key {
        "tile.bp.invertedDaylightDetector.name" => Some("Inverted Daylight Sensor"),
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------------------------- creative inventory

/// Where the creative inventory lists a backport block: `(tab, after this entry, entry)`. Tab 2 is Redstone and 5 the search (`item_gui_table::TABS`); the
/// block follows its vanilla sibling.
const CREATIVE: [(i32, Entry, Entry); 2] = [(2, (151, 0, None), (205, 0, None)), (5, (151, 0, None), (205, 0, None))];

/// The creative list of `tab` with the backport blocks whose switch is on, each after its vanilla sibling (appended when the sibling is not in the list).
pub fn creative_after(b: Backports, tab: i32, list: &mut Vec<Entry>) {
    for (t, after, entry) in CREATIVE {
        if t != tab || !mc_core::bp_ext::blocks::in_creative(b, entry.0) {
            continue;
        }
        match list.iter().position(|e| *e == after) {
            Some(i) => list.insert(i + 1, entry),
            None => list.push(entry),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_backports::Feature;

    #[test]
    fn the_render_row_is_the_detectors_with_the_inverted_top() {
        let (n, i) = (table::by_id(151).unwrap(), render(205).expect("a row for the inverted detector"));
        assert!(table::by_id(205).is_none(), "the generated table is the original's");
        assert_eq!((n.render_type, n.render_layer, n.is_cube, n.solid_render, n.shape), (i.render_type, i.render_layer, i.is_cube, i.solid_render, i.shape));
        for meta in 0..16 {
            assert_eq!(i.sprite(0, meta), Some("daylight_detector_side"));
            assert_eq!(i.sprite(1, meta), Some("bp_daylight_detector_inverted_top"));
            for face in 2..6 {
                assert_eq!(i.sprite(face, meta), n.sprite(face, meta));
            }
        }
        assert!(render(206).is_none());
        assert_eq!(render(151).map(|r| r as *const _), table::by_id(151).map(|r| r as *const _), "a vanilla id is the original's row");
        assert_eq!(sprite_name(SPRITE_BASE + 1), None);
        assert_eq!(sprite_name(5), None);
    }

    #[test]
    fn every_sprite_of_a_row_is_a_listed_backport_sprite_with_a_manifest_row_and_a_fallback() {
        for r in rows() {
            for meta in &r.1.sprites {
                for &i in meta {
                    if i >= SPRITE_BASE {
                        assert!(sprite_name(i).is_some(), "{i}");
                    }
                }
            }
        }
        let al = aliases();
        assert_eq!(al.len(), SPRITES.len(), "every sprite has a manifest fallback");
        assert_eq!(al[0], ("bp_daylight_detector_inverted_top", "daylight_detector_top".to_string()));
        // the fallback names a sprite of the vanilla atlas
        assert!(crate::block_render_table::ATLAS_SPRITES.contains(&"daylight_detector_top"));
    }

    #[test]
    fn the_creative_inventory_lists_the_block_after_its_sibling_only_with_the_switch_on() {
        let on = Backports::none().with(Feature::InvertedDetector, true);
        let redstone = crate::item_gui_table::TABS[2].items;
        let mut off = redstone.to_vec();
        creative_after(Backports::none(), 2, &mut off);
        assert_eq!(off, redstone, "off: 1.6.4's list");
        let mut l = redstone.to_vec();
        creative_after(on, 2, &mut l);
        let at = l.iter().position(|e| *e == (151, 0, None)).unwrap();
        assert_eq!(l[at + 1], (205, 0, None));
        assert_eq!(l.len(), redstone.len() + 1);
        let mut search = crate::item_gui_table::SEARCH.to_vec();
        creative_after(on, 5, &mut search);
        assert!(search.contains(&(205, 0, None)));
        // not in the other tabs
        let mut other = crate::item_gui_table::TABS[0].items.to_vec();
        creative_after(on, 0, &mut other);
        assert_eq!(other.len(), crate::item_gui_table::TABS[0].items.len());
        // only its own switch
        let mut wrong = redstone.to_vec();
        creative_after(Backports::none().with(Feature::Sponge, true), 2, &mut wrong);
        assert_eq!(wrong, redstone);
    }

    #[test]
    fn the_item_has_a_name_a_gui_entry_and_a_3d_block() {
        assert_eq!(item_gui(205).map(|g| g.id), Some(205));
        assert_eq!(block_gui(205).map(|g| g.sprites[1]), Some(Some("bp_daylight_detector_inverted_top")));
        assert!(item_gui(151).is_none() && block_gui(206).is_none());
        let lang = crate::lang::Lang::load(b"");
        assert_eq!(lang.translate("tile.bp.invertedDaylightDetector.name"), "Inverted Daylight Sensor");
        // the pick gives the normal detector (modern: one block with a state)
        assert_eq!(crate::pick_block::pick_item(205, 0), 151);
    }
}
