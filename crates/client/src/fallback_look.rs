//! FALLBACKS F4 on the client (`docs/extensions/fallbacks/SPEC.md`; the contract is `mc_core::fallback`): how this build draws an id it does not know instead of
//! skipping it. An unknown block is the generic "unknown" block - a full opaque cube with the `mcrs_unknown` sprite (dark grey with a magenta "?", drawn by
//! code in `mc_core::fallback::unknown_sprite`, stitched last into the block atlas so every known sprite keeps its place) - in the normal mesh pass; an unknown
//! item is that sprite as a flat icon (a block-range id as the cube); an unknown entity kind is a dropped-item marker with the unknown icon
//! ([`MARKER_ITEM`], `net_client::entities`). Known ids never reach any of this: every entry point answers `None` for an id the build registers.

use crate::block_render_table::BlockRender;
use crate::item_gui_table::{BlockGui, ItemGui};
use mc_core::fallback;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

/// The sprite index of a [`BlockRender`] that names the unknown sprite: above every backport sprite (`backport_blocks::SPRITE_BASE` + n), so it needs no row of
/// the backports' manifest.
pub const UNKNOWN_SPRITE_INDEX: u16 = 0xFFFF;

/// The item id of the marker an unknown mob or object is drawn as (an unregistered id, so it draws as the unknown icon).
pub const MARKER_ITEM: i32 = 32000;

/// The unknown block's render row: a full opaque standard cube, the unknown sprite on every face of every metadata.
pub fn block_row() -> &'static BlockRender {
    static R: OnceLock<BlockRender> = OnceLock::new();
    R.get_or_init(|| BlockRender {
        render_type: 0,
        render_layer: 0,
        is_cube: true,
        solid_render: true,
        shape: [0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        sprites: [[UNKNOWN_SPRITE_INDEX; 6]; 16],
    })
}

/// The render row of a block id this build does not register (`None` for every id it does).
#[inline]
pub fn render(id: i32) -> Option<&'static BlockRender> {
    fallback::is_placeholder_block(id).then(block_row)
}

/// The sprite as the atlas stitcher takes a generated one: `(name, side, ARGB pixels)`.
pub fn generated_sprite() -> crate::disc_texture::GeneratedSprite {
    let rgba = fallback::unknown_sprite();
    let px = rgba.as_chunks::<4>().0.iter().map(|c| (c[3] as u32) << 24 | (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32).collect();
    (fallback::UNKNOWN_SPRITE.to_string(), 16, px)
}

/// The GUI data of an unknown item: the sprite flat (from the blocks atlas, like the flowers), or as the cube for an id of the block range (174..=255).
pub fn item_gui(id: i32) -> Option<&'static ItemGui> {
    if !fallback::is_placeholder_item(id) {
        return None;
    }
    static MEMO: OnceLock<Mutex<HashMap<i32, &'static ItemGui>>> = OnceLock::new();
    let mut memo = MEMO.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    Some(*memo.entry(id).or_insert_with(|| {
        let line: &'static str = Box::leak(fallback::unknown_item_name(id).into_boxed_str());
        let tooltip: &'static [&'static str] = Box::leak(vec![line].into_boxed_slice());
        Box::leak(Box::new(ItemGui {
            id,
            meta: 0,
            ench: None,
            rarity: 15,
            glint: false,
            atlas: 0,
            is_3d: id <= 255,
            layered: false,
            sprite: [Some(fallback::UNKNOWN_SPRITE), None],
            tint: [0xffffff, 0],
            max_size: 64,
            max_damage: 0,
            tooltip,
        }))
    }))
}

/// The unknown block as a 3D item (the cube with the sprite on its six faces) for an id of the block range.
pub fn block_gui(id: i32) -> Option<&'static BlockGui> {
    static G: BlockGui = BlockGui {
        id: -1,
        meta: 0,
        render_type: 0,
        color: 0xffffff,
        bounds: [0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        sprites_meta: [Some(fallback::UNKNOWN_SPRITE); 6],
        sprites: [Some(fallback::UNKNOWN_SPRITE); 6],
    };
    (id <= 255 && fallback::is_placeholder_item(id)).then_some(&G)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item_render;
    use mc_core::item::ItemStack;

    #[test]
    fn an_unknown_item_draws_as_the_unknown_icon() {
        let g = item_render::gui(&ItemStack::new(2350, 1, 0)).expect("an icon");
        assert_eq!((g.atlas, g.is_3d, g.sprite[0]), (0, false, Some("mcrs_unknown")));
        assert_eq!(g.tooltip, &["Unknown item 2350"]);
        assert_eq!(g.max_size, 64);
        assert!(std::ptr::eq(g, item_gui(2350).unwrap()), "kept per id");
        assert!(item_render::block_gui(2350, 0).is_none(), "a flat item has no 3D block");
        // (the marker of an unknown entity is one of these)
        assert!(item_render::gui(&ItemStack::new(MARKER_ITEM, 1, 0)).is_some());
    }

    #[test]
    fn an_unknown_block_item_draws_as_the_cube() {
        let mut seen = 0;
        for id in [174, 241, 255] {
            if mc_core::fallback::is_placeholder_item(id) {
                let g = item_render::gui(&ItemStack::new(id, 1, 0)).expect("an icon");
                assert!(g.is_3d && g.sprite[0] == Some("mcrs_unknown"), "{id}");
                let b = item_render::block_gui(id, 0).expect("the cube");
                assert_eq!((b.render_type, b.bounds, b.sprites), (0, [0.0, 0.0, 0.0, 1.0, 1.0, 1.0], [Some("mcrs_unknown"); 6]));
                seen += 1;
            }
        }
        assert!(seen > 0);
    }

    #[test]
    fn known_items_are_untouched() {
        for id in [1, 4, 256, 276, 373, 403, 2256, 2267] {
            assert!(item_gui(id).is_none() && block_gui(id).is_none(), "{id}");
        }
        let stone = item_render::gui(&ItemStack::new(1, 1, 0)).expect("stone");
        assert_eq!((stone.id, stone.sprite[0]), (1, Some("stone")));
        // (an id of the vanilla gaps is not an unknown item: only 174..=255 and 2300.. are)
        assert!(item_gui(1000).is_none() && item_gui(2299).is_none());
        assert!(item_render::gui(&ItemStack::new(500, 1, 0)).is_none());
    }

    #[test]
    fn the_sprite_is_the_one_the_contract_draws() {
        let (name, side, px) = generated_sprite();
        assert_eq!((name.as_str(), side, px.len()), ("mcrs_unknown", 16, 256));
        let rgba = mc_core::fallback::unknown_sprite();
        assert!(px.iter().zip(rgba.as_chunks::<4>().0).all(|(p, c)| *p == u32::from_be_bytes([c[3], c[0], c[1], c[2]])));
        assert!(px.iter().all(|p| p >> 24 == 255), "opaque");
    }
}
