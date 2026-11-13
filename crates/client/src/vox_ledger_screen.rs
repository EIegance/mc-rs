//! VOX: the Ledger screen (`docs/extensions/villagers/PLAN.md` 6 and 6.1): the village's overview (name and kingdom, happiness, population, the price multiplier, mourning, the guards'
//! morale), the villagers with their needs (a tick or a cross each, the hints of the selected one), and the people of the village (Kings, members, the invite-only switch, join and
//! leave). A King renames the village, adds and removes Kings and members and sets the kingdom (made when the name is new); everyone else only views, and anyone joins (unless a King
//! made the village invite-only). Opened by `MCRS|Vox` VillageInfo (the Ledger block, or the Consul); every edit is answered with a fresh VillageInfo, which this screen shows as it is.
//! The screen does not pause the game: the connection must keep running for the server's answers. It looks like the game's own lists (dirt panel, vanilla buttons).

use crate::font::TextRenderer;
use crate::gui::{self, Button};
use crate::screen::{render_background, Action, Base, Screen};
use crate::container_screens::ledger_guards as lg;
use crate::vox_ui::{self, VillageInfo};
use crate::widgets::{ListWidget, TextField};
use crate::Ctx;
use mc_net::vox_channel as ch;

const TAB_OVERVIEW: i32 = 1;
const TAB_VILLAGERS: i32 = 2;
const TAB_PEOPLE: i32 = 3;
const TAB_GUARDS: i32 = 5;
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

const ROW_H: i32 = 26;
const LIST_TOP: i32 = 44;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Overview,
    Villagers,
    People,
    /// Alpha 2: the guards, their ranks and patrols (`container_screens::ledger_guards`).
    Guards,
}

/// A name of the people lists, as selected.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Picked {
    King(String),
    Member(String),
}

pub struct VoxLedgerScreen {
    base: Base,
    tab: Tab,
    list: ListWidget,
    rename: Option<TextField>,
    kingdom: Option<TextField>,
    player: Option<TextField>,
    selected: Option<i32>,
    picked: Option<Picked>,
    /// The people list's name rows of the last frame: (picked, y).
    name_rows: Vec<(Picked, i32)>,
    /// The Guards tab: the selected guard's entity, and the guards this screen set to garrison.
    gsel: Option<i32>,
    garrison: std::collections::HashSet<i32>,
}

impl VoxLedgerScreen {
    pub fn new() -> Self {
        Self { base: Base::default(), tab: Tab::Overview, list: ListWidget::new(0, 0, 0, 0, ROW_H), rename: None, kingdom: None, player: None, selected: None, picked: None, name_rows: Vec::new(), gsel: None, garrison: Default::default() }
    }

    fn field(x: i32, y: i32, w: i32, max: usize) -> TextField {
        let mut f = TextField::new(x, y, w, 16);
        f.set_max_length(max);
        f
    }

    fn active_field(&mut self) -> Option<&mut TextField> {
        match self.tab {
            Tab::Overview => [self.rename.as_mut(), self.kingdom.as_mut()].into_iter().flatten().find(|f| f.is_focused()),
            Tab::People | Tab::Guards => self.player.as_mut().filter(|f| f.is_focused()),
            Tab::Villagers => None,
        }
    }

    fn village(&self) -> Option<VillageInfo> {
        vox_ui::village()
    }
}

impl Default for VoxLedgerScreen {
    fn default() -> Self {
        Self::new()
    }
}

/// The text cut to `width` pixels.
fn cut(font: &TextRenderer, text: &str, width: i32) -> String {
    if font.width(text) <= width {
        text.to_string()
    } else {
        font.trim(text, width, false)
    }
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

/// The overview's lines (text, colour).
pub fn overview_lines(v: &VillageInfo) -> Vec<(String, i32)> {
    let signed = |p: i16| if p >= 0 { format!("+{p} %") } else { format!("{p} %") };
    let mut lines = vec![
        (role_line(v).to_string(), 0xFFFF55),
        (format!("Happiness: {}", v.happiness), 0xFFFFFF),
        (format!("Population: {} villagers", v.population), 0xFFFFFF),
        (format!("Size price: {}", signed(v.size_pct)), 0xFFFFFF),
    ];
    if v.mourn_pct > 0 {
        lines.push((format!("Mourning: -{} % production, {} day{} left", v.mourn_pct, v.mourn_days, if v.mourn_days == 1 { "" } else { "s" }), 0xFF8080));
    } else {
        lines.push(("Mourning: none".to_string(), 0xA0A0A0));
    }
    lines.push((if v.guard_morale >= 0 { format!("Guard morale: {}", v.guard_morale) } else { "Guard morale: no guards".to_string() }, 0xFFFFFF));
    if let Some([x, y, z]) = v.ledger {
        lines.push((format!("Ledger at {x}, {y}, {z}"), 0xA0A0A0));
    }
    lines
}

/// Whether the King's guard buttons show: on the Guards tab, for a King only (a member or a stranger reads).
pub fn guard_buttons_shown(v: &VillageInfo, on_guards_tab: bool) -> bool {
    on_guards_tab && v.is_king()
}

/// The line under a villager's title: when the next level comes, or the bad days.
pub fn villager_line(r: &ch::VillagerRow) -> String {
    if r.bad_days > 0 && r.level > 1 {
        format!("Unmet needs: bad day {}", r.bad_days)
    } else if r.level >= 5 || r.prof == 17 || r.prof == 14 {
        String::new()
    } else if r.days_next > 0 {
        format!("Next level in {}d", r.days_next)
    } else {
        String::new()
    }
}

fn mark(ctx: &mut Ctx, x: i32, y: i32, ok: bool) {
    let colour = if ok { 0xFF22AA22u32 } else { 0xFFCC2222 };
    gui::fill(&mut ctx.tess, x, y, x + 7, y + 7, 0xFF000000u32 as i32);
    gui::fill(&mut ctx.tess, x + 1, y + 1, x + 6, y + 6, colour as i32);
}

impl Screen for VoxLedgerScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        let cx = width / 2;
        for (i, (id, label)) in [(TAB_OVERVIEW, "Overview"), (TAB_VILLAGERS, "Villagers"), (TAB_PEOPLE, "People"), (TAB_GUARDS, "Guards")].into_iter().enumerate() {
            self.base.buttons.push(Button::sized(id, cx - 114 + i as i32 * 58, 22, 56, 18, label));
        }
        self.base.buttons.push(Button::sized(DONE, cx - 100, height - 26, 200, 20, &ctx.lang.translate("gui.done")));
        // the overview: rename and kingdom
        let old = (self.rename.take(), self.kingdom.take(), self.player.take());
        let mut rename = Self::field(cx - 110, 130, 150, 24);
        let mut kingdom = Self::field(cx - 110, 164, 150, 24);
        let mut player = Self::field(cx - 110, height - 56, 150, 16);
        for (f, o) in [(&mut rename, old.0), (&mut kingdom, old.1), (&mut player, old.2)] {
            if let Some(o) = o {
                f.set_text(&ctx.font, &o.text());
            }
        }
        self.rename = Some(rename);
        self.kingdom = Some(kingdom);
        self.player = Some(player);
        self.base.buttons.push(Button::sized(RENAME, cx + 44, 128, 66, 20, "Rename"));
        self.base.buttons.push(Button::sized(SET_KINGDOM, cx + 44, 162, 66, 20, "Set"));
        self.base.buttons.push(Button::sized(LEAVE_KINGDOM, cx - 110, 186, 150, 20, "Leave kingdom"));
        // the people: add, remove, invite-only, join, leave
        let y = height - 80;
        self.base.buttons.push(Button::sized(ADD_KING, cx - 110, y - 22, 72, 18, "Add King"));
        self.base.buttons.push(Button::sized(ADD_MEMBER, cx - 36, y - 22, 72, 18, "Add member"));
        self.base.buttons.push(Button::sized(REMOVE, cx + 38, y - 22, 72, 18, "Remove"));
        self.base.buttons.push(Button::sized(INVITE_ONLY, cx + 44, height - 58, 66, 20, "Invite"));
        // the guards (alpha 2): the King's buttons for the selected guard
        self.base.buttons.push(Button::sized(lg::MOVE, cx - 110, y - 22, 72, 18, "Move"));
        self.base.buttons.push(Button::sized(lg::PIN, cx - 36, y - 22, 72, 18, "Pin sector"));
        self.base.buttons.push(Button::sized(lg::GARRISON, cx + 38, y - 22, 72, 18, "Garrison"));
        self.base.buttons.push(Button::sized(lg::RENAME, cx + 44, height - 58, 66, 20, "Rename"));
        self.base.buttons.push(Button::sized(JOIN, cx - 110, 44, 105, 18, "Join village"));
        self.base.buttons.push(Button::sized(LEAVE, cx + 5, 44, 105, 18, "Leave village"));
        self.list = ListWidget::new(width, height, LIST_TOP + 20, height - 34 - 54, ROW_H);
    }

    fn tick(&mut self, _ctx: &mut Ctx) {
        for f in [self.rename.as_mut(), self.kingdom.as_mut(), self.player.as_mut()].into_iter().flatten() {
            f.tick();
        }
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        let (width, height) = (self.base.width, self.base.height);
        let cx = width / 2;
        render_background(ctx, width, height);
        let Some(v) = self.village() else {
            gui::draw_centered_string(ctx, "Loading the Ledger...", cx, height / 2, 0xFFFFFF);
            self.base.render_buttons(ctx, mouse_x, mouse_y);
            return;
        };
        // (alpha 2: the village's tier word beside its name, once the Guards message has told it)
        let tier = vox_ui::tier_word(v.village);
        let header = if tier.is_empty() { title_of(&v) } else { format!("{} ({tier})", title_of(&v)) };
        gui::draw_centered_string(ctx, &cut(&ctx.font, &header, width - 20), cx, 8, 0xFFFFFF);
        let king = v.is_king();
        // what each button says and does now
        {
            for (id, tab) in [(TAB_OVERVIEW, Tab::Overview), (TAB_VILLAGERS, Tab::Villagers), (TAB_PEOPLE, Tab::People), (TAB_GUARDS, Tab::Guards)] {
                self.base.button(id).active = self.tab != tab;
            }
            let on_people = self.tab == Tab::People;
            let on_overview = self.tab == Tab::Overview;
            for id in [RENAME, SET_KINGDOM, LEAVE_KINGDOM] {
                let b = self.base.button(id);
                b.visible = on_overview;
                b.active = king;
            }
            for id in [ADD_KING, ADD_MEMBER, REMOVE, INVITE_ONLY] {
                let b = self.base.button(id);
                b.visible = on_people;
                b.active = king;
            }
            // (the King's guard buttons: hidden for everyone else, who only read)
            let show = guard_buttons_shown(&v, self.tab == Tab::Guards);
            let picked_guard = self.gsel.is_some();
            for id in [lg::MOVE, lg::PIN, lg::GARRISON, lg::RENAME] {
                let b = self.base.button(id);
                b.visible = show;
                b.active = picked_guard;
            }
            let invite_label = if v.invite_only { "Invite: on" } else { "Invite: off" };
            let b = self.base.button(INVITE_ONLY);
            b.message = invite_label.to_string();
            let remove_ok = king && self.picked.is_some();
            self.base.button(REMOVE).active = remove_ok;
            let me_listed = v.role != ch::ROLE_STRANGER;
            let b = self.base.button(JOIN);
            b.visible = on_people;
            b.active = !me_listed && v.ledger.is_some();
            let b = self.base.button(LEAVE);
            b.visible = on_people;
            b.active = me_listed;
        }
        match self.tab {
            Tab::Overview => {
                for (i, (text, colour)) in overview_lines(&v).iter().enumerate() {
                    gui::draw_string(ctx, &cut(&ctx.font, text, width - 20), cx - 110, LIST_TOP + i as i32 * 10, *colour);
                }
                gui::draw_string(ctx, "Village name", cx - 110, 119, 0xA0A0A0);
                gui::draw_string(ctx, "Kingdom (a new name makes one)", cx - 110, 153, 0xA0A0A0);
                for f in [self.rename.as_mut(), self.kingdom.as_mut()].into_iter().flatten() {
                    f.render(ctx);
                }
            }
            Tab::Villagers => {
                let rows = &v.villagers;
                self.list.set_bounds(width, height, LIST_TOP + 22, height - 90);
                let content = rows.len() as i32 * ROW_H;
                if let Some((i, _)) = self.list.input(ctx, mouse_x, mouse_y, rows.len(), content) {
                    let e = rows[i].entity;
                    if self.selected != Some(e) {
                        self.selected = Some(e);
                        vox_ui::inspect(e);
                    }
                }
                let selected = self.selected.and_then(|e| rows.iter().position(|r| r.entity == e));
                gui::draw_string(ctx, &format!("{} villagers", rows.len()), cx - 110, LIST_TOP + 8, 0xA0A0A0);
                self.list.draw(ctx, rows.len(), content, selected, &mut |ctx, i, x, y, _h| {
                    let r = &rows[i];
                    gui::draw_string(ctx, &vox_ui::title(r.prof, r.level), x + 2, y + 1, 0xFFFFFF);
                    let line = villager_line(r);
                    let lw = ctx.font.width(&line);
                    gui::draw_string(ctx, &line, x + 218 - lw, y + 1, if r.bad_days > 0 { 0xFFAA55 } else { 0xA0A0A0 });
                    for code in 0..11u8 {
                        let skip = (code == 8 || code == 9) && r.prof != 15;
                        if !skip {
                            mark(ctx, x + 2 + i32::from(code) * 9, y + 13, vox_ui::bits_met(r.need_bits, code));
                        }
                    }
                });
                // the hints of the selected villager
                if let Some(n) = vox_ui::needs().filter(|n| Some(n.entity) == self.selected) {
                    let mut y = height - 84;
                    for r in n.needs.iter().filter(|r| r.state != 0).take(4) {
                        let text = format!("{}: {}", vox_ui::need_name(r.need), vox_ui::hint_text(r));
                        gui::draw_string(ctx, &cut(&ctx.font, &text, width - 20), cx - 110, y, 0xFFAA55);
                        y += 10;
                    }
                    if n.needs.iter().all(|r| r.state == 0) {
                        gui::draw_string(ctx, "All needs met", cx - 110, y, 0x55FF55);
                    }
                }
            }
            Tab::Guards => {
                let Some(info) = vox_ui::guards().filter(|g| g.village == v.village) else {
                    gui::draw_centered_string(ctx, "Loading the guards...", cx, height / 2, 0xA0A0A0);
                    self.base.render_buttons(ctx, mouse_x, mouse_y);
                    return;
                };
                let bottom = if v.is_king() { height - 108 } else { height - 34 };
                self.list.set_bounds(width, height, LIST_TOP + 22, bottom);
                let content = info.guards.len() as i32 * lg::ROW_H;
                if let Some((i, _)) = self.list.input(ctx, mouse_x, mouse_y, info.guards.len(), content) {
                    self.gsel = Some(info.guards[i].entity);
                }
                gui::draw_string(ctx, &cut(&ctx.font, &lg::header_line(&info), width - 20), cx - 110, LIST_TOP + 8, 0xA0A0A0);
                let selected = self.gsel.and_then(|e| info.guards.iter().position(|g| g.entity == e));
                let garrison = &self.garrison;
                self.list.draw(ctx, info.guards.len(), content, selected, &mut |ctx, i, x, y, _h| {
                    let g = &info.guards[i];
                    let (first, second) = lg::guard_lines(g, &info.patrols, garrison.contains(&g.entity));
                    let colour = match g.rank {
                        3 => 0xFF5555,
                        2 => 0xFFFFFF,
                        _ => 0xC0C0C0,
                    };
                    gui::draw_string(ctx, &first, x + 2, y + 1, colour);
                    let merit = lg::merit_text(g);
                    let mw = ctx.font.width(&merit);
                    gui::draw_string(ctx, &merit, x + 218 - mw, y + 1, 0xA0A0A0);
                    gui::draw_string(ctx, &second, x + 2, y + 10, 0x808080);
                });
                if info.guards.is_empty() {
                    gui::draw_centered_string(ctx, "No guards", cx, LIST_TOP + 40, 0x707070);
                }
                // the pinned sector of the selected guard's patrol, under the list
                if v.is_king() {
                    if let Some(p) = selected.and_then(|i| info.patrols.iter().find(|p| p.id == info.guards[i].patrol)) {
                        let n = lg::sector_count(&info.patrols);
                        gui::draw_string(ctx, &format!("{}: pinned {}, tonight {}", p.name, lg::sector_name(p.pin, n), lg::sector_name(p.sector, n)), cx - 110, height - 98, 0xA0A0A0);
                    }
                    gui::draw_string(ctx, "Patrol name", cx - 110, height - 68, 0xA0A0A0);
                    if let Some(f) = self.player.as_mut() {
                        f.render(ctx);
                    }
                }
            }
            Tab::People => {
                self.name_rows.clear();
                let mut y = LIST_TOP + 22;
                // (the names stop above the buttons)
                let limit = height - 112;
                let section = |ctx: &mut Ctx, title: &str, names: &[String], king: bool, y: &mut i32, rows: &mut Vec<(Picked, i32)>, picked: &Option<Picked>| {
                    gui::draw_string(ctx, title, cx - 110, *y, 0xA0A0A0);
                    *y += 11;
                    for n in names.iter().take(12) {
                        if *y > limit {
                            break;
                        }
                        let p = if king { Picked::King(n.clone()) } else { Picked::Member(n.clone()) };
                        let on = picked.as_ref() == Some(&p);
                        if on {
                            gui::fill(&mut ctx.tess, cx - 112, *y - 1, cx + 112, *y + 9, 0x60FFFFFF);
                        }
                        gui::draw_string(ctx, n, cx - 108, *y, if king { 0xFFFF55 } else { 0xFFFFFF });
                        rows.push((p, *y));
                        *y += 10;
                    }
                    if names.is_empty() {
                        gui::draw_string(ctx, "none", cx - 108, *y, 0x707070);
                        *y += 10;
                    }
                };
                let mut rows = Vec::new();
                section(ctx, "Kings", &v.kings, true, &mut y, &mut rows, &self.picked);
                y += 4;
                section(ctx, "Members", &v.members, false, &mut y, &mut rows, &self.picked);
                self.name_rows = rows;
                gui::draw_string(ctx, "Player name", cx - 110, height - 68, 0xA0A0A0);
                if let Some(f) = self.player.as_mut() {
                    f.render(ctx);
                }
            }
        }
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        let ids = self.base.clicked(ctx, mouse_x, mouse_y, button);
        let Some(v) = self.village() else {
            return if ids.contains(&DONE) { Action::Close } else { Action::None };
        };
        let text_of = |f: &Option<TextField>| f.as_ref().map(|f| f.text().trim().to_string()).unwrap_or_default();
        for id in ids {
            match id {
                DONE => return Action::Close,
                TAB_OVERVIEW => self.tab = Tab::Overview,
                TAB_VILLAGERS => self.tab = Tab::Villagers,
                TAB_PEOPLE => self.tab = Tab::People,
                TAB_GUARDS => self.tab = Tab::Guards,
                lg::MOVE | lg::PIN | lg::GARRISON | lg::RENAME => {
                    if let Some(info) = vox_ui::guards().filter(|g| g.village == v.village) {
                        if let Some(m) = lg::edit_for(id, v.village, &info, self.gsel, &text_of(&self.player), &mut self.garrison) {
                            vox_ui::send(&m);
                        }
                    }
                }
                RENAME => vox_ui::edit(v.village, ch::EDIT_RENAME, &text_of(&self.rename)),
                SET_KINGDOM => vox_ui::edit(v.village, ch::EDIT_SET_KINGDOM, &text_of(&self.kingdom)),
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
            Tab::Guards => {
                if v.is_king() {
                    if let Some(f) = self.player.as_mut() {
                        f.mouse_clicked(ctx, mouse_x, mouse_y, button);
                    }
                }
            }
            Tab::People => {
                if let Some(f) = self.player.as_mut() {
                    f.mouse_clicked(ctx, mouse_x, mouse_y, button);
                }
                if button == 0 {
                    if let Some((p, _)) = self.name_rows.iter().find(|(_, y)| mouse_y >= *y - 1 && mouse_y < *y + 9 && (mouse_x - self.base.width / 2).abs() <= 112) {
                        self.picked = if self.picked.as_ref() == Some(p) { None } else { Some(p.clone()) };
                    }
                }
            }
            Tab::Villagers => {}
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

#[cfg(test)]
mod tests {
    use super::*;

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
    fn the_overview_says_what_the_player_is_and_what_the_village_is() {
        let lines = overview_lines(&village(ch::ROLE_KING));
        assert_eq!(lines[0].0, "You are a King of this village");
        assert!(lines.iter().any(|l| l.0 == "Happiness: 72"));
        assert!(lines.iter().any(|l| l.0 == "Size price: +8 %"));
        assert!(lines.iter().any(|l| l.0 == "Mourning: -30 % production, 5 days left"));
        assert!(lines.iter().any(|l| l.0 == "Guard morale: 41"));
        assert!(lines.iter().any(|l| l.0 == "Ledger at 1, 64, 2"));
        let mut v = village(ch::ROLE_STRANGER);
        v.guard_morale = -1;
        v.mourn_pct = 0;
        let lines = overview_lines(&v);
        assert_eq!(lines[0].0, "You are a stranger here (+50 % prices)");
        assert!(lines.iter().any(|l| l.0 == "Guard morale: no guards") && lines.iter().any(|l| l.0 == "Mourning: none"));
        v.ledger = None;
        assert_eq!(role_line(&v), "This village has no Ledger: everyone is a stranger");
        assert_eq!(role_line(&village(ch::ROLE_MEMBER)), "You are a member of this village");
    }

    #[test]
    fn a_villager_row_says_when_the_next_level_comes() {
        let row = |prof, level, days_next, bad_days| ch::VillagerRow { entity: 1, prof, level, days_next, bad_days, need_bits: 0 };
        assert_eq!(villager_line(&row(5, 2, 3, 0)), "Next level in 3d");
        assert_eq!(villager_line(&row(5, 5, 0, 0)), "");
        assert_eq!(villager_line(&row(17, 1, 1, 0)), "", "the Consul has no levels");
        assert_eq!(villager_line(&row(5, 3, 2, 2)), "Unmet needs: bad day 2");
        assert_eq!(villager_line(&row(5, 1, 1, 2)), "Next level in 1d", "level 1 cannot fall");
    }
}
