//! `BeaconScreen` (beacon.png, 230 x 219) over `BeaconMenu`'s slots: the payment slot at (136, 110), the player's inventory at
//! (36 + 18c, 137 + 18r) and the hotbar at y 195; the effect buttons of each pyramid level (`BeaconButtonWidget`, 22 x 22: a
//! primary power per level 1 to 3 on the left, the secondary power - regeneration and a second copy of the primary - on the
//! right at level 4), the Done and Cancel buttons, the four payment items drawn in a row, the tooltips of the buttons.
//!
//! The buttons work on the screen's own copy of the beacon's levels and effects (`beacon.getLevels()`, `getPrimaryEffect()`:
//! the client's block entity, filled by the menu's window properties); Done sends them as `MC|Beacon`
//! ([`crate::player::SandboxPlayer::beacon_confirm`]).

use crate::container::ContainerState;
use crate::lang::Lang;
use crate::player::SharedPlayer;
use crate::Ctx;
use render_gl::gl;

const TEXTURE: &str = "textures/gui/container/beacon.png";
const ICONS: &str = "textures/gui/container/inventory.png";

/// `BeaconBlockEntity.EFFECTS`: the effects of each pyramid row (speed, haste; resistance, jump boost; strength; regeneration).
pub const EFFECTS: [&[i32]; 4] = [&[1, 3], &[11, 8], &[5], &[10]];

pub const BACKGROUND_WIDTH: i32 = 230;
pub const BACKGROUND_HEIGHT: i32 = 219;

/// The payment slot (136, 110), then the player's 27 slots from (36, 137) and the hotbar at 137 + 58.
pub fn slot_pos(i: usize) -> (i32, i32) {
    if i == 0 {
        (136, 110)
    } else {
        let k = (i - 1) as i32;
        if k < 27 {
            (36 + k % 9 * 18, 137 + k / 9 * 18)
        } else {
            (36 + (k - 27) * 18, 137 + 58)
        }
    }
}

/// `PaymentSlot.isItemAllowed`: an emerald, a diamond, a gold or an iron ingot.
pub fn payment_allowed(id: i32) -> bool {
    matches!(id, 388 | 264 | 266 | 265)
}

/// `StatusEffect.getIconIndex()` of the beacon's effects (`setIcon(column, row)`: `column + row * 8`).
pub fn icon_index(effect: i32) -> i32 {
    match effect {
        1 => 0,
        3 => 2,
        5 => 4,
        8 => 2 + 8,
        10 => 7,
        11 => 6 + 8,
        _ => panic!("the icon of status effect {effect} is not ported"),
    }
}

/// `StatusEffect.getTranslationKey()`.
pub fn effect_key(effect: i32) -> &'static str {
    match effect {
        1 => "potion.moveSpeed",
        3 => "potion.digSpeed",
        5 => "potion.damageBoost",
        8 => "potion.jump",
        10 => "potion.regeneration",
        11 => "potion.resistance",
        _ => panic!("the name of status effect {effect} is not ported"),
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Done,
    Cancel,
    /// `EffectButtonWidget(id, x, y, effectId, effectStrength)`: the strength is the row of the pyramid (3: the secondary).
    Effect { effect: i32, strength: i32 },
}

/// `BeaconButtonWidget`.
#[derive(Clone, Debug)]
pub struct Button {
    /// `id`: -1 Done, -2 Cancel, `row << 8 | effect`.
    pub id: i32,
    pub x: i32,
    pub y: i32,
    pub kind: Kind,
    pub active: bool,
    pub disabled: bool,
    pub hovered: bool,
}

pub const BUTTON_SIZE: i32 = 22;

impl Button {
    fn new(id: i32, x: i32, y: i32, kind: Kind) -> Self {
        Self { id, x, y, kind, active: true, disabled: false, hovered: false }
    }

    /// The icon's texture and rectangle: the sprite sheet of the screen for Done (90, 220) and Cancel (112, 220), the inventory
    /// texture for an effect (`(index % 8) * 18`, `198 + (index / 8) * 18`).
    pub fn icon(&self) -> (&'static str, i32, i32) {
        match self.kind {
            Kind::Done => (TEXTURE, 90, 220),
            Kind::Cancel => (TEXTURE, 112, 220),
            Kind::Effect { effect, .. } => {
                let i = icon_index(effect);
                (ICONS, i % 8 * 18, 198 + i / 8 * 18)
            }
        }
    }

    /// The button texture's column (`u`): 0 normal, 22 selected (disabled), 44 inactive, 66 hovered.
    pub fn frame_u(&self) -> i32 {
        if !self.active {
            BUTTON_SIZE * 2
        } else if self.disabled {
            BUTTON_SIZE
        } else if self.hovered {
            BUTTON_SIZE * 3
        } else {
            0
        }
    }

    fn contains(&self, mouse_x: i32, mouse_y: i32) -> bool {
        mouse_x >= self.x && mouse_y >= self.y && mouse_x < self.x + BUTTON_SIZE && mouse_y < self.y + BUTTON_SIZE
    }
}

/// What the screen keeps: its copy of the beacon's `levels`, primary and secondary effect, the buttons.
pub struct State {
    pub levels: i32,
    pub primary: i32,
    pub secondary: i32,
    pub buttons: Vec<Button>,
    accepts_payment: bool,
}

/// What a click on a button asks of the screen.
#[derive(PartialEq, Debug)]
pub enum Click {
    /// Cancel: the screen closes.
    Close,
    /// Done: `MC|Beacon` with the two effects, then the screen closes.
    Confirm(i32, i32),
    /// An effect button: the effect is chosen and the buttons are rebuilt (the selected one does nothing).
    Handled,
}

impl State {
    pub fn new(levels: i32, primary: i32, secondary: i32) -> Self {
        Self { levels, primary, secondary, buttons: Vec::new(), accepts_payment: false }
    }

    /// `init()`: the Done button at (x + 164, y + 107) and the Cancel button at (x + 190, y + 107), Done not active yet.
    pub fn init(&mut self, st: &ContainerState) {
        self.buttons.push(Button::new(-1, st.x + 164, st.y + 107, Kind::Done));
        self.buttons.push(Button::new(-2, st.x + 190, st.y + 107, Kind::Cancel));
        self.accepts_payment = true;
        self.buttons[0].active = false;
    }

    /// `tick()`: the first time the levels are known the effect buttons are made (a row of buttons per pyramid level 1 to 3 at
    /// y + 22 + 25 row, the secondary row at y + 47), inactive above the beacon's levels, the chosen effect shown as selected;
    /// Done works while there is a payment and a primary effect.
    pub fn tick(&mut self, st: &ContainerState, has_payment: bool) {
        if self.accepts_payment && self.levels >= 0 {
            self.accepts_payment = false;
            for (row, effects) in EFFECTS.iter().enumerate().take(3) {
                let n = effects.len() as i32;
                let width = n * 22 + (n - 1) * 2;
                for (k, &effect) in effects.iter().enumerate() {
                    let mut b = Button::new((row as i32) << 8 | effect, st.x + 76 + k as i32 * 24 - width / 2, st.y + 22 + row as i32 * 25, Kind::Effect { effect, strength: row as i32 });
                    if row as i32 >= self.levels {
                        b.active = false;
                    } else if effect == self.primary {
                        b.disabled = true;
                    }
                    self.buttons.push(b);
                }
            }
            let row = 3usize;
            let count = EFFECTS[row].len() as i32 + 1;
            let width = count * 22 + (count - 1) * 2;
            for (k, &effect) in EFFECTS[row].iter().enumerate() {
                let mut b = Button::new((row as i32) << 8 | effect, st.x + 167 + k as i32 * 24 - width / 2, st.y + 47, Kind::Effect { effect, strength: row as i32 });
                if row as i32 >= self.levels {
                    b.active = false;
                } else if effect == self.secondary {
                    b.disabled = true;
                }
                self.buttons.push(b);
            }
            if self.primary > 0 {
                let effect = self.primary;
                let mut b = Button::new((row as i32) << 8 | effect, st.x + 167 + (count - 1) * 24 - width / 2, st.y + 47, Kind::Effect { effect, strength: row as i32 });
                if row as i32 >= self.levels {
                    b.active = false;
                } else if effect == self.secondary {
                    b.disabled = true;
                }
                self.buttons.push(b);
            }
        }
        self.buttons[0].active = has_payment && self.primary > 0;
    }

    /// `BeaconBlockEntity.setPrimaryEffect(id)`: only an effect of the rows below the levels (at most three) stays.
    fn set_primary(&mut self, id: i32) {
        self.primary = 0;
        if EFFECTS.iter().take(self.levels.clamp(0, 3) as usize).any(|row| row.contains(&id)) {
            self.primary = id;
        }
    }

    /// `setSecondaryEffect(id)`: any effect of the four rows, from level 4.
    fn set_secondary(&mut self, id: i32) {
        self.secondary = 0;
        if self.levels >= 4 && EFFECTS.iter().any(|row| row.contains(&id)) {
            self.secondary = id;
        }
    }

    /// `Screen.mouseClicked` and `buttonClicked(button)`: the first active button under the mouse acts.
    pub fn click(&mut self, st: &ContainerState, has_payment: bool, mouse_x: i32, mouse_y: i32) -> Option<Click> {
        let mut i = 0;
        while i < self.buttons.len() {
            let b = self.buttons[i].clone();
            if b.active && b.contains(mouse_x, mouse_y) {
                match b.kind {
                    Kind::Cancel => return Some(Click::Close),
                    Kind::Done => return Some(Click::Confirm(self.primary, self.secondary)),
                    Kind::Effect { effect, .. } => {
                        if b.disabled {
                            return Some(Click::Handled);
                        }
                        if b.id >> 8 < 3 {
                            self.set_primary(effect);
                        } else {
                            self.set_secondary(effect);
                        }
                        self.buttons.clear();
                        self.init(st);
                        self.tick(st, has_payment);
                        return Some(Click::Handled);
                    }
                }
            }
            i += 1;
        }
        None
    }

    /// The tooltip of the hovered button: "Done", "Cancel", or the effect's name (" II" for the secondary row, except
    /// regeneration).
    pub fn tooltip(&self, lang: &Lang) -> Option<String> {
        let b = self.buttons.iter().find(|b| b.hovered)?;
        Some(match b.kind {
            Kind::Done => lang.translate("gui.done"),
            Kind::Cancel => lang.translate("gui.cancel"),
            Kind::Effect { effect, strength } => {
                let mut name = lang.translate(effect_key(effect));
                if strength >= 3 && effect != 10 {
                    name.push_str(" II");
                }
                name
            }
        })
    }
}

/// The payment slot's stack (the beacon's own inventory), for Done's `active`.
pub fn has_payment(player: &SharedPlayer) -> bool {
    player.borrow().open_slot(0).is_some()
}

/// `Screen.render`'s buttons: `BeaconButtonWidget.render`.
pub fn render_buttons(ctx: &mut Ctx, s: &mut State, mouse_x: i32, mouse_y: i32) {
    for b in s.buttons.iter_mut() {
        ctx.bind(TEXTURE);
        unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
        b.hovered = b.contains(mouse_x, mouse_y);
        crate::gui::draw_texture(&mut ctx.tess, 0.0, b.x, b.y, b.frame_u(), 219, BUTTON_SIZE, BUTTON_SIZE);
        let (tex, u, v) = b.icon();
        if tex != TEXTURE {
            ctx.bind(tex);
        }
        crate::gui::draw_texture(&mut ctx.tess, 0.0, b.x + 2, b.y + 2, u, v, 18, 18);
    }
}

/// `renderMenuBackground`: the panel and the four payment items (an emerald, a diamond, a gold and an iron ingot) at
/// (42 + 22k, 109).
pub fn render_background(ctx: &mut Ctx, st: &mut ContainerState) {
    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
    ctx.bind(TEXTURE);
    let (x, y) = (st.x, st.y);
    crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, x, y, 0, 0, st.background_width, st.background_height);
    unsafe {
        gl::PushMatrix();
        crate::item_render::lighting::turn_on_gui();
        gl::Enable(crate::item_render::RESCALE_NORMAL);
        gl::Enable(gl::LIGHTING);
    }
    st.items.z_offset = 100.0;
    for (k, id) in [388, 264, 266, 265].into_iter().enumerate() {
        let stack = mc_core::item::ItemStack::new(id, 1, 0);
        st.items.render_gui_item_with_glint(ctx, Some(&stack), x + 42 + k as i32 * 22, y + 109);
    }
    st.items.z_offset = 0.0;
    unsafe {
        gl::Disable(gl::LIGHTING);
        gl::PopMatrix();
        gl::Disable(crate::item_render::RESCALE_NORMAL);
    }
}

/// `renderLabels`: the two headings centred at (62, 10) and (169, 10), the hovered button's tooltip (relative to the panel).
pub fn render_labels(ctx: &mut Ctx, st: &mut ContainerState, s: &State, mouse_x: i32, mouse_y: i32) {
    crate::item_render::lighting::turn_off();
    for (key, x) in [("tile.beacon.primary", 62), ("tile.beacon.secondary", 169)] {
        let text = ctx.lang.translate(key);
        crate::gui::draw_centered_string(ctx, &text, x, 10, 14737632);
    }
    if let Some(text) = s.tooltip(&ctx.lang) {
        crate::container::render_tooltip(ctx, st, &[text], mouse_x - st.x, mouse_y - st.y);
    }
    crate::item_render::lighting::turn_on_gui();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::{OpenContainer, SandboxPlayer};
    use mc_core::item::ItemStack;
    use mc_core::menu::MenuKind;

    fn panel() -> ContainerState {
        let mut st = ContainerState::new();
        st.background_width = BACKGROUND_WIDTH;
        st.background_height = BACKGROUND_HEIGHT;
        st.init(320, 240);
        st
    }

    fn screen(levels: i32, primary: i32, secondary: i32, payment: bool) -> (ContainerState, State) {
        let st = panel();
        let mut s = State::new(levels, primary, secondary);
        s.init(&st);
        s.tick(&st, payment);
        (st, s)
    }

    /// `BeaconMenu`'s constructor: the payment slot (136, 110), the inventory from (36, 137), the hotbar at 137 + 58.
    #[test]
    fn slot_layout() {
        assert_eq!(slot_pos(0), (136, 110));
        assert_eq!(slot_pos(1), (36, 137));
        assert_eq!(slot_pos(27), (36 + 8 * 18, 137 + 2 * 18));
        assert_eq!(slot_pos(28), (36, 195));
        assert_eq!(slot_pos(36), (36 + 8 * 18, 195));
    }

    /// At level 4 with speed chosen: Done and Cancel, two buttons for level 1, two for level 2, one for level 3, regeneration
    /// and a second copy of the chosen primary power as the secondaries, in `BeaconScreen.tick`'s positions.
    #[test]
    fn the_buttons_of_a_full_pyramid() {
        let (st, s) = screen(4, 1, 0, true);
        let at = |id: i32| s.buttons.iter().find(|b| b.id == id).unwrap_or_else(|| panic!("button {id:#x}")).clone();
        assert_eq!(s.buttons.len(), 9);
        let (done, cancel) = (at(-1), at(-2));
        assert_eq!((done.x - st.x, done.y - st.y, cancel.x - st.x, cancel.y - st.y), (164, 107, 190, 107));
        assert!(done.active, "a payment and a primary effect");
        // row 0 (speed, haste): width 2 * 22 + 2 = 46, centred on x + 76
        let (speed, haste) = (at(1), at(3));
        assert_eq!((speed.x - st.x, speed.y - st.y, haste.x - st.x, haste.y - st.y), (76 - 23, 22, 76 - 23 + 24, 22));
        assert!(speed.disabled && !haste.disabled, "the chosen one is shown selected");
        // rows 1 and 2
        let (resistance, jump, strength) = (at(1 << 8 | 11), at(1 << 8 | 8), at(2 << 8 | 5));
        assert_eq!((resistance.y - st.y, jump.y - st.y, strength.y - st.y), (47, 47, 72));
        assert_eq!(strength.x - st.x, 76 - 11);
        // the secondaries: regeneration, then the primary again, 24 apart, centred on x + 167
        let (regen, copy) = (at(3 << 8 | 10), at(3 << 8 | 1));
        assert_eq!((regen.x - st.x, regen.y - st.y, copy.x - st.x, copy.y - st.y), (167 - 23, 47, 167 - 23 + 24, 47));
        assert!(s.buttons.iter().all(|b| b.id < 0 || b.active));
    }

    /// Buttons above the pyramid's levels are inactive; Done needs a payment and a primary power.
    #[test]
    fn levels_gate_the_buttons() {
        let (_, s) = screen(2, 0, 0, true);
        for b in &s.buttons {
            if let Kind::Effect { strength, .. } = b.kind {
                assert_eq!(b.active, strength < 2, "{:#x}", b.id);
            }
        }
        // (no primary power chosen: no second copy of it, and Done stays off)
        assert_eq!(s.buttons.len(), 2 + 2 + 2 + 1 + 1);
        assert!(!s.buttons[0].active);
        let (_, s) = screen(1, 1, 0, false);
        assert!(!s.buttons[0].active, "no payment");
        let (_, s) = screen(0, 0, 0, true);
        assert!(s.buttons.iter().filter(|b| matches!(b.kind, Kind::Effect { .. })).all(|b| !b.active));
    }

    /// A click on an effect chooses it (an effect of a row below the levels only) and the buttons are made again; the chosen
    /// one cannot be clicked; Done sends the choice, Cancel closes; an inactive button does nothing.
    #[test]
    fn clicks() {
        let (st, mut s) = screen(4, 0, 0, true);
        let centre = |s: &State, id: i32| {
            let b = s.buttons.iter().find(|b| b.id == id).unwrap();
            (b.x + 11, b.y + 11)
        };
        assert!(!s.buttons[0].active);
        let (x, y) = centre(&s, 3);
        assert_eq!(s.click(&st, true, x, y), Some(Click::Handled));
        assert_eq!(s.primary, 3);
        assert!(s.buttons.iter().find(|b| b.id == 3).unwrap().disabled);
        assert!(s.buttons[0].active, "a payment and a primary power");
        assert!(s.buttons.iter().any(|b| b.id == 3 << 8 | 3), "the chosen primary is also offered as a secondary");
        // the secondary: strength has no secondary row; regeneration does
        let (x, y) = centre(&s, 3 << 8 | 10);
        assert_eq!(s.click(&st, true, x, y), Some(Click::Handled));
        assert_eq!(s.secondary, 10);
        // the selected button does nothing
        let (x, y) = centre(&s, 3);
        assert_eq!(s.click(&st, true, x, y), Some(Click::Handled));
        assert_eq!((s.primary, s.secondary), (3, 10));
        let (x, y) = (s.buttons[0].x + 3, s.buttons[0].y + 3);
        assert_eq!(s.click(&st, true, x, y), Some(Click::Confirm(3, 10)));
        let (x, y) = (s.buttons[1].x + 3, s.buttons[1].y + 3);
        assert_eq!(s.click(&st, true, x, y), Some(Click::Close));
        // level 1: a level-2 power is not active
        let (st, mut s) = screen(1, 0, 0, true);
        let (x, y) = centre(&s, 1 << 8 | 11);
        assert_eq!(s.click(&st, true, x, y), None);
        assert_eq!(s.primary, 0);
        // `setPrimaryEffect` / `setSecondaryEffect`: only the rows below the levels, secondaries from level 4
        s.set_primary(11);
        assert_eq!(s.primary, 0);
        s.set_secondary(10);
        assert_eq!(s.secondary, 0);
    }

    /// The effect buttons' icons: the status effects' sprite sheet cells, 18 x 18 at (index % 8 * 18, 198 + index / 8 * 18).
    #[test]
    fn effect_icons_and_tooltips() {
        let icon = |effect: i32| Button::new(0, 0, 0, Kind::Effect { effect, strength: 0 }).icon();
        assert_eq!(icon(1), (ICONS, 0, 198));
        assert_eq!(icon(3), (ICONS, 36, 198));
        assert_eq!(icon(5), (ICONS, 72, 198));
        assert_eq!(icon(10), (ICONS, 126, 198));
        assert_eq!(icon(8), (ICONS, 36, 216));
        assert_eq!(icon(11), (ICONS, 108, 216));
        assert_eq!(Button::new(-1, 0, 0, Kind::Done).icon(), (TEXTURE, 90, 220));
        assert_eq!(Button::new(-2, 0, 0, Kind::Cancel).icon(), (TEXTURE, 112, 220));
        // the frame: normal 0, selected 22, inactive 44, hovered 66
        let mut b = Button::new(0, 0, 0, Kind::Done);
        assert_eq!(b.frame_u(), 0);
        b.hovered = true;
        assert_eq!(b.frame_u(), 66);
        b.disabled = true;
        assert_eq!(b.frame_u(), 22);
        b.active = false;
        assert_eq!(b.frame_u(), 44);
        // " II" on the secondary row, but not for regeneration
        let lang = Lang::load(b"potion.moveSpeed=Speed\npotion.regeneration=Regeneration\ngui.done=Done\n");
        let (_, mut s) = screen(4, 1, 0, true);
        for b in s.buttons.iter_mut() {
            b.hovered = b.id == 3 << 8 | 1;
        }
        assert_eq!(s.tooltip(&lang).as_deref(), Some("Speed II"));
        for b in s.buttons.iter_mut() {
            b.hovered = b.id == 3 << 8 | 10;
        }
        assert_eq!(s.tooltip(&lang).as_deref(), Some("Regeneration"));
        for b in s.buttons.iter_mut() {
            b.hovered = b.id == 1;
        }
        assert_eq!(s.tooltip(&lang).as_deref(), Some("Speed"));
    }

    /// Done sends the effects only if the payment slot gives an item up (`MC|Beacon`): the emerald is used up, the choice queued;
    /// without a payment nothing is. The payment slot takes one emerald, diamond, gold or iron ingot, never a stack.
    #[test]
    fn done_takes_the_payment() {
        let mut p = SandboxPlayer::new();
        p.creative = false;
        p.inv.items[0] = Some(ItemStack::new(388, 1, 0));
        p.inv.items[1] = Some(ItemStack::new(1, 5, 0));
        p.inv.items[2] = Some(ItemStack::new(264, 4, 0));
        p.open = Some(OpenContainer::new(MenuKind::Beacon(5, 70, 6), "container.beacon"));
        // hotbar slot k is menu slot 28 + k: stone is no payment, a stack of diamonds is not one item
        p.click_open_menu(29, 0, 1);
        p.click_open_menu(30, 0, 1);
        assert!(p.open_slot(0).is_none());
        p.beacon_confirm(1, 0);
        assert!(p.beacon_choices.is_empty(), "no payment, no effects");
        p.click_open_menu(28, 0, 1);
        assert_eq!(p.open_slot(0).map(|s| s.id), Some(388));
        assert!(payment_allowed(264) && !payment_allowed(1));
        p.beacon_confirm(1, 10);
        assert_eq!(p.beacon_choices, vec![(5, 70, 6, 1, 10)]);
        assert!(p.open_slot(0).is_none(), "the emerald is used up");
    }
}
