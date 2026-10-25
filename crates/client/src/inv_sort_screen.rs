//! The inventory layout editor (EXT-SORT-6; **not vanilla**, an extension; design `docs/extensions/inventory-sorting-design.md` section 12):
//! Options > Extensions... > Quality of Life > Sorting... > Edit Layouts...
//!
//! A picture of the player inventory and the hotbar (the lower part of the chest texture, the slots at vanilla's places), and beside it the rules of the
//! selected slot. Click a slot, then pick a rule for it: a tool type (the best one wins), one item (the creative screen's search list), a category of the
//! groups table, Food or Building Block; up to two fallbacks follow the first rule. Keep Empty, Locked and Kept are the slot's other marks. Every slot shows
//! its rule: the item as a grey ghost, a corner mark for the class of the rule, a tiny `2` / `3` when fallbacks follow, a dark slot for Keep Empty and
//! Locked, a lock for Kept. The model (`inv_sort::edit`) holds every change; this file draws and routes the mouse.
//!
//! Done writes the player's layouts to `rust-sorting.txt` (`inv_sort::store`). The pickers are in `inv_sort_pickers.rs`.

use std::cell::RefCell;
use std::rc::Rc;

use mc_core::inv_sort::rules::SLOTS;
use mc_core::inv_sort::{Rule, SlotState};
use render_gl::gl;

use crate::container::{self, ContainerState};
use crate::font::TextRenderer;
use crate::gui::{self, Button};
use crate::inv_sort::edit::{self, Editor};
use crate::inv_sort::store;
use crate::inv_sort_pickers::{ItemPickerScreen, LayoutsScreen, PickList, PickerKind};
use crate::item_render::{self, lighting, RESCALE_NORMAL};
use crate::screen::{render_background, Action, Base, ConfirmScreen, Screen};
use crate::{settings_store, Ctx};

/// The model, shared with the screens the editor opens.
pub type Shared = Rc<RefCell<Editor>>;

// ---- ids --------------------------------------------------------------------------------------------------------------------------------

const LAYOUT: i32 = 1;
const LAYOUTS: i32 = 2;
const USED: i32 = 3;
/// The rule rows are `ROW + i` and their remove buttons `REMOVE + i` (i = 0 to 2).
const ROW: i32 = 10;
const REMOVE: i32 = 20;
const TOOL: i32 = 30;
const ITEM: i32 = 31;
const CATEGORY: i32 = 32;
const PICK: i32 = 33;
const PREFER: i32 = 34;
const EMPTY: i32 = 35;
const LOCKED: i32 = 36;
const KEPT: i32 = 37;
const PRESETS: i32 = 40;
const RESET: i32 = 41;
const DONE: i32 = 200;
/// The id of the "Reset ...?" confirm screen.
const RESET_ID: i32 = 7101;

// ---- geometry (GUI pixels; the screens are laid out for 320 x 240, the least window, up) ----------------------------------------------------

/// The picture: the lower part of `generic_54.png` (the player inventory of a chest), 176 x 96 at v = 126.
pub const PIC_W: i32 = 176;
pub const PIC_H: i32 = 96;
const BUTTON_H: i32 = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// Where everything is for a window of `width x height` GUI pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geo {
    pub width: i32,
    pub height: i32,
    /// The left edge of the picture and the width of picture + panel.
    pub left: i32,
    pub total: i32,
    /// The picture's top left.
    pub pic: (i32, i32),
    pub panel_x: i32,
    pub panel_y: i32,
    pub panel_w: i32,
    pub top_y: i32,
    pub bottom_y: i32,
}

pub fn geo(width: i32, height: i32) -> Geo {
    let panel_w = (width - PIC_W - 4 - 8).clamp(120, 190);
    let total = PIC_W + 4 + panel_w;
    let left = ((width - total) / 2).max(0);
    let top_y = 18;
    let pic_y = top_y + BUTTON_H + 4;
    Geo { width, height, left, total, pic: (left, pic_y), panel_x: left + PIC_W + 4, panel_y: pic_y, panel_w, top_y, bottom_y: height - 26 }
}

/// The top left of the 16 x 16 item square of slot `slot` (0..9 the hotbar, 9..36 the main inventory, top left first): the chest screen's inventory
/// slots at `(8 + 18 c, 15 + 18 r)` and the hotbar at `(8 + 18 c, 73)` of the picture.
pub fn slot_origin(g: &Geo, slot: usize) -> (i32, i32) {
    let (px, py) = g.pic;
    if slot < 9 {
        (px + 8 + 18 * slot as i32, py + 73)
    } else {
        let i = slot as i32 - 9;
        (px + 8 + 18 * (i % 9), py + 15 + 18 * (i / 9))
    }
}

/// The slot under the pointer (`isMouseOverSlot`: the 16 x 16 square and a pixel round it).
pub fn slot_at(g: &Geo, x: i32, y: i32) -> Option<usize> {
    (0..SLOTS).find(|&s| {
        let (sx, sy) = slot_origin(g, s);
        x >= sx - 1 && x < sx + 17 && y >= sy - 1 && y < sy + 17
    })
}

/// Every button of the editor, `(id, rect)`: the layout row, the rule rows with their remove buttons, the three add buttons, Pick / Prefer, the two
/// states, Kept (under the picture) and the bottom row.
pub fn rects(g: &Geo) -> Vec<(i32, Rect)> {
    let r = |x, y, w| Rect { x, y, w, h: BUTTON_H };
    let mut v = Vec::new();
    // the top row: Layout, "...", Used Here
    let w1 = (g.total - 20 - 8) / 2;
    let w2 = g.total - 20 - 8 - w1;
    v.push((LAYOUT, r(g.left, g.top_y, w1)));
    v.push((LAYOUTS, r(g.left + w1 + 4, g.top_y, 20)));
    v.push((USED, r(g.left + w1 + 4 + 20 + 4, g.top_y, w2)));
    // the rule rows
    for i in 0..3 {
        let y = g.panel_y + 12 + 20 * i;
        v.push((ROW + i, r(g.panel_x, y, g.panel_w - 22)));
        v.push((REMOVE + i, r(g.panel_x + g.panel_w - 20, y, 20)));
    }
    let add_y = g.panel_y + 74;
    let third = (g.panel_w - 4) / 3;
    v.push((TOOL, r(g.panel_x, add_y, third)));
    v.push((ITEM, r(g.panel_x + third + 2, add_y, third)));
    v.push((CATEGORY, r(g.panel_x + 2 * (third + 2), add_y, g.panel_w - 2 * (third + 2))));
    let pick_y = add_y + 22;
    let pick_w = (g.panel_w - 2) / 3;
    v.push((PICK, r(g.panel_x, pick_y, pick_w)));
    v.push((PREFER, r(g.panel_x + pick_w + 2, pick_y, g.panel_w - pick_w - 2)));
    let state_y = pick_y + 22;
    let half = (g.panel_w - 2) / 2;
    v.push((EMPTY, r(g.panel_x, state_y, half)));
    v.push((LOCKED, r(g.panel_x + half + 2, state_y, g.panel_w - half - 2)));
    // Kept under the picture
    v.push((KEPT, r(g.left + (PIC_W - 110) / 2, g.pic.1 + PIC_H + 4, 110)));
    // the bottom row
    let bw = ((g.total - 8) / 3).min(120);
    let x0 = g.left + (g.total - (3 * bw + 8)) / 2;
    v.push((PRESETS, r(x0, g.bottom_y, bw)));
    v.push((RESET, r(x0 + bw + 4, g.bottom_y, bw)));
    v.push((DONE, r(x0 + 2 * (bw + 4), g.bottom_y, bw)));
    v
}

// ---- what a button does ------------------------------------------------------------------------------------------------------------------

/// The GL state the settings screens draw their buttons in: no lighting and no depth test (an item tooltip of the frame before leaves both on), white.
pub fn plain_state() {
    lighting::turn_off();
    unsafe {
        gl::Disable(gl::LIGHTING);
        gl::Disable(gl::DEPTH_TEST);
        gl::Disable(RESCALE_NORMAL);
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
    }
}

/// What a click on a button asks of the screen after the model has changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Stay,
    Layouts,
    Tool,
    Item,
    Category,
    Presets,
    Reset,
    Done,
}

/// The model's side of a click on button `id`; the screens it opens and Done are the caller's.
pub fn route(ed: &mut Editor, id: i32) -> Route {
    match id {
        LAYOUT => ed.cycle_layout(),
        LAYOUTS => return Route::Layouts,
        USED => {
            ed.use_here();
        }
        i if (ROW..ROW + 3).contains(&i) => {
            ed.select_row((i - ROW) as usize);
        }
        i if (REMOVE..REMOVE + 3).contains(&i) => {
            ed.remove_rule((i - REMOVE) as usize);
        }
        TOOL => return Route::Tool,
        ITEM => return Route::Item,
        CATEGORY => return Route::Category,
        PICK => {
            ed.cycle_pick();
        }
        PREFER => {
            ed.cycle_prefer();
        }
        EMPTY => ed.toggle_keep_empty(),
        LOCKED => ed.toggle_locked(),
        KEPT => ed.toggle_kept(),
        PRESETS => return Route::Presets,
        RESET => return Route::Reset,
        DONE => return Route::Done,
        _ => {}
    }
    Route::Stay
}

// ---- text -------------------------------------------------------------------------------------------------------------------------------

/// `text` cut to `width` pixels with `...` at the end.
pub fn fit(font: &TextRenderer, text: &str, width: i32) -> String {
    if font.width(text) <= width {
        return text.to_string();
    }
    let mut s = String::new();
    for c in text.chars() {
        let mut t = s.clone();
        t.push(c);
        if font.width(&format!("{t}...")) > width {
            break;
        }
        s = t;
    }
    format!("{s}...")
}

/// The first of `variants` (longest first) that fits `width` pixels of text (a button has 3 px of room each side), else the last one cut.
pub fn variant(font: &TextRenderer, variants: &[String], width: i32) -> String {
    let room = width - 6;
    variants.iter().find(|t| font.width(t) <= room).cloned().unwrap_or_else(|| fit(font, variants.last().map_or("", String::as_str), room))
}

fn on_off(b: bool) -> &'static str {
    if b {
        "ON"
    } else {
        "OFF"
    }
}

/// The hover text of a button (only with Option Hints on).
fn hint(id: i32) -> Option<&'static str> {
    Some(match id {
        LAYOUT => "Switches to your next layout.",
        LAYOUTS => "Adds, renames, copies and deletes layouts.",
        USED => "Makes this layout the one this world or server uses.",
        ROW..=12 => "The rule the buttons below set; the first one wins.",
        REMOVE..=22 => "Removes this rule.",
        TOOL => "The best tool of a type goes in this slot.",
        ITEM => "One item, or every variant of it.",
        CATEGORY => "A group of items or a block category.",
        PICK => "The best tool, or the most worn one first.",
        PREFER => "Tools with this enchantment rank first.",
        EMPTY => "The slot receives nothing unless the inventory is full.",
        LOCKED => "Sorting never touches this slot.",
        KEPT => "A deposit never empties this slot.",
        PRESETS => "Replaces the rules with a ready-made layout.",
        RESET => "Removes every rule and mark of this layout.",
        DONE => "Saves your layouts.",
        _ => return None,
    })
}

/// A rule in full, for the slot tooltip.
fn rule_full(rule: &Rule, lang: &crate::lang::Lang) -> String {
    match *rule {
        Rule::Category { group, subgroup } => edit::cap(&edit::category_path(group, subgroup)),
        _ => edit::rule_text(rule, &|s| item_render::hover_name(s, lang)),
    }
}

// ---- the screen -------------------------------------------------------------------------------------------------------------------------

/// What a scene sets up (`optgui=ext:sorteditor:<preset>:<slot>:<kept slots joined by +>`): a preset, the selected slot, the kept slots.
#[derive(Clone, Debug, Default)]
pub struct SceneSpec {
    pub preset: String,
    pub selected: Option<usize>,
    pub row: usize,
    pub kept: Vec<usize>,
}

pub struct InvSortScreen {
    base: Base,
    ed: Option<Shared>,
    /// A scene or a test: nothing is read from or written to the file.
    detached: bool,
    /// The file is from a newer version of the game: it is never written.
    newer: bool,
    cs: ContainerState,
    geo: Geo,
    status: String,
}

impl InvSortScreen {
    pub fn new() -> Self {
        Self { base: Base::default(), ed: None, detached: false, newer: false, cs: ContainerState::new(), geo: geo(320, 240), status: String::new() }
    }

    /// An editor over nothing stored with `spec` applied (a scene).
    pub fn scene(spec: &SceneSpec) -> Self {
        let mut ed = Editor::fresh("Steve");
        if !spec.preset.is_empty() {
            ed.load_preset(&spec.preset);
        }
        for &k in &spec.kept {
            ed.select(k);
            if !ed.is_kept(k) {
                ed.toggle_kept();
            }
        }
        if let Some(s) = spec.selected {
            ed.select(s);
            ed.select_row(spec.row);
        }
        let mut me = Self::new();
        me.detached = true;
        me.ed = Some(Rc::new(RefCell::new(ed)));
        me
    }

    /// The model (once the screen is open).
    pub fn model(&self) -> Shared {
        self.ed.clone().expect("the editor is open")
    }

    fn set(&mut self, id: i32, message: String) {
        self.base.button(id).message = message;
    }

    /// The texts, states and visibility of every button from the model.
    fn refresh(&mut self, ctx: &Ctx) {
        let Some(ed) = self.ed.clone() else { return };
        let ed = ed.borrow();
        let font = &ctx.font;
        let spec = ed.spec().clone();
        let rules = spec.rules().to_vec();
        let state_rules = matches!(spec.state, SlotState::Rules(_));
        let width = |b: &mut Base, id: i32| b.button(id).width;
        // the layout row
        let w = width(&mut self.base, LAYOUT);
        let t = variant(font, &[format!("Layout: {}", ed.name), ed.name.clone()], w);
        self.set(LAYOUT, t);
        self.set(LAYOUTS, "...".to_string());
        let (used, can) = (ed.used_here(), ed.can_use_here());
        let w = width(&mut self.base, USED);
        let t = if can { variant(font, &[format!("Used Here: {}", on_off(used)), on_off(used).to_string()], w) } else { variant(font, &["Not in a world".to_string(), "No world".to_string()], w) };
        self.set(USED, t);
        self.base.button(USED).active = can && !used;
        // the rule rows
        for i in 0..3usize {
            let w = width(&mut self.base, ROW + i as i32);
            let (text, shown, active) = match &spec.state {
                SlotState::KeepEmpty if i == 0 => ("Keep Empty".to_string(), true, false),
                SlotState::Locked if i == 0 => ("Locked".to_string(), true, false),
                SlotState::Rules(_) if i < rules.len() => (edit::rule_text(&rules[i], &|s| item_render::hover_name(s, &ctx.lang)), true, true),
                SlotState::Rules(_) if i == rules.len() => (if i == 0 { "(nothing set)" } else { "(add a fallback)" }.to_string(), true, true),
                _ => (String::new(), false, false),
            };
            let selected = state_rules && i == ed.row;
            let text = if selected { format!("\u{a7}e> {}", fit(font, &text, w - 6 - font.width("> "))) } else { fit(font, &text, w - 6) };
            let b = self.base.button(ROW + i as i32);
            b.message = text;
            b.visible = shown;
            b.active = active;
            let x = self.base.button(REMOVE + i as i32);
            x.message = "x".to_string();
            x.visible = state_rules && i < rules.len();
        }
        // add buttons
        for (id, long, short) in [(TOOL, "Tool...", "Tool"), (ITEM, "Item...", "Item"), (CATEGORY, "Category...", "Group")] {
            let w = width(&mut self.base, id);
            let t = variant(font, &[long.to_string(), long.trim_end_matches("...").to_string(), short.to_string()], w);
            self.set(id, t);
        }
        // Pick and Prefer for a tool rule
        let tool = ed.tool();
        let w = width(&mut self.base, PICK);
        let pick = match tool {
            Some((_, p, _)) => (p == mc_core::inv_sort::Pick::Best).then_some("Best").unwrap_or("Most Worn"),
            None => "Best",
        };
        let t = variant(font, &[format!("Pick: {pick}"), pick.to_string(), pick.split(' ').next().unwrap_or(pick).to_string()], w);
        self.set(PICK, t);
        let w = width(&mut self.base, PREFER);
        let pref = tool.map_or("Any", |(_, _, p)| edit::prefer_name(p));
        let t = variant(font, &[format!("Prefer: {pref}"), pref.to_string()], w);
        self.set(PREFER, t);
        for id in [PICK, PREFER] {
            self.base.button(id).visible = tool.is_some();
        }
        // the states and Kept
        let keep = matches!(spec.state, SlotState::KeepEmpty);
        let locked = matches!(spec.state, SlotState::Locked);
        let w = width(&mut self.base, EMPTY);
        let t = variant(font, &[format!("Keep Empty: {}", on_off(keep)), format!("Empty: {}", on_off(keep))], w);
        self.set(EMPTY, t);
        let w = width(&mut self.base, LOCKED);
        let t = variant(font, &[format!("Locked: {}", on_off(locked))], w);
        self.set(LOCKED, t);
        let t = format!("Kept: {}", on_off(spec.kept));
        self.set(KEPT, t);
        let w = width(&mut self.base, PRESETS);
        let t = variant(font, &["Presets...".to_string(), "Presets".to_string()], w);
        self.set(PRESETS, t);
        let w = width(&mut self.base, RESET);
        let t = variant(font, &["Reset Layout".to_string(), "Reset".to_string()], w);
        self.set(RESET, t);
        let done = ctx.lang.translate("gui.done");
        self.set(DONE, done);
    }

    /// Writes the layouts. False (and a line of text) when it could not.
    fn save(&mut self, ctx: &Ctx) -> bool {
        let Some(ed) = self.ed.clone() else { return true };
        if self.detached {
            return true;
        }
        if self.newer {
            self.status = "\u{a7}cThe sorting file is from a newer version: not saved.".to_string();
            return false;
        }
        let entry = ed.borrow_mut().commit();
        match store::save_player(&store::path(&ctx.game_dir), &entry) {
            Ok(()) => true,
            Err(e) => {
                eprintln!("[client] sorting: cannot write {}: {e}", store::FILE_NAME);
                self.status = format!("\u{a7}cCould not save {}.", store::FILE_NAME);
                false
            }
        }
    }

    fn button(&mut self, ctx: &mut Ctx, id: i32) -> Action {
        let ed = self.model();
        let route = route(&mut ed.borrow_mut(), id);
        match route {
            Route::Stay => Action::None,
            Route::Layouts => Action::Open(Box::new(LayoutsScreen::new(ed))),
            Route::Tool => Action::Open(Box::new(PickList::new(ed, PickerKind::Tools))),
            Route::Item => Action::Open(Box::new(ItemPickerScreen::new(ed))),
            Route::Category => Action::Open(Box::new(PickList::new(ed, PickerKind::Categories))),
            Route::Presets => Action::Open(Box::new(PickList::new(ed, PickerKind::Presets))),
            Route::Reset => {
                let name = ed.borrow().name.clone();
                let t = |k: &str| ctx.lang.translate(k);
                Action::Open(Box::new(ConfirmScreen::new(format!("Reset {name} to an empty layout?"), String::new(), t("gui.yes"), t("gui.cancel"), RESET_ID)))
            }
            Route::Done if self.save(ctx) => Action::Back,
            Route::Done => Action::None,
        }
    }

    // ---- drawing ----

    /// The picture, with the slots drawn over it.
    fn draw_picture(&mut self, ctx: &mut Ctx, mouse: (i32, i32)) {
        let g = self.geo;
        unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
        ctx.bind("textures/gui/container/generic_54.png");
        gui::draw_texture(&mut ctx.tess, 0.0, g.pic.0, g.pic.1, 0, 126, PIC_W, PIC_H);
        let label = ctx.lang.translate("container.inventory");
        ctx.font.draw(&mut ctx.res, &mut ctx.tess, &label, g.pic.0 + 8, g.pic.1 + 3, 4210752, false);
        let ed = self.model();
        let ed = ed.borrow();
        // the ghost icons
        lighting::turn_on_gui();
        unsafe { gl::Enable(RESCALE_NORMAL) };
        for s in 0..SLOTS {
            if let Some(rule) = ed.spec_of(s).rules().first() {
                let (x, y) = slot_origin(&g, s);
                unsafe { gl::Enable(gl::DEPTH_TEST) };
                self.cs.items.z_offset = 100.0;
                self.cs.items.render_gui_item(ctx, &edit::rule_icon(rule), x, y);
                self.cs.items.z_offset = 0.0;
            }
        }
        unsafe { gl::Disable(RESCALE_NORMAL) };
        lighting::turn_off();
        unsafe {
            gl::Disable(gl::LIGHTING);
            gl::Disable(gl::DEPTH_TEST);
        }
        let hovered = slot_at(&g, mouse.0, mouse.1);
        let fill = |ctx: &mut Ctx, x1: i32, y1: i32, x2: i32, y2: i32, argb: u32| gui::fill(&mut ctx.tess, x1, y1, x2, y2, argb as i32);
        for s in 0..SLOTS {
            let (x, y) = slot_origin(&g, s);
            let spec = ed.spec_of(s);
            let rules = spec.rules();
            if !rules.is_empty() {
                // the item is a ghost: the grey of an empty slot over it
                fill(ctx, x, y, x + 16, y + 16, 0xA08B_8B8B);
            }
            if !matches!(spec.state, SlotState::Rules(_)) {
                fill(ctx, x, y, x + 16, y + 16, 0x6000_0000);
                if spec.state == SlotState::Locked {
                    for (x1, y1, x2, y2) in [(x - 1, y - 1, x + 17, y), (x - 1, y + 16, x + 17, y + 17), (x - 1, y, x, y + 16), (x + 16, y, x + 17, y + 16)] {
                        fill(ctx, x1, y1, x2, y2, 0xFF8B_8B8B);
                    }
                }
            }
            if hovered == Some(s) || ed.selected == s {
                fill(ctx, x, y, x + 16, y + 16, 0x80FF_FFFF);
            }
            if ed.selected == s {
                for (x1, y1, x2, y2) in [(x - 1, y - 1, x + 17, y), (x - 1, y + 16, x + 17, y + 17), (x - 1, y, x, y + 16), (x + 16, y, x + 17, y + 16)] {
                    fill(ctx, x1, y1, x2, y2, 0xFFFF_FF55);
                }
            }
            if let Some(rule) = rules.first() {
                // the class mark: a 3 x 3 corner
                fill(ctx, x, y, x + 3, y + 3, 0xFF00_0000);
                fill(ctx, x, y, x + 2, y + 2, edit::rule_mark(rule));
            }
            if spec.kept {
                draw_lock(ctx, x, y + 6);
            }
            if rules.len() > 1 {
                self.cs.items.render_gui_item_decoration(ctx, Some(&edit::rule_icon(&rules[0])), x, y, Some(&rules.len().to_string()));
            }
        }
        // (the buttons draw after this with the lighting and the depth test off: with the depth test on, a text's shadow hides the text)
    }

    /// The tooltip of the slot under the pointer: its name, its rules, its marks.
    fn slot_tooltip(&self, ctx: &Ctx, slot: usize) -> Vec<String> {
        let ed = self.model();
        let ed = ed.borrow();
        let spec = ed.spec_of(slot);
        let mut lines = vec![format!("\u{a7}f{}", edit::slot_title(slot))];
        match &spec.state {
            SlotState::KeepEmpty => lines.push("\u{a7}7Keep Empty".to_string()),
            SlotState::Locked => lines.push("\u{a7}7Locked".to_string()),
            SlotState::Rules(r) if r.is_empty() => lines.push("\u{a7}7Nothing set".to_string()),
            SlotState::Rules(r) => {
                for (i, rule) in r.iter().enumerate() {
                    lines.push(format!("\u{a7}7{}. {}", i + 1, rule_full(rule, &ctx.lang)));
                }
            }
        }
        if spec.kept {
            lines.push("\u{a7}6Kept".to_string());
        }
        lines
    }

    /// `--do screen:WHAT` / the scene steps: `slot:h1`, `rule:tool:pickaxe` (also `item:<id>:<meta>`, `type:<id>`, `category:<group>`, `food`, `block`),
    /// `fallback`, `kept`, `empty`, `locked`, `preset:<name>`, `reset`, `done`.
    fn step(&mut self, ctx: &mut Ctx, what: &str) -> Action {
        let ed = self.model();
        let mut parts = what.splitn(2, ':');
        let (name, arg) = (parts.next().unwrap_or("").trim().to_ascii_lowercase(), parts.next().unwrap_or("").trim().to_string());
        match name.as_str() {
            "slot" => match mc_core::inv_sort::rules::parse_slot_name(&arg) {
                Some(i) => ed.borrow_mut().select(i),
                None => eprintln!("[client] screen:slot:{arg}: no such slot"),
            },
            "rule" => match parse_rule(&arg) {
                Some(r) => {
                    ed.borrow_mut().set_rule(r);
                }
                None => eprintln!("[client] screen:rule:{arg}: no such rule"),
            },
            "fallback" => {
                let n = ed.borrow().rules().len();
                ed.borrow_mut().select_row(n);
            }
            "kept" => ed.borrow_mut().toggle_kept(),
            "empty" => ed.borrow_mut().toggle_keep_empty(),
            "locked" => ed.borrow_mut().toggle_locked(),
            "pick" => {
                ed.borrow_mut().cycle_pick();
            }
            "prefer" => {
                ed.borrow_mut().cycle_prefer();
            }
            "preset" => {
                if !ed.borrow_mut().load_preset(&arg) {
                    eprintln!("[client] screen:preset:{arg}: no such preset");
                }
            }
            "reset" => ed.borrow_mut().reset(),
            "used" => {
                ed.borrow_mut().use_here();
            }
            "done" => {
                if self.save(ctx) {
                    return Action::Back;
                }
            }
            other => eprintln!("[client] screen:{other}: the layout editor has no such step"),
        }
        Action::None
    }
}

impl Default for InvSortScreen {
    fn default() -> Self {
        Self::new()
    }
}

/// `tool:pickaxe`, `item:50:0`, `type:35`, `category:food` (or `category:group/subgroup`), `food`, `block`.
fn parse_rule(text: &str) -> Option<Rule> {
    let (kind, arg) = text.split_once(':').unwrap_or((text, ""));
    let kind = kind.trim().to_ascii_lowercase();
    let rest: Vec<&str> = arg.split(':').map(str::trim).collect();
    let num = |i: usize| rest.get(i).and_then(|v| v.parse::<i32>().ok());
    match kind.as_str() {
        "tool" => mc_core::inv_sort::ToolType::from_word(&rest.first()?.to_ascii_lowercase()).map(Rule::tool),
        "item" => Some(Rule::Item { id: num(0)?, meta: num(1).unwrap_or(0) }),
        "type" => Some(Rule::ItemType { id: num(0)? }),
        // (a group's name holds a colon itself: `building: stone/cobblestone`)
        "category" => {
            let (g, s) = arg.split_once('/').map_or((arg, None), |(g, s)| (g, Some(s)));
            let group = mc_core::inv_sort::rules::group_index(&g.trim().to_ascii_lowercase())?;
            match s {
                None => Some(Rule::Category { group, subgroup: None }),
                Some(s) => Some(Rule::Category { group, subgroup: Some(mc_core::inv_sort::rules::subgroup_index(group, &s.trim().to_ascii_lowercase())?) }),
            }
        }
        "food" => Some(Rule::Food),
        "block" => Some(Rule::BuildingBlock),
        _ => None,
    }
}

/// The mark of a kept slot: a small padlock at the bottom left of the slot's square (`y` is the top of the lock).
fn draw_lock(ctx: &mut Ctx, x: i32, y: i32) {
    let fill = |ctx: &mut Ctx, x1: i32, y1: i32, x2: i32, y2: i32, argb: u32| gui::fill(&mut ctx.tess, x1, y1, x2, y2, argb as i32);
    // the shackle, then the body with a keyhole
    fill(ctx, x + 1, y + 1, x + 6, y + 6, 0xFF00_0000);
    fill(ctx, x + 2, y + 2, x + 5, y + 6, 0xFFE8_B030);
    fill(ctx, x + 3, y + 3, x + 4, y + 6, 0xFF00_0000);
    fill(ctx, x, y + 4, x + 7, y + 10, 0xFF00_0000);
    fill(ctx, x + 1, y + 5, x + 6, y + 9, 0xFFE8_B030);
    fill(ctx, x + 3, y + 6, x + 4, y + 8, 0xFF00_0000);
}

impl Screen for InvSortScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.cs.init(width, height);
        self.geo = geo(width, height);
        if self.ed.is_none() {
            let loaded = store::load(&store::path(&ctx.game_dir));
            if let Some(p) = loaded.problems.first() {
                self.status = format!("\u{a7}eSorting file: line {} skipped", p.line);
            }
            self.newer = loaded.newer;
            let scope = store::scope();
            self.ed = Some(Rc::new(RefCell::new(Editor::open(loaded.file, &ctx.local.name, scope.as_deref()))));
        }
        for (id, r) in rects(&self.geo) {
            self.base.buttons.push(Button::sized(id, r.x, r.y, r.w, r.h, ""));
        }
        self.refresh(ctx);
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        self.refresh(ctx);
        let g = self.geo;
        plain_state();
        render_background(ctx, g.width, g.height);
        gui::draw_centered_string(ctx, "Inventory Layout", g.width / 2, 6, 16777215);
        self.draw_picture(ctx, (mouse_x, mouse_y));
        plain_state();
        // the selected slot's name over the rule rows
        let ed = self.model();
        let (title, kept) = {
            let ed = ed.borrow();
            (edit::slot_title(ed.selected), ed.spec().kept)
        };
        let title = if kept { format!("{title} \u{a7}6(kept)") } else { title };
        gui::draw_string(ctx, &title, g.panel_x, g.panel_y, 16777215);
        if !self.status.is_empty() {
            let line = fit(&ctx.font, &self.status, g.width - 8);
            gui::draw_centered_string(ctx, &line, g.width / 2, g.bottom_y - 11, 16777215);
        }
        self.base.render_buttons(ctx, mouse_x, mouse_y);
        // the tooltips: the slot's rules, else the button's hint (with Option Hints)
        self.cs.init(g.width, g.height);
        if let Some(s) = slot_at(&g, mouse_x, mouse_y) {
            let lines = self.slot_tooltip(ctx, s);
            container::render_tooltip(ctx, &mut self.cs, &lines, mouse_x, mouse_y);
        } else if settings_store::option_hints() {
            let hovered = self.base.buttons.iter().find(|b| b.visible && mouse_x >= b.x && mouse_y >= b.y && mouse_x < b.x + b.width && mouse_y < b.y + b.height).map(|b| b.id);
            if let Some(text) = hovered.and_then(hint) {
                crate::settings_screens::draw_tooltip(ctx, text, mouse_x, mouse_y, g.width, g.height);
            }
        }
        plain_state();
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        if let Some(&id) = self.base.clicked(ctx, mouse_x, mouse_y, button).first() {
            // Shift-click on a rule row moves that rule up (a fallback ahead of the rule before it)
            if ctx.shift && (ROW..ROW + 3).contains(&id) {
                self.model().borrow_mut().move_rule((id - ROW) as usize, true);
                return Action::None;
            }
            return self.button(ctx, id);
        }
        if let Some(s) = slot_at(&self.geo, mouse_x, mouse_y) {
            let ed = self.model();
            let mut ed = ed.borrow_mut();
            match button {
                0 if ctx.shift && s != ed.selected => {
                    let from = ed.selected;
                    ed.copy_slot(from, s);
                }
                0 => ed.select(s),
                1 => ed.clear_slot(s),
                _ => {}
            }
        }
        Action::None
    }

    fn mouse_released(&mut self, _ctx: &mut Ctx, _x: i32, _y: i32, button: i32) {
        self.base.released(button);
    }

    fn key_pressed(&mut self, ctx: &mut Ctx, _chr: char, key: i32) -> Action {
        match key {
            crate::keys::ESCAPE => {
                // (what is set is not thrown away: Escape saves like Done and closes the screens)
                if self.save(ctx) {
                    return Action::Close;
                }
            }
            // Q clears the selected rule
            16 => {
                let ed = self.model();
                let row = ed.borrow().row;
                ed.borrow_mut().remove_rule(row);
            }
            _ => {}
        }
        Action::None
    }

    fn confirm_result(&mut self, _ctx: &mut Ctx, result: bool, id: i32) -> Action {
        if result && id == RESET_ID {
            self.model().borrow_mut().reset();
        }
        Action::None
    }

    fn script_screen(&mut self, ctx: &mut Ctx, what: &str) -> Option<Action> {
        Some(self.step(ctx, what))
    }
}

// ---- the named screens (`--open ext:<name>`, the scene key `optgui=ext:<name>:..`) -----------------------------------------------------------

/// The screens of the sorting editor by name: `sorteditor:<preset>:<slot>[:<kept slots joined by +>[:<rule row>]]`, `sortitems[:<search text>]`,
/// `sortcategories[:<group to open>]`, `sorttools`, `sortpresets`, `sortlayouts`. They run over a model that is not stored (Steve, the Standard
/// layout), for the scenes and for tests.
pub fn named(name: &str) -> Option<Box<dyn Screen>> {
    let mut parts = name.split(':').map(str::trim);
    let head = parts.next()?.to_ascii_lowercase();
    let rest: Vec<&str> = parts.collect();
    let arg = |i: usize| rest.get(i).copied().unwrap_or("");
    let slot = |s: &str| mc_core::inv_sort::rules::parse_slot_name(s);
    let model = |preset: &str| {
        let mut e = Editor::fresh("Steve");
        if !preset.is_empty() {
            e.load_preset(&capitalise(preset));
        }
        Rc::new(RefCell::new(e))
    };
    Some(match head.as_str() {
        "sorteditor" => Box::new(InvSortScreen::scene(&SceneSpec {
            preset: capitalise(arg(0)),
            selected: slot(arg(1)),
            row: arg(3).parse().unwrap_or(0),
            kept: arg(2).split('+').filter_map(slot).collect(),
        })),
        "sortitems" => Box::new(ItemPickerScreen::new(model("")).with_search(arg(0))),
        "sortcategories" => Box::new(PickList::new(model(""), PickerKind::Categories).opened(arg(0))),
        "sorttools" => Box::new(PickList::new(model(""), PickerKind::Tools)),
        "sortpresets" => Box::new(PickList::new(model(arg(0)), PickerKind::Presets)),
        "sortlayouts" => Box::new(LayoutsScreen::new(model(arg(0)))),
        _ => return None,
    })
}

/// `miner` -> `Miner` (a preset by its name in any case).
fn capitalise(name: &str) -> String {
    mc_core::inv_sort::PRESET_NAMES.iter().find(|p| p.eq_ignore_ascii_case(name)).map_or_else(String::new, |p| (*p).to_string())
}

#[cfg(test)]
#[path = "inv_sort_screen_tests.rs"]
mod tests;
