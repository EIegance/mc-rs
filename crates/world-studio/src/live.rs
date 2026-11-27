//! Live mode (WG-B5): the studio connected to a running server's world gen admin socket (`<server>/worldgen/admin.json`, protocol in
//! `mc_worldgen_config::admin`). A worker thread owns the blocking client; the UI sends [`Cmd`]s and reads [`Msg`]s every frame, so a slow
//! server never freezes the window.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use egui::{self, RichText};
use mc_worldgen_config::admin::{AdminClient, AdminError, AdminInfo, WorldInfo};
use mc_worldgen_config::WorldgenConfig;
use serde_json::{json, Value};

/// How often an idle connection asks the server for news.
const POLL: Duration = Duration::from_secs(2);
const LOG_LINES: usize = 40;

/// What the UI asks the worker for.
pub enum Cmd {
    /// Store the config as a version; with `activate`, make it the active one as well.
    Publish { cfg: Box<WorldgenConfig>, activate: bool },
    Activate(u32),
    /// Read a stored version (to open it in the editor).
    Fetch(u32),
    /// ST-3: store a content pack (`.mcsp` bytes) in the server's world. With `Some(sections)` the server lays it over its pack with the same id
    /// instead of replacing it (the sections are the pack's alone; see `mc_content::pack::merge_over`).
    PublishContent(Vec<u8>, Option<Vec<String>>),
    /// ST-3: remove a pack file from the server's world.
    RemoveContent(String),
    Stop,
}

/// What the worker reports.
pub enum Msg {
    Connected { info: Box<WorldInfo>, active: Box<WorldgenConfig> },
    Info(Box<WorldInfo>),
    Events(Vec<Value>),
    /// A command succeeded (text for the status line).
    Done(String),
    /// A command was refused (the connection is fine).
    Failed(String),
    Fetched(u32, Box<WorldgenConfig>),
    /// ST-3: the server's `content_info` answer.
    Content(Value),
    /// The connection is gone.
    Lost(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Connecting,
    Connected,
    Lost(String),
}

/// What the app must do after a frame's messages.
pub enum Out {
    /// The connection came up: the active version's config opens in the editor.
    Connected(Box<WorldInfo>, Box<WorldgenConfig>),
    /// The user asked for a stored version to be opened.
    Fetched(u32, Box<WorldgenConfig>),
    /// A command (publish, activate, content) went through: the server's biome registry may have changed.
    Done,
    /// A command sent with [`Live::send_marking`] went through: what it carried is now on the server (the pages may be marked saved).
    /// Carries the fingerprints of the pages as they were when the command was sent: only those count as saved (edits made while it ran stay modified).
    Published(Gens),
    /// A command sent with [`Live::send_marking`] failed (refused, too big, connection lost): nothing was stored, the pages stay modified.
    PublishFailed(String),
}

/// The fingerprints of the five content pages (pack details, entities, loot, atmosphere, structures) at one moment.
pub type Gens = [u64; 5];

pub struct Live {
    tx: Sender<Cmd>,
    rx: Receiver<Msg>,
    pub folder: PathBuf,
    pub status: Status,
    pub info: Option<WorldInfo>,
    pub log: VecDeque<String>,
    /// (ok, text) of the last command's result.
    pub note: Option<(bool, String)>,
    /// ST-3: the server's content packs (its `content_info` answer); `None` from a server that does not know the command.
    pub content: Option<Value>,
    /// Commands sent and not answered yet.
    pub pending: u32,
    /// One entry per command in flight, in order: the pages' fingerprints when its success saves the pages (see [`Live::send_marking`]).
    marks: VecDeque<Option<Gens>>,
}

fn fail(e: AdminError) -> String {
    match e.code.as_str() {
        "io" => format!("lost the connection: {}", e.message),
        "no_worldgen" => "this server's world has no worldgen folder (the extension is off, or the world predates it)".into(),
        _ => e.message,
    }
}

/// The text of one server event for the log.
fn event_text(e: &Value) -> String {
    let n = |k: &str| e.get(k).and_then(Value::as_u64).map_or(String::new(), |v| v.to_string());
    let s = |k: &str| e.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    match e.get("kind").and_then(Value::as_str).unwrap_or("?") {
        "connect" => format!("{} connected", s("app")),
        "publish" => format!("version {} {} ({})", n("version"), if e.get("created").and_then(Value::as_bool) == Some(false) { "was already stored" } else { "published" }, s("name")),
        "activate" => format!("version {} is active (was {})", n("version"), n("was")),
        "chunks" => format!("{} chunks loaded", n("loaded")),
        "error" => format!("server error: {}", s("message")),
        other => other.to_string(),
    }
}

impl Live {
    /// Starts connecting to the server whose `admin.json` is at / inside `picked`. `Err`: no such file (nothing started).
    pub fn connect(picked: &Path, ctx: egui::Context) -> Result<Live, String> {
        let file = AdminInfo::locate(picked)
            .ok_or_else(|| format!("{}: no worldgen/admin.json here. Pick the server folder (the one with server.properties) of a running server with the worldgen extension on.", picked.display()))?;
        let (tx, worker_rx) = channel::<Cmd>();
        let (worker_tx, rx) = channel::<Msg>();
        let thread_file = file.clone();
        std::thread::Builder::new()
            .name("studio-live".into())
            .spawn(move || run(&thread_file, &worker_rx, &worker_tx, &ctx))
            .map_err(|e| e.to_string())?;
        Ok(Live { tx, rx, folder: picked.to_path_buf(), status: Status::Connecting, info: None, log: VecDeque::new(), note: None, content: None, pending: 0, marks: VecDeque::new() })
    }

    /// False when the command went nowhere (the connection is lost or its worker is gone): nothing is pending then.
    pub fn send(&mut self, cmd: Cmd) -> bool {
        self.send_flagged(cmd, None)
    }

    /// Like [`Self::send`], for a command that carries the pages' content: `poll` reports [`Out::Published`] when the server accepted it and
    /// [`Out::PublishFailed`] when it did not, so the pages are marked saved only on success.
    /// `gens`: the pages' fingerprints at this moment, handed back by [`Out::Published`].
    pub fn send_marking(&mut self, cmd: Cmd, gens: Gens) -> bool {
        self.send_flagged(cmd, Some(gens))
    }

    fn send_flagged(&mut self, cmd: Cmd, marking: Option<Gens>) -> bool {
        if matches!(self.status, Status::Lost(_)) || self.tx.send(cmd).is_err() {
            return false;
        }
        self.pending += 1;
        self.marks.push_back(marking);
        true
    }

    /// True once the connection is up or has failed (the screenshot waits for it).
    pub fn settled(&self) -> bool {
        self.status != Status::Connecting && self.pending == 0
    }

    fn log_line(&mut self, text: String) {
        self.log.push_back(text);
        while self.log.len() > LOG_LINES {
            self.log.pop_front();
        }
    }

    /// Reads what the worker sent since the last frame.
    pub fn poll(&mut self) -> Vec<Out> {
        let mut out = Vec::new();
        loop {
            match self.rx.try_recv() {
                Ok(Msg::Connected { info, active }) => {
                    self.status = Status::Connected;
                    self.log_line(format!("connected to '{}' (seed {})", info.level_name, info.seed));
                    self.info = Some((*info).clone());
                    out.push(Out::Connected(info, active));
                }
                Ok(Msg::Info(info)) => self.info = Some(*info),
                Ok(Msg::Content(v)) => self.content = Some(v),
                Ok(Msg::Events(events)) => {
                    for e in &events {
                        self.log_line(event_text(e));
                    }
                }
                Ok(Msg::Done(text)) => {
                    self.pending = self.pending.saturating_sub(1);
                    self.log_line(text.clone());
                    self.note = Some((true, text));
                    out.push(Out::Done);
                    if let Some(Some(g)) = self.marks.pop_front() {
                        out.push(Out::Published(g));
                    }
                }
                Ok(Msg::Failed(text)) => {
                    self.pending = self.pending.saturating_sub(1);
                    self.log_line(format!("refused: {text}"));
                    if let Some(Some(_)) = self.marks.pop_front() {
                        out.push(Out::PublishFailed(text.clone()));
                    }
                    self.note = Some((false, text));
                }
                Ok(Msg::Fetched(n, cfg)) => {
                    self.pending = self.pending.saturating_sub(1);
                    self.marks.pop_front();
                    out.push(Out::Fetched(n, cfg));
                }
                Ok(Msg::Lost(why)) => {
                    self.pending = 0;
                    // a publish in flight when the connection ended did not (provably) arrive: its pages stay modified
                    if self.marks.iter().any(Option::is_some) {
                        out.push(Out::PublishFailed(format!("the connection ended: {why}")));
                    }
                    self.marks.clear();
                    self.log_line(format!("connection ended: {why}"));
                    self.status = Status::Lost(why);
                }
                Err(_) => break,
            }
        }
        out
    }

    /// The server's version that `hash` is, if any.
    pub fn version_of(&self, hash: &str) -> Option<u32> {
        self.info.as_ref()?.versions.iter().find(|v| v.hash == hash).map(|v| v.number)
    }

    /// The panel above the pages: the server, the version list with Activate / Open / Undo, Publish. `cfg` is the editor's document.
    pub fn panel(&mut self, ui: &mut egui::Ui, cfg: &WorldgenConfig, hash: &str, valid: bool) {
        let dark = ui.visuals().dark_mode;
        crate::theme::section(ui, crate::theme::palette(dark), "Live server");
        match self.status.clone() {
            Status::Connecting => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(format!("Connecting to {} ...", self.folder.display()));
                });
                return;
            }
            Status::Lost(why) => {
                ui.colored_label(ui.visuals().error_fg_color, format!("Not connected: {why}"));
                ui.weak("The document stays open as a normal copy. Use Connect to server again when the server runs.");
                return;
            }
            Status::Connected => {}
        }
        let Some(info) = self.info.clone() else { return };
        ui.label(RichText::new(format!("'{}'   seed {}   engine {}", info.level_name, info.seed, info.engine)).strong());
        let players = if info.players.is_empty() { "nobody online".to_string() } else { info.players.join(", ") };
        ui.weak(format!("{players}   {} chunks loaded   y {}..{}", info.loaded_chunks, info.bounds.min_y, info.bounds.max_y));
        let matching = self.version_of(hash);
        ui.horizontal_wrapped(|ui| {
            let publish_hint = if !valid {
                "Fix the problems first: the server refuses a config that does not validate"
            } else if matching.is_some() {
                "This exact config is stored already"
            } else {
                "Store this document as a new, immutable version on the server. New chunks keep using the active version until you activate it"
            };
            if ui.add_enabled(valid && matching.is_none(), egui::Button::new("Publish")).on_hover_text(publish_hint).on_disabled_hover_text(publish_hint).clicked() {
                self.send(Cmd::Publish { cfg: Box::new(cfg.clone()), activate: false });
            }
            let both_hint = "Store this document as a version and make it the active one: chunks the server generates from now on use it (chunks already made keep theirs)";
            let already_active = matching == Some(info.active);
            if ui.add_enabled(valid && !already_active, egui::Button::new("Publish and activate")).on_hover_text(both_hint).on_disabled_hover_text(if valid { "Already the active version" } else { "Fix the problems first" }).clicked() {
                self.send(Cmd::Publish { cfg: Box::new(cfg.clone()), activate: true });
            }
            if let Some(prev) = info.previous {
                let tip = format!("Make version {prev} the active one again; chunks made meanwhile keep their version");
                if ui.button(format!("Undo (activate #{prev})")).on_hover_text(tip).clicked() {
                    self.send(Cmd::Activate(prev));
                }
            }
            if self.pending > 0 {
                ui.spinner();
            }
        });
        match matching {
            Some(n) => ui.weak(format!("This document is version {n}{}.", if n == info.active { " (the active one)" } else { "" })),
            None => ui.weak("This document is not stored on the server yet."),
        };
        if let Some((ok, text)) = &self.note {
            ui.colored_label(if *ok { crate::theme::ok(ui) } else { crate::theme::err(ui) }, text);
        }
        ui.add_space(4.0);
        ui.label(RichText::new("Versions").strong());
        let mut send = Vec::new();
        egui::Grid::new("live-versions").num_columns(5).spacing([10.0, 3.0]).show(ui, |ui| {
            for v in info.versions.iter().rev() {
                let active = v.number == info.active;
                let label = RichText::new(format!("#{}", v.number));
                ui.label(if active { label.strong().color(crate::theme::ok(ui)) } else { label });
                ui.label(if v.name.is_empty() { "(unnamed)".to_string() } else { v.name.clone() });
                let chunks = info.stamps.get(&v.hash).copied().unwrap_or(0);
                ui.weak(format!("{}  {} chunk{}", &v.hash[..8.min(v.hash.len())], chunks, if chunks == 1 { "" } else { "s" })).on_hover_text("The version's content hash, and how many loaded chunks it made");
                if active {
                    ui.label("active");
                } else if ui.small_button("Activate").on_hover_text("New chunks are made with this version from now on").clicked() {
                    send.push(Cmd::Activate(v.number));
                }
                if ui.small_button("Open").on_hover_text("Load this version into the editor").clicked() {
                    send.push(Cmd::Fetch(v.number));
                }
                ui.end_row();
            }
        });
        for c in send {
            self.send(c);
        }
        if !self.log.is_empty() {
            ui.add_space(4.0);
            ui.label(RichText::new("Events").strong());
            for line in self.log.iter().rev().take(6) {
                ui.weak(line);
            }
        }
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Stop);
    }
}

/// The worker: connect, then answer commands and poll for news.
fn run(file: &Path, commands: &Receiver<Cmd>, out: &Sender<Msg>, ctx: &egui::Context) {
    let send = |m: Msg| {
        let _ = out.send(m);
        ctx.request_repaint();
    };
    let started = (|| -> Result<(AdminClient, WorldInfo, WorldgenConfig, u64), String> {
        let info = AdminInfo::read(file)?;
        let mut client = AdminClient::connect(&info, "world-studio").map_err(|e| {
            if e.code == "io" {
                format!("{} (the server is not running? admin.json may be left over from one that stopped)", e.message)
            } else {
                fail(e)
            }
        })?;
        let world = client.world_info().map_err(fail)?;
        let active = client.version(world.active).map_err(fail)?;
        let last = client.events(u64::MAX).map_err(fail)?.last;
        Ok((client, world, active, last))
    })();
    let (mut client, world, active, mut since) = match started {
        Ok(v) => v,
        Err(why) => return send(Msg::Lost(why)),
    };
    send(Msg::Connected { info: Box::new(world), active: Box::new(active) });
    loop {
        let result = match commands.recv_timeout(POLL) {
            Ok(Cmd::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            Ok(cmd) => Some(command(&mut client, cmd)),
            Err(RecvTimeoutError::Timeout) => None,
        };
        let mut failed = None;
        match result {
            Some(Ok(Msg::Fetched(n, cfg))) => send(Msg::Fetched(n, cfg)),
            Some(Ok(msg)) => send(msg),
            Some(Err(e)) if e.code == "io" => failed = Some(fail(e)),
            Some(Err(e)) => send(Msg::Failed(fail(e))),
            None => {}
        }
        if failed.is_none() {
            match client.events(since) {
                Ok(batch) => {
                    since = batch.last;
                    if !batch.events.is_empty() {
                        send(Msg::Events(batch.events));
                    }
                }
                Err(e) => failed = Some(fail(e)),
            }
        }
        if failed.is_none() {
            match client.world_info() {
                Ok(info) => send(Msg::Info(Box::new(info))),
                Err(e) => failed = Some(fail(e)),
            }
        }
        if failed.is_none() {
            // (a server that does not know the command is fine: the page then shows no packs)
            match client.call("content_info", Value::Null) {
                Ok(reply) => send(Msg::Content(reply.json)),
                Err(e) if e.code == "io" => failed = Some(fail(e)),
                Err(_) => {}
            }
        }
        if let Some(why) = failed {
            return send(Msg::Lost(why));
        }
    }
}

/// `client.publish`, with the sculpted stamps the config names sent along: a stamp new to the server would otherwise refuse the config
/// ("the stamp X is not available: import it first"). A server that does not know the field ignores it.
pub fn publish_with_stamps(client: &mut AdminClient, cfg: &WorldgenConfig) -> Result<mc_worldgen_config::admin::PublishResult, AdminError> {
    let config: Value = serde_json::from_str(&cfg.version_file_json()).map_err(|e| AdminError::new("protocol", e.to_string()))?;
    let mut stamps = serde_json::Map::new();
    for r in mc_worldgen_config::stamps::referenced(&cfg.gen) {
        if let Some(bytes) = mc_worldgen_config::stamps::raw(&r.sha) {
            stamps.insert(r.sha.clone(), Value::String(mc_content::b64::encode(&bytes)));
        }
    }
    let mut request = json!({"config": config});
    if !stamps.is_empty() {
        request["stamps"] = Value::Object(stamps);
    }
    let reply = client.call("publish", request)?;
    serde_json::from_value(reply.json).map_err(|e| AdminError::new("protocol", e.to_string()))
}

fn command(client: &mut AdminClient, cmd: Cmd) -> Result<Msg, AdminError> {
    match cmd {
        Cmd::Publish { cfg, activate } => {
            let p = publish_with_stamps(client, &cfg)?;
            let stored = if p.created { format!("Published as version {}", p.number) } else { format!("Version {} holds this config already", p.number) };
            if activate {
                client.activate(p.number)?;
                Ok(Msg::Done(format!("{stored} and activated it: new chunks use it now.")))
            } else {
                Ok(Msg::Done(format!("{stored}.")))
            }
        }
        Cmd::Activate(n) => {
            client.activate(n)?;
            Ok(Msg::Done(format!("Version {n} is active: new chunks use it now.")))
        }
        Cmd::Fetch(n) => Ok(Msg::Fetched(n, Box::new(client.version(n)?))),
        Cmd::PublishContent(bytes, merge) => {
            let text = mc_content::b64::encode(&bytes);
            if text.len() + 1024 > mc_worldgen_config::admin::MAX_LINE {
                return Ok(Msg::Failed(format!("the pack is {} bytes: too big to publish live (about 12 MiB at most); put it in the server's world content folder instead", bytes.len())));
            }
            let mut request = json!({"data": text});
            if let Some(replace) = merge {
                request["merge"] = json!({"replace": replace});
            }
            let r = client.call("content_publish", request)?.json;
            let s = |k: &str| r.get(k).and_then(Value::as_str).unwrap_or("").to_string();
            let mut msg = format!("{} {} ({}).", if r.get("replaced").and_then(Value::as_bool) == Some(true) { "Updated" } else { "Published" }, s("name"), s("summary"));
            if let Some(h) = r.get("worldgen_applied").and_then(Value::as_str) {
                msg.push_str(&format!(" Its world gen (config {h}) is the active one: new chunks use it."));
            }
            if r.get("restart_needed").and_then(Value::as_bool) == Some(true) {
                msg.push_str(" What clients draw shows after the server restarts.");
            }
            if let Some(n) = r.get("notes").and_then(Value::as_array).and_then(|a| a.first()).and_then(Value::as_str) {
                msg.push_str(&format!(" Note: {n}"));
            }
            Ok(Msg::Done(msg))
        }
        Cmd::RemoveContent(file) => {
            client.call("content_remove", json!({"file": file}))?;
            Ok(Msg::Done(format!("Removed {file} from the server's world (a backup was made).")))
        }
        Cmd::Stop => unreachable!("handled by the loop"),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use mc_worldgen_config::admin::{write_message, VersionEntry, PROTOCOL_VERSION};
    use serde_json::json;
    use std::io::BufRead;

    /// A server that speaks just enough of the protocol: one connection, a list of versions, an active one. `activate 99` makes it hang up.
    pub(crate) fn fake_server(dir: &Path, token_ok: bool) -> std::thread::JoinHandle<()> {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let info = AdminInfo { protocol: PROTOCOL_VERSION, port, token: "tok".into(), pid: 1, engine: 1 };
        let file = AdminInfo::path_in(dir);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, serde_json::to_string(&info).unwrap()).unwrap();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
            let vanilla = WorldgenConfig::vanilla();
            let mut versions = vec![VersionEntry { number: 0, hash: vanilla.content_hash(), name: "vanilla".into() }];
            let mut active = 0u32;
            let mut events: Vec<Value> = Vec::new();
            let mut line = String::new();
            while reader.read_line(&mut line).map(|n| n > 0).unwrap_or(false) {
                let req: Value = serde_json::from_str(&line).unwrap();
                line.clear();
                let id = req["id"].clone();
                let mut body = match req["cmd"].as_str().unwrap() {
                    "hello" if !token_ok => json!({"ok": false, "code": "bad_token", "error": "the token is wrong"}),
                    "hello" => json!({"ok": true, "protocol": 1, "engine": 1}),
                    "world_info" => json!({
                        "ok": true, "seed": 99, "level_name": "fake", "bounds": {"min_y": 0, "max_y": 255}, "engine": 1,
                        "versions": versions, "active": active, "active_hash": versions[active as usize].hash,
                        "previous": if active > 0 { json!(active - 1) } else { Value::Null },
                        "players": ["alex"], "loaded_chunks": 5, "stamps": {}
                    }),
                    "version" => json!({"ok": true, "config": vanilla.to_value()}),
                    "events" => {
                        let since = req["since"].as_u64().unwrap_or(0).min(events.len() as u64) as usize;
                        json!({"ok": true, "last": events.len(), "events": events.iter().skip(since).collect::<Vec<_>>()})
                    }
                    "publish" => {
                        let cfg = WorldgenConfig::from_json_str(&req["config"].to_string()).unwrap();
                        let number = versions.len() as u32;
                        versions.push(VersionEntry { number, hash: cfg.content_hash(), name: cfg.name.clone() });
                        events.push(json!({"seq": events.len() + 1, "kind": "publish", "version": number, "name": cfg.name}));
                        json!({"ok": true, "number": number, "hash": cfg.content_hash(), "created": true})
                    }
                    "activate" => {
                        active = req["version"].as_u64().unwrap() as u32;
                        if active == 99 {
                            return;
                        }
                        json!({"ok": true})
                    }
                    "content_publish" if req["data"].as_str().is_some_and(str::is_empty) => json!({"ok": false, "code": "bad_pack", "error": "the pack is empty"}),
                    "content_publish" => json!({"ok": true, "name": "pack", "summary": "1 thing", "replaced": false}),
                    other => json!({"ok": false, "code": "unknown_command", "error": other}),
                };
                body["id"] = id;
                if write_message(&mut stream, &body, &[]).is_err() || body["code"] == "bad_token" {
                    return;
                }
            }
        })
    }

    fn wait(live: &mut Live, what: &str, mut done: impl FnMut(&mut Live) -> bool) -> Vec<Out> {
        let mut outs = Vec::new();
        for _ in 0..300 {
            outs.extend(live.poll());
            if done(live) {
                return outs;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("timed out waiting for {what}");
    }

    #[test]
    fn connect_publish_activate_undo_and_lose_the_connection() {
        let tmp = tempfile::tempdir().unwrap();
        let _server = fake_server(tmp.path(), true);
        let mut live = Live::connect(tmp.path(), egui::Context::default()).expect("admin.json found");
        assert_eq!(live.status, Status::Connecting);
        let outs = wait(&mut live, "the connection", |l| l.status == Status::Connected);
        let Some(Out::Connected(info, cfg)) = outs.into_iter().next() else { panic!("no Connected") };
        assert_eq!((info.seed, info.level_name.as_str(), info.active), (99, "fake", 0));
        assert_eq!(cfg.content_hash(), WorldgenConfig::vanilla().content_hash());
        assert_eq!(live.version_of(&cfg.content_hash()), Some(0));

        // publish + activate: the version list and the active one follow
        let mut edited = WorldgenConfig::vanilla();
        edited.gen.terrain.sea_level = 70;
        edited.name = "high sea".into();
        live.send(Cmd::Publish { cfg: Box::new(edited.clone()), activate: true });
        assert_eq!(live.pending, 1);
        wait(&mut live, "publish and activate", |l| l.pending == 0 && l.info.as_ref().is_some_and(|i| i.active == 1));
        assert_eq!(live.info.as_ref().unwrap().versions.len(), 2);
        assert_eq!(live.version_of(&edited.content_hash()), Some(1));
        assert!(live.note.as_ref().is_some_and(|(ok, t)| *ok && t.contains("activated")), "{:?}", live.note);
        wait(&mut live, "the event", |l| l.log.iter().any(|t| t.contains("high sea")));

        // undo = activate the previous version
        let prev = live.info.as_ref().unwrap().previous.expect("an undo target");
        live.send(Cmd::Activate(prev));
        wait(&mut live, "undo", |l| l.pending == 0 && l.info.as_ref().is_some_and(|i| i.active == 0));

        // open a stored version in the editor
        live.send(Cmd::Fetch(1));
        let outs = wait(&mut live, "fetch", |l| l.pending == 0);
        assert!(outs.iter().any(|o| matches!(o, Out::Fetched(1, _))));

        // the server hangs up: the connection is lost, with a reason, and nothing hangs
        live.send(Cmd::Activate(99));
        wait(&mut live, "the loss", |l| matches!(l.status, Status::Lost(_)));
        assert!(live.settled());
        assert!(live.log.iter().any(|t| t.contains("connection ended")));
    }

    /// M1: only a publish the server accepted lets the pages count as saved; a refused one, a too-big one and a lost connection do not.
    #[test]
    fn a_marking_publish_reports_success_only_when_the_server_took_it() {
        let tmp = tempfile::tempdir().unwrap();
        let _server = fake_server(tmp.path(), true);
        let mut live = Live::connect(tmp.path(), egui::Context::default()).expect("admin.json found");
        wait(&mut live, "the connection", |l| l.status == Status::Connected);
        let published = |outs: &[Out]| outs.iter().filter(|o| matches!(o, Out::Published(_))).count();
        let failed = |outs: &[Out]| outs.iter().filter(|o| matches!(o, Out::PublishFailed(_))).count();

        live.send_marking(Cmd::PublishContent(vec![1, 2, 3], None), [7; 5]);
        let outs = wait(&mut live, "an accepted publish", |l| l.pending == 0);
        assert_eq!((published(&outs), failed(&outs)), (1, 0));
        // the answer hands back the fingerprints of the moment of the send (M1)
        assert!(outs.iter().any(|o| matches!(o, Out::Published(g) if *g == [7; 5])));

        // refused by the server
        live.send_marking(Cmd::PublishContent(Vec::new(), None), [0; 5]);
        let outs = wait(&mut live, "a refused publish", |l| l.pending == 0);
        assert_eq!((published(&outs), failed(&outs)), (0, 1));
        // too big for one line (answered by the worker without the server)
        live.send_marking(Cmd::PublishContent(vec![0; 13 << 20], None), [0; 5]);
        let outs = wait(&mut live, "a too big publish", |l| l.pending == 0);
        assert_eq!((published(&outs), failed(&outs)), (0, 1));
        // an unmarked command in between never reports either
        live.send(Cmd::PublishContent(vec![1], None));
        live.send_marking(Cmd::PublishContent(Vec::new(), None), [0; 5]);
        let outs = wait(&mut live, "mixed commands", |l| l.pending == 0);
        assert_eq!((published(&outs), failed(&outs)), (0, 1));

        // the connection ends with a publish in flight
        live.send_marking(Cmd::Activate(99), [0; 5]);
        let outs = wait(&mut live, "the loss", |l| matches!(l.status, Status::Lost(_)));
        assert_eq!((published(&outs), failed(&outs)), (0, 1));
        // S4: nothing can be sent into a lost connection, and nothing waits for an answer
        assert!(!live.send(Cmd::Activate(1)));
        assert!(!live.send_marking(Cmd::PublishContent(vec![1], None), [0; 5]));
        assert_eq!(live.pending, 0);
    }

    #[test]
    fn a_wrong_token_and_a_missing_file_are_reported() {
        let tmp = tempfile::tempdir().unwrap();
        let e = Live::connect(tmp.path(), egui::Context::default()).err().expect("no admin.json");
        assert!(e.contains("admin.json"), "{e}");
        let _server = fake_server(tmp.path(), false);
        let mut live = Live::connect(&AdminInfo::path_in(tmp.path()), egui::Context::default()).expect("found from the file itself");
        wait(&mut live, "the refusal", |l| matches!(l.status, Status::Lost(_)));
        let Status::Lost(why) = &live.status else { unreachable!() };
        assert!(why.contains("token"), "{why}");
        assert!(live.settled());
    }

    #[test]
    fn a_stale_admin_json_says_the_server_is_not_running() {
        let tmp = tempfile::tempdir().unwrap();
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let file = AdminInfo::path_in(tmp.path());
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, serde_json::to_string(&AdminInfo { protocol: 1, port, token: "t".into(), pid: 1, engine: 1 }).unwrap()).unwrap();
        let mut live = Live::connect(tmp.path(), egui::Context::default()).unwrap();
        wait(&mut live, "the failure", |l| matches!(l.status, Status::Lost(_)));
        let Status::Lost(why) = &live.status else { unreachable!() };
        assert!(why.contains("not running"), "{why}");
    }
}
