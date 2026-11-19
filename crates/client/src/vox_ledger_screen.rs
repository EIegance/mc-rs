//! VOX: the Ledger screen (`docs/extensions/villagers/PLAN.md` 6 and 6.1; alpha 5, A5-7, user 2026-11-15: "exactly like the 1.14 UI, plus the extra info and tabs"). One grey
//! container panel over the darkened world, drawn like the 1.14 trading screen (`vox_panel`: the bevelled panel, the container's text colours, slot-like list insets, the
//! modern scroll handle, tick and cross boxes), with a row of icon tabs sticking out over its top edge like the creative inventory's (a tooltip names each): Overview (the
//! village's numbers, the three happiness bars, rename and kingdom for a King), Happiness (the three parts with their have / want inputs), Villagers (the unhappiest first, a
//! box per need), Economy (each station's store, read-only), Guards, People (Kings, members, invite-only, join and leave) and History (the chronicle). A King renames the
//! village, adds and removes Kings and members and sets the kingdom (made when the name is new); everyone else only views, and anyone joins (unless a King made the village
//! invite-only). Opened by `MCRS|Vox` VillageInfo (the Ledger block, or the Consul); every edit is answered with a fresh VillageInfo, which this screen shows as it is. The screen
//! does not pause the game: the connection must keep running for the server's answers.

use crate::container_screens::ledger_guards as lg;
use crate::font::TextRenderer;
use crate::gui::{self, Button};
use crate::screen::{render_background, Action, Base, Screen};
use crate::vox_panel::{self as vp, Box9, Frame, Icons, ScrollList, PH, PW};
use crate::vox_ui::{self, HappyInfo, VillageInfo};
use crate::widgets::TextField;
use crate::Ctx;
use render_gl::gl;
use mc_core::vox_ext::types::Prof;
use mc_net::vox_channel as ch;

const DONE: i32 = 4;
const RENAME: i32 = 10;
const SET_KINGDOM: i32 = 11;
const LEAVE_KINGDOM: i32 = 12;
const ADD_KING: i32 = 20;
const ADD_MEMBER: i32 = 21;
const REMOVE: i32 = 22;
const INVITE_ONLY: i32 = 23;
const JOIN: i32 = 24;
const LEAVE: i32 = 25;

/// The lists (relative to the panel): x, y and width; the scroll handle is 2 px right of them.
const LIST_X: i32 = 8;
const LIST_Y: i32 = 34;
const LIST_W: i32 = 244;
/// Ticks between two asks for the stores (about 3 seconds).
const STORES_EVERY: i32 = 60;

/// Where everything sits, relative to the panel's top left (the screen draws and places from these; the layout test checks them for overlaps and clipping).
pub mod lay {
    use super::PW;
    /// Done button: x, y, w, h.
    pub const DONE: (i32, i32, i32, i32) = (PW - 48, 4, 42, 14);
    pub const HEADER_Y: i32 = 7;
    /// The line under the header.
    pub const SUB_Y: i32 = 22;
    #[cfg(test)]
    pub const TEXT_H: i32 = 8;
    pub const FIELD_H: i32 = 16;
    pub const BTN_H: i32 = 16;
    pub const FIELD_W: i32 = 150;
    /// The Overview: three happiness bars, the six-cell grid, then the two name fields with their labels.
    pub const BAR_Y0: i32 = 34;
    pub const BAR_STEP: i32 = 11;
    pub const GRID_Y0: i32 = 69;
    pub const GRID_STEP: i32 = 19;
    pub const GRID_COL: i32 = 130;
    pub const NAME_LABEL_Y: i32 = 130;
    pub const NAME_Y: i32 = 141;
    pub const KINGDOM_LABEL_Y: i32 = 162;
    pub const KINGDOM_Y: i32 = 173;
    /// The Guards tab (a King): the sector line, the button row, then the patrol name.
    pub const G_SECTOR_Y: i32 = 126;
    pub const G_BUTTONS_Y: i32 = 138;
    pub const G_LABEL_Y: i32 = 160;
    pub const G_NAME_Y: i32 = 172;
    /// The People tab.
    pub const P_BUTTONS_Y: i32 = 120;
    pub const P_LABEL_Y: i32 = 140;
    pub const P_NAME_Y: i32 = 150;
    pub const P_BOTTOM_Y: i32 = 172;
    /// The Villagers tab: the hint lines under the list.
    pub const V_HINT_Y: i32 = 160;
    /// The room for the text on the right of a villager row, right of the 11 need boxes.
    pub const V_ROW_TEXT_W: i32 = super::LIST_W - 4 - 136;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Overview,
    /// The three parts of the happiness with their inputs (alpha 4, A4-1).
    Happiness,
    Villagers,
    /// Alpha 5 (A5-3): each workstation's store.
    Economy,
    /// Alpha 2: the guards, their ranks and patrols (`container_screens::ledger_guards`).
    Guards,
    People,
    /// Alpha 4 (A4-2): the village chronicle, newest first.
    History,
}

impl Tab {
    pub fn name(self) -> &'static str {
        match self {
            Tab::Overview => "Overview",
            Tab::Happiness => "Happiness",
            Tab::Villagers => "Villagers",
            Tab::Economy => "Economy",
            Tab::Guards => "Guards",
            Tab::People => "People",
            Tab::History => "History",
        }
    }

    /// The tab's icon (item id, damage): an emerald, a golden apple, a villager spawn egg, a chest, an iron sword, a name tag, a book.
    pub fn icon(self) -> (i32, i32) {
        match self {
            Tab::Overview => (388, 0),
            Tab::Happiness => (322, 0),
            Tab::Villagers => (383, 120),
            Tab::Economy => (54, 0),
            Tab::Guards => (267, 0),
            Tab::People => (421, 0),
            Tab::History => (340, 0),
        }
    }
}

/// The tabs this server and village have, in order: Happiness needs the Happy message of this village, Economy the Village Work switch, History a chronicle.
pub fn tabs_for(has_happy: bool, has_work: bool, has_history: bool) -> Vec<Tab> {
    let mut v = vec![Tab::Overview];
    if has_happy {
        v.push(Tab::Happiness);
    }
    v.extend([Tab::Villagers]);
    if has_work {
        v.push(Tab::Economy);
    }
    v.extend([Tab::Guards, Tab::People]);
    if has_history {
        v.push(Tab::History);
    }
    v
}

/// A name of the people lists, as selected.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Picked {
    King(String),
    Member(String),
}

/// One row of the People list: a heading, a name, or "none".
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PLine {
    Heading(&'static str),
    King(String),
    Member(String),
    None,
}

/// The People list: "Kings", their names, "Members", theirs (a "none" under an empty group).
pub fn people_lines(v: &VillageInfo) -> Vec<PLine> {
    let mut out = vec![PLine::Heading("Kings")];
    out.extend(v.kings.iter().cloned().map(PLine::King));
    if v.kings.is_empty() {
        out.push(PLine::None);
    }
    out.push(PLine::Heading("Members"));
    out.extend(v.members.iter().cloned().map(PLine::Member));
    if v.members.is_empty() {
        out.push(PLine::None);
    }
    out
}

/// One row of the Happiness list: a part's header (name, points, maximum) or one of its inputs (text, as wanted).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HLine {
    Part(&'static str, u8, u8),
    Input(String, bool),
}

/// The Happiness list: each part (Needs, Safety, Leisure) with its points and, under it, the inputs behind them (have / want).
pub fn happy_lines(h: &HappyInfo) -> Vec<HLine> {
    let mut out = Vec::new();
    for (part, name, points, max) in [(ch::part::NEEDS, "Needs", h.needs, h.needs_max), (ch::part::SAFETY, "Safety", h.safety, 25), (ch::part::LEISURE, "Leisure", h.leisure, 25)] {
        out.push(HLine::Part(name, points, max));
        for r in h.rows.iter().filter(|r| r.part == part) {
            let (text, ok) = vox_ui::happy_row_text(r);
            out.push(HLine::Input(text, ok));
        }
    }
    out
}

/// A cell of the Overview's grid: an icon (item id, damage), its text and the colour of the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub icon: (i32, i32),
    pub text: String,
    pub colour: i32,
}

/// The Overview's grid: population, prices, mourning, guard morale, the Ledger, the Kings and members.
pub fn overview_cells(v: &VillageInfo) -> Vec<Cell> {
    let signed = |p: i16| if p >= 0 { format!("+{p} %") } else { format!("{p} %") };
    let cell = |icon, text: String, colour| Cell { icon, text, colour };
    let mourning = if v.mourn_pct > 0 {
        cell((352, 0), format!("Mourning -{} %, {}d", v.mourn_pct, v.mourn_days), vp::BAD)
    } else {
        cell((352, 0), "No mourning".to_string(), vp::DIM)
    };
    let morale = if v.guard_morale >= 0 { cell((267, 0), format!("Guard morale {}", v.guard_morale), vp::TEXT) } else { cell((267, 0), "No guards".to_string(), vp::DIM) };
    let ledger = match v.ledger {
        Some([x, y, z]) => cell((mc_core::bp_ext::vox_blocks::LEDGER, 0), format!("{x}, {y}, {z}"), vp::TEXT),
        None => cell((mc_core::bp_ext::vox_blocks::LEDGER, 0), "No Ledger".to_string(), vp::DIM),
    };
    vec![
        cell((397, 3), format!("{} villagers", v.population), vp::TEXT),
        cell((388, 0), format!("Prices {}", signed(v.size_pct)), vp::TEXT),
        mourning,
        morale,
        ledger,
        cell((421, 0), format!("{} Kings, {} members", v.kings.len(), v.members.len()), vp::TEXT),
    ]
}

/// The bars of the Overview: (label, points, maximum) for the three parts when the Happy message is this village's, else the one number out of 100.
pub fn happy_bars(v: &VillageInfo, happy: Option<&HappyInfo>) -> Vec<(&'static str, i32, i32)> {
    match happy_of(v, happy) {
        Some(h) => vec![("Needs", i32::from(h.needs), i32::from(h.needs_max)), ("Safety", i32::from(h.safety), 25), ("Leisure", i32::from(h.leisure), 25)],
        None => vec![("Happiness", i32::from(v.happiness), 100)],
    }
}

/// The bar's colour: green when it is mostly full, amber when half, red below.
pub fn bar_colour(points: i32, max: i32) -> i32 {
    let f = if max > 0 { points * 100 / max } else { 0 };
    if f >= 60 {
        0x2FBF4F
    } else if f >= 30 {
        0xD0A030
    } else {
        0xC03030
    }
}

/// The item icons of a guard's armour and weapon tier (0 leather / wood to 3 diamond).
pub fn gear_icons(armour: u8, weapon: u8) -> (i32, i32) {
    (*[299, 303, 307, 311].get(usize::from(armour)).unwrap_or(&299), *[268, 272, 267, 276].get(usize::from(weapon)).unwrap_or(&268))
}

/// The icon of a station row: the profession's workstation block (an emerald for one without).
pub fn station_icon(prof: u8) -> i32 {
    Prof::from_id(prof).and_then(Prof::workstation).map_or(388, i32::from)
}

pub struct VoxLedgerScreen {
    base: Base,
    frame: Frame,
    tab: Tab,
    tabs: Vec<Tab>,
    icons: Icons,
    vlist: ScrollList,
    elist: ScrollList,
    glist: ScrollList,
    plist: ScrollList,
    hlist: ScrollList,
    happy_list: ScrollList,
    rename: Option<TextField>,
    kingdom: Option<TextField>,
    player: Option<TextField>,
    selected: Option<i32>,
    picked: Option<Picked>,
    /// The Guards tab: the selected guard's entity, and the guards this screen set to garrison.
    gsel: Option<i32>,
    garrison: std::collections::HashSet<i32>,
    ticks: i32,
}

impl VoxLedgerScreen {
    pub fn new() -> Self {
        Self::on_tab(Tab::Overview)
    }

    /// A screen that opens on `tab` (the demo scenes; the tab must exist for the village, else the Overview shows).
    pub fn on_tab(tab: Tab) -> Self {
        Self {
            base: Base::default(),
            frame: Frame { x: 0, y: 0 },
            tab,
            tabs: Vec::new(),
            icons: Icons::default(),
            vlist: ScrollList::new(20, 6),
            elist: ScrollList::new(20, 6),
            glist: ScrollList::new(22, 7),
            plist: ScrollList::new(10, 8),
            hlist: ScrollList::new(12, 13),
            happy_list: ScrollList::new(12, 13),
            rename: None,
            kingdom: None,
            player: None,
            selected: None,
            picked: None,
            gsel: None,
            garrison: Default::default(),
            ticks: 0,
        }
    }

    fn field(x: i32, y: i32, w: i32, max: usize) -> TextField {
        let mut f = TextField::new(x, y, w, lay::FIELD_H);
        f.set_max_length(max);
        f
    }

    fn active_field(&mut self) -> Option<&mut TextField> {
        match self.tab {
            Tab::Overview => [self.rename.as_mut(), self.kingdom.as_mut()].into_iter().flatten().find(|f| f.is_focused()),
            Tab::People | Tab::Guards => self.player.as_mut().filter(|f| f.is_focused()),
            _ => None,
        }
    }

    fn village(&self) -> Option<VillageInfo> {
        vox_ui::village()
    }

    /// The tab switch: the Economy tab asks for the stores at once.
    fn go(&mut self, tab: Tab) {
        if self.tab != tab {
            self.tab = tab;
            if tab == Tab::Economy {
                vox_ui::ask_stores();
            }
        }
    }
}

impl Default for VoxLedgerScreen {
    fn default() -> Self {
        Self::new()
    }
}

/// The text cut to `width` pixels.
fn cut(font: &TextRenderer, text: &str, width: i32) -> String {
    vp::fit(font, text, width)
}

/// The title: "Oakvale, Westmark".
pub fn title_of(v: &VillageInfo) -> String {
    let name = if v.name.is_empty() { "Unnamed village" } else { &v.name };
    if v.kingdom.is_empty() {
        name.to_string()
    } else {
        format!("{name}, {}", v.kingdom)
    }
}

/// What the player is to the village, in words.
pub fn role_line(v: &VillageInfo) -> &'static str {
    match v.role {
        ch::ROLE_KING => "You are a King of this village",
        ch::ROLE_MEMBER => "You are a member of this village",
        _ if v.ledger.is_none() => "This village has no Ledger: everyone is a stranger",
        _ => "You are a stranger here (+50 % prices)",
    }
}

/// The Happy message that belongs to this village's happiness (the parts must add up to the number the Ledger shows; a stale or foreign message is not used).
pub fn happy_of<'a>(v: &VillageInfo, happy: Option<&'a HappyInfo>) -> Option<&'a HappyInfo> {
    happy.filter(|h| h.village == v.village && h.total() == i32::from(v.happiness))
}

/// Whether the King's guard buttons show: on the Guards tab, for a King only (a member or a stranger reads).
pub fn guard_buttons_shown(v: &VillageInfo, on_guards_tab: bool) -> bool {
    on_guards_tab && v.is_king()
}

/// The line under a villager's title: when the next level comes, or the bad days.
pub fn villager_line(r: &ch::VillagerRow) -> String {
    if r.bad_days > 0 && r.level > 1 {
        format!("Bad day {}", r.bad_days)
    } else if r.level >= 5 || r.prof == 17 || r.prof == 14 {
        String::new()
    } else if r.days_next > 0 {
        format!("Next level in {}d", r.days_next)
    } else {
        String::new()
    }
}

/// Unmet needs a Ledger row shows (the guard needs only for a guard).
pub fn unmet_count(r: &ch::VillagerRow) -> usize {
    (0..11u8).filter(|&c| !((c == 8 || c == 9) && r.prof != 15) && !vox_ui::bits_met(r.need_bits, c)).count()
}

/// The order of the Villagers tab: the unhappiest villager first (most unmet needs), the server's order among equals (alpha 4, A4-1).
pub fn villager_order(rows: &[ch::VillagerRow]) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..rows.len()).collect();
    idx.sort_by_key(|&i| std::cmp::Reverse(unmet_count(&rows[i])));
    idx
}

/// The depth of a tooltip box (vanilla's `zLevel` of a hovering text): above the item icons the screens queue ([`vp::ICON_Z`], a glint moves them 50 more).
pub const TOOLTIP_Z: f32 = 300.0;

/// A vanilla-styled tooltip box (the container tooltip's frame) for a screen without a container: `lines` at the mouse, kept inside the screen. Draw it LAST
/// (after `Icons::flush`): the box is at [`TOOLTIP_Z`] with the depth test off, as vanilla's hovering text is, so no icon, text or button covers it (playtest
/// 0.7.17: the Economy tab's tooltip was drawn under the tab icons).
pub fn draw_tooltip(ctx: &mut Ctx, lines: &[String], x: i32, y: i32, sw: i32, sh: i32) {
    if lines.is_empty() {
        return;
    }
    unsafe {
        gl::Disable(gl::LIGHTING);
        gl::Disable(gl::DEPTH_TEST);
    }
    let w = lines.iter().map(|l| ctx.font.width(l)).max().unwrap_or(0);
    let h = if lines.len() > 1 { 8 + 2 + (lines.len() as i32 - 1) * 10 } else { 8 };
    let mut tx = x + 12;
    let mut ty = y - 12;
    if tx + w > sw {
        tx -= 28 + w;
    }
    if tx < 4 {
        tx = 4;
    }
    if ty + h + 6 > sh {
        ty = sh - h - 6;
    }
    if ty < 6 {
        ty = 6;
    }
    let bg = -267386864;
    let (b1, b2) = (1347420415, (1347420415 & 16711422) >> 1 | 1347420415 & 0xFF000000u32 as i32);
    let (t, z) = (&mut ctx.tess, TOOLTIP_Z);
    gui::fill_gradient(t, z, tx - 3, ty - 4, tx + w + 3, ty - 3, bg, bg);
    gui::fill_gradient(t, z, tx - 3, ty + h + 3, tx + w + 3, ty + h + 4, bg, bg);
    gui::fill_gradient(t, z, tx - 3, ty - 3, tx + w + 3, ty + h + 3, bg, bg);
    gui::fill_gradient(t, z, tx - 4, ty - 3, tx - 3, ty + h + 3, bg, bg);
    gui::fill_gradient(t, z, tx + w + 3, ty - 3, tx + w + 4, ty + h + 3, bg, bg);
    gui::fill_gradient(t, z, tx - 3, ty - 2, tx - 2, ty + h + 2, b1, b2);
    gui::fill_gradient(t, z, tx + w + 2, ty - 2, tx + w + 3, ty + h + 2, b1, b2);
    gui::fill_gradient(t, z, tx - 3, ty - 3, tx + w + 3, ty - 2, b1, b1);
    gui::fill_gradient(t, z, tx - 3, ty + h + 2, tx + w + 3, ty + h + 3, b2, b2);
    let mut ly = ty;
    for (i, l) in lines.iter().enumerate() {
        ctx.font.draw_with_shadow(&mut ctx.res, &mut ctx.tess, l, tx, ly, -1);
        if i == 0 {
            ly += 2;
        }
        ly += 10;
    }
    unsafe {
        gl::Enable(gl::DEPTH_TEST);
    }
}

/// The tooltip lines of the need mark `code` of the villager `entity` of the Villagers tab: the villager's own hint is used when its Needs message is here.
pub fn mark_tooltip(code: u8, met: bool, entity: i32) -> Vec<String> {
    let row = vox_ui::needs().filter(|n| n.entity == entity).and_then(|n| n.needs.iter().find(|r| r.need == code).copied());
    vox_ui::need_tooltip(code, met, row.as_ref())
}

impl Screen for VoxLedgerScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        let f = Frame::centered(width, height);
        self.frame = f;
        let (x, y) = (f.x, f.y);
        self.base.buttons.push(Button::sized(DONE, x + lay::DONE.0, y + lay::DONE.1, lay::DONE.2, lay::DONE.3, &ctx.lang.translate("gui.done")));
        // the overview: rename and kingdom (a field and its button each)
        let old = (self.rename.take(), self.kingdom.take(), self.player.take());
        let mut rename = Self::field(x + 8, y + lay::NAME_Y, lay::FIELD_W, 24);
        let mut kingdom = Self::field(x + 8, y + lay::KINGDOM_Y, lay::FIELD_W, 24);
        let mut player = Self::field(x + 8, y + lay::P_NAME_Y, lay::FIELD_W, 16);
        for (fld, o) in [(&mut rename, old.0), (&mut kingdom, old.1), (&mut player, old.2)] {
            if let Some(o) = o {
                fld.set_text(&ctx.font, &o.text());
            }
        }
        self.rename = Some(rename);
        self.kingdom = Some(kingdom);
        self.player = Some(player);
        self.base.buttons.push(Button::sized(RENAME, x + 164, y + lay::NAME_Y, 50, lay::BTN_H, "Rename"));
        self.base.buttons.push(Button::sized(SET_KINGDOM, x + 164, y + lay::KINGDOM_Y, 50, lay::BTN_H, "Set"));
        self.base.buttons.push(Button::sized(LEAVE_KINGDOM, x + 216, y + lay::KINGDOM_Y, 52, lay::BTN_H, "Leave"));
        // the people: add, remove, invite-only, join, leave
        self.base.buttons.push(Button::sized(ADD_KING, x + 8, y + lay::P_BUTTONS_Y, 80, lay::BTN_H, "Add King"));
        self.base.buttons.push(Button::sized(ADD_MEMBER, x + 94, y + lay::P_BUTTONS_Y, 80, lay::BTN_H, "Add member"));
        self.base.buttons.push(Button::sized(REMOVE, x + 180, y + lay::P_BUTTONS_Y, 80, lay::BTN_H, "Remove"));
        self.base.buttons.push(Button::sized(INVITE_ONLY, x + 164, y + lay::P_NAME_Y, 104, lay::BTN_H, "Invite"));
        self.base.buttons.push(Button::sized(JOIN, x + 8, y + lay::P_BOTTOM_Y, 126, lay::BTN_H, "Join village"));
        self.base.buttons.push(Button::sized(LEAVE, x + 142, y + lay::P_BOTTOM_Y, 126, lay::BTN_H, "Leave village"));
        // the guards (alpha 2): the King's buttons for the selected guard
        self.base.buttons.push(Button::sized(lg::MOVE, x + 8, y + lay::G_BUTTONS_Y, 80, lay::BTN_H, "Move"));
        self.base.buttons.push(Button::sized(lg::PIN, x + 94, y + lay::G_BUTTONS_Y, 80, lay::BTN_H, "Pin sector"));
        self.base.buttons.push(Button::sized(lg::GARRISON, x + 180, y + lay::G_BUTTONS_Y, 80, lay::BTN_H, "Garrison"));
        self.base.buttons.push(Button::sized(lg::RENAME, x + 164, y + lay::G_NAME_Y, 104, lay::BTN_H, "Rename patrol"));
        for l in [&mut self.vlist, &mut self.elist, &mut self.glist, &mut self.plist, &mut self.hlist, &mut self.happy_list] {
            l.place(x + LIST_X, y + LIST_Y, LIST_W);
        }
        self.plist.place(x + LIST_X, y + LIST_Y + 1, LIST_W);
        self.hlist.place(x + LIST_X, y + LIST_Y + 1, LIST_W);
        self.happy_list.place(x + LIST_X, y + LIST_Y + 1, LIST_W);
        if self.tab == Tab::Economy {
            vox_ui::ask_stores();
        }
    }

    fn tick(&mut self, _ctx: &mut Ctx) {
        for f in [self.rename.as_mut(), self.kingdom.as_mut(), self.player.as_mut()].into_iter().flatten() {
            f.tick();
        }
        self.ticks += 1;
        if self.tab == Tab::Economy && self.ticks % STORES_EVERY == 0 {
            vox_ui::ask_stores();
        }
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        let (width, height) = (self.base.width, self.base.height);
        render_background(ctx, width, height);
        let f = Frame::centered(width, height);
        let Some(v) = self.village() else {
            vp::panel(ctx, f.x, f.y, PW, 40);
            vp::text(ctx, "Loading the Ledger...", f.x + 8, f.y + 16, vp::DIM);
            return;
        };
        let happy_msg = vox_ui::happy();
        let happy = happy_of(&v, happy_msg.as_ref());
        let has_history = vox_ui::history(v.village).is_some();
        self.tabs = tabs_for(happy.is_some(), vox_ui::village_work_on(), has_history);
        if !self.tabs.contains(&self.tab) {
            self.tab = Tab::Overview;
        }
        let king = v.is_king();
        let (x, y) = (f.x, f.y);
        vp::panel(ctx, x, y, PW, PH);
        // the tabs over the panel's top edge
        let mut tip: Vec<String> = Vec::new();
        let hover_tab = f.tab_at(mouse_x, mouse_y, self.tabs.len());
        for (i, t) in self.tabs.iter().enumerate() {
            let on = *t == self.tab;
            vp::tab(ctx, f, i, on, hover_tab == Some(i));
            let (ix, iy) = vp::tab_icon_pos(f, i, on);
            let (id, dmg) = t.icon();
            self.icons.push(id, dmg, 1, ix, iy);
        }
        if let Some(i) = hover_tab {
            tip = vec![self.tabs[i].name().to_string()];
        }
        // the title: the village, its kingdom and the tier word
        let tier = vox_ui::tier_word(v.village);
        let header = if tier.is_empty() { title_of(&v) } else { format!("{} ({tier})", title_of(&v)) };
        vp::text(ctx, &cut(&ctx.font, &header, PW - 64), x + 8, y + lay::HEADER_Y, vp::TEXT);
        // what each button says and does now
        for id in [RENAME, SET_KINGDOM, LEAVE_KINGDOM, ADD_KING, ADD_MEMBER, REMOVE, INVITE_ONLY, JOIN, LEAVE, lg::MOVE, lg::PIN, lg::GARRISON, lg::RENAME] {
            self.base.button(id).visible = false;
        }
        match self.tab {
            Tab::Overview => {
                for id in [RENAME, SET_KINGDOM, LEAVE_KINGDOM] {
                    let b = self.base.button(id);
                    b.visible = true;
                    b.active = king;
                }
            }
            Tab::People => {
                for id in [ADD_KING, ADD_MEMBER, REMOVE, INVITE_ONLY, JOIN, LEAVE] {
                    self.base.button(id).visible = true;
                }
                for id in [ADD_KING, ADD_MEMBER, INVITE_ONLY] {
                    self.base.button(id).active = king;
                }
                self.base.button(INVITE_ONLY).message = if v.invite_only { "Invite: on" } else { "Invite: off" }.to_string();
                self.base.button(REMOVE).active = king && self.picked.is_some();
                let me_listed = v.role != ch::ROLE_STRANGER;
                self.base.button(JOIN).active = !me_listed && v.ledger.is_some();
                self.base.button(LEAVE).active = me_listed;
            }
            // (the King's guard buttons: hidden for everyone else, who only read)
            Tab::Guards if guard_buttons_shown(&v, true) => {
                let picked_guard = self.gsel.is_some();
                for id in [lg::MOVE, lg::PIN, lg::GARRISON, lg::RENAME] {
                    let b = self.base.button(id);
                    b.visible = true;
                    b.active = picked_guard;
                }
            }
            _ => {}
        }
        match self.tab {
            Tab::Overview => {
                vp::text(ctx, &cut(&ctx.font, role_line(&v), PW - 16), x + 8, y + lay::SUB_Y, if king { vp::GOOD } else { vp::TEXT });
                // the happiness bars (alpha 4, A4-1: the hover names the inputs behind the three parts)
                let bars = happy_bars(&v, happy);
                for (i, (label, points, max)) in bars.iter().enumerate() {
                    let by = y + lay::BAR_Y0 + i as i32 * lay::BAR_STEP;
                    vp::text(ctx, label, x + 8, by, vp::TEXT);
                    vp::bar(ctx, x + 60, by + 1, 130, 7, *points as f32 / (*max).max(1) as f32, bar_colour(*points, *max));
                    vp::text(ctx, &format!("{points}/{max}"), x + 196, by, vp::TEXT);
                }
                if let Some(h) = happy {
                    let (bx, by) = (x + 8, y + lay::BAR_Y0);
                    if mouse_x >= bx && mouse_x < bx + 220 && mouse_y >= by - 1 && mouse_y < by + 3 * lay::BAR_STEP {
                        tip = vox_ui::happy_tooltip(h);
                    }
                }
                // the grid: an icon and a value, two columns
                for (i, c) in overview_cells(&v).iter().enumerate() {
                    let (cx, cy) = (x + 8 + (i as i32 % 2) * lay::GRID_COL, y + lay::GRID_Y0 + (i as i32 / 2) * lay::GRID_STEP);
                    vp::slot(ctx, cx + 1, cy + 1);
                    self.icons.push(c.icon.0, c.icon.1, 1, cx + 1, cy + 1);
                    vp::text(ctx, &cut(&ctx.font, &c.text, 106), cx + 22, cy + 6, c.colour);
                }
                vp::text(ctx, if king { "Village name" } else { "Only a King renames the village" }, x + 8, y + lay::NAME_LABEL_Y, vp::DIM);
                vp::text(ctx, "Kingdom (a new name makes one)", x + 8, y + lay::KINGDOM_LABEL_Y, vp::DIM);
                for fld in [self.rename.as_mut(), self.kingdom.as_mut()].into_iter().flatten() {
                    fld.render(ctx);
                }
            }
            Tab::Happiness => {
                let lines = happy.map(happy_lines).unwrap_or_default();
                self.happy_list.drive(ctx, mouse_x, mouse_y, lines.len());
                let l = &self.happy_list;
                vp::inset(ctx, l.x - 1, l.y - 1, l.w + 2, l.height() + 2);
                for row in 0..l.rows {
                    let Some(line) = lines.get(l.start + row) else { break };
                    let ry = l.row_y(row);
                    match line {
                        HLine::Part(name, points, max) => {
                            vp::text(ctx, name, l.x + 3, ry + 2, vp::TEXT);
                            vp::bar(ctx, l.x + 52, ry + 2, 120, 7, f32::from(*points) / f32::from((*max).max(1)), bar_colour(i32::from(*points), i32::from(*max)));
                            vp::text(ctx, &format!("{points}/{max}"), l.x + 178, ry + 2, vp::TEXT);
                        }
                        HLine::Input(text, ok) => {
                            vp::need_box(ctx, l.x + 8, ry + 1, if *ok { Box9::Met } else { Box9::Unmet });
                            vp::text(ctx, &cut(&ctx.font, text, l.w - 28), l.x + 22, ry + 2, if *ok { vp::GOOD } else { vp::BAD });
                        }
                    }
                }
                l.draw_bar(ctx, lines.len());
                vp::text(ctx, "What each part counts; green is as wanted", x + 8, y + 22, vp::DIM);
            }
            Tab::Villagers => {
                let rows = &v.villagers;
                // (alpha 4, A4-1: the unhappiest first)
                let order = villager_order(rows);
                self.vlist.drive(ctx, mouse_x, mouse_y, rows.len());
                vp::text(ctx, &format!("{} villagers", rows.len()), x + 8, y + 22, vp::TEXT);
                vp::text_right(ctx, "unhappiest first", x + PW - 22, y + 22, vp::DIM);
                let l = &self.vlist;
                vp::inset(ctx, l.x - 1, l.y - 1, l.w + 2, l.height() + 2);
                let in_list = vox_ui::need_hints_on();
                for row in 0..l.rows {
                    let Some(&k) = order.get(l.start + row) else { break };
                    let r = &rows[k];
                    let ry = l.row_y(row);
                    if self.selected == Some(r.entity) {
                        gui::fill(&mut ctx.tess, l.x, ry, l.x + l.w, ry + l.row_h, 0x40000000);
                    }
                    self.icons.push(station_icon(r.prof), 0, 1, l.x + 2, ry + 2);
                    vp::text(ctx, &vox_ui::title(r.prof, r.level), l.x + 22, ry + 2, vp::TEXT);
                    if r.prof != 17 && r.prof != 14 {
                        vp::pips(ctx, l.x + l.w - 34, ry + 3, r.level, 5);
                    }
                    for code in 0..11u8 {
                        let skip = (code == 8 || code == 9) && r.prof != 15;
                        if skip {
                            continue;
                        }
                        let mx = l.x + 22 + i32::from(code) * 10;
                        let met = vox_ui::bits_met(r.need_bits, code);
                        vp::need_box(ctx, mx, ry + 10, if met { Box9::Met } else if r.bad_days > 0 { Box9::Warn } else { Box9::Unmet });
                        if in_list && mouse_x >= mx && mouse_x < mx + 9 && mouse_y >= ry + 10 && mouse_y < ry + 19 && l.row_at(mouse_x.max(l.x), mouse_y, order.len()) == Some(l.start + row) {
                            tip = mark_tooltip(code, met, r.entity);
                        }
                    }
                    let line = cut(&ctx.font, &villager_line(r), lay::V_ROW_TEXT_W);
                    vp::text_right(ctx, &line, l.x + l.w - 4, ry + 11, if r.bad_days > 0 { vp::WARN } else { vp::SUB });
                }
                l.draw_bar(ctx, rows.len());
                // the hints of the selected villager (the two worst, then its XP towards the next level)
                if let Some(n) = vox_ui::needs().filter(|n| Some(n.entity) == self.selected) {
                    let mut ty = y + lay::V_HINT_Y;
                    for r in n.needs.iter().filter(|r| r.state != 0).take(3) {
                        let text = format!("{}: {}", vox_ui::need_name(r.need), vox_ui::hint_text(r));
                        vp::text(ctx, &cut(&ctx.font, &text, PW - 20), x + 8, ty, vp::WARN);
                        ty += 10;
                    }
                    if n.needs.iter().all(|r| r.state == 0) {
                        vp::text(ctx, "All needs met", x + 8, ty, vp::GOOD);
                    }
                } else if !rows.is_empty() {
                    vp::text(ctx, "Click a villager to see what it misses", x + 8, y + lay::V_HINT_Y, vp::DIM);
                }
            }
            Tab::Economy => {
                let stores = vox_ui::stores().filter(|s| s.village == v.village);
                let list = stores.as_ref().map(|s| s.stores.as_slice()).unwrap_or(&[]);
                self.elist.drive(ctx, mouse_x, mouse_y, list.len());
                match &stores {
                    Some(_) => vp::text(ctx, &format!("{} stations", list.len()), x + 8, y + 22, vp::TEXT),
                    None => vp::text(ctx, "Asking the stations...", x + 8, y + 22, vp::DIM),
                }
                vp::text_right(ctx, "only the villagers take from a store", x + PW - 22, y + 22, vp::DIM);
                let l = &self.elist;
                vp::inset(ctx, l.x - 1, l.y - 1, l.w + 2, l.height() + 2);
                for row in 0..l.rows {
                    let Some(s) = list.get(l.start + row) else { break };
                    let ry = l.row_y(row);
                    self.icons.push(station_icon(s.prof), 0, 1, l.x + 2, ry + 2);
                    let name = Prof::from_id(s.prof).map_or("Station", Prof::name);
                    vp::text(ctx, name, l.x + 22, ry + 6, vp::TEXT);
                    if s.items.is_empty() {
                        vp::text(ctx, "empty", l.x + 100, ry + 6, vp::SUB);
                    }
                    for (k, it) in s.items.iter().take(6).enumerate() {
                        let (ix, iy) = (l.x + 100 + k as i32 * 18, ry + 2);
                        vp::slot(ctx, ix, iy);
                        self.icons.push(i32::from(it.item), i32::from(it.damage), i32::from(it.count), ix, iy);
                        if mouse_x >= ix && mouse_x < ix + 16 && mouse_y >= iy && mouse_y < iy + 16 {
                            tip = crate::container::item_tooltip_lines(ctx, &mc_core::item::ItemStack::new(i32::from(it.item), 1, i32::from(it.damage)));
                        }
                    }
                    if s.carrying {
                        vp::text_right(ctx, "->", l.x + l.w - 4, ry + 6, vp::WARN);
                    }
                }
                l.draw_bar(ctx, list.len());
                if stores.as_ref().is_some_and(|s| s.stores.is_empty()) {
                    vp::text(ctx, "No station holds anything yet", l.x + 6, l.y + 6, vp::SUB);
                }
                vp::text(ctx, "An arrow: a carrier is on its way with a delivery", x + 8, y + 160, vp::DIM);
            }
            Tab::History => {
                // the chronicle, newest first, a line each
                let rows = vox_ui::history(v.village).unwrap_or_default();
                self.hlist.drive(ctx, mouse_x, mouse_y, rows.len());
                vp::text(ctx, "What has happened here", x + 8, y + 22, vp::TEXT);
                let l = &self.hlist;
                vp::inset(ctx, l.x - 1, l.y - 1, l.w + 2, l.height() + 2);
                if rows.is_empty() {
                    vp::text(ctx, "Nothing has happened here yet", l.x + 5, l.y + 5, vp::SUB);
                }
                for row in 0..l.rows {
                    let Some(r) = rows.len().checked_sub(1 + l.start + row).and_then(|i| rows.get(i)) else { break };
                    let text = vox_ui::history_text(r);
                    vp::text(ctx, &cut(&ctx.font, &text, l.w - 8), l.x + 4, l.row_y(row) + 2, vp::TEXT);
                }
                l.draw_bar(ctx, rows.len());
            }
            Tab::Guards => {
                let Some(info) = vox_ui::guards().filter(|g| g.village == v.village) else {
                    vp::text(ctx, "Loading the guards...", x + 8, y + 22, vp::DIM);
                    for b in &self.base.buttons {
                        vp::button(ctx, b, mouse_x, mouse_y);
                    }
                    self.icons.flush(ctx);
                    draw_tooltip(ctx, &tip, mouse_x, mouse_y, width, height);
                    return;
                };
                self.glist.rows = if king { 4 } else { 7 };
                self.glist.drive(ctx, mouse_x, mouse_y, info.guards.len());
                vp::text(ctx, &cut(&ctx.font, &lg::header_line(&info), PW - 20), x + 8, y + 22, vp::TEXT);
                let selected = self.gsel.and_then(|e| info.guards.iter().position(|g| g.entity == e));
                let l = &self.glist;
                vp::inset(ctx, l.x - 1, l.y - 1, l.w + 2, l.height() + 2);
                for row in 0..l.rows {
                    let Some(g) = info.guards.get(l.start + row) else { break };
                    let ry = l.row_y(row);
                    if selected == Some(l.start + row) {
                        gui::fill(&mut ctx.tess, l.x, ry, l.x + l.w, ry + l.row_h, 0x40000000);
                    }
                    let (first, second) = lg::guard_lines(g, &info.patrols, self.garrison.contains(&g.entity));
                    let (armour, weapon) = gear_icons(g.armour, g.weapon);
                    self.icons.push(armour, 0, 1, l.x + l.w - 38, ry + 3);
                    self.icons.push(weapon, 0, 1, l.x + l.w - 20, ry + 3);
                    vp::text(ctx, &cut(&ctx.font, &first, l.w - 110), l.x + 3, ry + 2, if g.rank == 3 { vp::BAD } else { vp::TEXT });
                    vp::text_right(ctx, &lg::merit_text(g), l.x + l.w - 42, ry + 2, vp::SUB);
                    vp::text(ctx, &cut(&ctx.font, &second, l.w - 46), l.x + 3, ry + 12, vp::SUB);
                }
                l.draw_bar(ctx, info.guards.len());
                if info.guards.is_empty() {
                    vp::text(ctx, "No guards", l.x + 6, l.y + 6, vp::SUB);
                }
                // the pinned sector of the selected guard's patrol, under the list
                if king {
                    if let Some(p) = selected.and_then(|i| info.patrols.iter().find(|p| p.id == info.guards[i].patrol)) {
                        let n = lg::sector_count(&info);
                        vp::text(ctx, &cut(&ctx.font, &format!("{}: pinned {}, tonight {}", p.name, lg::sector_name(p.pin, n), lg::sector_name(p.sector, n)), PW - 20), x + 8, y + lay::G_SECTOR_Y, vp::DIM);
                    }
                    vp::text(ctx, "Patrol name", x + 8, y + lay::G_LABEL_Y, vp::DIM);
                    // (the name field sits under the buttons)
                    if let Some(fld) = self.player.as_mut() {
                        fld.set_pos(x + 8, y + lay::G_NAME_Y);
                        fld.render(ctx);
                    }
                }
            }
            Tab::People => {
                let lines = people_lines(&v);
                self.plist.drive(ctx, mouse_x, mouse_y, lines.len());
                let l = &self.plist;
                vp::inset(ctx, l.x - 1, l.y - 1, l.w + 2, l.height() + 2);
                for row in 0..l.rows {
                    let Some(line) = lines.get(l.start + row) else { break };
                    let ry = l.row_y(row);
                    match line {
                        PLine::Heading(h) => vp::text(ctx, h, l.x + 3, ry + 1, vp::TEXT),
                        PLine::None => vp::text(ctx, "none", l.x + 10, ry + 1, vp::SUB),
                        PLine::King(n) | PLine::Member(n) => {
                            let p = if matches!(line, PLine::King(_)) { Picked::King(n.clone()) } else { Picked::Member(n.clone()) };
                            if self.picked.as_ref() == Some(&p) {
                                gui::fill(&mut ctx.tess, l.x, ry, l.x + l.w, ry + l.row_h, 0x40000000);
                            }
                            vp::text(ctx, n, l.x + 10, ry + 1, if matches!(line, PLine::King(_)) { vp::WARN } else { vp::TEXT });
                        }
                    }
                }
                l.draw_bar(ctx, lines.len());
                vp::text(ctx, "Player name", x + 8, y + lay::P_LABEL_Y, vp::DIM);
                if let Some(fld) = self.player.as_mut() {
                    fld.set_pos(x + 8, y + lay::P_NAME_Y);
                    fld.render(ctx);
                }
            }
        }
        for b in &self.base.buttons {
            vp::button(ctx, b, mouse_x, mouse_y);
        }
        if self.base.buttons.iter().any(|b| b.id == LEAVE_KINGDOM && b.visible && mouse_x >= b.x && mouse_x < b.x + b.width && mouse_y >= b.y && mouse_y < b.y + b.height) {
            tip = vec!["Leave the kingdom".to_string()];
        }
        self.icons.flush(ctx);
        draw_tooltip(ctx, &tip, mouse_x, mouse_y, width, height);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        let ids = self.base.clicked(ctx, mouse_x, mouse_y, button);
        let Some(v) = self.village() else {
            return if ids.contains(&DONE) { Action::Close } else { Action::None };
        };
        if button == 0 {
            if let Some(i) = self.frame.tab_at(mouse_x, mouse_y, self.tabs.len()) {
                crate::sound::click();
                self.go(self.tabs[i]);
                return Action::None;
            }
        }
        let text_of = |f: &Option<TextField>| f.as_ref().map(|f| f.text().trim().to_string()).unwrap_or_default();
        for id in ids {
            match id {
                DONE => return Action::Close,
                lg::MOVE | lg::PIN | lg::GARRISON | lg::RENAME => {
                    if let Some(info) = vox_ui::guards().filter(|g| g.village == v.village) {
                        if let Some(m) = lg::edit_for(id, v.village, &info, self.gsel, &text_of(&self.player), &mut self.garrison) {
                            vox_ui::send(&m);
                        }
                    }
                }
                RENAME => vox_ui::edit(v.village, ch::EDIT_RENAME, &text_of(&self.rename)),
                SET_KINGDOM => {
                    let name = text_of(&self.kingdom);
                    if may_set_kingdom(&name) {
                        vox_ui::edit(v.village, ch::EDIT_SET_KINGDOM, &name);
                    }
                }
                LEAVE_KINGDOM => vox_ui::edit(v.village, ch::EDIT_SET_KINGDOM, ""),
                ADD_KING => vox_ui::edit(v.village, ch::EDIT_ADD_KING, &text_of(&self.player)),
                ADD_MEMBER => vox_ui::edit(v.village, ch::EDIT_ADD_MEMBER, &text_of(&self.player)),
                REMOVE => match self.picked.take() {
                    Some(Picked::King(n)) => vox_ui::edit(v.village, ch::EDIT_REMOVE_KING, &n),
                    Some(Picked::Member(n)) => vox_ui::edit(v.village, ch::EDIT_REMOVE_MEMBER, &n),
                    None => {}
                },
                INVITE_ONLY => vox_ui::edit(v.village, ch::EDIT_INVITE_ONLY, if v.invite_only { "0" } else { "1" }),
                JOIN => vox_ui::edit(v.village, ch::EDIT_JOIN, ""),
                LEAVE => vox_ui::edit(v.village, ch::EDIT_LEAVE, ""),
                _ => {}
            }
        }
        match self.tab {
            Tab::Overview => {
                for f in [self.rename.as_mut(), self.kingdom.as_mut()].into_iter().flatten() {
                    f.mouse_clicked(ctx, mouse_x, mouse_y, button);
                }
            }
            Tab::Happiness => {
                let n = happy_of(&v, vox_ui::happy().as_ref()).map_or(0, |h| happy_lines(h).len());
                if button == 0 {
                    self.happy_list.press(mouse_x, mouse_y, n);
                }
            }
            Tab::History => {
                let n = vox_ui::history(v.village).map_or(0, |r| r.len());
                if button == 0 {
                    self.hlist.press(mouse_x, mouse_y, n);
                }
            }
            Tab::Economy => {
                let n = vox_ui::stores().filter(|s| s.village == v.village).map_or(0, |s| s.stores.len());
                if button == 0 {
                    self.elist.press(mouse_x, mouse_y, n);
                }
            }
            Tab::Guards => {
                if v.is_king() {
                    if let Some(f) = self.player.as_mut() {
                        f.mouse_clicked(ctx, mouse_x, mouse_y, button);
                    }
                }
                if let Some(info) = vox_ui::guards().filter(|g| g.village == v.village) {
                    if button == 0 && !self.glist.press(mouse_x, mouse_y, info.guards.len()) {
                        if let Some(i) = self.glist.row_at(mouse_x, mouse_y, info.guards.len()) {
                            self.gsel = Some(info.guards[i].entity);
                        }
                    }
                }
            }
            Tab::People => {
                if let Some(f) = self.player.as_mut() {
                    f.mouse_clicked(ctx, mouse_x, mouse_y, button);
                }
                let lines = people_lines(&v);
                if button == 0 && !self.plist.press(mouse_x, mouse_y, lines.len()) {
                    let p = self.plist.row_at(mouse_x, mouse_y, lines.len()).and_then(|i| match &lines[i] {
                        PLine::King(n) => Some(Picked::King(n.clone())),
                        PLine::Member(n) => Some(Picked::Member(n.clone())),
                        _ => None,
                    });
                    if let Some(p) = p {
                        self.picked = if self.picked.as_ref() == Some(&p) { None } else { Some(p) };
                    }
                }
            }
            Tab::Villagers => {
                let order = villager_order(&v.villagers);
                if button == 0 && !self.vlist.press(mouse_x, mouse_y, v.villagers.len()) {
                    if let Some(i) = self.vlist.row_at(mouse_x, mouse_y, v.villagers.len()) {
                        let e = v.villagers[order[i]].entity;
                        if self.selected != Some(e) {
                            self.selected = Some(e);
                            vox_ui::inspect(e);
                        }
                    }
                }
            }
        }
        Action::None
    }

    fn mouse_released(&mut self, _ctx: &mut Ctx, _x: i32, _y: i32, button: i32) {
        self.base.released(button);
    }

    fn key_pressed(&mut self, ctx: &mut Ctx, chr: char, key: i32) -> Action {
        if let Some(f) = self.active_field() {
            if key != crate::keys::ESCAPE && f.key_pressed(ctx, chr, key) {
                return Action::None;
            }
            if key == crate::keys::ESCAPE {
                f.set_focused(false);
                return Action::None;
            }
        }
        if key == crate::keys::ESCAPE {
            Action::Close
        } else {
            Action::None
        }
    }

    fn repeat_events(&self) -> bool {
        true
    }

    /// The Ledger screen does not pause the game: the connection must keep running for the server's answers.
    fn pauses_game(&self) -> bool {
        false
    }
}

/// Whether "Set" may send a kingdom name: an empty (or blank) field would send an empty name, which the server reads as leaving the kingdom
/// (only "Leave kingdom" leaves it).
fn may_set_kingdom(name: &str) -> bool {
    !name.trim().is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_kingdom_never_sends_an_empty_name() {
        assert!(!may_set_kingdom(""));
        assert!(!may_set_kingdom("   "));
        assert!(may_set_kingdom("Westmark"));
    }

    fn village(role: u8) -> VillageInfo {
        VillageInfo { village: 1, role, name: "Oakvale".into(), kingdom: "Westmark".into(), ledger: Some([1, 64, 2]), happiness: 72, population: 14, size_pct: 8, mourn_pct: 30, mourn_days: 5, guard_morale: 41, ..Default::default() }
    }

    #[test]
    fn the_guards_tab_hides_the_king_buttons_from_members() {
        assert!(guard_buttons_shown(&village(ch::ROLE_KING), true));
        assert!(!guard_buttons_shown(&village(ch::ROLE_MEMBER), true));
        assert!(!guard_buttons_shown(&village(ch::ROLE_STRANGER), true));
        assert!(!guard_buttons_shown(&village(ch::ROLE_KING), false));
    }

    #[test]
    fn the_title_names_the_village_and_its_kingdom() {
        assert_eq!(title_of(&village(0)), "Oakvale, Westmark");
        let mut v = village(0);
        v.kingdom.clear();
        assert_eq!(title_of(&v), "Oakvale");
        v.name.clear();
        assert_eq!(title_of(&v), "Unnamed village");
    }

    #[test]
    fn the_role_line_says_what_the_player_is() {
        assert_eq!(role_line(&village(ch::ROLE_KING)), "You are a King of this village");
        let mut v = village(ch::ROLE_STRANGER);
        assert_eq!(role_line(&v), "You are a stranger here (+50 % prices)");
        v.ledger = None;
        assert_eq!(role_line(&v), "This village has no Ledger: everyone is a stranger");
        assert_eq!(role_line(&village(ch::ROLE_MEMBER)), "You are a member of this village");
    }

    #[test]
    fn the_overview_grid_says_what_the_village_is() {
        let cells = overview_cells(&village(ch::ROLE_KING));
        let text: Vec<&str> = cells.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(text, ["14 villagers", "Prices +8 %", "Mourning -30 %, 5d", "Guard morale 41", "1, 64, 2", "0 Kings, 0 members"]);
        let mut v = village(ch::ROLE_STRANGER);
        v.guard_morale = -1;
        v.mourn_pct = 0;
        v.ledger = None;
        v.kings = vec!["A".into(), "B".into()];
        let text: Vec<String> = overview_cells(&v).into_iter().map(|c| c.text).collect();
        assert_eq!(text[2..], ["No mourning", "No guards", "No Ledger", "2 Kings, 0 members"]);
    }

    #[test]
    fn the_overview_bars_split_the_happiness_into_its_three_parts() {
        let v = village(ch::ROLE_KING);
        // happiness 72 = 40 + 20 + 12
        let h = HappyInfo { village: 1, needs: 40, needs_max: 50, safety: 20, leisure: 12, rows: vec![] };
        assert_eq!(happy_bars(&v, Some(&h)), vec![("Needs", 40, 50), ("Safety", 20, 25), ("Leisure", 12, 25)]);
        assert_eq!(h.total(), i32::from(v.happiness), "the parts add up to the shown happiness");
        // a message of another village, or one that does not add up, is not used: the one number
        assert_eq!(happy_bars(&v, Some(&HappyInfo { village: 2, ..h.clone() })), vec![("Happiness", 72, 100)]);
        assert_eq!(happy_bars(&v, Some(&HappyInfo { needs: 41, ..h.clone() })), vec![("Happiness", 72, 100)]);
        assert_eq!(happy_bars(&v, None), vec![("Happiness", 72, 100)]);
        assert!(happy_of(&v, Some(&h)).is_some() && happy_of(&v, None).is_none());
    }

    #[test]
    fn the_bar_colour_goes_green_amber_red() {
        assert_eq!(bar_colour(50, 50), 0x2FBF4F);
        assert_eq!(bar_colour(15, 50), 0xD0A030);
        assert_eq!(bar_colour(2, 50), 0xC03030);
        assert_eq!(bar_colour(0, 0), 0xC03030, "no maximum never divides");
    }

    #[test]
    fn the_happiness_list_groups_the_inputs_under_their_part() {
        let row = |part, input| ch::HappyRow { part, input, have: 1, want: 1 };
        let h = HappyInfo { village: 1, needs: 40, needs_max: 50, safety: 20, leisure: 12, rows: vec![row(ch::part::SAFETY, 0), row(ch::part::NEEDS, 0), row(ch::part::SAFETY, 0)] };
        let lines = happy_lines(&h);
        assert_eq!(lines[0], HLine::Part("Needs", 40, 50));
        assert!(matches!(lines[1], HLine::Input(..)));
        assert_eq!(lines[2], HLine::Part("Safety", 20, 25));
        assert!(matches!((&lines[3], &lines[4]), (HLine::Input(..), HLine::Input(..))));
        assert_eq!(lines[5], HLine::Part("Leisure", 12, 25));
        assert_eq!(lines.len(), 6);
        assert_eq!(happy_lines(&HappyInfo { rows: vec![], ..h }).len(), 3, "the three headers alone");
    }

    #[test]
    fn the_tabs_follow_what_the_server_and_the_village_have() {
        assert_eq!(tabs_for(false, false, false), vec![Tab::Overview, Tab::Villagers, Tab::Guards, Tab::People]);
        assert_eq!(tabs_for(true, true, true), vec![Tab::Overview, Tab::Happiness, Tab::Villagers, Tab::Economy, Tab::Guards, Tab::People, Tab::History]);
        assert!(tabs_for(true, true, true).len() as i32 * 29 + 4 <= PW, "every tab fits over the panel");
        let all = tabs_for(true, true, true);
        let icons: std::collections::HashSet<(i32, i32)> = all.iter().map(|t| t.icon()).collect();
        assert_eq!(icons.len(), all.len(), "an icon each");
    }

    #[test]
    fn the_people_list_has_a_none_under_an_empty_group() {
        let mut v = village(ch::ROLE_KING);
        assert_eq!(people_lines(&v), vec![PLine::Heading("Kings"), PLine::None, PLine::Heading("Members"), PLine::None]);
        v.kings = vec!["Ann".into()];
        v.members = vec!["Bo".into(), "Cy".into()];
        assert_eq!(people_lines(&v), vec![PLine::Heading("Kings"), PLine::King("Ann".into()), PLine::Heading("Members"), PLine::Member("Bo".into()), PLine::Member("Cy".into())]);
    }

    #[test]
    fn a_guard_shows_its_gear_and_a_station_its_workstation() {
        assert_eq!(gear_icons(0, 0), (299, 268));
        assert_eq!(gear_icons(3, 3), (311, 276));
        assert_eq!(gear_icons(9, 9), (299, 268), "an unknown tier shows the first");
        assert_eq!(station_icon(Prof::Farmer.id()), i32::from(Prof::Farmer.workstation().unwrap()));
        assert_eq!(station_icon(Prof::Nitwit.id()), 388, "no workstation: an emerald");
        assert_eq!(station_icon(250), 388, "an unknown profession too");
    }

    #[test]
    fn the_villagers_tab_puts_the_unhappiest_first() {
        let row = |entity, need_bits| ch::VillagerRow { entity, prof: 5, level: 1, days_next: 1, bad_days: 0, need_bits };
        // need bits 0..=10; guard needs (8, 9) do not count for a librarian
        let all = 0b111_1111_1111u16;
        let rows = [row(1, all), row(2, 0b101), row(3, all & !0b1111), row(4, all)];
        assert_eq!(unmet_count(&rows[0]), 0);
        assert_eq!(unmet_count(&rows[1]), 11 - 2 - 2, "bits 0 and 2 met; 8 and 9 not shown");
        assert_eq!(unmet_count(&rows[2]), 4);
        assert_eq!(villager_order(&rows), vec![1, 2, 0, 3], "most unmet first, the server's order among equals");
        assert!(villager_order(&[]).is_empty());
        let guard = ch::VillagerRow { prof: 15, ..rows[1] };
        assert_eq!(unmet_count(&guard), 11 - 2, "a guard's morale and patrol way count");
    }

    /// Playtest 0.7.17: the Economy tab's tooltip was drawn under the tab icons (the icons are queued and drawn at `ICON_Z` with the depth test on; the tooltip
    /// box was at depth 0). The box is above every icon, and each VOX screen that queues icons draws its tooltip after the icons' flush, with nothing drawn after.
    #[test]
    fn a_tooltip_is_drawn_above_the_icons_and_after_them() {
        const { assert!(TOOLTIP_Z > vp::ICON_Z + 50.0, "above the icons, even with the glint's shift") };
        for (name, src) in [("ledger", include_str!("vox_ledger_screen.rs")), ("station", include_str!("vox_station_screen.rs"))] {
            let src = src.split("\nmod tests {").next().unwrap();
            let flush = src.rfind("icons.flush(ctx)").unwrap_or_else(|| panic!("{name}: queues icons"));
            let tip = src.rfind("draw_tooltip(ctx,").unwrap_or_else(|| panic!("{name}: draws a tooltip"));
            assert!(tip > flush, "{name}: the tooltip comes after the icons are flushed");
            // (the screens' own draw_tooltip body disables the depth test before it draws)
        }
        let body = include_str!("vox_ledger_screen.rs").split("pub fn draw_tooltip").nth(1).unwrap().split("\n}\n").next().unwrap();
        assert!(body.find("gl::Disable(gl::DEPTH_TEST)").unwrap() < body.find("fill_gradient").unwrap(), "depth test off before the box is drawn");
    }

    #[test]
    fn a_mark_tooltip_falls_back_to_the_generic_text() {
        // (no Needs message of that villager in this process state)
        let t = mark_tooltip(0, false, 12345);
        assert_eq!(t[0], "\u{a7}cBed: missing");
        assert_eq!(t.len(), 2);
        assert_eq!(mark_tooltip(3, true, 12345), vec!["\u{a7}aFood: met".to_string()]);
    }

    #[test]
    fn a_villager_row_says_when_the_next_level_comes() {
        let row = |prof, level, days_next, bad_days| ch::VillagerRow { entity: 1, prof, level, days_next, bad_days, need_bits: 0 };
        assert_eq!(villager_line(&row(5, 2, 3, 0)), "Next level in 3d");
        assert_eq!(villager_line(&row(5, 5, 0, 0)), "");
        assert_eq!(villager_line(&row(17, 1, 1, 0)), "", "the Consul has no levels");
        assert_eq!(villager_line(&row(5, 3, 2, 2)), "Bad day 2");
        assert_eq!(villager_line(&row(5, 1, 1, 2)), "Next level in 1d", "level 1 cannot fall");
    }

    type R = (&'static str, i32, i32, i32, i32);

    fn overlaps(a: &R, b: &R) -> bool {
        a.1 < b.1 + b.3 && b.1 < a.1 + a.3 && a.2 < b.2 + b.4 && b.2 < a.2 + a.4
    }

    /// Every widget of a tab (x, y, w, h relative to the panel; a text is as wide as its longest line can be, a field with its 1 px frame).
    fn rects(tab: Tab, king: bool) -> Vec<R> {
        use lay::*;
        let list = |rows: i32, row_h: i32, y: i32| -> Vec<R> { vec![("list", LIST_X - 1, y - 1, LIST_W + 2, rows * row_h + 2), ("scroll", LIST_X + LIST_W + 2, y, 6, rows * row_h)] };
        let field = |y: i32| -> R { ("field", 7, y - 1, FIELD_W + 2, FIELD_H + 2) };
        let btn = |n: &'static str, x: i32, y: i32, w: i32| -> R { (n, x, y, w, BTN_H) };
        let mut v: Vec<R> = vec![("done", DONE.0, DONE.1, DONE.2, DONE.3), ("header", 8, HEADER_Y, PW - 64, TEXT_H)];
        match tab {
            Tab::Overview => {
                v.push(("role", 8, SUB_Y, PW - 16, TEXT_H));
                for i in 0..3 {
                    let by = BAR_Y0 + i * BAR_STEP;
                    v.extend([("bar label", 8, by, 44, TEXT_H), ("bar", 60, by + 1, 130, 7), ("bar value", 196, by, 34, TEXT_H)]);
                }
                for i in 0..6 {
                    let (cx, cy) = (8 + (i % 2) * GRID_COL, GRID_Y0 + (i / 2) * GRID_STEP);
                    v.extend([("cell", cx, cy, 19, 19), ("cell text", cx + 22, cy + 6, 106, TEXT_H)]);
                }
                v.extend([("name label", 8, NAME_LABEL_Y, 170, TEXT_H), field(NAME_Y), btn("rename", 164, NAME_Y, 50)]);
                v.extend([("kingdom label", 8, KINGDOM_LABEL_Y, 170, TEXT_H), field(KINGDOM_Y), btn("set", 164, KINGDOM_Y, 50), btn("leave", 216, KINGDOM_Y, 52)]);
            }
            Tab::Villagers => {
                v.extend([("count", 8, SUB_Y, 70, TEXT_H), ("order", PW - 22 - 90, SUB_Y, 90, TEXT_H)]);
                v.extend(list(6, 20, LIST_Y));
                v.push(("hints", 8, V_HINT_Y, PW - 20, 3 * 10 - 2));
            }
            Tab::Guards => {
                v.push(("header2", 8, SUB_Y, PW - 20, TEXT_H));
                if king {
                    v.extend(list(4, 22, LIST_Y));
                    v.extend([("sector", 8, G_SECTOR_Y, PW - 20, TEXT_H), btn("move", 8, G_BUTTONS_Y, 80), btn("pin", 94, G_BUTTONS_Y, 80), btn("garrison", 180, G_BUTTONS_Y, 80)]);
                    v.extend([("patrol label", 8, G_LABEL_Y, 70, TEXT_H), field(G_NAME_Y), btn("rename patrol", 164, G_NAME_Y, 104)]);
                } else {
                    v.extend(list(7, 22, LIST_Y));
                }
            }
            Tab::People => {
                v.extend(list(8, 10, LIST_Y + 1));
                v.extend([btn("add king", 8, P_BUTTONS_Y, 80), btn("add member", 94, P_BUTTONS_Y, 80), btn("remove", 180, P_BUTTONS_Y, 80)]);
                v.extend([("player label", 8, P_LABEL_Y, 70, TEXT_H), field(P_NAME_Y), btn("invite", 164, P_NAME_Y, 104), btn("join", 8, P_BOTTOM_Y, 126), btn("leave", 142, P_BOTTOM_Y, 126)]);
            }
            _ => {}
        }
        v
    }

    #[test]
    fn no_ledger_tab_overlaps_or_leaves_the_panel() {
        for tab in [Tab::Overview, Tab::Villagers, Tab::Guards, Tab::People] {
            for king in [true, false] {
                let v = rects(tab, king);
                for r in &v {
                    // the panel's bevel is 3 px
                    assert!(r.1 >= 3 && r.2 >= 3 && r.1 + r.3 <= PW - 3 && r.2 + r.4 <= PH - 3, "{tab:?}: {r:?} outside the {PW} x {PH} panel");
                }
                for (i, a) in v.iter().enumerate() {
                    for b in &v[i + 1..] {
                        assert!(!overlaps(a, b), "{tab:?} king {king}: {a:?} overlaps {b:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_villager_row_text_fits_beside_the_need_boxes() {
        // the longest line is "Next level in 4d" / "Bad day 5"; 6 px a glyph is wider than the game font
        for line in ["Next level in 4d", "Bad day 5"] {
            assert!(line.chars().count() as i32 * 6 <= lay::V_ROW_TEXT_W, "{line}");
        }
    }

    // 854 x 480 at GUI scale 2 is 427 x 240 units; the tabs stick out TAB_UP over the panel
    const _: () = assert!(PH + vp::TAB_UP <= 240);
}
