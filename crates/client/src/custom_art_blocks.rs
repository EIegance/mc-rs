//! CUSTOM-ART slice A1 on the client (the game side is `mc_core::custom_art`): how the Easel and the Disc Lathe are drawn, how their items and the three art
//! items look in a slot, what the creative inventory lists and what the keys say in English.
//!
//! **Placeholder looks** (user answer 1): the two blocks are plain 16x16 cubes drawn with sprites 1.6.4 already has - the Easel in birch planks, the Disc
//! Writer as a jukebox with a note block's top - so no new texture file is needed until the user makes the real ones. The art items reuse the painting and
//! the record 13 sprites, tinted. When the real textures exist, they replace the names in [`easel_row`] / [`writer_row`] and the `sprite` fields below.

use crate::block_render_table::{self as table, BlockRender};
use crate::item_gui_table::{BlockGui, Entry, ItemGui};
use mc_core::custom_art::{BLANK_DISC, CUSTOM_DISC, CUSTOM_PAINTING, DISC_LATHE, EASEL};
use mc_core::custom_art::tag::{DiscLook, DiscTag};
use mc_core::sonar::SONAR;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

const WHITE: [i32; 2] = [0xffffffu32 as i32, 0x0u32 as i32];

/// The Easel's row: the planks' row (a full cube) with the user's easel faces (`vox_easel_*`: the sides, the top, the bottom; with `bp_vox_blocks` off or the file
/// missing they are birch planks, the manifest's fallback), whatever the facing (metadata 0..=3).
fn easel_row() -> (i32, BlockRender) {
    let base = table::by_id(5).expect("the planks' row");
    let (side, top, bottom) = (crate::backport_blocks::sprite_index("vox_easel_side"), crate::backport_blocks::sprite_index("vox_easel_top"), crate::backport_blocks::sprite_index("vox_easel_bottom"));
    (EASEL, BlockRender { render_type: base.render_type, render_layer: 0, is_cube: true, solid_render: true, shape: base.shape, sprites: [[bottom, top, side, side, side, side]; 16] })
}

/// The Disc Lathe's row: the jukebox's sides and bottom with the user's lathe top (`vox_lathe_top`; a note block's face as the fallback).
fn writer_row() -> (i32, BlockRender) {
    let base = table::by_id(84).expect("the jukebox's row");
    let mut sprites = base.sprites;
    for faces in sprites.iter_mut() {
        faces[1] = crate::backport_blocks::sprite_index("vox_lathe_top");
    }
    (DISC_LATHE, BlockRender { render_type: 0, render_layer: 0, is_cube: true, solid_render: true, shape: base.shape, sprites })
}

/// SPAWN-SONAR's block (placeholder look): a note block's sides with an iron block's top.
fn sonar_row() -> (i32, BlockRender) {
    let base = table::by_id(25).expect("the note block's row");
    let iron = table::by_id(42).expect("the iron block's row");
    let mut sprites = base.sprites;
    for faces in sprites.iter_mut() {
        faces[1] = iron.sprites[0][0];
    }
    (SONAR, BlockRender { render_type: 0, render_layer: 0, is_cube: true, solid_render: true, shape: base.shape, sprites })
}

fn rows() -> &'static [(i32, BlockRender)] {
    static R: OnceLock<Vec<(i32, BlockRender)>> = OnceLock::new();
    R.get_or_init(|| vec![easel_row(), writer_row(), sonar_row()])
}

/// The render row of an art block id (`None` for any other id).
pub fn render(id: i32) -> Option<&'static BlockRender> {
    if !mc_core::custom_art::is_block(id) && !mc_core::sonar::is_block(id) {
        return None;
    }
    rows().iter().find(|r| r.0 == id).map(|r| &r.1)
}

// ---------------------------------------------------------------------------------------------------------------- items

macro_rules! block_item {
    ($id:expr, $sprite:expr, $key:expr) => {
        ItemGui {
            id: $id,
            meta: 0,
            ench: None,
            rarity: 15,
            glint: false,
            atlas: 0,
            is_3d: true,
            layered: false,
            sprite: [Some($sprite), None],
            tint: WHITE,
            max_size: 64,
            max_damage: 0,
            tooltip: &[concat!("\u{e000}", $key, "\u{e001}\u{e004}")],
        }
    };
}

macro_rules! flat_item {
    ($id:expr, $sprite:expr, $tint:expr, $rarity:expr, $max:expr, $key:expr) => {
        ItemGui {
            id: $id,
            meta: 0,
            ench: None,
            rarity: $rarity,
            glint: false,
            atlas: 1,
            is_3d: false,
            layered: false,
            sprite: [Some($sprite), None],
            tint: [$tint as i32, 0],
            max_size: $max,
            max_damage: 0,
            tooltip: &[concat!("\u{e000}", $key, "\u{e001}\u{e004}")],
        }
    };
}

static EASEL_GUI: ItemGui = block_item!(EASEL, "vox_easel_top", "tile.ca.easel.name");
static LATHE_GUI: ItemGui = block_item!(DISC_LATHE, "vox_lathe_top", "tile.ca.discLathe.name");
static SONAR_GUI: ItemGui = block_item!(SONAR, "noteblock", "tile.ca.sonar.name");
static PAINTING_GUI: ItemGui = flat_item!(CUSTOM_PAINTING, "painting", 0xb0d8ffu32, 15, 64, "item.ca.customPainting.name");
static BLANK_GUI: ItemGui = flat_item!(BLANK_DISC, "record_13", 0x606060u32, 15, 64, "item.ca.blankDisc.name");

/// DISC-LOOK-VANILLA: the Custom Disc's entry for a look: two layers (`disc_texture`: the vanilla record with its label in colour A, untinted; then the label's
/// B group) the second tinted by dye B. Built once per (pattern, A, B) (at most 12 x 16 x 16 entries).
pub fn disc_gui_for(look: DiscLook) -> &'static ItemGui {
    static CACHE: OnceLock<Mutex<HashMap<DiscLook, &'static ItemGui>>> = OnceLock::new();
    let look = look.clamped();
    let mut cache = CACHE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    cache.entry(look).or_insert_with(|| {
        let (_, b) = look.rgb();
        let [la, lb] = crate::disc_texture::sprite_names(look);
        Box::leak(Box::new(ItemGui {
            id: CUSTOM_DISC,
            meta: 0,
            ench: None,
            rarity: 11,
            glint: false,
            atlas: 1,
            is_3d: false,
            layered: true,
            sprite: [Some(la), Some(lb)],
            tint: [0xFFFFFF, b as i32],
            max_size: 1,
            max_damage: 0,
            tooltip: &["\u{e000}item.ca.customDisc.name\u{e001}\u{e004}"],
        }))
    })
}

/// The entry of a Custom Disc stack: the look in its tag (the default look for a disc without one).
pub fn disc_gui(stack: &mc_core::item::ItemStack) -> &'static ItemGui {
    disc_gui_for(DiscTag::from_stack(stack).map(|t| t.look).unwrap_or_default())
}

/// ... and the two blocks as 3D items (bottom, top, north, south, west, east).
static EASEL_BLOCK_GUI: BlockGui = BlockGui {
    id: EASEL,
    meta: 0,
    render_type: 0,
    color: 0xffffffu32 as i32,
    bounds: [0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    sprites_meta: [Some("vox_easel_bottom"), Some("vox_easel_top"), Some("vox_easel_side"), Some("vox_easel_side"), Some("vox_easel_side"), Some("vox_easel_side")],
    sprites: [Some("vox_easel_bottom"), Some("vox_easel_top"), Some("vox_easel_side"), Some("vox_easel_side"), Some("vox_easel_side"), Some("vox_easel_side")],
};
static SONAR_BLOCK_GUI: BlockGui = BlockGui {
    id: SONAR,
    meta: 0,
    render_type: 0,
    color: 0xffffffu32 as i32,
    bounds: [0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    sprites_meta: [Some("noteblock"), Some("iron_block"), Some("noteblock"), Some("noteblock"), Some("noteblock"), Some("noteblock")],
    sprites: [Some("noteblock"), Some("iron_block"), Some("noteblock"), Some("noteblock"), Some("noteblock"), Some("noteblock")],
};
static LATHE_BLOCK_GUI: BlockGui = BlockGui {
    id: DISC_LATHE,
    meta: 0,
    render_type: 0,
    color: 0xffffffu32 as i32,
    bounds: [0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    sprites_meta: [Some("jukebox_side"), Some("vox_lathe_top"), Some("jukebox_side"), Some("jukebox_side"), Some("jukebox_side"), Some("jukebox_side")],
    sprites: [Some("jukebox_side"), Some("vox_lathe_top"), Some("jukebox_side"), Some("jukebox_side"), Some("jukebox_side"), Some("jukebox_side")],
};

/// The item entry of an art id (always: an item in an inventory outlives its switch).
pub fn item_gui(id: i32) -> Option<&'static ItemGui> {
    match id {
        EASEL => Some(&EASEL_GUI),
        DISC_LATHE => Some(&LATHE_GUI),
        SONAR => Some(&SONAR_GUI),
        CUSTOM_PAINTING => Some(&PAINTING_GUI),
        BLANK_DISC => Some(&BLANK_GUI),
        CUSTOM_DISC => Some(disc_gui_for(DiscLook::default())),
        _ => None,
    }
}

/// The 3D block entry of an art block id.
pub fn block_gui(id: i32) -> Option<&'static BlockGui> {
    match id {
        EASEL => Some(&EASEL_BLOCK_GUI),
        DISC_LATHE => Some(&LATHE_BLOCK_GUI),
        SONAR => Some(&SONAR_BLOCK_GUI),
        _ => None,
    }
}

/// English text for the keys of the art content (1.6.4's language file has none).
pub fn lang_default(key: &str) -> Option<&'static str> {
    match key {
        "tile.ca.easel.name" => Some("Easel"),
        "tile.ca.discLathe.name" => Some("Disc Lathe"),
        "tile.ca.sonar.name" => Some("Sonar"),
        "item.ca.customPainting.name" => Some("Custom Painting"),
        "item.ca.blankDisc.name" => Some("Blank Disc"),
        "item.ca.customDisc.name" => Some("Custom Disc"),
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------------------------- creative inventory

/// Where the creative inventory lists an art id: `(tab, after this entry, id)`. Tab 1 is Decorations, 4 Misc and 5 the search (`item_gui_table::TABS`): the
/// Easel follows the crafting table, the Disc Lathe the jukebox, the Blank Disc the last record.
const CREATIVE: [(i32, Entry, i32); 8] = [
    // SPAWN-SONAR: after the note block in Redstone and in the search
    (2, (25, 0, None), SONAR),
    (5, (25, 0, None), SONAR),
    (1, (58, 0, None), EASEL),
    (5, (58, 0, None), EASEL),
    (1, (84, 0, None), DISC_LATHE),
    (5, (84, 0, None), DISC_LATHE),
    (4, (2267, 0, None), BLANK_DISC),
    (5, (2267, 0, None), BLANK_DISC),
];

/// The creative list of `tab` with the art content while `ca_enabled` is on, each after its vanilla sibling (appended when the sibling is not there).
pub fn creative_after(tab: i32, list: &mut Vec<Entry>) {
    for (t, after, id) in CREATIVE {
        if t != tab || !(mc_core::custom_art::in_creative(id) || mc_core::sonar::in_creative(id)) {
            continue;
        }
        let at = list.iter().position(|e| *e == after).map_or(list.len(), |i| i + 1);
        list.insert(at, (id, 0, None));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_blocks_have_render_rows_and_the_vanilla_ones_are_the_originals() {
        for id in [EASEL, DISC_LATHE] {
            let r = render(id).expect("a row");
            assert!(r.is_cube && r.solid_render && r.render_layer == 0);
            for meta in 0..16 {
                for face in 0..6 {
                    assert!(r.sprite(face, meta).is_some(), "id {id} meta {meta} face {face}");
                }
            }
        }
        // (the user's textures, VOX WP-B; with `bp_vox_blocks` off their names are aliases of birch planks and the note block: the manifest's fallbacks)
        assert_eq!(render(EASEL).unwrap().sprite(2, 1), Some("vox_easel_side"));
        assert_eq!(render(DISC_LATHE).unwrap().sprite(1, 0), Some("vox_lathe_top"));
        assert_eq!(render(DISC_LATHE).unwrap().sprite(2, 0), Some("jukebox_side"));
        assert!(render(234).is_none() && render(58).is_none() && render(231).is_none());
        assert!(table::by_id(EASEL).is_none(), "the generated table is the original's");
    }

    #[test]
    fn every_art_id_has_a_gui_entry_with_an_english_name() {
        for id in [EASEL, DISC_LATHE, CUSTOM_PAINTING, BLANK_DISC, CUSTOM_DISC] {
            let g = item_gui(id).unwrap_or_else(|| panic!("{id}"));
            assert_eq!(g.id, id);
            let key = g.tooltip[0].trim_matches(|c| matches!(c, '\u{e000}' | '\u{e001}' | '\u{e004}'));
            assert_eq!(lang_default(key), mc_core::custom_art::display_name(id), "{id}");
            assert_eq!(g.max_size, mc_core::item::by_id(id).unwrap().max_stack_size, "{id}");
        }
        assert!(block_gui(EASEL).is_some() && block_gui(DISC_LATHE).is_some() && block_gui(CUSTOM_DISC).is_none());
        // a Custom Disc stack takes the look of its tag: layered, the pattern's two sprites; layer 0 (the record with colour A baked in) is not tinted, layer 1 by dye B
        let look = DiscLook { pattern: 3, color_a: 1, color_b: 14 };
        let stack = DiscTag { hash: "0".repeat(64), title: String::new(), author: String::new(), seconds: 10, signal: 1, look }.to_stack();
        let g = disc_gui(&stack);
        assert!(g.layered && g.atlas == 1 && !g.is_3d);
        assert_eq!(g.sprite, [Some("ca_disc_3_a1"), Some("ca_disc_3_b")]);
        assert_eq!(g.tint, [0xFFFFFF, 0xeb8844]);
        assert!(std::ptr::eq(g, disc_gui_for(look)), "built once");
        assert_eq!(disc_gui(&mc_core::item::ItemStack::new(CUSTOM_DISC, 1, 0)).sprite[0], Some("ca_disc_0_a12"), "no tag: the default look");
        assert!(item_gui(2403).is_none() && lang_default("tile.ca.nothing.name").is_none());
    }

    #[test]
    fn the_creative_lists_get_the_content_only_while_on() {
        let tab1: Vec<Entry> = vec![(1, 0, None), (58, 0, None), (60, 0, None), (84, 0, None)];
        let mut off = tab1.clone();
        creative_after(1, &mut off);
        assert_eq!(off, tab1);
        mc_core::custom_art::scoped(true, || {
            let mut on = tab1.clone();
            creative_after(1, &mut on);
            assert_eq!(on, [(1, 0, None), (58, 0, None), (EASEL, 0, None), (60, 0, None), (84, 0, None), (DISC_LATHE, 0, None)]);
            let mut misc: Vec<Entry> = vec![(2266, 0, None), (2267, 0, None)];
            creative_after(4, &mut misc);
            assert_eq!(misc.last(), Some(&(BLANK_DISC, 0, None)));
            // no sibling in the list: appended; a tab with none of it: unchanged
            let mut empty: Vec<Entry> = Vec::new();
            creative_after(5, &mut empty);
            assert_eq!(empty, [(EASEL, 0, None), (DISC_LATHE, 0, None), (BLANK_DISC, 0, None)]);
            let mut other: Vec<Entry> = vec![(1, 0, None)];
            creative_after(7, &mut other);
            assert_eq!(other.len(), 1);
        });
    }
}
