//! ART-UI-VANILLA: the panel of the Easel and the Disc Lathe and their player inventory part, drawn from vanilla's own container texture (`generic_54.png`),
//! so the inventory and the hotbar look exactly like a chest's: the vanilla background with its rounded corners and bevels, the 18 px slot frames, the 4 px gap
//! between the inventory and the hotbar. The "Inventory" label of the chest is not drawn (ART-UI-NO-INV-LABEL, user 2026-11-06).
//!
//! The panel is wider than vanilla's 176 (the top part holds the canvas, the waveform, the pickers), so it is cut out of the texture and its flat parts
//! stretched:
//! - the top part (`height - 96` tall): the texture's corners and one flat column and row stretched between them,
//! - the bottom 96 rows: the texture's own inventory part (`v = 126`, as the chest draws it), 176 wide, centred, with the flat grey either side of it
//!   stretched from one column of the texture (the rows' bevel colours stay the vanilla ones, so there is no seam anywhere).
//!
//! The slots are vanilla's relative to the 176 wide part: `(8 + 18 c, height - 82 + 18 r)` and the hotbar at `height - 24`, moved right by the centring.

use crate::container::ContainerState;
use crate::Ctx;
use render_gl::gl;

/// The height of the inventory part (the chest draws 96 rows from `v = 126`).
pub const STRIP: i32 = 96;
/// The width of vanilla's panel.
pub const VANILLA_WIDTH: i32 = 176;
const TEXTURE: &str = "textures/gui/container/generic_54.png";
/// The first row of the inventory part in the texture, and the flat rows / columns the stretched parts are taken from.
const STRIP_V: i32 = 126;
const FLAT_V: i32 = 125;
const FLAT_U: i32 = 20;
const EDGE: i32 = 7;

/// How far the vanilla 176 wide inventory part is moved right in a panel `width` wide.
pub fn inventory_offset(width: i32) -> i32 {
    ((width - VANILLA_WIDTH) / 2).max(0)
}

/// The position of the player's slot `k` (0..27 the inventory, 27..36 the hotbar) in a panel `width` x `height`: vanilla's `(8 + 18 c, height - 82 + 18 r)`, the
/// hotbar at `height - 24`.
pub fn player_slot(width: i32, height: i32, k: i32) -> (i32, i32) {
    let off = inventory_offset(width);
    if k < 27 {
        (off + 8 + k % 9 * 18, height - 82 + k / 9 * 18)
    } else {
        (off + 8 + (k - 27) * 18, height - 24)
    }
}

/// A textured rectangle: the `sw` x `sh` texels at `(u, v)` stretched over `dw` x `dh` GUI pixels at `(x, y)`.
fn piece(ctx: &mut Ctx, z: f64, (x, y, dw, dh): (i32, i32, i32, i32), (u, v, sw, sh): (i32, i32, i32, i32)) {
    if dw <= 0 || dh <= 0 {
        return;
    }
    let s = 0.00390625f32;
    let (u0, u1, v0, v1) = ((u as f32 * s) as f64, ((u + sw) as f32 * s) as f64, (v as f32 * s) as f64, ((v + sh) as f32 * s) as f64);
    ctx.tess.begin();
    ctx.tess.vertex_uv(x as f64, (y + dh) as f64, z, u0, v1);
    ctx.tess.vertex_uv((x + dw) as f64, (y + dh) as f64, z, u1, v1);
    ctx.tess.vertex_uv((x + dw) as f64, y as f64, z, u1, v0);
    ctx.tess.vertex_uv(x as f64, y as f64, z, u0, v0);
    ctx.tess.end();
}

/// A rectangle `(x, y, width, height)`.
pub type Rect = (i32, i32, i32, i32);

/// The panel's pieces as `(destination, source)` rectangles for a panel `width` x `height` (the destination relative to the panel's corner).
pub fn pieces(width: i32, height: i32) -> Vec<(Rect, Rect)> {
    let top = height - STRIP;
    let off = inventory_offset(width);
    let mut v = vec![
        // the top part: the corners and the top edge, then the body (the texture's flat row 125 stretched down)
        ((0, 0, EDGE, EDGE), (0, 0, EDGE, EDGE)),
        ((EDGE, 0, width - 2 * EDGE, EDGE), (FLAT_U, 0, 1, EDGE)),
        ((width - EDGE, 0, EDGE, EDGE), (VANILLA_WIDTH - EDGE, 0, EDGE, EDGE)),
        ((0, EDGE, EDGE, top - EDGE), (0, FLAT_V, EDGE, 1)),
        ((EDGE, EDGE, width - 2 * EDGE, top - EDGE), (FLAT_U, FLAT_V, 1, 1)),
        ((width - EDGE, EDGE, EDGE, top - EDGE), (VANILLA_WIDTH - EDGE, FLAT_V, EDGE, 1)),
        // the inventory part: the left edge, the grey beside the slots, the slots' own 162 columns, the grey, the right edge
        ((0, top, EDGE, STRIP), (0, STRIP_V, EDGE, STRIP)),
        ((EDGE, top, off, STRIP), (5, STRIP_V, 1, STRIP)),
        ((off + EDGE, top, VANILLA_WIDTH - 2 * EDGE, STRIP), (EDGE, STRIP_V, VANILLA_WIDTH - 2 * EDGE, STRIP)),
        ((off + VANILLA_WIDTH - EDGE, top, off, STRIP), (170, STRIP_V, 1, STRIP)),
        ((width - EDGE, top, EDGE, STRIP), (VANILLA_WIDTH - EDGE, STRIP_V, EDGE, STRIP)),
    ];
    v.retain(|(d, _)| d.2 > 0 && d.3 > 0);
    v
}

/// The panel: the vanilla background, with the inventory part at the bottom. Drawn first (the screen's own fills and frames come after it).
pub fn render_panel(ctx: &mut Ctx, st: &ContainerState, width: i32, height: i32) {
    unsafe {
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
        gl::Enable(gl::TEXTURE_2D);
        gl::Enable(gl::BLEND);
        gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
    }
    ctx.bind(TEXTURE);
    let z = st.draw_offset as f64;
    for ((x, y, w, h), src) in pieces(width, height) {
        piece(ctx, z, (st.x + x, st.y + y, w, h), src);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ART-UI-NO-INV-LABEL: neither art screen draws the "Inventory" label (the language key is read by no code of the two screens or this panel). The GUI
    /// code has no seam to capture the text a screen draws, so this checks the sources; vanilla's screens (chest, crafting table, ...) keep their label.
    #[test]
    fn the_art_screens_draw_no_inventory_label() {
        let key = ["container", ".inventory"].concat();
        let call = ["render_inventory", "_label"].concat();
        for (name, src) in [("art_panel", include_str!("art_panel.rs")), ("easel", include_str!("easel.rs")), ("disc_lathe", include_str!("disc_lathe.rs"))] {
            assert!(!src.contains(&key), "{name} reads the label's language key");
            assert!(!src.contains(&call), "{name} draws the label");
        }
        assert!(include_str!("chest.rs").contains(&key), "vanilla's chest keeps its label");
    }

    /// The destinations cover the panel exactly once (no gap, no overlap, so no seam), for both screens' sizes and vanilla's own.
    #[test]
    fn the_pieces_tile_the_panel() {
        for (w, h) in [(200, 240), (256, 240), (176, 166), (176, 222)] {
            let mut cover = vec![0u8; (w * h) as usize];
            for ((x, y, dw, dh), _) in pieces(w, h) {
                assert!(x >= 0 && y >= 0 && x + dw <= w && y + dh <= h, "{w}x{h}: piece {x},{y} {dw}x{dh} is inside");
                for yy in y..y + dh {
                    for xx in x..x + dw {
                        cover[(yy * w + xx) as usize] += 1;
                    }
                }
            }
            assert!(cover.iter().all(|c| *c == 1), "{w}x{h}: every pixel exactly once");
        }
    }

    /// The inventory part is vanilla's 176 x 96 from the texture's row 126 whole, in the middle (the chest draws exactly this at its x = 0).
    #[test]
    fn the_inventory_part_is_the_chests_96_rows_in_the_middle() {
        for w in [200, 256] {
            let off = inventory_offset(w);
            let mid = pieces(w, 240).into_iter().find(|(_, s)| *s == (EDGE, STRIP_V, VANILLA_WIDTH - 2 * EDGE, STRIP)).unwrap().0;
            assert_eq!(mid, (off + EDGE, 240 - STRIP, VANILLA_WIDTH - 2 * EDGE, STRIP));
            assert_eq!(off * 2 + VANILLA_WIDTH, w);
        }
        // at vanilla's own width there is nothing to stretch
        assert!(pieces(176, 166).iter().all(|(d, s)| d.2 == s.2 || s.2 == 1));
    }

    /// The slots are vanilla's: 18 px apart, the inventory 3 x 9 from `height - 82`, the hotbar `height - 24` (a 4 px gap under the inventory's last row).
    #[test]
    fn the_player_slots_are_vanillas() {
        for (w, h) in [(200, 240), (256, 240)] {
            let off = inventory_offset(w);
            assert_eq!(player_slot(w, h, 0), (off + 8, h - 82));
            assert_eq!(player_slot(w, h, 8), (off + 8 + 8 * 18, h - 82));
            assert_eq!(player_slot(w, h, 26), (off + 8 + 8 * 18, h - 82 + 2 * 18));
            assert_eq!(player_slot(w, h, 27), (off + 8, h - 24));
            assert_eq!(player_slot(w, h, 35), (off + 8 + 8 * 18, h - 24));
            // the gap between the last inventory row's bottom (y + 16) and the hotbar's top
            assert_eq!(player_slot(w, h, 27).1 - (player_slot(w, h, 26).1 + 18), 4);
        }
        // the same numbers as the chest's own layout in vanilla's 176 wide panel (the chest draws the 96 rows from y = 125, a panel of 221 rows)
        for k in [0, 13, 26, 27, 35] {
            assert_eq!(player_slot(176, 221, k), super::super::chest::slot_pos(6, 54 + k as usize), "slot {k}");
        }
    }
}
