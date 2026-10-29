//! `MultiplayerScreen` with servers.dat (`ServerList`), `AddServerScreen` (add / edit) and `DirectConnectScreen`.
//! LAN discovery (`LanServerDetector` / `LanServerList`, in `mc_server::lan`) and the pinging of the servers
//! (`server_ping.rs`: MOTD, players, signal bars, "out of date") are ported.
//! Joining opens `ConnectScreen` (`connect.rs`).

use crate::gui::{self, Button};
use crate::server_ping::{self, Shared};
use crate::screen::{render_background, Action, Base, ConfirmScreen, Screen};
use crate::widgets::{ListWidget, TextField};
use crate::Ctx;
use mc_core::nbt::{self, NamedCompound, Nbt, NbtCompound, NbtList};
use mc_jvm::JString;
use mc_server::lan::{LanNet, LanServer, LanServerDetector, LanServerList};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

/// `ServerListEntry`.
#[derive(Clone, Debug, Default)]
pub struct ServerEntry {
    pub name: String,
    pub ip: String,
    pub hide_address: bool,
    /// `acceptTextures` (null when never answered: not written).
    pub accept_textures: Option<bool>,
    /// `status`, `motd`, `ping`, `protocol`, `version`, `loaded`: what the poll thread fills (shared by the clones, as the entry is one object).
    pub ping: Shared,
}

fn servers_path(ctx: &Ctx) -> std::path::PathBuf {
    ctx.game_dir.join("servers.dat")
}

/// `ServerList.load`: uncompressed NBT, `servers` list.
fn load_servers(ctx: &Ctx) -> Vec<ServerEntry> {
    let Ok(bytes) = std::fs::read(servers_path(ctx)) else { return Vec::new() };
    let Ok(root) = nbt::read(&bytes) else { return Vec::new() };
    let mut out = Vec::new();
    if let Some(list) = root.compound.get_list("servers") {
        for e in &list.elements {
            if let Nbt::Compound(c) = e {
                let s = |k: &str| c.get_string(k).map(|v| v.to_string_lossy()).unwrap_or_default();
                let b = |k: &str| matches!(c.get(k), Some(Nbt::Byte(v)) if *v != 0);
                out.push(ServerEntry {
                    name: s("name"),
                    ip: s("ip"),
                    hide_address: b("hideAddress"),
                    accept_textures: if c.contains("acceptTextures") { Some(b("acceptTextures")) } else { None },
                    ping: Shared::default(),
                });
            }
        }
    }
    out
}

/// `ServerList.save` (`NbtIo.writeSafely`: a temporary file, then replace).
fn save_servers(ctx: &Ctx, servers: &[ServerEntry]) {
    let mut list = NbtList::new();
    for s in servers {
        let mut c = NbtCompound::new();
        c.put("name", Nbt::String(JString::from(s.name.as_str())));
        c.put("ip", Nbt::String(JString::from(s.ip.as_str())));
        c.put("hideAddress", Nbt::Byte(s.hide_address as i8));
        if let Some(a) = s.accept_textures {
            c.put("acceptTextures", Nbt::Byte(a as i8));
        }
        list.add(Nbt::Compound(c));
    }
    let mut root = NbtCompound::new();
    root.put("servers", Nbt::List(list));
    let Ok(bytes) = nbt::write(&NamedCompound { name: JString::new(), compound: root }) else { return };
    let path = servers_path(ctx);
    let tmp = path.with_file_name("servers.dat_tmp");
    if std::fs::write(&tmp, bytes).is_ok() {
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::rename(&tmp, &path);
    }
}

#[derive(PartialEq)]
enum Dialog {
    None,
    Delete,
    Direct,
    Add,
    Edit,
}

pub struct MultiplayerScreen {
    base: Base,
    initialized: bool,
    servers: Vec<ServerEntry>,
    selected: i32,
    list: ListWidget,
    ticks: i32,
    dialog: Dialog,
    new_server: Rc<RefCell<ServerEntry>>,
    /// `lanServerList` (the detector's thread fills it), `lanServerDetector` (None once the screen was left: `removed()` interrupts it, and
    /// coming back does not start it again) and `lanServers` (what `tick` last copied).
    lan_list: Arc<Mutex<LanServerList>>,
    detector: Option<LanServerDetector>,
    lan: Vec<LanServer>,
}

impl MultiplayerScreen {
    pub fn new() -> Self {
        Self {
            base: Base::default(),
            initialized: false,
            servers: Vec::new(),
            selected: -1,
            list: ListWidget::new(0, 0, 0, 0, 36),
            ticks: 0,
            dialog: Dialog::None,
            new_server: Default::default(),
            lan_list: Default::default(),
            detector: None,
            lan: Vec::new(),
        }
    }

    /// One entry per server and per LAN game heard, plus the LAN "Scanning" line.
    fn size(&self) -> usize {
        self.servers.len() + self.lan.len() + 1
    }

    /// `removed()`: the detector is interrupted when the screen is left for another one (a dialog, the connect screen, a refresh).
    fn leaving(&mut self, action: &Action) {
        if matches!(action, Action::Open(_) | Action::Connect(_) | Action::Replace(_) | Action::Reinit | Action::Back | Action::Close | Action::Title) {
            self.detector = None;
        }
    }

    /// `selectServer(index)`: a server of the list, or a LAN game (`new ServerListEntry(motd, "address:port")`).
    fn select_server(&self, ctx: &Ctx, index: usize) -> Action {
        if index < self.servers.len() {
            self.connect(ctx, &self.servers[index].ip)
        } else if let Some(l) = self.lan.get(index - self.servers.len()) {
            self.connect(ctx, &l.port)
        } else {
            Action::None
        }
    }

    /// `connectToServer(server)`: `new ConnectScreen(this, minecraft, server)`.
    fn connect(&self, _ctx: &Ctx, address: &str) -> Action {
        Action::Connect(address.to_string())
    }

    fn button_clicked(&mut self, ctx: &mut Ctx, id: i32) -> Action {
        if !self.base.button(id).active {
            return Action::None;
        }
        let t = |k: &str| ctx.lang.translate(k);
        match id {
            2 => {
                let name = self.servers[self.selected as usize].name.clone();
                self.dialog = Dialog::Delete;
                return Action::Open(Box::new(ConfirmScreen::new(
                    t("selectServer.deleteQuestion"),
                    format!("'{name}' {}", t("selectServer.deleteWarning")),
                    t("selectServer.deleteButton"),
                    t("gui.cancel"),
                    self.selected,
                )));
            }
            1 => return self.select_server(ctx, self.selected as usize),
            4 => {
                self.dialog = Dialog::Direct;
                self.new_server = Rc::new(RefCell::new(ServerEntry { name: t("selectServer.defaultName"), ..Default::default() }));
                return Action::Open(Box::new(DirectConnectScreen::new(self.new_server.clone())));
            }
            3 => {
                self.dialog = Dialog::Add;
                self.new_server = Rc::new(RefCell::new(ServerEntry { name: t("selectServer.defaultName"), ..Default::default() }));
                return Action::Open(Box::new(AddServerScreen::new(self.new_server.clone())));
            }
            7 => {
                self.dialog = Dialog::Edit;
                let s = &self.servers[self.selected as usize];
                self.new_server = Rc::new(RefCell::new(ServerEntry {
                    name: s.name.clone(),
                    ip: s.ip.clone(),
                    hide_address: s.hide_address,
                    accept_textures: None,
                    ping: Shared::default(),
                }));
                return Action::Open(Box::new(AddServerScreen::new(self.new_server.clone())));
            }
            0 => return Action::Back,
            8 => {
                // Refresh: a new MultiplayerScreen (re-reads servers.dat)
                *self = Self::new();
                return Action::Reinit;
            }
            _ => {}
        }
        Action::None
    }

    fn key_pressed_inner(&mut self, ctx: &mut Ctx, _chr: char, key: i32) -> Action {
        use crate::keys::*;
        let sel = self.selected;
        if key == 59 {
            // F1: hide the addresses
            ctx.options.hide_server_address = !ctx.options.hide_server_address;
            ctx.options.save();
        } else if ctx.shift && key == 200 {
            if sel > 0 && (sel as usize) < self.servers.len() {
                self.servers.swap(sel as usize, sel as usize - 1);
                save_servers(ctx, &self.servers);
                self.selected -= 1;
                if (sel as usize) < self.servers.len() - 1 {
                    self.list.scroll(-36, self.size() as i32 * 36);
                }
            }
        } else if ctx.shift && key == 208 {
            if sel >= 0 && (sel as usize) < self.servers.len().saturating_sub(1) {
                self.servers.swap(sel as usize, sel as usize + 1);
                save_servers(ctx, &self.servers);
                self.selected += 1;
                if sel > 0 {
                    self.list.scroll(36, self.size() as i32 * 36);
                }
            }
        } else if key != RETURN && key != NUMPADENTER {
            if key == ESCAPE {
                return Action::Close;
            }
        } else {
            // buttons.get(2): Join Server
            return self.button_clicked(ctx, 1);
        }
        Action::None
    }
}

impl Screen for MultiplayerScreen {
    fn repeat_events(&self) -> bool {
        true
    }

    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        if !self.initialized {
            self.initialized = true;
            self.servers = load_servers(ctx);
            self.lan_list = Default::default();
            match LanServerDetector::start(self.lan_list.clone(), &LanNet::from_env()) {
                Ok(d) => self.detector = Some(d),
                Err(e) => eprintln!("Unable to start LAN server detection: {e}"),
            }
            self.list = ListWidget::new(width, height, 32, height - 64, 36);
        } else {
            self.list.set_bounds(width, height, 32, height - 64);
        }
        let t = |k: &str| ctx.lang.translate(k);
        let (w2, h) = (width / 2, height);
        self.base.buttons.push(Button::sized(7, w2 - 154, h - 28, 70, 20, &t("selectServer.edit")));
        self.base.buttons.push(Button::sized(2, w2 - 74, h - 28, 70, 20, &t("selectServer.delete")));
        self.base.buttons.push(Button::sized(1, w2 - 154, h - 52, 100, 20, &t("selectServer.select")));
        self.base.buttons.push(Button::sized(4, w2 - 50, h - 52, 100, 20, &t("selectServer.direct")));
        self.base.buttons.push(Button::sized(3, w2 + 4 + 50, h - 52, 100, 20, &t("selectServer.add")));
        self.base.buttons.push(Button::sized(8, w2 + 4, h - 28, 70, 20, &t("selectServer.refresh")));
        self.base.buttons.push(Button::sized(0, w2 + 4 + 76, h - 28, 75, 20, &t("gui.cancel")));
        let valid = self.selected >= 0 && (self.selected as usize) < self.size();
        for id in [1, 7, 2] {
            self.base.button(id).active = valid;
        }
    }

    fn tick(&mut self, _ctx: &mut Ctx) {
        self.ticks += 1;
        let mut list = self.lan_list.lock().unwrap_or_else(|e| e.into_inner());
        if list.has_servers {
            self.lan = list.servers().to_vec();
            list.refresh();
        }
    }

    fn removed(&mut self) {
        self.detector = None;
    }

    /// `--do screen:lan` / `MC_MENU_DO=screen:lan`: select the first LAN game heard and press "Join Server" (not possible until one was heard).
    fn script_screen(&mut self, ctx: &mut Ctx, what: &str) -> Option<Action> {
        if what == "join2" {
            // a double click that also pressed "Join Server": two connections from one click burst
            if self.servers.is_empty() {
                return None;
            }
            self.selected = 0;
            ctx.pending = Some(self.select_server(ctx, 0));
            return Some(self.select_server(ctx, 0));
        }
        if what == "join" {
            // `--do screen:join`: select the first server of the list and press "Join Server" (the entry is drawn, so its poll runs)
            if self.servers.is_empty() {
                return None;
            }
            eprintln!("[client] joining the listed server {}", self.servers[0].ip);
            crate::sound::click();
            self.selected = 0;
            let a = self.select_server(ctx, 0);
            self.leaving(&a);
            return Some(a);
        }
        if what != "lan" {
            eprintln!("[client] screen:{what}: this screen has no such step");
            return Some(Action::None);
        }
        if self.lan.is_empty() {
            return None;
        }
        eprintln!("[client] joining the LAN game {} ({})", self.lan[0].motd, self.lan[0].port);
        self.selected = self.servers.len() as i32;
        let a = self.select_server(ctx, self.servers.len());
        self.leaving(&a);
        Some(a)
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        render_background(ctx, self.base.width, self.base.height);
        let n = self.size();
        if let Some((i, double)) = self.list.input(ctx, mouse_x, mouse_y, n, n as i32 * 36) {
            if i < self.servers.len() + self.lan.len() {
                let prev = self.selected;
                self.selected = i as i32;
                // (`var4 == null || var4.protocol == 78`: a LAN game has no entry)
                let join = self.servers.get(i).is_none_or(|s| s.ping.get().protocol == 78);
                let own = i < self.servers.len();
                self.base.button(1).active = join;
                self.base.button(7).active = own;
                self.base.button(2).active = own;
                if double && join {
                    let a = self.select_server(ctx, i);
                    self.leaving(&a);
                    ctx.pending = Some(a);
                } else if own && ctx.shift && prev >= 0 && (prev as usize) < self.servers.len() {
                    self.servers.swap(prev as usize, i);
                    save_servers(ctx, &self.servers);
                }
            }
        }
        let (scanning, hidden) = (ctx.lang.translate("lanServer.scanning"), ctx.lang.translate("selectServer.hiddenAddress"));
        let title = ctx.lang.translate("multiplayer.title");
        let servers = self.servers.clone();
        let lan = self.lan.clone();
        let lan_title = ctx.lang.translate("lanServer.title");
        let hide_all = ctx.options.hide_server_address;
        let (w, ticks) = (self.base.width, self.ticks);
        let selected = if self.selected >= 0 { Some(self.selected as usize) } else { None };
        // `tooltip` (reset at the start of `render`)
        let mut tooltip: Option<String> = None;
        self.list.draw(ctx, n, n as i32 * 36, selected, &mut |ctx, i, x, y, _h| {
            if i < servers.len() {
                // `renderServerEntry`: the poll starts here, for an entry on screen
                let s = &servers[i];
                server_ping::start_if_needed(&s.ping, &s.ip);
                let f = s.ping.get();
                gui::draw_string(ctx, &s.name, x + 2, y + 1, 16777215);
                gui::draw_string(ctx, &f.motd, x + 2, y + 12, 8421504);
                let sw = ctx.font.width(&f.status);
                gui::draw_string(ctx, &f.status, x + 215 - sw, y + 12, 8421504);
                if f.protocol != 78 {
                    let v = format!("\u{a7}4{}", f.version);
                    let vw = ctx.font.width(&v);
                    gui::draw_string(ctx, &v, x + 200 - vw, y + 1, 8421504);
                } else if let Some(u) = f.update.as_ref().filter(|u| u.needed_by(mc_update::COMPAT)) {
                    // SRV-UPDATE: the server announced an update this build needs (joining asks before it downloads anything)
                    let v = format!("\u{a7}eUpdate required ({})", u.describe());
                    let vw = ctx.font.width(&v);
                    gui::draw_string(ctx, &v, x + 200 - vw, y + 1, 8421504);
                }
                let addr = if !hide_all && !s.hide_address { s.ip.clone() } else { hidden.clone() };
                gui::draw_string(ctx, &addr, x + 2, y + 12 + 11, 3158064);
                unsafe { render_gl::gl::Color4f(1.0, 1.0, 1.0, 1.0) };
                ctx.bind("textures/gui/icons.png");
                let (col, row, tip) = server_ping::icon(&f, i, ctx.time_ms());
                gui::draw_texture(&mut ctx.tess, 0.0, x + 205, y, col * 10, 176 + row * 8, 10, 8);
                let m = 4;
                if mouse_x >= x + 205 - m && mouse_y >= y - m && mouse_x <= x + 205 + 10 + m && mouse_y <= y + 8 + m {
                    tooltip = Some(tip);
                }
            } else if i < servers.len() + lan.len() {
                // `renderLanServerEntry`
                let l = &lan[i - servers.len()];
                gui::draw_string(ctx, &lan_title, x + 2, y + 1, 16777215);
                gui::draw_string(ctx, &l.motd, x + 2, y + 12, 8421504);
                let addr = if !hide_all { l.port.clone() } else { hidden.clone() };
                gui::draw_string(ctx, &addr, x + 2, y + 12 + 11, 3158064);
            } else {
                gui::draw_centered_string(ctx, &scanning, w / 2, y + 1, 16777215);
                let dots = match ticks / 3 % 4 {
                    1 | 3 => "o O o",
                    2 => "o o O",
                    _ => "O o o",
                };
                gui::draw_centered_string(ctx, dots, w / 2, y + 12, 8421504);
            }
        });
        gui::draw_centered_string(ctx, &title, w / 2, 20, 16777215);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
        if let Some(t) = tooltip {
            // `drawTooltip`
            let (x, y) = (mouse_x + 12, mouse_y - 12);
            let tw = ctx.font.width(&t);
            gui::fill_gradient(&mut ctx.tess, 0.0, x - 3, y - 3, x + tw + 3, y + 8 + 3, -1073741824, -1073741824);
            ctx.font.draw_with_shadow(&mut ctx.res, &mut ctx.tess, &t, x, y, -1);
        }
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        for id in self.base.clicked(ctx, mouse_x, mouse_y, button) {
            let a = self.button_clicked(ctx, id);
            if !matches!(a, Action::None) {
                self.leaving(&a);
                return a;
            }
        }
        Action::None
    }

    fn key_pressed(&mut self, ctx: &mut Ctx, chr: char, key: i32) -> Action {
        let a = self.key_pressed_inner(ctx, chr, key);
        self.leaving(&a);
        a
    }

    fn confirm_result(&mut self, ctx: &mut Ctx, result: bool, id: i32) -> Action {
        let dialog = std::mem::replace(&mut self.dialog, Dialog::None);
        let entry = self.new_server.borrow().clone();
        match dialog {
            Dialog::Delete => {
                if result {
                    self.servers.remove(id as usize);
                    save_servers(ctx, &self.servers);
                    self.selected = -1;
                }
            }
            Dialog::Direct => {
                if result {
                    return self.connect(ctx, &entry.ip);
                }
            }
            Dialog::Add => {
                if result {
                    self.servers.push(entry);
                    save_servers(ctx, &self.servers);
                    self.selected = -1;
                }
            }
            Dialog::Edit => {
                if result {
                    let s = &mut self.servers[self.selected as usize];
                    s.name = entry.name;
                    s.ip = entry.ip;
                    s.hide_address = entry.hide_address;
                    save_servers(ctx, &self.servers);
                }
            }
            Dialog::None => {}
        }
        Action::None
    }
}

/// `split(":").length > 0`: false only for strings made of colons.
fn has_address(s: &str) -> bool {
    !s.is_empty() && !s.chars().all(|c| c == ':')
}

pub struct AddServerScreen {
    base: Base,
    server: Rc<RefCell<ServerEntry>>,
    name_field: TextField,
    address_field: TextField,
}

impl AddServerScreen {
    pub(crate) fn new(server: Rc<RefCell<ServerEntry>>) -> Self {
        Self { base: Base::default(), server, name_field: TextField::new(0, 0, 0, 0), address_field: TextField::new(0, 0, 0, 0) }
    }

    fn hide_label(&self, ctx: &Ctx) -> String {
        let yes_no = if self.server.borrow().hide_address { "gui.yes" } else { "gui.no" };
        format!("{}: {}", ctx.lang.translate("addServer.hideAddress"), ctx.lang.translate(yes_no))
    }

    fn update_add(&mut self) {
        self.base.button(0).active = has_address(&self.address_field.text()) && !self.name_field.text().is_empty();
    }

    fn button_clicked(&mut self, ctx: &mut Ctx, id: i32) -> Action {
        if !self.base.button(id).active {
            return Action::None;
        }
        match id {
            1 => Action::Confirm(false, 0),
            0 => {
                let mut s = self.server.borrow_mut();
                s.name = self.name_field.text();
                s.ip = self.address_field.text();
                Action::Confirm(true, 0)
            }
            2 => {
                let h = !self.server.borrow().hide_address;
                self.server.borrow_mut().hide_address = h;
                let label = self.hide_label(ctx);
                self.base.button(2).message = label;
                Action::None
            }
            _ => Action::None,
        }
    }
}

impl Screen for AddServerScreen {
    fn repeat_events(&self) -> bool {
        true
    }

    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        let t = |k: &str| ctx.lang.translate(k);
        self.base.buttons.push(Button::new(0, width / 2 - 100, height / 4 + 96 + 12, &t("addServer.add")));
        self.base.buttons.push(Button::new(1, width / 2 - 100, height / 4 + 120 + 12, &t("gui.cancel")));
        let label = self.hide_label(ctx);
        self.base.buttons.push(Button::new(2, width / 2 - 100, 142, &label));
        let s = self.server.borrow().clone();
        self.name_field = TextField::new(width / 2 - 100, 66, 200, 20);
        self.name_field.set_focused(true);
        self.name_field.set_text(&ctx.font, &s.name);
        self.address_field = TextField::new(width / 2 - 100, 106, 200, 20);
        self.address_field.set_max_length(128);
        self.address_field.set_text(&ctx.font, &s.ip);
        self.update_add();
    }

    fn tick(&mut self, _ctx: &mut Ctx) {
        self.name_field.tick();
        self.address_field.tick();
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        let w = self.base.width;
        render_background(ctx, w, self.base.height);
        let t = |k: &str| ctx.lang.translate(k);
        let (title, name, ip) = (t("addServer.title"), t("addServer.enterName"), t("addServer.enterIp"));
        gui::draw_centered_string(ctx, &title, w / 2, 17, 16777215);
        gui::draw_string(ctx, &name, w / 2 - 100, 53, 10526880);
        gui::draw_string(ctx, &ip, w / 2 - 100, 94, 10526880);
        self.name_field.render(ctx);
        self.address_field.render(ctx);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        for id in self.base.clicked(ctx, mouse_x, mouse_y, button) {
            let a = self.button_clicked(ctx, id);
            if !matches!(a, Action::None) {
                return a;
            }
        }
        self.address_field.mouse_clicked(ctx, mouse_x, mouse_y, button);
        self.name_field.mouse_clicked(ctx, mouse_x, mouse_y, button);
        Action::None
    }

    fn key_pressed(&mut self, ctx: &mut Ctx, chr: char, key: i32) -> Action {
        self.name_field.key_pressed(ctx, chr, key);
        self.address_field.key_pressed(ctx, chr, key);
        if key == crate::keys::TAB {
            let (a, b) = (self.name_field.is_focused(), self.address_field.is_focused());
            self.name_field.set_focused(!a);
            self.address_field.set_focused(!b);
        }
        let mut action = Action::None;
        if key == crate::keys::RETURN || key == crate::keys::NUMPADENTER {
            action = self.button_clicked(ctx, 0);
        }
        self.update_add();
        action
    }
}

pub struct DirectConnectScreen {
    base: Base,
    server: Rc<RefCell<ServerEntry>>,
    field: TextField,
}

impl DirectConnectScreen {
    pub(crate) fn new(server: Rc<RefCell<ServerEntry>>) -> Self {
        Self { base: Base::default(), server, field: TextField::new(0, 0, 0, 0) }
    }

    /// `removed()`: the address is remembered as `lastServer`.
    fn remember(&self, ctx: &mut Ctx) {
        ctx.options.last_server = self.field.text();
        ctx.options.save();
    }

    fn button_clicked(&mut self, ctx: &mut Ctx, id: i32) -> Action {
        if !self.base.button(id).active {
            return Action::None;
        }
        match id {
            1 => {
                self.remember(ctx);
                Action::Confirm(false, 0)
            }
            0 => {
                self.server.borrow_mut().ip = self.field.text();
                self.remember(ctx);
                Action::Confirm(true, 0)
            }
            _ => Action::None,
        }
    }
}

impl Screen for DirectConnectScreen {
    fn repeat_events(&self) -> bool {
        true
    }

    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        let t = |k: &str| ctx.lang.translate(k);
        self.base.buttons.push(Button::new(0, width / 2 - 100, height / 4 + 96 + 12, &t("selectServer.select")));
        self.base.buttons.push(Button::new(1, width / 2 - 100, height / 4 + 120 + 12, &t("gui.cancel")));
        self.field = TextField::new(width / 2 - 100, 116, 200, 20);
        self.field.set_max_length(128);
        self.field.set_focused(true);
        let last = ctx.options.last_server.clone();
        self.field.set_text(&ctx.font, &last);
        self.base.button(0).active = has_address(&self.field.text());
    }

    fn tick(&mut self, _ctx: &mut Ctx) {
        self.field.tick();
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        let w = self.base.width;
        render_background(ctx, w, self.base.height);
        gui::draw_centered_string(ctx, &ctx.lang.translate("selectServer.direct"), w / 2, 20, 16777215);
        gui::draw_string(ctx, &ctx.lang.translate("addServer.enterIp"), w / 2 - 100, 100, 10526880);
        self.field.render(ctx);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        for id in self.base.clicked(ctx, mouse_x, mouse_y, button) {
            let a = self.button_clicked(ctx, id);
            if !matches!(a, Action::None) {
                return a;
            }
        }
        self.field.mouse_clicked(ctx, mouse_x, mouse_y, button);
        Action::None
    }

    fn key_pressed(&mut self, ctx: &mut Ctx, chr: char, key: i32) -> Action {
        if self.field.key_pressed(ctx, chr, key) {
            self.base.button(0).active = has_address(&self.field.text());
        } else if key == crate::keys::RETURN || key == crate::keys::NUMPADENTER {
            return self.button_clicked(ctx, 0);
        }
        Action::None
    }
}
