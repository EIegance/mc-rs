//! The multiplayer screens of the connection: `ConnectScreen` ("Connecting to the server...", then "Logging in..."),
//! `DownloadingTerrainScreen` and `DisconnectedScreen`, and `ServerAddress.parse`. Offline accounts only: the key exchange
//! is answered without the session server (`net_client`).

use crate::gui::{self, Button};
use crate::net_client::conn::{Connection, OpenError};
use crate::net_client::{open_failure, Failure, Remote, Settings};
use crate::screen::{draw_background_texture, render_background, Action, Base, Screen};
use crate::Ctx;
use std::sync::mpsc;

/// `ServerAddress.parse(address)`: host and port (25565 by default). A bracketed IPv6 address keeps its colons. (The DNS SRV lookup
/// of `_minecraft._tcp.<host>` for the default port is not done: without a record vanilla's result is the same.)
pub fn parse_address(address: &str) -> (String, i32) {
    let mut parts: Vec<String> = address.split(':').map(String::from).collect();
    while parts.len() > 1 && parts.last().is_some_and(|p| p.is_empty()) {
        parts.pop();
    }
    if address.starts_with('[') {
        if let Some(end) = address.find(']').filter(|&e| e > 0) {
            let host = address[1..end].to_string();
            let rest = address[end + 1..].trim();
            parts = match rest.strip_prefix(':') {
                Some(port) if !rest.is_empty() => vec![host, port.to_string()],
                _ => vec![host],
            };
        }
    }
    if parts.len() > 2 {
        parts = vec![address.to_string()];
    }
    let host = parts[0].clone();
    // (`getPortOrDefault`: any int parses; the socket then refuses a port out of range)
    let port = parts.get(1).and_then(|p| p.trim().parse::<i32>().ok()).unwrap_or(25565);
    (host, port)
}

/// The settings `GameOptions.syncClientSettings` sends after the login.
pub fn client_settings(ctx: &Ctx) -> Settings {
    let o = &ctx.options;
    Settings {
        language: o.language.clone(),
        view_distance: o.view_distance,
        chat_visibility: o.chat_visibility,
        chat_colors: o.chat_colors,
        difficulty: o.difficulty,
        show_cape: o.show_cape,
        skin: ctx.local.upload(crate::ext_options::current().share_skin),
    }
}

/// What the connect thread found: the socket, and (SRV-UPDATE) the update a newer server announced. The announcement never stops the join: the
/// game says "update from the launcher" in the chat once the player is in (user 2026-11-16).
struct Opened {
    conn: Box<Result<Connection, OpenError>>,
    update: Option<mc_update::announce::Announce>,
}

/// The connect thread's work: the update probe (when `probe_address` is given), then the socket, always.
fn open_for_join(host: &str, port: i32, probe_address: Option<&str>) -> Opened {
    let update = probe_address.and_then(crate::server_update::probe);
    let conn = Box::new(match u16::try_from(port) {
        Ok(port) => Remote::open(host, port),
        Err(_) => Err(OpenError::Other(format!("java.lang.IllegalArgumentException: port out of range:{port}"))),
    });
    Opened { conn, update }
}

enum State {
    /// The socket is being opened on a thread (`networkHandler == null`).
    Connecting(mpsc::Receiver<Opened>),
    /// The handshake went out; the key exchange and the login are under way (`networkHandler != null`).
    LoggingIn(Box<Remote>),
    /// The remote went on to the game, or the screen was replaced.
    Finished,
}

/// `ConnectScreen`.
pub struct ConnectScreen {
    base: Base,
    host: String,
    port: i32,
    username: String,
    settings: Settings,
    state: State,
    /// The update the server announced: said in the chat after the login.
    update: Option<mc_update::announce::Announce>,
}

impl ConnectScreen {
    /// `new ConnectScreen(parent, minecraft, server)`: the connection starts at once.
    pub fn new(ctx: &Ctx, address: &str) -> Self {
        let (host, port) = parse_address(address);
        eprintln!("Connecting to {host}, {port}");
        // (RENDER-FIX-BD: a lost graphics device relaunches into this server)
        crate::exit_save::register_server(address);
        let (tx, rx) = mpsc::channel();
        let (h, p) = (host.clone(), port);
        // SRV-UPDATE: with the setting on (and an update key in this build) the server is asked first whether it offers an update this build needs
        let probe = crate::server_update::enabled().then(|| address.to_string());
        // (the launcher's check before the game starts asks the server joined last)
        if probe.is_some() {
            mc_update::job::remember_server(&ctx.game_dir, address);
        }
        std::thread::Builder::new()
            .name("connect".into())
            .spawn(move || {
                let _ = tx.send(open_for_join(&h, p, probe.as_deref()));
            })
            .expect("thread");
        Self { base: Base::default(), host, port, username: ctx.local.name.clone(), settings: client_settings(ctx), state: State::Connecting(rx), update: None }
    }

    fn failed(&self, ctx: &mut Ctx, reason: String) {
        let screen = DisconnectedScreen::new("connect.failed", "disconnect.genericReason".into(), Some(vec![reason]));
        ctx.pending = Some(Action::Replace(Box::new(screen)));
    }
}

impl Screen for ConnectScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.base.buttons.push(Button::new(0, width / 2 - 100, height / 4 + 120 + 12, &ctx.lang.translate("gui.cancel")));
    }

    fn tick(&mut self, ctx: &mut Ctx) {
        match std::mem::replace(&mut self.state, State::Finished) {
            State::Connecting(rx) => match rx.try_recv() {
                Ok(Opened { conn: opened, update }) => match *opened {
                    Ok(conn) => {
                        self.update = update;
                        let remote = Remote::new(conn, &self.host, self.port, &self.username, self.settings.clone());
                        self.state = State::LoggingIn(Box::new(remote));
                    }
                    Err(e) => {
                        let reason = open_failure(&e, &self.host);
                        eprintln!("[net] connect failed: {reason}");
                        self.failed(ctx, reason);
                    }
                },
                Err(mpsc::TryRecvError::Empty) => self.state = State::Connecting(rx),
                Err(mpsc::TryRecvError::Disconnected) => self.failed(ctx, "java.lang.Exception: the connection thread failed".into()),
            },
            State::LoggingIn(mut remote) => match remote.pump_login() {
                Ok(Some(info)) => {
                    if let Some(a) = self.update.take() {
                        // (the chat line, and with "Always update automatically" the background download; the world's chat shows it)
                        crate::server_update::on_joined(&ctx.game_dir, &crate::server_update::join_address(&self.host, self.port), &a);
                    }
                    ctx.pending = Some(Action::JoinRemote(remote, info));
                }
                Ok(None) => self.state = State::LoggingIn(remote),
                Err(f) => {
                    let (title, reason, args) = f.screen();
                    ctx.pending = Some(Action::Replace(Box::new(DisconnectedScreen::new(title, reason, args))));
                }
            },
            State::Finished => {}
        }
    }

    /// Escape does nothing here (`keyPressed` is empty).
    fn key_pressed(&mut self, _ctx: &mut Ctx, _chr: char, _key: i32) -> Action {
        Action::None
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        render_background(ctx, self.base.width, self.base.height);
        let (w, h) = (self.base.width, self.base.height);
        match &self.state {
            State::Connecting(_) => {
                let t = ctx.lang.translate("connect.connecting");
                gui::draw_centered_string(ctx, &t, w / 2, h / 2 - 50, 16777215);
                gui::draw_centered_string(ctx, "", w / 2, h / 2 - 10, 16777215);
            }
            _ => {
                let t = ctx.lang.translate("connect.authorizing");
                gui::draw_centered_string(ctx, &t, w / 2, h / 2 - 50, 16777215);
                // (`networkHandler.message` is never set)
                gui::draw_centered_string(ctx, "", w / 2, h / 2 - 10, 16777215);
            }
        }
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        if self.base.clicked(ctx, mouse_x, mouse_y, button).contains(&0) {
            // aborted: the handler (if any) disconnects when it is dropped
            self.state = State::Finished;
            return Action::Back;
        }
        Action::None
    }
}

/// `DisconnectedScreen(parent, title, reason, args)`.
pub struct DisconnectedScreen {
    base: Base,
    title: String,
    reason: String,
    args: Option<Vec<String>>,
    lines: Vec<String>,
}

impl DisconnectedScreen {
    pub fn new(title: &str, reason: String, args: Option<Vec<String>>) -> Self {
        Self { base: Base::default(), title: title.to_string(), reason, args, lines: Vec::new() }
    }
}

impl Screen for DisconnectedScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.base.buttons.push(Button::new(0, width / 2 - 100, height / 4 + 120 + 12, &ctx.lang.translate("gui.toMenu")));
        let text = match &self.args {
            Some(a) => {
                let refs: Vec<&str> = a.iter().map(|s| s.as_str()).collect();
                ctx.lang.translate_format(&self.reason, &refs)
            }
            None => ctx.lang.translate(&self.reason),
        };
        self.lines = ctx.font.split(&text, width - 50);
    }

    fn key_pressed(&mut self, _ctx: &mut Ctx, _chr: char, _key: i32) -> Action {
        Action::None
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        render_background(ctx, self.base.width, self.base.height);
        let (w, h) = (self.base.width, self.base.height);
        let title = ctx.lang.translate(&self.title);
        gui::draw_centered_string(ctx, &title, w / 2, h / 2 - 50, 11184810);
        let mut y = h / 2 - 30;
        for l in self.lines.clone() {
            gui::draw_centered_string(ctx, &l, w / 2, y, 16777215);
            y += ctx.font.font_height;
        }
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        if self.base.clicked(ctx, mouse_x, mouse_y, button).contains(&0) {
            return Action::Back;
        }
        Action::None
    }
}

/// `DownloadingTerrainScreen`: the dirt background and one line until the first position packet. (The keep-alive every 20 ticks
/// and the network tick are the game's: it owns the connection.)
pub struct DownloadingTerrainScreen {
    base: Base,
}

impl DownloadingTerrainScreen {
    pub fn new() -> Self {
        Self { base: Base::default() }
    }
}

impl Screen for DownloadingTerrainScreen {
    fn init(&mut self, _ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
    }

    fn key_pressed(&mut self, _ctx: &mut Ctx, _chr: char, _key: i32) -> Action {
        Action::None
    }

    fn render(&mut self, ctx: &mut Ctx, _mouse_x: i32, _mouse_y: i32, _delta: f32) {
        draw_background_texture(ctx, self.base.width, self.base.height, 0);
        let t = ctx.lang.translate("multiplayer.downloadingTerrain");
        gui::draw_centered_string(ctx, &t, self.base.width / 2, self.base.height / 2 - 50, 16777215);
    }

    fn mouse_clicked(&mut self, _ctx: &mut Ctx, _x: i32, _y: i32, _b: i32) -> Action {
        Action::None
    }

    fn is_downloading_terrain(&self) -> bool {
        true
    }
}

/// `Failure` to the screens that follow a connection lost in the game: the title, the multiplayer list, the message.
pub fn disconnected_screen(f: &Failure) -> DisconnectedScreen {
    let (title, reason, args) = f.screen();
    DisconnectedScreen::new(title, reason, args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// A server of a newer build: its list ping announces an update, and the game connection afterwards is accepted like any.
    fn newer_server() -> (String, std::thread::JoinHandle<usize>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        let a = mc_update::announce::Announce { compat: mc_update::COMPAT + 1, version: "0.9.0".into(), size: 5 << 20, sha256: [3; 32] };
        let text = format!("\u{a7}1\u{0}78\u{0}1.6.4\u{0}motd\u{0}2\u{0}20{}", a.ping_suffix());
        let h = std::thread::spawn(move || {
            let mut accepted = 0;
            // the ping, then the connection of the join
            for i in 0..2 {
                let (mut st, _) = l.accept().unwrap();
                accepted += 1;
                if i == 0 {
                    let mut b = [0u8; 64];
                    let _ = st.read(&mut b);
                    let units: Vec<u16> = text.encode_utf16().collect();
                    let mut out = vec![255u8];
                    out.extend((units.len() as i16).to_be_bytes());
                    for u in units {
                        out.extend(u.to_be_bytes());
                    }
                    let _ = st.write_all(&out);
                    // (the rest of the ping request is read before the socket closes: no reset cuts the answer short)
                    let _ = st.set_read_timeout(Some(std::time::Duration::from_millis(300)));
                    while st.read(&mut b).is_ok_and(|n| n > 0) {}
                }
            }
            accepted
        });
        (addr, h)
    }

    #[test]
    fn joining_a_newer_server_opens_the_connection_and_carries_the_announcement() {
        let (addr, server) = newer_server();
        let (host, port) = parse_address(&addr);
        let o = open_for_join(&host, port, Some(&addr));
        assert!(o.conn.is_ok(), "no Update / Cancel gate: the socket is opened");
        let u = o.update.expect("the announcement came with it");
        assert_eq!((u.version.as_str(), u.compat), ("0.9.0", mc_update::COMPAT + 1));
        assert_eq!(server.join().unwrap(), 2, "one ping, one join");
    }

    #[test]
    fn without_the_probe_the_join_is_vanillas() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = i32::from(l.local_addr().unwrap().port());
        let o = open_for_join("127.0.0.1", port, None);
        assert!(o.conn.is_ok() && o.update.is_none());
        assert!(open_for_join("127.0.0.1", 70000, None).conn.is_err(), "a port out of range fails as before");
    }
}
