//! The Voice Chat screen (VOICE V3; **not vanilla**, an extension): Options > Music & Sounds > "Voice Chat...", and the "Voice Chat Screen..." row of
//! the Gameplay page (or the Voice Chat key, V4). Three tabs in vanilla's style (150 px buttons, the vanilla font, a tooltip for the description under the pointer):
//!
//! - **Microphone**: the switch, talk mode, the microphone to use, its volume, the activation level, the HUD indicator and the head icons on the left; on
//!   the right Mic Test, a **level meter** (with the activation level as a line you can drag in Activation mode), a hint, the transport line (UDP and its
//!   round trip, TCP fallback, not available) and the processing switches, the quality and Voice on LAN. Every change applies at once (Live) and is written
//!   as the other settings screens write it. Mic Test is switched off again when the screen closes (a microphone must not stay open on its own).
//! - **Players**: everybody on the server with a volume slider (0 to 200 %) and a Mute button, kept in `voice-players.json` ([`super::players`]).
//! - **Groups** (V4): not in a group, a name, an optional password, a type (normal or isolated) and Create / Join; in one, its name, kind and members and
//!   Leave. The server's refusals (wrong password, name taken ...) show under the buttons.
//!
//! The pure parts (the meter's scale, the device cycle, the rows' places) are plain functions with tests; the screen only draws and routes the mouse.

use mc_settings::{setting, Setting};

use super::icons;
use super::net;
use super::players::{self, Pref, MAX_VOLUME, VOLUME_STEP};
use crate::gui::{self, Button};
use crate::widgets::TextField;
use mc_voice::control::GroupKind;
use crate::screen::{render_background, Action, Base, Screen};
use crate::settings_model::{self as model, Edit, Env, Values};
use crate::settings_screens::{self, draw_tooltip};
use crate::{gfx_options, keys, settings_store, Ctx};

const DONE: i32 = 200;
const TAB_MIC: i32 = 1300;
const TAB_PLAYERS: i32 = 1301;
const TAB_GROUPS: i32 = 1302;
/// The Groups tab's buttons.
const G_CREATE: i32 = 1400;
const G_JOIN: i32 = 1401;
const G_KIND: i32 = 1402;
const G_LEAVE: i32 = 1403;
/// The setting buttons are `ITEM + index in [`ITEMS`]`, the volume sliders of the player rows `VOL + slot`, their Mute buttons `MUTE + slot`.
const ITEM: i32 = 1000;
const VOL: i32 = 1100;
const MUTE: i32 = 1200;

const COLUMN: i32 = 150;
const GAP: i32 = 10;
const TITLE_Y: i32 = 8;
const TAB_Y: i32 = 20;

/// The decibel range of the meter and of the Activation Level slider.
pub const DB_MIN: f32 = -80.0;
pub const DB_MAX: f32 = 0.0;

/// One setting button: its key, the column (0 left, 1 right) and the top in GUI pixels.
pub struct Item {
    pub key: &'static str,
    pub col: u8,
    pub y: i32,
}

pub const ITEMS: [Item; 12] = [
    Item { key: "voice_enabled", col: 0, y: 46 },
    Item { key: "voice_mode", col: 0, y: 68 },
    Item { key: "voice_mic_device", col: 0, y: 90 },
    Item { key: "voice_mic_gain", col: 0, y: 112 },
    Item { key: "voice_activation_db", col: 0, y: 134 },
    Item { key: "voice_hud", col: 0, y: 156 },
    Item { key: "voice_icons", col: 0, y: 178 },
    Item { key: "voice_mic_test", col: 1, y: 46 },
    Item { key: "voice_denoise", col: 1, y: 114 },
    Item { key: "voice_agc", col: 1, y: 136 },
    Item { key: "voice_bitrate", col: 1, y: 158 },
    Item { key: "voice_lan", col: 1, y: 180 },
];

/// The meter: its top, height and the lines below it (hint, transport).
const METER_Y: i32 = 70;
const METER_H: i32 = 10;
const HINT_Y: i32 = 84;
const TRANSPORT_Y: i32 = 102;

/// A player row: where the list starts, the row pitch, the name column, the slider and the Mute button.
const LIST_TOP: i32 = 60;
const ROW_H: i32 = 22;
const NAME_W: i32 = 98;
const SLIDER_W: i32 = 130;
const MUTE_W: i32 = 72;

// (a player row: name, slider and Mute button fit the two columns' 310 px)
const _: () = assert!(NAME_W + 6 + SLIDER_W + 4 + MUTE_W <= 2 * COLUMN + GAP);

/// The Groups tab (a column 200 px wide): the labels and fields, the type button, Create / Join, the refusal line and the hint, or, in a group, the
/// title lines, the members and Leave. Everything ends above the Done button of the smallest window (240 px).
const G_W: i32 = 200;
const G_NAME_LABEL: i32 = 44;
const G_NAME_Y: i32 = 54;
const G_PW_LABEL: i32 = 78;
const G_PW_Y: i32 = 88;
const G_KIND_Y: i32 = 114;
const G_ROW_Y: i32 = 138;
const G_NOTICE_Y: i32 = 162;
const G_HINT_Y: i32 = 174;
const G_TITLE_Y: i32 = 46;
const G_MEMBERS_Y: i32 = 74;
const G_MEMBER_ROWS: usize = 6;
const G_MEMBER_PITCH: i32 = 11;
const G_LEAVE_Y: i32 = 152;

// (the form's first rows and the group view's title lines do not overlap)
const _: () = assert!(G_NAME_LABEL + 9 <= G_NAME_Y && G_NAME_Y + 20 <= G_PW_LABEL && G_PW_LABEL + 9 <= G_PW_Y && G_PW_Y + 20 <= G_KIND_Y);
const _: () = assert!(G_TITLE_Y + 12 + 9 <= G_MEMBERS_Y);

// ---- the pure parts ---------------------------------------------------------------------------------------------------------------------

/// The left edge of the left column for a window `width` wide.
pub fn left_x(width: i32) -> i32 {
    width / 2 - COLUMN - GAP / 2
}

pub fn right_x(width: i32) -> i32 {
    width / 2 + GAP / 2
}

/// The meter's x for a level in dBFS (clamped to the scale), over a bar `width` wide starting at `left`.
pub fn meter_x(db: f32, left: i32, width: i32) -> i32 {
    left + (((db - DB_MIN) / (DB_MAX - DB_MIN)).clamp(0.0, 1.0) * width as f32).round() as i32
}

/// The level (whole dB, -80 to 0) at an x over the bar: where a drag of the activation line sets it.
pub fn db_at(x: i32, left: i32, width: i32) -> i32 {
    (DB_MIN + ((x - left) as f32 / width.max(1) as f32).clamp(0.0, 1.0) * (DB_MAX - DB_MIN)).round() as i32
}

/// The colour of the part of the bar at a level: green, yellow from -18 dB, red from -6 dB.
pub fn meter_color(db: f32) -> i32 {
    if db >= -6.0 {
        0xFFE04040u32 as i32
    } else if db >= -18.0 {
        0xFFE0C040u32 as i32
    } else {
        0xFF40C040u32 as i32
    }
}

/// The word of `voice_mic_device` after `current` when the system has `count` input devices: default, 1 to count (at most 16, the registry's list), default.
pub fn next_device_word(current: Option<&str>, count: usize) -> String {
    let count = count.min(16);
    let at = match current {
        Some("default") | None => 0,
        Some(w) => w.parse::<usize>().ok().filter(|n| (1..=count).contains(n)).unwrap_or(0),
    };
    if at >= count {
        "default".to_string()
    } else {
        (at + 1).to_string()
    }
}

/// The text of the Microphone button for the word of `voice_mic_device`.
pub fn mic_button_text(word: Option<&str>) -> String {
    format!("Mic: {}", super::mic_label(word))
}

/// The percent a slider knob at `pos` (0 to 1) means, in steps of [`VOLUME_STEP`].
pub fn volume_of(pos: f32) -> u32 {
    let steps = (MAX_VOLUME / VOLUME_STEP) as f32;
    ((pos.clamp(0.0, 1.0) * steps).round() as u32) * VOLUME_STEP
}

pub fn volume_pos(volume: u32) -> f32 {
    volume.min(MAX_VOLUME) as f32 / MAX_VOLUME as f32
}

/// How many player rows fit a window `height` high.
pub fn slots_for(height: i32) -> usize {
    (((height - 34 - LIST_TOP) / ROW_H).max(1) as usize).min(12)
}

/// The first row shown after the list was scrolled by `delta` rows (positive: down), kept inside the list.
pub fn scrolled(first: usize, delta: i32, total: usize, slots: usize) -> usize {
    let max_first = total.saturating_sub(slots);
    (first as i32 + delta).clamp(0, max_first as i32) as usize
}

/// A name cut to fit `max` px (measured by `width`), with ".." where it was cut.
pub fn fit_name(name: &str, max: i32, width: &dyn Fn(&str) -> i32) -> String {
    if width(name) <= max {
        return name.to_string();
    }
    let mut s: String = name.to_string();
    while !s.is_empty() && width(&format!("{s}..")) > max {
        s.pop();
    }
    format!("{s}..")
}

// ---- the screen -------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tab {
    Microphone,
    Players,
    Groups,
}

/// The text of the type button and the line under the buttons that says what the type means.
pub fn kind_text(kind: GroupKind) -> &'static str {
    match kind {
        GroupKind::Normal => "Type: Normal",
        GroupKind::Isolated => "Type: Isolated",
    }
}

pub fn kind_hint(kind: GroupKind) -> &'static str {
    match kind {
        GroupKind::Normal => "Members hear each other everywhere and still hear the players near them.",
        GroupKind::Isolated => "Members hear only each other, and nobody else hears them.",
    }
}

pub fn other_kind(kind: GroupKind) -> GroupKind {
    match kind {
        GroupKind::Normal => GroupKind::Isolated,
        GroupKind::Isolated => GroupKind::Normal,
    }
}

pub struct VoiceScreen {
    base: Base,
    env: Env,
    tab: Tab,
    values: Values,
    seen: (u64, u64),
    last_edit: Option<(usize, Edit)>,
    meter_drag: bool,
    /// The players of the server (without this player), the first row shown and the rows that fit.
    roster: Vec<String>,
    first: usize,
    slots: usize,
    /// The player of each visible row.
    shown: Vec<String>,
    /// The generation of `players` the rows were made from.
    prefs_seen: u64,
    /// The Groups tab: the two fields and the type a new group gets.
    name_field: TextField,
    pw_field: TextField,
    kind: GroupKind,
}

impl VoiceScreen {
    pub fn new() -> Self {
        Self {
            base: Base::default(),
            env: settings_screens::env(),
            tab: Tab::Microphone,
            values: Values::default(),
            seen: (0, 0),
            last_edit: None,
            meter_drag: false,
            roster: Vec::new(),
            first: 0,
            slots: 1,
            shown: Vec::new(),
            prefs_seen: 0,
            name_field: TextField::new(0, 0, 0, 0),
            pw_field: TextField::new(0, 0, 0, 0),
            kind: GroupKind::Normal,
        }
    }

    fn setting_of(i: usize) -> &'static Setting {
        setting(ITEMS[i].key).expect("a registry row")
    }

    fn mode_is_activation(&self) -> bool {
        self.values.get("voice_mode") == Some("activation")
    }

    /// Texts, knobs and greying of the setting buttons from the options now.
    fn refresh(&mut self) {
        self.values = settings_screens::snapshot();
        self.seen = (gfx_options::epoch(), crate::ext_options::epoch());
        let activation = self.mode_is_activation();
        for i in 0..ITEMS.len() {
            let s = Self::setting_of(i);
            let greyed = model::greyed(s, self.env, &self.values) || (s.key == "voice_activation_db" && !activation);
            let b = self.base.button(ITEM + i as i32);
            b.message = if s.key == "voice_mic_device" { mic_button_text(self.values.get(s.key)) } else { model::text(s, self.env, &self.values) };
            b.active = !greyed;
            if !b.dragging && model::is_slider(s) {
                b.slider = Some(model::slider_pos(s, self.env, &self.values));
            }
        }
    }

    fn set_tab(&mut self, tab: Tab) {
        self.tab = tab;
        self.base.button(TAB_MIC).active = tab != Tab::Microphone;
        self.base.button(TAB_PLAYERS).active = tab != Tab::Players;
        self.base.button(TAB_GROUPS).active = tab != Tab::Groups;
        self.layout_rows();
        self.layout_groups();
    }

    /// Whether the Groups tab shows the create / join form (a session that allows groups, this player in none).
    fn form_shown(&self) -> bool {
        self.tab == Tab::Groups && net::has_session() && net::groups_allowed() && net::group().is_none()
    }

    /// Which of the Groups tab's buttons and fields show, and whether Create and Join can be pressed (a name is needed).
    fn layout_groups(&mut self) {
        let usable = self.tab == Tab::Groups && net::has_session() && net::groups_allowed();
        let in_group = net::group().is_some();
        let form = usable && !in_group;
        let has_name = !self.name_field.text().trim().is_empty();
        for id in [G_CREATE, G_JOIN] {
            let b = self.base.button(id);
            b.visible = form;
            b.active = has_name;
        }
        let kind = self.kind;
        let b = self.base.button(G_KIND);
        b.visible = form;
        b.message = kind_text(kind).to_string();
        self.base.button(G_LEAVE).visible = usable && in_group;
        self.name_field.visible = form;
        self.pw_field.visible = form;
    }

    fn create_or_join(&mut self, create: bool) {
        let name = self.name_field.text();
        if name.trim().is_empty() {
            return;
        }
        let pw = self.pw_field.text();
        if create {
            net::create_group(self.kind, name.trim(), pw.trim());
        } else {
            net::join_group(name.trim(), pw.trim());
        }
    }

    fn draw_groups(&mut self, ctx: &mut Ctx) {
        let width = self.base.width;
        let mid = width / 2;
        if !net::has_session() {
            gui::draw_centered_string(ctx, "This server has no voice chat.", mid, 70, 0xAAAAAA);
            return;
        }
        if !net::groups_allowed() {
            gui::draw_centered_string(ctx, "Groups are turned off on this server.", mid, 70, 0xAAAAAA);
            return;
        }
        if let Some(g) = net::group() {
            let title = super::group_header(&g.name, g.kind);
            gui::draw_centered_string(ctx, &title, mid, G_TITLE_Y, 0xFFFFFF);
            gui::draw_centered_string(ctx, kind_hint(g.kind), mid, G_TITLE_Y + 12, 0x909090);
            let x = mid - G_W / 2;
            for (i, eid) in g.members.iter().take(G_MEMBER_ROWS).enumerate() {
                let name = net::name_of_eid(*eid).unwrap_or_else(|| "?".to_string());
                let y = G_MEMBERS_Y + i as i32 * G_MEMBER_PITCH;
                if let Some(icon) = super::state_of(&name).filter(|i| *i == icons::HeadIcon::Speaking) {
                    icons::draw_head(&mut ctx.tess, icon, x, y - 1);
                }
                gui::draw_string(ctx, &name, x + 12, y, 0xFFFFFF);
            }
            if g.members.len() > G_MEMBER_ROWS {
                let line = format!("and {} more", g.members.len() - G_MEMBER_ROWS);
                gui::draw_string(ctx, &line, x + 12, G_MEMBERS_Y + G_MEMBER_ROWS as i32 * G_MEMBER_PITCH, 0x909090);
            }
            return;
        }
        let x = mid - G_W / 2;
        gui::draw_string(ctx, "Group name", x, G_NAME_LABEL, 0xA0A0A0);
        gui::draw_string(ctx, "Password (optional)", x, G_PW_LABEL, 0xA0A0A0);
        self.name_field.render(ctx);
        self.pw_field.render(ctx);
        if self.name_field.is_focused() || self.pw_field.is_focused() {
            crate::voice::set_typing();
        }
        if let Some(n) = net::notice() {
            gui::draw_centered_string(ctx, n.text(), mid, G_NOTICE_Y, 0xFF5555);
        }
        let lines = crate::options_screens::wrap(&ctx.font, kind_hint(self.kind), 300);
        for (n, l) in lines.iter().take(2).enumerate() {
            gui::draw_centered_string(ctx, l, mid, G_HINT_Y + 9 * n as i32, 0x909090);
        }
    }

    /// Which buttons show: the setting buttons on the Microphone tab, the player rows on the Players tab (each row's slider and Mute button).
    fn layout_rows(&mut self) {
        let mic = self.tab == Tab::Microphone;
        let rows = self.tab == Tab::Players;
        for i in 0..ITEMS.len() {
            self.base.button(ITEM + i as i32).visible = mic;
        }
        self.first = scrolled(self.first, 0, self.roster.len(), self.slots);
        self.shown = self.roster.iter().skip(self.first).take(self.slots).cloned().collect();
        let x = left_x(self.base.width);
        for slot in 0..self.slots {
            let name = self.shown.get(slot).cloned();
            let pref = name.as_deref().map(players::get).unwrap_or_default();
            let y = LIST_TOP + slot as i32 * ROW_H;
            let vol = self.base.button(VOL + slot as i32);
            vol.visible = rows && name.is_some();
            vol.x = x + NAME_W + 6;
            vol.y = y;
            vol.width = SLIDER_W;
            if !vol.dragging {
                vol.slider = Some(volume_pos(pref.volume));
            }
            vol.message = format!("Volume: {}", pref.volume_text());
            let mute = self.base.button(MUTE + slot as i32);
            mute.visible = rows && name.is_some();
            mute.x = x + NAME_W + 6 + SLIDER_W + 4;
            mute.y = y;
            mute.width = MUTE_W;
            mute.message = if pref.muted { "Unmute".to_string() } else { "Mute".to_string() };
        }
        self.prefs_seen = players::generation();
    }

    /// A setting slider's knob moved: its notch is set (once per notch).
    fn slider_moved(&mut self, ctx: &mut Ctx, i: usize) {
        let s = Self::setting_of(i);
        let Some(pos) = self.base.button(ITEM + i as i32).slider else { return };
        let Some((t, edit)) = model::slider_edit(s, self.env, pos) else { return };
        let now = self.values.get(t.key);
        let same = match &edit {
            Edit::Set(w) => now == Some(w.as_str()),
            Edit::Remove => now.is_none(),
            Edit::Default => false,
        };
        if same || self.last_edit.as_ref() == Some(&(i, edit.clone())) {
            return;
        }
        settings_screens::apply(ctx, &[(t, edit.clone())], self.env);
        self.last_edit = Some((i, edit));
        self.refresh();
    }

    /// A player's volume slider moved: the volume is kept (and written) when the notch changed.
    fn volume_moved(&mut self, slot: usize) {
        let Some(name) = self.shown.get(slot).cloned() else { return };
        let Some(pos) = self.base.button(VOL + slot as i32).slider else { return };
        let volume = volume_of(pos);
        if players::get(&name).volume != volume {
            players::update(&name, |p| Pref { volume, ..p });
            self.layout_rows();
        }
    }

    fn drive_sliders(&mut self, ctx: &mut Ctx, mouse_x: i32) {
        for i in 0..ITEMS.len() {
            let b = self.base.button(ITEM + i as i32);
            if b.slider.is_some() && b.dragging && b.visible {
                b.slider = Some(((mouse_x - (b.x + 4)) as f32 / (b.width - 8) as f32).clamp(0.0, 1.0));
                self.slider_moved(ctx, i);
            }
        }
        for slot in 0..self.slots {
            let b = self.base.button(VOL + slot as i32);
            if b.dragging && b.visible {
                b.slider = Some(((mouse_x - (b.x + 4)) as f32 / (b.width - 8) as f32).clamp(0.0, 1.0));
                self.volume_moved(slot);
            }
        }
    }

    fn click_item(&mut self, ctx: &mut Ctx, i: usize) {
        let s = Self::setting_of(i);
        if model::is_slider(s) {
            self.slider_moved(ctx, i);
        } else if s.key == "voice_mic_device" {
            let word = next_device_word(self.values.get(s.key), super::mic::input_device_names().len());
            // (the device's name is kept beside the position, so a reordered list does not change the choice)
            super::remember_mic_choice(&word);
            settings_screens::apply(ctx, &[(s, Edit::Set(word))], self.env);
            self.refresh();
        } else if let Some((t, edit)) = model::click(s, self.env, &self.values) {
            settings_screens::apply(ctx, &[(t, edit)], self.env);
            self.refresh();
        }
    }

    /// The meter's rectangle `(x, y, w, h)`.
    fn meter(&self) -> (i32, i32, i32, i32) {
        (right_x(self.base.width), METER_Y, COLUMN, METER_H)
    }

    /// The activation line was clicked or dragged: the level is set (Activation mode only).
    fn meter_set(&mut self, ctx: &mut Ctx, mouse_x: i32) {
        if !self.mode_is_activation() || !self.values.is_on("voice_enabled") {
            return;
        }
        let (x, _, w, _) = self.meter();
        let db = db_at(mouse_x, x, w);
        if self.values.get("voice_activation_db") != Some(db.to_string().as_str()) {
            let s = setting("voice_activation_db").expect("a registry row");
            settings_screens::apply(ctx, &[(s, Edit::Set(db.to_string()))], self.env);
            self.refresh();
        }
    }

    fn draw_meter(&self, ctx: &mut Ctx) {
        let (x, y, w, h) = self.meter();
        let live = super::status();
        gui::fill(&mut ctx.tess, x - 1, y - 1, x + w + 1, y + h + 1, 0xFF000000u32 as i32);
        gui::fill(&mut ctx.tess, x, y, x + w, y + h, 0xFF303030u32 as i32);
        if let Some((level, _)) = live {
            // (the bar in the colour of each stretch it reaches)
            let end = meter_x(level, x, w);
            let mut from = x;
            for (db, col) in [(-18.0f32, meter_color(-30.0)), (-6.0, meter_color(-12.0)), (DB_MAX, meter_color(0.0))] {
                let to = meter_x(db, x, w).min(end);
                if to > from {
                    gui::fill(&mut ctx.tess, from, y, to, y + h, col);
                    from = to;
                }
            }
        }
        if self.mode_is_activation() {
            let db: f32 = self.values.get("voice_activation_db").and_then(|v| v.parse().ok()).unwrap_or(-50.0);
            let lx = meter_x(db, x, w).clamp(x + 1, x + w - 1);
            gui::fill(&mut ctx.tess, lx - 1, y - 3, lx + 1, y + h + 3, 0xFFFFFFFFu32 as i32);
        }
    }

    fn hint_text(&self, ctx: &Ctx) -> (String, i32) {
        let live = super::status();
        if !self.values.is_on("voice_enabled") {
            return ("Voice chat is off.".to_string(), 0xAAAAAA);
        }
        if super::mic_failed() {
            return (icons::no_mic_hint(super::mic_problem()).to_string(), 0xFF5555);
        }
        if super::mic_silent() {
            return (icons::SILENT_HINT.to_string(), 0xFFFF55);
        }
        if !self.values.is_on("voice_mic_test") && live.is_none() {
            return ("Turn on Mic Test to see your level and hear yourself.".to_string(), 0xAAAAAA);
        }
        if self.mode_is_activation() {
            ("Speak: drag the white line to the level that opens the microphone.".to_string(), 0xFFFFFF)
        } else {
            let key = crate::options::GameOptions::key_name(ctx.options.keys[super::KEY_INDEX].code, &ctx.lang);
            (format!("Hold {key} and speak: the meter moves and you hear yourself."), 0xFFFFFF)
        }
    }

    fn draw_players(&self, ctx: &mut Ctx) {
        let width = self.base.width;
        let x = left_x(width);
        if self.roster.is_empty() {
            let text = if super::roster_known() { "Nobody else is on this server." } else { "Join a server to set the volume of its players." };
            gui::draw_centered_string(ctx, text, width / 2, LIST_TOP + 20, 0xAAAAAA);
            return;
        }
        for (slot, name) in self.shown.iter().enumerate() {
            let y = LIST_TOP + slot as i32 * ROW_H;
            let pref = players::get(name);
            if let Some(icon) = super::state_of(name) {
                icons::draw_head(&mut ctx.tess, icon, x, y + 6);
            }
            let cut = {
                let font = &ctx.font;
                fit_name(name, NAME_W - 12, &|t| font.width(t))
            };
            let text = if pref.muted { format!("\u{a7}c{cut}") } else { cut };
            gui::draw_string(ctx, &text, x + 12, y + 6, 0xFFFFFF);
        }
        let more = self.roster.len().saturating_sub(self.slots);
        if more > 0 {
            let line = format!("{}-{} of {} (scroll for more)", self.first + 1, self.first + self.shown.len(), self.roster.len());
            gui::draw_centered_string(ctx, &line, width / 2, LIST_TOP + self.slots as i32 * ROW_H, 0x909090);
        }
        if !super::net::has_session() {
            gui::draw_centered_string(ctx, "This server has no voice chat; your choices are kept.", width / 2, 34, 0xFFAA00);
        }
    }
}

impl Screen for VoiceScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.env = settings_screens::env();
        self.slots = slots_for(height);
        let (lx, rx) = (left_x(width), right_x(width));
        for (i, item) in ITEMS.iter().enumerate() {
            let s = Self::setting_of(i);
            let x = if item.col == 0 { lx } else { rx };
            let mut b = if model::is_slider(s) { Button::slider(ITEM + i as i32, x, item.y, "", 0.0) } else { Button::option(ITEM + i as i32, x, item.y, "") };
            b.width = COLUMN;
            self.base.buttons.push(b);
        }
        for slot in 0..self.slots {
            let mut v = Button::slider(VOL + slot as i32, lx, LIST_TOP, "", 0.0);
            v.width = SLIDER_W;
            self.base.buttons.push(v);
            self.base.buttons.push(Button::sized(MUTE + slot as i32, lx, LIST_TOP, MUTE_W, 20, "Mute"));
        }
        let tab_w = 100;
        let (t0, tx) = (width / 2 - tab_w - tab_w / 2 - 2, tab_w + 2);
        self.base.buttons.push(Button::sized(TAB_MIC, t0, TAB_Y, tab_w, 20, "Microphone"));
        self.base.buttons.push(Button::sized(TAB_PLAYERS, t0 + tx, TAB_Y, tab_w, 20, "Players"));
        self.base.buttons.push(Button::sized(TAB_GROUPS, t0 + 2 * tx, TAB_Y, tab_w, 20, "Groups"));
        let gx = width / 2 - G_W / 2;
        self.base.buttons.push(Button::sized(G_KIND, gx, G_KIND_Y, G_W, 20, kind_text(self.kind)));
        self.base.buttons.push(Button::sized(G_CREATE, gx, G_ROW_Y, G_W / 2 - 2, 20, "Create"));
        self.base.buttons.push(Button::sized(G_JOIN, gx + G_W / 2 + 2, G_ROW_Y, G_W / 2 - 2, 20, "Join"));
        self.base.buttons.push(Button::sized(G_LEAVE, gx, G_LEAVE_Y, G_W, 20, "Leave Group"));
        // (the fields keep what was typed when the window is resized)
        let (old_name, old_pw) = (self.name_field.text(), self.pw_field.text());
        self.name_field = TextField::new(gx, G_NAME_Y, G_W, 20);
        self.pw_field = TextField::new(gx, G_PW_Y, G_W, 20);
        for (f, old) in [(&mut self.name_field, old_name), (&mut self.pw_field, old_pw)] {
            f.set_max_length(mc_voice::control::MAX_GROUP_TEXT);
            f.set_text(&ctx.font, &old);
        }
        // (the password is not shown on a stream or in a screenshot)
        self.pw_field.masked = true;
        self.name_field.set_focused(true);
        self.base.buttons.push(Button::sized(DONE, width / 2 - 100, height - 28, 200, 20, &ctx.lang.translate("gui.done")));
        self.last_edit = None;
        self.meter_drag = false;
        self.roster = super::roster();
        self.refresh();
        let tab = self.tab;
        self.set_tab(tab);
    }

    fn repeat_events(&self) -> bool {
        true
    }

    fn tick(&mut self, _ctx: &mut Ctx) {
        self.name_field.tick();
        self.pw_field.tick();
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        if self.seen != (gfx_options::epoch(), crate::ext_options::epoch()) {
            self.refresh();
        }
        // (the group follows the server: a join is answered a moment after the click)
        self.layout_groups();
        // the roster follows the server (players join and leave), the rows follow the choices
        let now = super::roster();
        if now != self.roster {
            self.roster = now;
            self.layout_rows();
        } else if self.prefs_seen != players::generation() {
            self.layout_rows();
        }
        if self.tab == Tab::Players {
            for d in std::mem::take(&mut ctx.wheel) {
                self.first = scrolled(self.first, -(d.signum()), self.roster.len(), self.slots);
                self.layout_rows();
            }
        }
        render_background(ctx, self.base.width, self.base.height);
        self.drive_sliders(ctx, mouse_x);
        if self.meter_drag {
            self.meter_set(ctx, mouse_x);
        }
        self.base.render_buttons(ctx, mouse_x, mouse_y);
        gui::draw_centered_string(ctx, "Voice Chat", self.base.width / 2, TITLE_Y, 16777215);
        let (tr, rtt) = super::transport();
        let (line, color) = icons::transport_line(tr, rtt, super::net::has_session());
        match self.tab {
            Tab::Microphone => {
                self.draw_meter(ctx);
                let (hint, hc) = self.hint_text(ctx);
                let lines = crate::options_screens::wrap(&ctx.font, &hint, COLUMN);
                for (n, l) in lines.iter().take(2).enumerate() {
                    gui::draw_string(ctx, l, right_x(self.base.width), HINT_Y + 9 * n as i32, hc);
                }
                gui::draw_string(ctx, &line, right_x(self.base.width), TRANSPORT_Y, color);
                let hovered = self.base.buttons.iter().find(|b| b.visible && b.id >= ITEM && b.id < ITEM + 100 && b.clicked(mouse_x, mouse_y)).map(|b| b.id);
                if let Some(hint) = hovered.map(|id| Self::setting_of((id - ITEM) as usize).hint).filter(|h| !h.is_empty()) {
                    draw_tooltip(ctx, hint, mouse_x, mouse_y, self.base.width, self.base.height);
                }
            }
            Tab::Players => {
                gui::draw_centered_string(ctx, &line, self.base.width / 2, 46, color);
                self.draw_players(ctx);
            }
            Tab::Groups => self.draw_groups(ctx),
        }
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        for id in self.base.clicked(ctx, mouse_x, mouse_y, button) {
            match id {
                DONE => {
                    ctx.options.save();
                    return settings_screens::done_action();
                }
                TAB_MIC => self.set_tab(Tab::Microphone),
                TAB_PLAYERS => self.set_tab(Tab::Players),
                TAB_GROUPS => self.set_tab(Tab::Groups),
                G_KIND => {
                    self.kind = other_kind(self.kind);
                    self.layout_groups();
                }
                G_CREATE => self.create_or_join(true),
                G_JOIN => self.create_or_join(false),
                G_LEAVE => net::leave_group(),
                id if (ITEM..ITEM + ITEMS.len() as i32).contains(&id) => self.click_item(ctx, (id - ITEM) as usize),
                id if (VOL..VOL + 100).contains(&id) => self.volume_moved((id - VOL) as usize),
                id if (MUTE..MUTE + 100).contains(&id) => {
                    if let Some(name) = self.shown.get((id - MUTE) as usize).cloned() {
                        players::update(&name, |p| Pref { muted: !p.muted, ..p });
                        self.layout_rows();
                    }
                }
                _ => {}
            }
        }
        if self.form_shown() {
            self.name_field.mouse_clicked(ctx, mouse_x, mouse_y, button);
            self.pw_field.mouse_clicked(ctx, mouse_x, mouse_y, button);
        }
        if button == 0 && self.tab == Tab::Microphone {
            let (x, y, w, h) = self.meter();
            if mouse_x >= x - 2 && mouse_x < x + w + 2 && mouse_y >= y - 4 && mouse_y < y + h + 4 && self.mode_is_activation() {
                self.meter_drag = true;
                self.meter_set(ctx, mouse_x);
            }
        }
        Action::None
    }

    fn mouse_released(&mut self, ctx: &mut Ctx, _mouse_x: i32, _mouse_y: i32, button: i32) {
        self.base.released(button);
        self.meter_drag = false;
        if self.last_edit.take().is_some() {
            // (a slider let go saves, as the other screens do)
            ctx.options.save();
        }
    }

    fn key_pressed(&mut self, ctx: &mut Ctx, chr: char, key: i32) -> Action {
        if key == keys::ESCAPE {
            return Action::Back;
        }
        if self.form_shown() {
            match key {
                keys::TAB => {
                    let name_focused = self.name_field.is_focused();
                    self.name_field.set_focused(!name_focused);
                    self.pw_field.set_focused(name_focused);
                }
                // (Enter joins: the group is usually made once and joined by everybody else)
                keys::RETURN | keys::NUMPADENTER => self.create_or_join(false),
                _ => {
                    self.name_field.key_pressed(ctx, chr, key);
                    self.pw_field.key_pressed(ctx, chr, key);
                }
            }
            self.layout_groups();
            return Action::None;
        }
        match key {
            keys::UP if self.tab == Tab::Players => {
                self.first = scrolled(self.first, -1, self.roster.len(), self.slots);
                self.layout_rows();
                Action::None
            }
            keys::DOWN if self.tab == Tab::Players => {
                self.first = scrolled(self.first, 1, self.roster.len(), self.slots);
                self.layout_rows();
                Action::None
            }
            _ => Action::None,
        }
    }

    fn removed(&mut self) {
        // the microphone test does not outlive the screen it is looked at on
        settings_store::with(|s| {
            if s.effective("voice_mic_test", &|_| None).is_some_and(|w| w == "on") {
                s.set("voice_mic_test", None);
            }
        });
        gfx_options::save_if_dirty();
        settings_store::save_if_dirty();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_item_is_a_voice_registry_row_once_and_the_rows_do_not_overlap() {
        let mut seen = std::collections::HashSet::new();
        for item in &ITEMS {
            let s = setting(item.key).unwrap_or_else(|| panic!("{}", item.key));
            assert!(super::super::KEYS.contains(&item.key), "{}", item.key);
            assert!(seen.insert(item.key), "{} twice", item.key);
            assert!(matches!(s.control, mc_settings::Control::Toggle | mc_settings::Control::Choice(_) | mc_settings::Control::Slider { .. }));
        }
        // every voice key but none is on the screen
        assert_eq!(seen.len(), super::super::KEYS.len(), "a voice key without a button");
        for col in [0u8, 1] {
            let mut ys: Vec<i32> = ITEMS.iter().filter(|i| i.col == col).map(|i| i.y).collect();
            ys.sort();
            assert!(ys.windows(2).all(|w| w[1] - w[0] >= 20), "{ys:?}");
        }
        // the right column holds the meter and the lines between Mic Test and the next button
        let right: Vec<i32> = ITEMS.iter().filter(|i| i.col == 1).map(|i| i.y).collect();
        assert!(right[0] + 20 <= METER_Y - 4 && METER_Y + METER_H + 3 <= HINT_Y && HINT_Y + 18 <= TRANSPORT_Y && TRANSPORT_Y + 9 <= right[1]);
    }

    #[test]
    fn everything_fits_the_least_window_320_by_240() {
        let last = ITEMS.iter().map(|i| i.y + 20).max().unwrap();
        assert!(last <= 240 - 28 - 4, "{last}");
        // two columns of 150 and a gap in 320 px
        assert!(left_x(320) >= 0 && right_x(320) + COLUMN <= 320 && left_x(320) + COLUMN <= right_x(320));
        assert!(slots_for(240) >= 6 && LIST_TOP + slots_for(240) as i32 * ROW_H <= 240 - 28 - 4);
    }

    #[test]
    fn the_meter_scale_runs_from_minus_80_to_0_and_a_drag_inverts_it() {
        assert_eq!(meter_x(-80.0, 100, 150), 100);
        assert_eq!(meter_x(0.0, 100, 150), 250);
        assert_eq!(meter_x(-40.0, 100, 150), 175);
        assert_eq!(meter_x(-120.0, 100, 150), 100);
        assert_eq!(meter_x(6.0, 100, 150), 250);
        assert_eq!(db_at(100, 100, 150), -80);
        assert_eq!(db_at(250, 100, 150), 0);
        assert_eq!(db_at(175, 100, 150), -40);
        assert_eq!(db_at(0, 100, 150), -80);
        assert_eq!(db_at(999, 100, 150), 0);
        // (the registry's slider accepts every notch a drag can make)
        let s = setting("voice_activation_db").unwrap();
        for x in 100..=250 {
            assert!(s.accepts(&db_at(x, 100, 150).to_string()), "x {x}");
        }
        assert_eq!((meter_color(-40.0), meter_color(-10.0), meter_color(-3.0)), (0xFF40C040u32 as i32, 0xFFE0C040u32 as i32, 0xFFE04040u32 as i32));
    }

    #[test]
    fn the_microphone_button_cycles_through_the_devices_there_are() {
        assert_eq!(next_device_word(None, 3), "1");
        assert_eq!(next_device_word(Some("default"), 3), "1");
        assert_eq!(next_device_word(Some("1"), 3), "2");
        assert_eq!(next_device_word(Some("3"), 3), "default");
        // no device, or a stored number beyond the list: back to default
        assert_eq!(next_device_word(Some("default"), 0), "default");
        assert_eq!(next_device_word(Some("7"), 2), "1");
        // the registry lists 16 devices at most
        assert_eq!(next_device_word(Some("16"), 20), "default");
        assert_eq!(next_device_word(Some("15"), 20), "16");
        for n in 0..=10 {
            let mut w = "default".to_string();
            for _ in 0..20 {
                w = next_device_word(Some(&w), n);
                assert!(setting("voice_mic_device").unwrap().accepts(&w), "{w} with {n} devices");
            }
        }
    }

    #[test]
    fn the_volume_slider_moves_in_steps_of_five_percent_to_200() {
        assert_eq!(volume_of(0.0), 0);
        assert_eq!(volume_of(0.5), 100);
        assert_eq!(volume_of(1.0), 200);
        assert_eq!(volume_of(0.4999), 100);
        assert_eq!(volume_of(0.2512), 50);
        assert_eq!(volume_of(7.0), 200);
        for v in (0..=200).step_by(5) {
            assert_eq!(volume_of(volume_pos(v)), v);
        }
    }

    #[test]
    fn the_player_list_scrolls_inside_its_bounds() {
        assert_eq!(scrolled(0, -1, 10, 6), 0);
        assert_eq!(scrolled(0, 1, 10, 6), 1);
        assert_eq!(scrolled(4, 3, 10, 6), 4);
        assert_eq!(scrolled(5, 0, 3, 6), 0, "a list that shrank");
        assert_eq!(scrolled(0, 5, 0, 6), 0);
    }

    #[test]
    fn a_long_name_is_cut_to_the_column() {
        let w = |t: &str| t.chars().count() as i32 * 6;
        assert_eq!(fit_name("Steve", 86, &w), "Steve");
        let cut = fit_name("AVeryLongPlayerName", 60, &w);
        assert!(cut.ends_with("..") && w(&cut) <= 60, "{cut}");
        assert_eq!(fit_name("abcdefghij", 0, &w), "..");
    }

    #[test]
    fn the_microphone_button_text_names_the_device_or_default() {
        assert_eq!(mic_button_text(None), "Mic: Default");
        assert_eq!(mic_button_text(Some("default")), "Mic: Default");
    }

    #[test]
    fn the_groups_tab_fits_the_least_window_and_its_rows_do_not_overlap() {
        let limit = 240 - 28 - 4;
        // the form: label, field, label, field, type, Create / Join, refusal, two hint lines
        let form = [G_NAME_LABEL, G_NAME_Y, G_PW_LABEL, G_PW_Y, G_KIND_Y, G_ROW_Y, G_NOTICE_Y, G_HINT_Y];
        assert!(form.windows(2).all(|w| w[1] > w[0]));
        assert!(G_KIND_Y + 20 <= G_ROW_Y && G_ROW_Y + 20 <= G_NOTICE_Y && G_NOTICE_Y + 9 <= G_HINT_Y && G_HINT_Y + 18 <= limit);
        // the group view: title lines, the members, Leave
        assert!(G_MEMBERS_Y + (G_MEMBER_ROWS as i32 + 1) * G_MEMBER_PITCH <= G_LEAVE_Y && G_LEAVE_Y + 20 <= limit);
        // three tabs of 100 px and a 2 px gap in a 320 px window
        let t0 = 320 / 2 - 100 - 50 - 2;
        assert!(t0 >= 0 && t0 + 3 * 100 + 2 * 2 <= 320);
        // the column is inside the window and the tabs sit above the content
        assert!(320 / 2 - G_W / 2 >= 0 && TAB_Y + 20 <= G_NAME_LABEL.min(G_TITLE_Y));
    }

    #[test]
    fn the_group_type_button_cycles_and_each_type_says_what_it_does() {
        assert_eq!(other_kind(GroupKind::Normal), GroupKind::Isolated);
        assert_eq!(other_kind(other_kind(GroupKind::Isolated)), GroupKind::Isolated);
        assert_ne!(kind_text(GroupKind::Normal), kind_text(GroupKind::Isolated));
        assert!(kind_hint(GroupKind::Normal).contains("near") && kind_hint(GroupKind::Isolated).contains("only each other"));
    }
}
