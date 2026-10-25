//! The sort buttons and the middle click (EXT-SORT-7; design 10). **Off by default**: both change a vanilla screen or input, so they need the
//! extension on and their own option (`inv_sort_buttons`, `inv_sort_middle`); with them off nothing here runs and the screens are byte-identical.
//!
//! * A 10 x 10 vanilla button at the right end of the container's title row and of the "Inventory" title row of a sortable container screen, and
//!   right of the main grid's top edge in the survival inventory. The glyph shows the section's order: three horizontal bars (Rows), three
//!   vertical bars (Columns), a 2 x 2 block (Groups), two vertical blocks (Group Columns); a dot when the chest is remembered.
//! * Left click = the sort key, Shift + click = Shift + key (Quick Stack on the container, Restock on the inventory), right click = Ctrl + key
//!   (remember or forget the chest). The wheel over a button changes that section's order (the chest or the inventory row of the settings).
//! * Middle click (the pick-item button) with an empty cursor sorts what the mouse is over, like the key. **The rule for the creative
//!   pick-block**: in creative a middle click on a slot that holds a stack stays vanilla's copy-stack click; on an empty slot or outside the slots
//!   it sorts. In survival, where the server ignores the pick click, the middle click always sorts (when there is something to sort).

use super::executor::Part;
use super::trigger::Modifier;
use mc_core::inv_sort::Order;

/// The side of a button.
pub const SIZE: i32 = 10;

/// What a button sorts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Container,
    Player,
}

impl Which {
    pub fn part(self) -> Part {
        match self {
            Which::Container => Part::Container,
            Which::Player => Part::Player,
        }
    }
}

/// A button, at `(x, y)` relative to the screen's panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Button {
    pub which: Which,
    pub x: i32,
    pub y: i32,
}

impl Button {
    /// Whether the panel-relative mouse position is on the button.
    pub fn contains(&self, mx: i32, my: i32) -> bool {
        mx >= self.x && mx < self.x + SIZE && my >= self.y && my < self.y + SIZE
    }
}

/// The buttons of a screen with a panel of `bg_w` x `bg_h`. `has_open`: a container window is open (else the player's own, the survival
/// inventory); `sortable`: that container may be sorted (design 6.1). A container that cannot be sorted (a furnace, a table) gets none.
pub fn places(has_open: bool, sortable: bool, bg_w: i32, bg_h: i32) -> Vec<Button> {
    match (has_open, sortable) {
        // the survival inventory: right of the main grid's top edge (the grid starts at y 84, its last column ends at x 170)
        (false, _) => vec![Button { which: Which::Player, x: bg_w - 17, y: 72 }],
        // a sortable container: the right end of the title row and of the "Inventory" row (`bg_h - 96 + 2` is its text line)
        (true, true) => vec![Button { which: Which::Container, x: bg_w - 18, y: 4 }, Button { which: Which::Player, x: bg_w - 18, y: bg_h - 96 }],
        (true, false) => Vec::new(),
    }
}

/// The modifier a click on a button stands for: left = the key, Shift + left = Shift + key, right (or Ctrl + left) = Ctrl + key. Other mouse
/// buttons are not for the sort buttons.
pub fn click_modifier(button: i32, shift: bool, ctrl: bool) -> Option<Modifier> {
    match button {
        0 => Some(Modifier::of(shift, ctrl)),
        1 => Some(Modifier::Ctrl),
        _ => None,
    }
}

/// The glyph of an order as rectangles `[x1, y1, x2, y2]` relative to the button (a 6 x 6 area at (2, 2)); `remembered` draws the dot of a
/// remembered chest instead.
pub fn glyph(order: Order, remembered: bool) -> Vec<[i32; 4]> {
    if remembered {
        return vec![[4, 4, 6, 6]];
    }
    match order {
        // three horizontal bars
        Order::Rows => vec![[2, 2, 8, 3], [2, 4, 8, 5], [2, 6, 8, 7]],
        // three vertical bars
        Order::Columns => vec![[2, 2, 3, 8], [4, 2, 5, 8], [6, 2, 7, 8]],
        // a 2 x 2 block of squares
        Order::Groups => vec![[2, 2, 4, 4], [6, 2, 8, 4], [2, 6, 4, 8], [6, 6, 8, 8]],
        // two vertical blocks
        Order::GroupColumns => vec![[2, 2, 4, 8], [6, 2, 8, 8]],
    }
}

/// The next (`up`: the previous) order in the settings' order of Rows, Columns, Groups, Group Columns, wrapping round.
pub fn cycle(order: Order, up: bool) -> Order {
    const ALL: [Order; 4] = [Order::Rows, Order::Columns, Order::Groups, Order::GroupColumns];
    let i = ALL.iter().position(|&o| o == order).unwrap_or(2);
    ALL[(i + if up { 3 } else { 1 }) % 4]
}

/// The registry word of an order.
pub fn word(order: Order) -> &'static str {
    match order {
        Order::Rows => "rows",
        Order::Columns => "columns",
        Order::Groups => "groups",
        Order::GroupColumns => "group_columns",
    }
}

/// The setting a button's wheel changes.
pub fn order_key(which: Which) -> &'static str {
    match which {
        Which::Container => "inv_sort_chest",
        Which::Player => "inv_sort_inventory",
    }
}

/// The wheel over a button: the order after the turns in `events` (LWJGL's wheel deltas; up is positive, one step per turn), `None` when there
/// was no turn.
pub fn wheel_order(order: Order, events: &[i32]) -> Option<Order> {
    let mut o = order;
    let mut turned = false;
    for &d in events.iter().filter(|&&d| d != 0) {
        o = cycle(o, d > 0);
        turned = true;
    }
    turned.then_some(o)
}

/// The tooltip of a button (Option Hints only): what a click does, with the sort key's name.
pub fn tooltip(which: Which, key: &str) -> String {
    match which {
        Which::Container => format!("Sort ({key})"),
        Which::Player => format!("Sort Inventory ({key})"),
    }
}

/// Whether a middle click sorts: the creative pick-block stays vanilla's copy on a slot that holds a stack (see the module comment). `slot_has_stack`:
/// the clicked slot holds a stack.
pub fn middle_sorts(creative: bool, slot_has_stack: bool) -> bool {
    !(creative && slot_has_stack)
}

/// Draws a button at `(x, y)` of the current matrix (the panel's): the vanilla button texture of `widgets.png` (the left and right halves, 8 rows
/// from the top and the last 2 of a button 20 high) and the glyph in the text colours of a vanilla button.
pub fn draw(ctx: &mut crate::Ctx, b: &Button, hovered: bool, order: Order, remembered: bool) {
    use render_gl::gl;
    unsafe {
        gl::Disable(gl::LIGHTING);
        gl::Disable(gl::DEPTH_TEST);
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
    }
    ctx.bind("textures/gui/widgets.png");
    let v = 46 + if hovered { 2 } else { 1 } * 20;
    let half = SIZE / 2;
    for (dx, u) in [(0, 0), (half, 200 - half)] {
        crate::gui::draw_texture(&mut ctx.tess, 0.0, b.x + dx, b.y, u, v, half, SIZE - 2);
        crate::gui::draw_texture(&mut ctx.tess, 0.0, b.x + dx, b.y + SIZE - 2, u, v + 18, half, 2);
    }
    // (a vanilla button's text colours: 14737632 normal, 16777120 hovered)
    let color = 0xFF00_0000u32 as i32 | if hovered { 16777120 } else { 14737632 };
    for [x1, y1, x2, y2] in glyph(order, remembered) {
        crate::gui::fill(&mut ctx.tess, b.x + x1, b.y + y1, b.x + x2, b.y + y2, color);
    }
    unsafe {
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
        gl::Enable(gl::LIGHTING);
        gl::Enable(gl::DEPTH_TEST);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sortable_container_gets_two_buttons_in_the_title_rows_and_the_inventory_one() {
        let b = places(true, true, 176, 168);
        assert_eq!(b, vec![Button { which: Which::Container, x: 158, y: 4 }, Button { which: Which::Player, x: 158, y: 72 }]);
        // the Inventory row of a 6-row chest (222 high)
        assert_eq!(places(true, true, 176, 222)[1].y, 126);
        assert_eq!(places(false, false, 176, 166), vec![Button { which: Which::Player, x: 159, y: 72 }]);
        assert!(places(true, false, 176, 166).is_empty(), "a furnace is not sorted");
    }

    #[test]
    fn the_buttons_stay_inside_the_panel_and_off_the_slots() {
        // slots are 16 x 16 at (8 + 18 i, 18 + 18 j) for a chest of three rows and (8 + 18 i, bg_h - 82 + 18 j) for the inventory
        for rows in 1..=6 {
            let (w, h) = (176, 114 + rows * 18);
            let slots: Vec<(i32, i32)> = (0..rows).flat_map(|j| (0..9).map(move |i| (8 + 18 * i, 18 + 18 * j))).chain((0..3).flat_map(|j| (0..9).map(move |i| (8 + 18 * i, h - 82 + 18 * j)))).chain((0..9).map(|i| (8 + 18 * i, h - 24))).collect();
            for b in places(true, true, w, h) {
                assert!(b.x >= 0 && b.y >= 0 && b.x + SIZE <= w && b.y + SIZE <= h, "{b:?} leaves the panel");
                for (sx, sy) in &slots {
                    let apart = b.x + SIZE <= *sx || *sx + 16 <= b.x || b.y + SIZE <= *sy || *sy + 16 <= b.y;
                    assert!(apart, "{b:?} covers the slot at {sx},{sy} of a {rows}-row chest");
                }
            }
        }
        // the survival inventory: the grid starts at y 83, the crafting output at (144, 36) 16 x 16
        let b = places(false, false, 176, 166)[0];
        assert!(b.y + SIZE <= 83 && b.y >= 36 + 16 && b.x + SIZE <= 176);
    }

    #[test]
    fn a_button_takes_clicks_on_its_ten_pixels() {
        let b = Button { which: Which::Container, x: 158, y: 4 };
        assert!(b.contains(158, 4) && b.contains(167, 13));
        assert!(!b.contains(157, 4) && !b.contains(168, 4) && !b.contains(158, 3) && !b.contains(158, 14));
    }

    #[test]
    fn clicks_map_to_the_keys_modifiers() {
        assert_eq!(click_modifier(0, false, false), Some(Modifier::None));
        assert_eq!(click_modifier(0, true, false), Some(Modifier::Shift));
        assert_eq!(click_modifier(1, false, false), Some(Modifier::Ctrl));
        assert_eq!(click_modifier(1, true, false), Some(Modifier::Ctrl));
        assert_eq!(click_modifier(0, false, true), Some(Modifier::Ctrl));
        assert_eq!(click_modifier(2, false, false), None, "the middle button is not a button click");
    }

    #[test]
    fn every_glyph_is_inside_the_button_and_the_four_orders_differ() {
        let mut seen = Vec::new();
        for o in [Order::Rows, Order::Columns, Order::Groups, Order::GroupColumns] {
            let g = glyph(o, false);
            for [x1, y1, x2, y2] in &g {
                assert!(*x1 >= 1 && *y1 >= 1 && *x2 <= SIZE - 1 && *y2 <= SIZE - 1 && x1 < x2 && y1 < y2, "{o:?}: {g:?}");
            }
            assert!(!seen.contains(&g), "{o:?} looks like another order");
            seen.push(g);
        }
        assert_eq!(glyph(Order::Rows, false).len(), 3, "three bars");
        assert_eq!(glyph(Order::Columns, false).len(), 3);
        assert_eq!(glyph(Order::Groups, false).len(), 4, "a 2 x 2 block");
        assert_eq!(glyph(Order::GroupColumns, false).len(), 2, "two blocks");
        assert_eq!(glyph(Order::Rows, true), vec![[4, 4, 6, 6]], "a remembered chest shows a dot, whatever the order");
    }

    #[test]
    fn the_wheel_steps_through_the_orders_and_wraps() {
        assert_eq!(cycle(Order::Rows, false), Order::Columns);
        assert_eq!(cycle(Order::GroupColumns, false), Order::Rows);
        assert_eq!(cycle(Order::Rows, true), Order::GroupColumns);
        assert_eq!(wheel_order(Order::Groups, &[]), None);
        assert_eq!(wheel_order(Order::Groups, &[0]), None);
        assert_eq!(wheel_order(Order::Groups, &[120]), Some(Order::Columns));
        assert_eq!(wheel_order(Order::Groups, &[-120, -120]), Some(Order::Rows), "two turns the other way");
        assert_eq!(wheel_order(Order::Groups, &[120, -120]), Some(Order::Groups));
        for o in [Order::Rows, Order::Columns, Order::Groups, Order::GroupColumns] {
            assert_eq!(super::super::parse_order(word(o)), o, "the word the wheel stores is the one the setting reads");
        }
    }

    #[test]
    fn the_creative_pick_block_keeps_working_on_a_stack() {
        assert!(!middle_sorts(true, true), "creative, on a stack: vanilla's copy");
        assert!(middle_sorts(true, false), "creative, on an empty slot or outside: sorts");
        assert!(middle_sorts(false, true) && middle_sorts(false, false), "survival: always sorts");
    }

    #[test]
    fn the_tooltip_names_the_key() {
        assert_eq!(tooltip(Which::Container, "R"), "Sort (R)");
        assert_eq!(tooltip(Which::Player, "R"), "Sort Inventory (R)");
        assert_eq!(order_key(Which::Container), "inv_sort_chest");
        assert_eq!(order_key(Which::Player), "inv_sort_inventory");
    }
}
