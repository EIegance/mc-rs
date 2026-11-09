//! The screens the layout editor opens (EXT-SORT-6; design 12.2 to 12.4): the item picker (the creative screen's search list), the category / tool /
//! preset lists (vanilla's scrolling list) and the layouts list. They all work on the editor's shared model (`inv_sort::edit::Editor`): a pick sets the rule
//! of the selected row and goes back.

use mc_core::inv_sort::groups_table::{GROUPS, SUBGROUPS};
use mc_core::inv_sort::{Rule, ToolType, PRESET_NAMES};
use mc_core::item::ItemStack;
use render_gl::gl;

use crate::container::{self, ContainerState};
use crate::flat_screens::{draw_plain, render_icon};
use crate::gui::{self, Button};
use crate::inv_sort::edit;
use crate::inv_sort_screen::{fit, plain_state, Shared};
use crate::item_render::{lighting, RESCALE_NORMAL};
use crate::screen::{render_background, Action, Base, ConfirmScreen, Screen};
use crate::widgets::{ListWidget, TextField};
use crate::Ctx;

const SELECT: i32 = 0;
const CANCEL: i32 = 1;
const PRESET_ID: i32 = 7102;
const DELETE_ID: i32 = 7103;

// ---- the item picker --------------------------------------------------------------------------------------------------------------------

const MATCH: i32 = 1;
/// The creative search tab: 195 x 136, the 9 x 5 grid at (9, 18), the scroll bar at (175, 18) 12 x 15 in a 112 px track.
const PANEL_W: i32 = 195;
const PANEL_H: i32 = 136;

/// `Item...`: the creative screen's search tab (the same list in creative order, the same search by tooltip text, the same scroll bar) over a panel of
/// its own. Clicking an item sets the rule: this variant only (an Item rule) or any variant (an Item Type rule), as the Match button says.
pub struct ItemPickerScreen {
    base: Base,
    ed: Shared,
    st: ContainerState,
    search: TextField,
    /// The text the search field starts with.
    start_text: String,
    items: Vec<ItemStack>,
    scroll: f32,
    scrolling: bool,
    was_down: bool,
    any_variant: bool,
    opened: bool,
}

impl ItemPickerScreen {
    pub fn new(ed: Shared) -> Self {
        Self {
            base: Base::default(),
            ed,
            st: ContainerState::new(),
            search: TextField::new(0, 0, 0, 0),
            start_text: String::new(),
            items: Vec::new(),
            scroll: 0.0,
            scrolling: false,
            was_down: false,
            any_variant: false,
            opened: false,
        }
    }

    /// A scene: the search field starts with this text.
    pub fn with_search(mut self, text: &str) -> Self {
        self.start_text = text.to_string();
        self
    }

    fn rows(&self) -> i32 {
        self.items.len() as i32 / 9 - 5 + 1
    }

    fn has_scrollbar(&self) -> bool {
        self.items.len() > 45
    }

    /// `scrollItems(position)`: the first visible row.
    fn first_row(&self) -> i32 {
        (((self.scroll * self.rows() as f32) as f64 + 0.5) as i32).max(0)
    }

    fn search(&mut self, ctx: &Ctx) {
        self.items = crate::creative::search_items(&self.search.text(), ctx.options.advanced_item_tooltips, &ctx.lang);
        self.scroll = 0.0;
    }

    /// The item at grid cell (col, row) of the visible 9 x 5.
    fn item_at(&self, col: i32, row: i32) -> Option<&ItemStack> {
        let k = col + (row + self.first_row()) * 9;
        usize::try_from(k).ok().and_then(|k| self.items.get(k))
    }

    fn cell_at(&self, mx: i32, my: i32) -> Option<(i32, i32)> {
        (0..5).flat_map(|r| (0..9).map(move |c| (c, r))).find(|&(c, r)| {
            let (x, y) = (self.st.x + 9 + c * 18, self.st.y + 18 + r * 18);
            mx >= x - 1 && mx < x + 17 && my >= y - 1 && my < y + 17
        })
    }

    fn match_text(&self) -> String {
        format!("Match: {}", if self.any_variant { "Any Variant" } else { "This Variant" })
    }
}

impl Screen for ItemPickerScreen {
    fn repeat_events(&self) -> bool {
        true
    }

    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.st.background_width = PANEL_W;
        self.st.background_height = PANEL_H;
        self.st.init(width, height);
        self.st.y = 22;
        let keep = self.opened.then(|| self.search.text());
        let mut f = TextField::new(self.st.x + 82, self.st.y + 6, 89, 9);
        f.set_max_length(15);
        f.has_border = false;
        f.editable_color = 16777215;
        f.focus_unlocked = false;
        f.set_focused(true);
        f.set_text(&ctx.font, keep.as_deref().unwrap_or(&self.start_text));
        self.search = f;
        self.search(ctx);
        self.opened = true;
        let by = height - 28;
        let text = self.match_text();
        self.base.buttons.push(Button::sized(MATCH, width / 2 - 155, by, 150, 20, &text));
        self.base.buttons.push(Button::sized(CANCEL, width / 2 + 5, by, 150, 20, &ctx.lang.translate("gui.cancel")));
    }

    fn tick(&mut self, _ctx: &mut Ctx) {
        self.search.tick();
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        // the wheel scrolls the list, a press on the bar drags it (`CreativeInventoryScreen.handleMouse` / `render`)
        for d in std::mem::take(&mut ctx.wheel) {
            if self.has_scrollbar() {
                self.scroll = (self.scroll as f64 - d.signum() as f64 / self.rows() as f64) as f32;
                self.scroll = self.scroll.clamp(0.0, 1.0);
            }
        }
        let down = ctx.ui_mouse_down;
        let (x0, y0) = (self.st.x + 175, self.st.y + 18);
        let (x1, y1) = (x0 + 14, y0 + 112);
        if !self.was_down && down && mouse_x >= x0 && mouse_y >= y0 && mouse_x < x1 && mouse_y < y1 {
            self.scrolling = self.has_scrollbar();
        }
        if !down {
            self.scrolling = false;
        }
        self.was_down = down;
        if self.scrolling {
            self.scroll = (((mouse_y - y0) as f32 - 7.5) / ((y1 - y0) as f32 - 15.0)).clamp(0.0, 1.0);
        }
        let w = self.st.width;
        plain_state();
        render_background(ctx, w, self.st.height);
        gui::draw_centered_string(ctx, "Choose an Item", w / 2, 8, 16777215);
        unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
        lighting::turn_on_gui();
        ctx.bind("textures/gui/container/creative_inventory/tab_item_search.png");
        gui::draw_texture(&mut ctx.tess, 0.0, self.st.x, self.st.y, 0, 0, PANEL_W, PANEL_H);
        self.search.render(ctx);
        unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
        ctx.bind("textures/gui/container/creative_inventory/tabs.png");
        let knob = ((y1 - y0 - 17) as f32 * self.scroll) as i32;
        gui::draw_texture(&mut ctx.tess, 0.0, x0, y0 + knob, 232 + if self.has_scrollbar() { 0 } else { 12 }, 0, 12, 15);
        // the items
        unsafe { gl::Enable(RESCALE_NORMAL) };
        for r in 0..5 {
            for c in 0..9 {
                if let Some(stack) = self.item_at(c, r).cloned() {
                    let (x, y) = (self.st.x + 9 + c * 18, self.st.y + 18 + r * 18);
                    unsafe { gl::Enable(gl::DEPTH_TEST) };
                    self.st.items.z_offset = 100.0;
                    self.st.items.render_gui_item_with_glint(ctx, Some(&stack), x, y);
                    self.st.items.z_offset = 0.0;
                }
            }
        }
        unsafe { gl::Disable(RESCALE_NORMAL) };
        lighting::turn_off();
        unsafe {
            gl::Disable(gl::LIGHTING);
            gl::Disable(gl::DEPTH_TEST);
        }
        let hovered = self.cell_at(mouse_x, mouse_y).filter(|&(c, r)| self.item_at(c, r).is_some());
        if let Some((c, r)) = hovered {
            let (x, y) = (self.st.x + 9 + c * 18, self.st.y + 18 + r * 18);
            container::fill_gradient(ctx, 0.0, x, y, x + 16, y + 16, -2130706433, -2130706433);
        }
        self.base.render_buttons(ctx, mouse_x, mouse_y);
        if let Some(stack) = hovered.and_then(|(c, r)| self.item_at(c, r)).cloned() {
            let lines = container::item_tooltip_lines(ctx, &stack);
            container::render_tooltip(ctx, &mut self.st, &lines, mouse_x, mouse_y);
        }
        plain_state();
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        self.search.mouse_clicked(ctx, mouse_x, mouse_y, button);
        if let Some(&id) = self.base.clicked(ctx, mouse_x, mouse_y, button).first() {
            return match id {
                MATCH => {
                    self.any_variant = !self.any_variant;
                    let text = self.match_text();
                    self.base.button(MATCH).message = text;
                    Action::None
                }
                _ => Action::Back,
            };
        }
        if button == 0 {
            if let Some(stack) = self.cell_at(mouse_x, mouse_y).and_then(|(c, r)| self.item_at(c, r)).cloned() {
                let rule = if self.any_variant { Rule::ItemType { id: stack.id } } else { Rule::Item { id: stack.id, meta: stack.metadata } };
                self.ed.borrow_mut().set_rule(rule);
                return Action::Back;
            }
        }
        Action::None
    }

    fn mouse_released(&mut self, _ctx: &mut Ctx, _x: i32, _y: i32, button: i32) {
        self.base.released(button);
    }

    fn key_pressed(&mut self, ctx: &mut Ctx, chr: char, key: i32) -> Action {
        if self.search.key_pressed(ctx, chr, key) {
            self.search(ctx);
            Action::None
        } else if key == crate::keys::ESCAPE {
            Action::Back
        } else {
            Action::None
        }
    }

    /// `--do screen:WHAT`: `search:TEXT`, `pick:INDEX` (the item at that place of the list), `any` (the Match button), `cancel`.
    fn script_screen(&mut self, ctx: &mut Ctx, what: &str) -> Option<Action> {
        let (name, arg) = what.split_once(':').unwrap_or((what, ""));
        match name.trim().to_ascii_lowercase().as_str() {
            "search" => {
                self.search.set_text(&ctx.font, arg.trim());
                self.search(ctx);
            }
            "any" => {
                self.any_variant = !self.any_variant;
                let text = self.match_text();
                self.base.button(MATCH).message = text;
            }
            "pick" => {
                if let Some(stack) = arg.trim().parse::<usize>().ok().and_then(|i| self.items.get(i)).cloned() {
                    let rule = if self.any_variant { Rule::ItemType { id: stack.id } } else { Rule::Item { id: stack.id, meta: stack.metadata } };
                    self.ed.borrow_mut().set_rule(rule);
                    return Some(Action::Back);
                }
                eprintln!("[client] screen:pick:{arg}: no such item");
            }
            "cancel" => return Some(Action::Back),
            other => eprintln!("[client] screen:{other}: the item picker has no such step"),
        }
        Some(Action::None)
    }
}

// ---- the lists --------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickerKind {
    /// The tool types, Food (best) and Building Block (most).
    Tools,
    /// The groups of the table with their subgroups.
    Categories,
    /// The built-in layouts.
    Presets,
}

#[derive(Clone, Debug, PartialEq)]
enum Value {
    Rule(Rule),
    Preset(&'static str),
}

struct Entry {
    icon: ItemStack,
    text: String,
    indent: i32,
    value: Value,
    /// A group with subgroups: whether they are shown.
    toggle: Option<bool>,
}

/// The groups in the order of the list: the block groups first (the building groups, wood, colourful blocks, light and glass, redstone), then the rest.
pub fn group_order() -> Vec<u8> {
    const BLOCKS: [u8; 7] = [0, 1, 2, 3, 4, 6, 9];
    let mut v: Vec<u8> = BLOCKS.to_vec();
    v.extend((0..GROUPS.len() as u8).filter(|g| !BLOCKS.contains(g)));
    v
}

/// The icon of a preset in the list.
fn preset_icon(name: &str) -> ItemStack {
    ItemStack::new(
        match name {
            "Fighter" => 276,
            "Miner" => 278,
            "Builder" => 4,
            "Farmer" => 293,
            _ => 58,
        },
        1,
        0,
    )
}

/// `Tool...`, `Category...` and `Presets...`: a vanilla scrolling list of 24 px rows with the icon and the name; Select (or a double click) takes the
/// row. A group with subgroups has a `+` / `-` at its right end that shows or hides them.
pub struct PickList {
    base: Base,
    ed: Shared,
    kind: PickerKind,
    list: ListWidget,
    entries: Vec<Entry>,
    selected: Option<usize>,
    expanded: Vec<u8>,
    /// The preset waiting for the answer of "Replace ... with the ... preset?".
    asked: Option<&'static str>,
}

impl PickList {
    pub fn new(ed: Shared, kind: PickerKind) -> Self {
        Self { base: Base::default(), ed, kind, list: ListWidget::new(0, 0, 0, 0, 24), entries: Vec::new(), selected: None, expanded: Vec::new(), asked: None }
    }

    /// A scene: this group (by name) starts open.
    pub fn opened(mut self, group: &str) -> Self {
        if let Some(g) = mc_core::inv_sort::rules::group_index(&group.to_ascii_lowercase()) {
            self.expanded.push(g);
        }
        self
    }

    fn title(&self) -> &'static str {
        match self.kind {
            PickerKind::Tools => "Choose a Tool",
            PickerKind::Categories => "Choose a Category",
            PickerKind::Presets => "Presets",
        }
    }

    fn build(&mut self) {
        let mut v = Vec::new();
        match self.kind {
            PickerKind::Tools => {
                for t in ToolType::ALL {
                    let r = Rule::tool(t);
                    v.push(Entry { icon: edit::rule_icon(&r), text: edit::tool_name(t).to_string(), indent: 0, value: Value::Rule(r), toggle: None });
                }
                v.push(Entry { icon: edit::rule_icon(&Rule::Food), text: "Food (best)".to_string(), indent: 0, value: Value::Rule(Rule::Food), toggle: None });
                v.push(Entry { icon: edit::rule_icon(&Rule::BuildingBlock), text: "Building Block (most)".to_string(), indent: 0, value: Value::Rule(Rule::BuildingBlock), toggle: None });
            }
            PickerKind::Categories => {
                for g in group_order() {
                    let subs: Vec<usize> = SUBGROUPS.iter().enumerate().filter(|(_, s)| s.group == g).map(|(i, _)| i).collect();
                    let open = self.expanded.contains(&g);
                    let r = Rule::Category { group: g, subgroup: None };
                    v.push(Entry { icon: edit::rule_icon(&r), text: edit::cap(GROUPS[usize::from(g)].0), indent: 0, value: Value::Rule(r), toggle: (subs.len() > 1).then_some(open) });
                    if open && subs.len() > 1 {
                        for i in subs {
                            let r = Rule::Category { group: g, subgroup: Some(i as u8) };
                            v.push(Entry { icon: edit::rule_icon(&r), text: edit::cap(SUBGROUPS[i].name), indent: 12, value: Value::Rule(r), toggle: None });
                        }
                    }
                }
            }
            PickerKind::Presets => {
                for name in PRESET_NAMES {
                    v.push(Entry { icon: preset_icon(name), text: name.to_string(), indent: 0, value: Value::Preset(name), toggle: None });
                }
            }
        }
        self.entries = v;
    }

    fn confirm(&mut self, ctx: &mut Ctx) -> Action {
        let Some(i) = self.selected.filter(|&i| i < self.entries.len()) else { return Action::None };
        match self.entries[i].value.clone() {
            Value::Rule(r) => {
                self.ed.borrow_mut().set_rule(r);
                Action::Back
            }
            Value::Preset(name) => {
                self.asked = Some(name);
                let current = self.ed.borrow().name.clone();
                let t = |k: &str| ctx.lang.translate(k);
                Action::Open(Box::new(ConfirmScreen::new(format!("Replace {current} with the {name} preset?"), String::new(), t("gui.yes"), t("gui.cancel"), PRESET_ID)))
            }
        }
    }

    /// Opens or closes the subgroups of the group at `index`.
    fn toggle(&mut self, index: usize) {
        if let Value::Rule(Rule::Category { group, .. }) = self.entries[index].value {
            match self.expanded.iter().position(|g| *g == group) {
                Some(p) => {
                    self.expanded.remove(p);
                }
                None => self.expanded.push(group),
            }
            self.build();
            self.selected = self.entries.iter().position(|e| e.value == Value::Rule(Rule::Category { group, subgroup: None }));
        }
    }
}

impl Screen for PickList {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.list = ListWidget::new(width, height, 32, height - 36, 24);
        self.build();
        self.base.buttons.push(Button::sized(SELECT, width / 2 - 155, height - 28, 150, 20, "Select"));
        self.base.buttons.push(Button::sized(CANCEL, width / 2 + 5, height - 28, 150, 20, &ctx.lang.translate("gui.cancel")));
        self.base.button(SELECT).active = self.selected.is_some();
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        let (w, h) = (self.base.width, self.base.height);
        plain_state();
        render_background(ctx, w, h);
        let size = self.entries.len();
        let content = size as i32 * 24;
        if let Some((index, double)) = self.list.input(ctx, mouse_x, mouse_y, size, content) {
            let on_toggle = self.entries[index].toggle.is_some() && mouse_x >= w / 2 + 84;
            if on_toggle {
                self.toggle(index);
            } else {
                self.selected = Some(index);
                if double {
                    let a = self.confirm(ctx);
                    if !matches!(a, Action::None) {
                        ctx.pending = Some(a);
                    }
                }
            }
            self.base.button(SELECT).active = self.selected.is_some();
        }
        let entries = &self.entries;
        let mut entry = |ctx: &mut Ctx, index: usize, x: i32, y: i32, _h: i32| {
            let e = &entries[index];
            render_icon(ctx, x + e.indent, y, Some(&e.icon));
            let text = fit(&ctx.font, &e.text, 150 - e.indent);
            draw_plain(ctx, &text, x + e.indent + 18 + 5, y + 6, 16777215);
            if let Some(open) = e.toggle {
                draw_plain(ctx, if open { "-" } else { "+" }, x + 202, y + 6, 10526880);
            }
        };
        self.list.draw(ctx, size, content, self.selected, &mut entry);
        gui::draw_centered_string(ctx, self.title(), w / 2, 12, 16777215);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
        unsafe {
            gl::Disable(RESCALE_NORMAL);
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
        }
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        match self.base.clicked(ctx, mouse_x, mouse_y, button).first() {
            Some(&SELECT) => self.confirm(ctx),
            Some(_) => Action::Back,
            None => Action::None,
        }
    }

    fn mouse_released(&mut self, _ctx: &mut Ctx, _x: i32, _y: i32, button: i32) {
        self.base.released(button);
    }

    fn key_pressed(&mut self, _ctx: &mut Ctx, _chr: char, key: i32) -> Action {
        if key == crate::keys::ESCAPE {
            Action::Back
        } else {
            Action::None
        }
    }

    fn confirm_result(&mut self, _ctx: &mut Ctx, result: bool, id: i32) -> Action {
        if id == PRESET_ID {
            if let (true, Some(name)) = (result, self.asked.take()) {
                self.ed.borrow_mut().load_preset(name);
                return Action::Back;
            }
        }
        Action::None
    }

    /// `--do screen:WHAT`: `select:TEXT` (the row whose text starts with it), `open:GROUP` / `close:GROUP` (a group's subgroups), `confirm`, `cancel`, `yes` / `no`
    /// (the preset question).
    fn script_screen(&mut self, ctx: &mut Ctx, what: &str) -> Option<Action> {
        let (name, arg) = what.split_once(':').unwrap_or((what, ""));
        let arg = arg.trim().to_ascii_lowercase();
        match name.trim().to_ascii_lowercase().as_str() {
            "select" => match self.entries.iter().position(|e| e.text.to_ascii_lowercase().starts_with(&arg)) {
                Some(i) => {
                    self.selected = Some(i);
                    self.base.button(SELECT).active = true;
                }
                None => eprintln!("[client] screen:select:{arg}: no such row"),
            },
            "open" | "close" => {
                if let Some(i) = self.entries.iter().position(|e| e.toggle.is_some() && e.text.to_ascii_lowercase().starts_with(&arg)) {
                    if (name.trim() == "open") != self.entries[i].toggle.unwrap_or(false) {
                        self.toggle(i);
                    }
                }
            }
            "confirm" => return Some(self.confirm(ctx)),
            "yes" => return Some(self.confirm_result(ctx, true, PRESET_ID)),
            "no" | "cancel" => return Some(Action::Back),
            other => eprintln!("[client] screen:{other}: the list has no such step"),
        }
        Some(Action::None)
    }
}

// ---- the layouts list -------------------------------------------------------------------------------------------------------------------

const NEW: i32 = 10;
const RENAME: i32 = 11;
const COPY: i32 = 12;
const DELETE: i32 = 13;
const BACK: i32 = 14;

/// The `...` button: the player's layouts in a list (a click switches to one) and a name field with New, Rename, Copy and Delete (which asks first).
pub struct LayoutsScreen {
    base: Base,
    ed: Shared,
    list: ListWidget,
    field: TextField,
    status: String,
}

impl LayoutsScreen {
    pub fn new(ed: Shared) -> Self {
        Self { base: Base::default(), ed, list: ListWidget::new(0, 0, 0, 0, 24), field: TextField::new(0, 0, 0, 0), status: String::new() }
    }

    fn report(&mut self, r: Result<(), &'static str>, font: &crate::font::TextRenderer) {
        match r {
            Ok(()) => {
                self.status.clear();
                let name = self.ed.borrow().name.clone();
                self.field.set_text(font, &name);
            }
            Err(e) => self.status = format!("\u{a7}c{e}"),
        }
    }
}

impl Screen for LayoutsScreen {
    fn repeat_events(&self) -> bool {
        true
    }

    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.list = ListWidget::new(width, height, 32, height - 60, 24);
        let mut f = TextField::new(width / 2 - 100, height - 52, 200, 20);
        f.set_max_length(edit::NAME_LENGTH);
        f.focus_unlocked = true;
        let name = self.ed.borrow().name.clone();
        f.set_text(&ctx.font, &name);
        self.field = f;
        let by = height - 26;
        let bw = ((width - 16) / 5 - 4).min(60);
        let x0 = (width - (5 * bw + 4 * 4)) / 2;
        for (i, (id, label)) in [(NEW, "New"), (RENAME, "Rename"), (COPY, "Copy"), (DELETE, "Delete"), (BACK, "Done")].into_iter().enumerate() {
            let label = if id == BACK { ctx.lang.translate("gui.done") } else { label.to_string() };
            self.base.buttons.push(Button::sized(id, x0 + i as i32 * (bw + 4), by, bw, 20, &label));
        }
        self.base.button(DELETE).active = self.ed.borrow().names().len() > 1;
    }

    fn tick(&mut self, _ctx: &mut Ctx) {
        self.field.tick();
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        let (w, h) = (self.base.width, self.base.height);
        render_background(ctx, w, h);
        let names = self.ed.borrow().names();
        let current = self.ed.borrow().name.clone();
        let selected = names.iter().position(|n| *n == current);
        let content = names.len() as i32 * 24;
        if let Some((index, _)) = self.list.input(ctx, mouse_x, mouse_y, names.len(), content) {
            if self.ed.borrow_mut().switch_to(&names[index]) {
                self.status.clear();
                self.field.set_text(&ctx.font, &names[index]);
            }
        }
        let mut entry = |ctx: &mut Ctx, index: usize, x: i32, y: i32, _h: i32| {
            render_icon(ctx, x, y, Some(&ItemStack::new(339, 1, 0)));
            let text = fit(&ctx.font, &names[index], 180);
            draw_plain(ctx, &text, x + 18 + 5, y + 6, 16777215);
        };
        self.list.draw(ctx, names.len(), content, selected, &mut entry);
        gui::draw_centered_string(ctx, "Layouts", w / 2, 8, 16777215);
        if !self.status.is_empty() {
            gui::draw_centered_string(ctx, &self.status.clone(), w / 2, 20, 16777215);
        }
        self.field.render(ctx);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
        unsafe {
            gl::Disable(RESCALE_NORMAL);
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
        }
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        self.field.mouse_clicked(ctx, mouse_x, mouse_y, button);
        let Some(&id) = self.base.clicked(ctx, mouse_x, mouse_y, button).first() else { return Action::None };
        let text = self.field.text();
        match id {
            NEW => {
                let r = self.ed.borrow_mut().new_layout(&text);
                self.report(r, &ctx.font);
            }
            RENAME => {
                let r = self.ed.borrow_mut().rename_layout(&text);
                self.report(r, &ctx.font);
            }
            COPY => {
                let r = self.ed.borrow_mut().copy_layout(&text);
                self.report(r, &ctx.font);
            }
            DELETE => {
                let name = self.ed.borrow().name.clone();
                let t = |k: &str| ctx.lang.translate(k);
                return Action::Open(Box::new(ConfirmScreen::new(format!("Delete {name}?"), String::new(), t("gui.yes"), t("gui.cancel"), DELETE_ID)));
            }
            _ => return Action::Back,
        }
        self.base.button(DELETE).active = self.ed.borrow().names().len() > 1;
        Action::None
    }

    fn mouse_released(&mut self, _ctx: &mut Ctx, _x: i32, _y: i32, button: i32) {
        self.base.released(button);
    }

    fn key_pressed(&mut self, ctx: &mut Ctx, chr: char, key: i32) -> Action {
        if !self.field.key_pressed(ctx, chr, key) && key == crate::keys::ESCAPE {
            return Action::Back;
        }
        Action::None
    }

    fn confirm_result(&mut self, ctx: &mut Ctx, result: bool, id: i32) -> Action {
        if result && id == DELETE_ID {
            let r = self.ed.borrow_mut().delete_layout();
            self.report(r, &ctx.font);
            self.base.button(DELETE).active = self.ed.borrow().names().len() > 1;
        }
        Action::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inv_sort::edit::Editor;
    use std::cell::RefCell;
    use std::rc::Rc;

    fn list(kind: PickerKind) -> PickList {
        let mut l = PickList::new(Rc::new(RefCell::new(Editor::fresh("Steve"))), kind);
        l.build();
        l
    }

    #[test]
    fn the_tool_list_has_every_tool_type_then_the_two_specials() {
        let l = list(PickerKind::Tools);
        assert_eq!(l.entries.len(), ToolType::ALL.len() + 2);
        assert_eq!(l.entries[0].value, Value::Rule(Rule::tool(ToolType::Sword)));
        assert_eq!(l.entries[ToolType::ALL.len()].value, Value::Rule(Rule::Food));
        assert_eq!(l.entries.last().unwrap().value, Value::Rule(Rule::BuildingBlock));
        assert!(l.entries.iter().all(|e| e.toggle.is_none() && e.icon.id > 0));
    }

    #[test]
    fn the_preset_list_is_the_five_presets() {
        let l = list(PickerKind::Presets);
        let names: Vec<_> = l.entries.iter().map(|e| e.text.as_str()).collect();
        assert_eq!(names, ["Standard", "Fighter", "Miner", "Builder", "Farmer"]);
    }

    #[test]
    fn the_category_list_has_the_block_groups_first_and_opens_its_subgroups() {
        let mut l = list(PickerKind::Categories);
        assert_eq!(l.entries.len(), GROUPS.len(), "collapsed: one row per group");
        let first: Vec<_> = l.entries.iter().take(7).map(|e| e.text.clone()).collect();
        assert_eq!(first[0], "Building: natural");
        assert_eq!(first[2], "Wood");
        assert!(first.contains(&"Light and glass".to_string()) && first.contains(&"Redstone".to_string()));
        assert!(group_order().len() == GROUPS.len() && group_order().iter().collect::<std::collections::HashSet<_>>().len() == GROUPS.len());
        // the stone group opens to its subgroups, indented, and the group stays selected
        let stone = l.entries.iter().position(|e| e.text == "Building: stone").unwrap();
        assert_eq!(l.entries[stone].toggle, Some(false));
        l.toggle(stone);
        let subs = SUBGROUPS.iter().filter(|s| s.group == 1).count();
        assert_eq!(l.entries.len(), GROUPS.len() + subs);
        assert!(l.entries[stone + 1].indent > 0 && matches!(l.entries[stone + 1].value, Value::Rule(Rule::Category { group: 1, subgroup: Some(_) })));
        assert_eq!(l.selected, Some(stone));
        l.toggle(stone);
        assert_eq!(l.entries.len(), GROUPS.len());
        // a scene opens a group by name
        let l = PickList::new(Rc::new(RefCell::new(Editor::fresh("Steve"))), PickerKind::Categories).opened("Wood");
        assert!(l.expanded.contains(&2));
    }

    #[test]
    fn every_category_row_is_a_rule_the_model_takes() {
        let mut l = list(PickerKind::Categories);
        for g in 0..GROUPS.len() {
            let e = l.entries.iter().position(|e| e.value == Value::Rule(Rule::Category { group: g as u8, subgroup: None })).unwrap();
            if l.entries[e].toggle == Some(false) {
                l.toggle(e);
            }
        }
        let mut ed = Editor::fresh("Steve");
        for e in &l.entries {
            let Value::Rule(r) = e.value else { panic!() };
            assert!(ed.set_rule(r));
            assert_eq!(ed.rules()[0], r);
        }
        // every subgroup of the table is in the list once
        assert_eq!(l.entries.iter().filter(|e| matches!(e.value, Value::Rule(Rule::Category { subgroup: Some(_), .. }))).count(), SUBGROUPS.iter().enumerate().filter(|(_, s)| SUBGROUPS.iter().filter(|o| o.group == s.group).count() > 1).count());
    }

    #[test]
    fn the_item_picker_lists_the_creative_search_tab() {
        // no text: every item of the search tab in creative order; text: the items with a tooltip line containing it
        let lang = crate::lang::Lang::load(b"");
        let all = crate::creative::search_items("", false, &lang);
        assert!(all.len() > 300, "{}", all.len());
        let torch = crate::creative::search_items("torch", false, &lang);
        assert!(torch.iter().any(|s| s.id == 50), "searching by name finds the torch");
        assert!(torch.len() < all.len());
    }
}
