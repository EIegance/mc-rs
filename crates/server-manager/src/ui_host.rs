//! RM-5: the "Add Linux host" dialog and the Host tab (status, the agent's key fingerprint, Unpair). The vanilla-looking Manager style: plain labels,
//! buttons and one window, like the "New server" dialog.

use crate::remote::jobs::{self, BundleSource, Fetch, Job, PushPlan, Tasks};
use crate::remote::link::{HostLink, LinkState};
use crate::remote::PairRequest;
use crate::{ERR, OK, WARN};
use eframe::egui::{self, Color32, RichText};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const DEFAULT_PORT: u16 = 25590;

pub struct AddHost {
    pub open: bool,
    pub address: String,
    pub port: String,
    pub code: String,
    pub name: String,
    pub error: Option<String>,
    /// A pairing is running (the dialog stays open until it ends).
    pub pending: bool,
    /// The game jar was found (the Manager folder or the game folder): the box "Copy the game's English console text" is shown.
    pub has_jar: bool,
    pub send_text: bool,
    /// What "Open the full guide" last said (the guide could not be found / opened).
    pub guide_note: Option<String>,
}

impl Default for AddHost {
    fn default() -> Self {
        AddHost { open: false, address: String::new(), port: DEFAULT_PORT.to_string(), code: String::new(), name: String::new(), error: None, pending: false, has_jar: false, send_text: true, guide_note: None }
    }
}

/// The file name of the full Linux server guide (RM-10: `docs/guides/LINUX-SERVER.md` made into one self-contained page by `make_linux_guide.py`).
pub const GUIDE_NAME: &str = "LINUX-SERVER.html";

/// Where the installed guide is: `linux/` of the install folder (the zip, the installers and the suite carry it there), the folder itself, a source
/// checkout's `docs/guides/`, or the newest `dist/linux-server-*` folder a package run left. `None` when none of them has it.
pub fn find_guide(app_dir: &std::path::Path) -> Option<PathBuf> {
    let mut candidates = vec![app_dir.join("linux").join(GUIDE_NAME), app_dir.join(GUIDE_NAME), app_dir.join("docs").join("guides").join(GUIDE_NAME)];
    if let Ok(rd) = std::fs::read_dir(app_dir.join("dist")) {
        let mut dirs: Vec<PathBuf> = rd.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("linux-server-")).map(|e| e.path().join(GUIDE_NAME)).collect();
        dirs.sort_by_key(|p| std::cmp::Reverse(p.metadata().and_then(|m| m.modified()).ok()));
        candidates.extend(dirs);
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// "Open the full guide": finds the guide and hands it to the system's browser. `Err` is the sentence to show.
fn open_guide(app_dir: &std::path::Path) -> Result<(), String> {
    let Some(path) = find_guide(app_dir) else {
        return Err(format!("The guide {GUIDE_NAME} was not found in {} (it is the file linux/{GUIDE_NAME} of the install). Reinstall this build, or open docs/guides/LINUX-SERVER.md of the source.", app_dir.display()));
    };
    std::process::Command::new(if cfg!(windows) { "explorer" } else { "xdg-open" }).arg(&path).spawn().map(|_| ()).map_err(|e| format!("Could not open {}: {e}", path.display()))
}

const INSTALL_TEXT: &str = "1. Copy the file linux/mc-agent from this install's folder to the machine (WinSCP, scp).\n2. On the machine run:  chmod +x mc-agent && sudo ./mc-agent install\n   It starts the service, prints the pair code and the agent's key fingerprint.\n3. Type the machine's address and the code above, then press Pair.\nA code is valid 30 minutes and works once; `sudo mc-agent pair` prints a new one.\nThe full guide covers the firewalls, backups, updates and what to do when something does not work.";

#[cfg(test)]
mod guide_tests {
    use super::*;

    #[test]
    fn the_guide_is_found_next_to_the_install_or_in_a_package_folder_and_a_missing_one_is_a_clear_message() {
        let t = tempfile::tempdir().unwrap();
        let app = t.path();
        assert_eq!(find_guide(app), None);
        let err = open_guide(app).unwrap_err();
        assert!(err.contains(GUIDE_NAME) && err.contains("not found"), "{err}");
        // a package run's folder (the newest one wins) ...
        let old = app.join("dist").join("linux-server-0.7.1");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join(GUIDE_NAME), "old").unwrap();
        assert_eq!(find_guide(app), Some(old.join(GUIDE_NAME)));
        // ... the install folder's linux/ is preferred over it, and over the folder itself
        std::fs::write(app.join(GUIDE_NAME), "top").unwrap();
        assert_eq!(find_guide(app), Some(app.join(GUIDE_NAME)));
        std::fs::create_dir_all(app.join("linux")).unwrap();
        std::fs::write(app.join("linux").join(GUIDE_NAME), "linux").unwrap();
        assert_eq!(find_guide(app), Some(app.join("linux").join(GUIDE_NAME)));
        // a directory with the name is no guide
        let t2 = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(t2.path().join("linux").join(GUIDE_NAME)).unwrap();
        assert_eq!(find_guide(t2.path()), None);
    }
}

/// The dialog. Returns the request when "Pair" is pressed with a usable form.
pub fn add_host_dialog(ctx: &egui::Context, st: &mut AddHost, busy: bool) -> Option<PairRequest> {
    if !st.open {
        return None;
    }
    let mut open = true;
    let mut request = None;
    egui::Window::new("Add Linux host").collapsible(false).resizable(false).open(&mut open).show(ctx, |ui| {
        egui::Grid::new("add-host-grid").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
            ui.label("Address:");
            ui.add(egui::TextEdit::singleline(&mut st.address).hint_text("host name or IP address").desired_width(240.0));
            ui.end_row();
            ui.label("Port:");
            ui.add(egui::TextEdit::singleline(&mut st.port).desired_width(70.0));
            ui.end_row();
            ui.label("Pair code:");
            ui.add(egui::TextEdit::singleline(&mut st.code).hint_text("K7QF-2MXD").desired_width(120.0));
            ui.end_row();
            ui.label("Name:");
            ui.add(egui::TextEdit::singleline(&mut st.name).hint_text("(the address)").desired_width(240.0));
            ui.end_row();
        });
        ui.add_space(4.0);
        if st.has_jar {
            ui.checkbox(&mut st.send_text, "Copy the game's English console text to the host").on_hover_text("Sends client.jar (about 10 MB) to the host once: the server console then shows English text instead of text keys like commands.players.list.");
        }
        egui::CollapsingHeader::new("How to install").show(ui, |ui| {
            ui.label(INSTALL_TEXT);
            if ui.small_button("Copy the install command").clicked() {
                ui.ctx().copy_text("chmod +x mc-agent && sudo ./mc-agent install".to_string());
            }
            if ui.small_button("Open the full guide").on_hover_text("Opens LINUX-SERVER.html from this install in your web browser: renting a VPS, the firewall, pairing, backups, updates and troubleshooting.").clicked() {
                st.guide_note = open_guide(&mc_host::layout::Layout::discover().app_dir).err();
            }
            if let Some(n) = &st.guide_note {
                ui.colored_label(WARN, n);
            }
        });
        if let Some(e) = &st.error {
            ui.colored_label(ERR, e);
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let port = st.port.trim().parse::<u16>().ok().filter(|p| *p != 0);
            let ready = port.is_some() && !st.address.trim().is_empty() && !st.code.trim().is_empty() && !busy;
            if ui.add_enabled(ready, egui::Button::new("Pair")).clicked() {
                request = Some(PairRequest { address: st.address.trim().to_string(), port: port.unwrap_or(DEFAULT_PORT), code: st.code.clone(), name: st.name.clone() });
            }
            if port.is_none() && !st.port.trim().is_empty() {
                ui.colored_label(WARN, "The port is a number from 1 to 65535.");
            }
            if busy {
                ui.spinner();
                ui.label("Pairing...");
            }
        });
    });
    if !open {
        st.open = false;
    }
    request
}

/// What a click on the Host tab asks for.
pub enum HostAction {
    None,
    ReconnectNow,
    Unpair,
    /// The host does not know this PC any more: open the pairing dialog for it (a new code; the entry is replaced).
    PairAgain,
}

/// "Connected", "Reconnecting to vps1... (retry in 5 s)", ... and its colour.
pub fn state_text(link: &HostLink) -> (String, Color32) {
    match link.state() {
        LinkState::Connected => ("Connected".to_string(), OK),
        LinkState::Connecting => (format!("Connecting to {}...", link.entry.name), WARN),
        LinkState::Reconnecting { attempt, reason, retry_in } => (format!("Reconnecting to {}... (try {attempt}, next in {retry_in} s): {reason}", link.entry.name), WARN),
        LinkState::Failed(why) => (why, ERR),
    }
}

const REFRESH: Duration = Duration::from_secs(5);

/// What the Host tab keeps between frames, per host (a thread-local of the UI thread).
struct HostUi {
    /// The install folder the bundle and the client update are looked for in.
    app_dir: PathBuf,
    bundle: Option<BundleSource>,
    client: Option<(PathBuf, String)>,
    looked_at: Option<Instant>,
    status: Fetch,
    pcs: Fetch,
    cfg: Fetch,
    /// The server the schedule form belongs to (it is reloaded when this changes).
    /// The name typed for a new server on this host.
    new_server: String,
    server: String,
    form_loaded: bool,
    every: u32,
    at: String,
    keep: u32,
    only_if_played: bool,
    auto_restart: bool,
    start_at_boot: bool,
    retry_crashed: bool,
    when_now: bool,
    allow_older: bool,
    send_client: bool,
    push: Option<Job>,
    rollback_confirm: bool,
    remove_pc: Option<String>,
    tasks: Tasks,
    btasks: Tasks,
    /// The remote-access switch: the host's answer to `agent.access.get`, and the buttons in flight.
    access: Fetch,
    atasks: Tasks,
}

impl HostUi {
    fn new() -> Self {
        HostUi {
            app_dir: mc_host::layout::Layout::discover().app_dir,
            bundle: None,
            client: None,
            looked_at: None,
            status: Fetch::default(),
            pcs: Fetch::default(),
            cfg: Fetch::default(),
            server: String::new(),
            new_server: String::new(),
            form_loaded: false,
            every: 24,
            at: "04:00".into(),
            keep: 7,
            only_if_played: true,
            auto_restart: true,
            start_at_boot: true,
            retry_crashed: true,
            when_now: true,
            allow_older: false,
            send_client: true,
            push: None,
            rollback_confirm: false,
            remove_pc: None,
            tasks: Tasks::default(),
            btasks: Tasks::default(),
            access: Fetch::default(),
            atasks: Tasks::default(),
        }
    }

    fn look(&mut self) {
        self.bundle = jobs::find_server_bundle(&self.app_dir, mc_update::embedded_pubkey().as_ref());
        self.client = jobs::find_client_update(&self.app_dir);
        self.looked_at = Some(Instant::now());
    }
}

thread_local! {
    static STATES: RefCell<HashMap<u32, HostUi>> = RefCell::new(HashMap::new());
}

/// The Host tab. `confirm` is the "really unpair?" step.
pub fn host_page(ui: &mut egui::Ui, link: &Arc<HostLink>, confirm: &mut bool) -> HostAction {
    let mut action = HostAction::None;
    STATES.with(|all| {
        let mut all = all.borrow_mut();
        let st = all.entry(link.entry.id).or_insert_with(HostUi::new);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            action = overview(ui, link, confirm);
            new_server_row(ui, link, st);
            ui.separator();
            update_section(ui, link, st);
            ui.separator();
            backup_section(ui, link, st);
            ui.separator();
            access_section(ui, link, st);
            ui.separator();
            paired_section(ui, link, st);
        });
    });
    action
}

fn overview(ui: &mut egui::Ui, link: &Arc<HostLink>, confirm: &mut bool) -> HostAction {
    let mut action = HostAction::None;
    let e = &link.entry;
    ui.heading(&e.name);
    let (text, color) = state_text(link);
    ui.label(RichText::new(text).color(color));
    ui.separator();
    egui::Grid::new("host-grid").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
        ui.label("Address");
        ui.label(format!("{}:{}", e.address, e.port));
        ui.end_row();
        ui.label("Agent key");
        ui.label(RichText::new(&e.fingerprint).monospace()).on_hover_text("The fingerprint of the agent's key, fixed when this PC paired. `mc-agent status` on the machine shows the same text.");
        ui.end_row();
        if let Some(i) = link.info() {
            ui.label("Agent version");
            ui.label(&i.agent_version);
            ui.end_row();
            ui.label("Features");
            ui.label(i.caps.join(", "));
            ui.end_row();
        }
        ui.label("Paired");
        ui.label(mc_settings::logtime::LogStamp::from_unix_local(e.paired_unix as i64).full());
        ui.end_row();
    });
    ui.add_space(6.0);
    ui.strong("Servers on this host");
    let servers = link.servers();
    if servers.is_empty() {
        ui.weak("None yet (or not connected).");
    }
    for s in servers {
        let st = s.status();
        ui.label(format!("{}  -  {}", s.name, if st.status.is_empty() { "unknown" } else { st.status.as_str() }));
    }
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if ui.button("Reconnect now").clicked() {
            action = HostAction::ReconnectNow;
        }
        if matches!(link.state(), LinkState::Failed(_)) && ui.button("Pair again...").on_hover_text("Run `sudo mc-agent pair` on the machine, then type the new code in the dialog.").clicked() {
            action = HostAction::PairAgain;
        }
        if *confirm {
            ui.colored_label(WARN, "Unpair this PC from the host?");
            if ui.button("Yes, unpair").clicked() {
                *confirm = false;
                action = HostAction::Unpair;
            }
            if ui.button("Cancel").clicked() {
                *confirm = false;
            }
        } else if ui.button("Unpair this PC...").on_hover_text("The host forgets this PC's key; the host's servers keep running. To use it again, pair again with a new code.").clicked() {
            *confirm = true;
        }
    });
    action
}

/// RM-8: "New server" on this host (`server.create`: a server folder with a `server.properties`; it appears in the list within seconds).
fn new_server_row(ui: &mut egui::Ui, link: &Arc<HostLink>, st: &mut HostUi) {
    ui.horizontal(|ui| {
        ui.label("New server:");
        ui.add(egui::TextEdit::singleline(&mut st.new_server).hint_text("name").desired_width(160.0));
        let name = st.new_server.trim().to_string();
        let valid = mc_host::profiles::valid_name(&name).is_ok() && !link.servers().iter().any(|s| s.name == name);
        let tip = "Makes another server folder on this host. Its own game port is set on its Properties tab (server-port); the host's firewall needs that port open.";
        if ui.add_enabled(valid && link.connected(), egui::Button::new("Create")).on_hover_text(tip).clicked() {
            link.call("server.create", json!({"name": name}), "create the server");
            st.new_server.clear();
        }
    });
    ui.weak("It gets the next free game port. Open that port in the host's firewall: sudo ufw allow PORT/tcp.");
}

// ------------------------------------------------------------------------------------------------ updates

fn update_section(ui: &mut egui::Ui, link: &Arc<HostLink>, st: &mut HostUi) {
    st.status.poll(link, "update.status", json!({}), REFRESH);
    if st.looked_at.is_none_or(|t| t.elapsed() > Duration::from_secs(30)) {
        st.look();
    }
    for (what, v) in st.tasks.poll(link) {
        if what == "roll back" {
            let (ok, text) = if v["rolled_back"] == true {
                (false, format!("The earlier build did not start either: {}", v["reason"].as_str().unwrap_or("")))
            } else {
                (true, format!("Rolled back to {}.", v["version"].as_str().unwrap_or("the earlier build")))
            };
            link.note(ok, text);
        }
        st.status.invalidate();
    }
    let online = link.connected();
    ui.heading("Server build");
    if online && !link.info().is_some_and(|i| i.caps.iter().any(|c| c == "update")) {
        ui.weak("This agent is too old for updates from here: install the new file on the machine once (`sudo ./mc-agent install`), then use this section.");
    }
    egui::Grid::new("host-build").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
        ui.label("Installed");
        ui.label(st.status.get("current").as_str().unwrap_or("unknown"));
        ui.end_row();
        if let Some(p) = st.status.get("previous").as_str() {
            ui.label("Before that");
            ui.label(p);
            ui.end_row();
        }
        if let Some(p) = st.status.get("pending_next_start").as_str() {
            ui.label("Waiting");
            ui.label(format!("{p} (used from the next server start)"));
            ui.end_row();
        }
    });
    if st.status.value.is_some() && st.status.get("can_update") == &Value::Bool(false) {
        ui.colored_label(WARN, "This agent has no update key, so it cannot take updates.");
    }
    ui.add_space(4.0);
    match &st.bundle {
        Some(b) => {
            ui.label(format!("Ready to push: version {} ({})", b.version, b.label));
        }
        None => {
            ui.weak("No signed Linux build found in this install (linux/mc-agent, or a .mcl file next to the Manager). package_personal.py makes it.");
        }
    }
    if let Some((_, v)) = &st.client {
        ui.checkbox(&mut st.send_client, format!("Also send the client update {v} (the host offers it to players with an older game)"));
    }
    ui.horizontal(|ui| {
        ui.radio_value(&mut st.when_now, true, "Restart the servers now").on_hover_text("The servers stop (they save), the new build is swapped in and they start again. If one does not start, everything goes back to the old build.");
        ui.radio_value(&mut st.when_now, false, "At the next server start");
        ui.checkbox(&mut st.allow_older, "Allow an older build");
    });
    let pushing = st.push.as_ref().is_some_and(|j| j.state().finished.is_none());
    ui.horizontal(|ui| {
        let can = online && st.bundle.is_some() && !pushing;
        if ui.add_enabled(can, egui::Button::new("Push build")).clicked() {
            if let Some(b) = st.bundle.clone() {
                let client = st.client.as_ref().filter(|_| st.send_client).map(|(p, _)| p.clone());
                st.push = Some(jobs::start_push(link, PushPlan { bundle: b, client, when: if st.when_now { "now" } else { "next_start" }, allow_older: st.allow_older }));
            }
        }
        if ui.button("Look again").on_hover_text("Looks for a newer build in this install's folder.").clicked() {
            st.look();
        }
        if st.rollback_confirm {
            ui.colored_label(WARN, "Go back to the earlier build?");
            if ui.button("Yes, roll back").clicked() {
                st.rollback_confirm = false;
                st.tasks.start(link, "roll back", "update.rollback", json!({}));
            }
            if ui.button("Cancel").clicked() {
                st.rollback_confirm = false;
            }
        } else if ui.add_enabled(online && !pushing && st.status.get("previous").is_string(), egui::Button::new("Roll back...")).clicked() {
            st.rollback_confirm = true;
        }
    });
    if let Some(j) = &st.push {
        let s = j.state();
        match &s.finished {
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(&s.stage);
                    if s.total_bytes > 0 && s.done_bytes > 0 {
                        let f = (s.done_bytes as f32 / s.total_bytes as f32).clamp(0.0, 1.0);
                        ui.add(egui::ProgressBar::new(f).desired_width(180.0).text(format!("{} / {}", crate::profiles::human(s.done_bytes), crate::profiles::human(s.total_bytes))));
                    }
                    if ui.small_button("Cancel").clicked() {
                        j.cancel();
                    }
                });
            }
            Some((ok, text)) => {
                ui.colored_label(if *ok { OK } else { ERR }, text);
            }
        }
    }
    if !st.tasks.is_empty() {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(st.tasks.labels());
        });
    }
    if let Some(e) = &st.status.error {
        ui.weak(format!("(update status: {e})"));
    }
    if st.push.as_ref().is_some_and(|j| j.state().finished.is_some()) {
        st.status.invalidate();
    }
}

// ------------------------------------------------------------------------------------------------ backups and supervision

fn backup_section(ui: &mut egui::Ui, link: &Arc<HostLink>, st: &mut HostUi) {
    let servers: Vec<String> = link.servers().iter().map(|s| s.name.clone()).collect();
    ui.heading("Backups and supervision");
    if servers.is_empty() {
        ui.weak("No server on this host yet.");
        return;
    }
    if !servers.contains(&st.server) {
        st.server = servers[0].clone();
        st.form_loaded = false;
        st.cfg = Fetch::default();
    }
    if servers.len() > 1 {
        let before = st.server.clone();
        egui::ComboBox::from_id_salt("host-server").selected_text(&st.server).show_ui(ui, |ui| {
            for s in &servers {
                ui.selectable_value(&mut st.server, s.clone(), s);
            }
        });
        if st.server != before {
            st.form_loaded = false;
            st.cfg = Fetch::default();
        }
    }
    let server = st.server.clone();
    st.cfg.poll(link, "server.config.get", json!({"server": server}), REFRESH);
    if !st.form_loaded {
        if let Some(v) = st.cfg.value.clone() {
            st.form_loaded = true;
            st.every = v["backup"]["every_hours"].as_u64().unwrap_or(24) as u32;
            st.at = v["backup"]["at"].as_str().unwrap_or("04:00").to_string();
            st.keep = v["backup"]["keep"].as_u64().unwrap_or(7) as u32;
            st.only_if_played = v["backup"]["only_if_played"].as_bool().unwrap_or(true);
            st.auto_restart = v["auto_restart"].as_bool().unwrap_or(true);
            st.start_at_boot = v["start_at_boot"].as_bool().unwrap_or(true);
            st.retry_crashed = v["retry_crashed_hourly"].as_bool().unwrap_or(true);
        }
    }
    let online = link.connected();
    for (what, v) in st.btasks.poll(link) {
        if what.starts_with("back up") {
            link.note(true, format!("Backup {} written.", v["file"].as_str().unwrap_or("")));
        } else if what.starts_with("save") {
            link.note(true, format!("Saved: {}.", what.trim_start_matches("save the ")));
        }
    }
    ui.horizontal_wrapped(|ui| {
        ui.label("Every");
        ui.add(egui::DragValue::new(&mut st.every).range(1..=720).suffix(" h"));
        ui.label("from");
        ui.add(egui::TextEdit::singleline(&mut st.at).desired_width(48.0).hint_text("04:00")).on_hover_text("The first backup of the day, machine time (HH:MM).");
        ui.label("keep");
        ui.add(egui::DragValue::new(&mut st.keep).range(1..=1000));
        ui.label("backups");
    });
    ui.checkbox(&mut st.only_if_played, "Skip a backup when nobody played since the last one");
    ui.horizontal(|ui| {
        if ui.add_enabled(online && st.form_loaded, egui::Button::new("Save schedule")).clicked() {
            match jobs::schedule_args(&server, st.every, &st.at, st.keep, st.only_if_played) {
                Ok(args) => st.btasks.start(link, "save the backup schedule", "server.config.set", args),
                Err(e) => link.note(false, e),
            }
        }
        if ui.add_enabled(online && !st.btasks.busy_with("back up"), egui::Button::new("Back up now")).on_hover_text("Backs up the world named by level-name; the list and downloads are on the Worlds tab.").clicked() {
            st.btasks.start(link, "back up the world", "backup.now", json!({"server": server}));
        }
    });
    ui.weak("The schedule runs on the host. The default is daily at 04:00, keeping 7, skipped when nobody played.");
    ui.add_space(4.0);
    let (a, b, r) = (st.auto_restart, st.start_at_boot, st.retry_crashed);
    ui.add_enabled_ui(online && st.form_loaded, |ui| {
        ui.checkbox(&mut st.auto_restart, "Restart after a crash").on_hover_text("Waits 5 s, then 10, 20 ... up to 5 minutes; gives up after 5 crashes in 15 minutes.");
        ui.checkbox(&mut st.retry_crashed, "Retry crashed server hourly").on_hover_text("After the 5-crashes stop, the host starts the server again by itself once an hour. Stop it to keep it down.");
        ui.checkbox(&mut st.start_at_boot, "Start when the machine boots").on_hover_text("A server that was running comes back when the host restarts.");
    });
    if st.auto_restart != a {
        st.btasks.start(link, "save the crash restart switch", "server.config.set", json!({"server": server, "auto_restart": st.auto_restart}));
    }
    if st.retry_crashed != r {
        st.btasks.start(link, "save the hourly retry switch", "server.config.set", json!({"server": server, "retry_crashed_hourly": st.retry_crashed}));
    }
    if st.start_at_boot != b {
        st.btasks.start(link, "save the boot switch", "server.config.set", json!({"server": server, "start_at_boot": st.start_at_boot}));
    }
}

// ------------------------------------------------------------------------------------------------ who may manage the host

/// The agent accepts Manager connections from private (local network) addresses only, unless this switch (or `install --allow-internet`) opens it.
fn access_section(ui: &mut egui::Ui, link: &Arc<HostLink>, st: &mut HostUi) {
    st.access.poll(link, "agent.access.get", json!({}), Duration::from_secs(10));
    let _ = st.atasks.poll(link);
    ui.heading("Remote access");
    let online = link.connected();
    let known = st.access.value.is_some();
    let mut on = st.access.get("mode").as_str() == Some("any");
    let r = ui.add_enabled(online && known, egui::Checkbox::new(&mut on, "Manage from the internet")).on_hover_text("Off: the host only accepts a Manager on its own network (private addresses, Tailscale included). On: any address may connect (a pair code or a paired key is still needed).");
    if r.changed() {
        st.atasks.start(link, "change who may manage the host", "agent.access.set", json!({"mode": if on { "any" } else { "lan" }}));
        st.access.value = Some(json!({"mode": if on { "any" } else { "lan" }}));
        st.access.invalidate();
    }
    ui.weak("The host's firewall (ufw) is set by `sudo mc-agent install` (add `--allow-internet` to open it); this switch only changes what the agent accepts.");
}

// ------------------------------------------------------------------------------------------------ paired PCs

fn paired_section(ui: &mut egui::Ui, link: &Arc<HostLink>, st: &mut HostUi) {
    st.pcs.poll(link, "pair.list", json!({}), Duration::from_secs(10));
    ui.heading("Paired PCs");
    ui.weak("Every paired PC has full control of this host. `sudo mc-agent pair` on the machine makes a code for another one.");
    let pcs: Vec<Value> = st.pcs.get("pcs").as_array().cloned().unwrap_or_default();
    let online = link.connected();
    egui::Grid::new("host-pcs").num_columns(4).spacing([14.0, 4.0]).striped(true).show(ui, |ui| {
        for p in &pcs {
            let name = p["name"].as_str().unwrap_or("").to_string();
            let you = p["you"].as_bool().unwrap_or(false);
            ui.label(&name);
            ui.label(RichText::new(p["fingerprint"].as_str().unwrap_or("")).monospace());
            ui.label(mc_settings::logtime::LogStamp::from_unix_local(p["paired_unix"].as_i64().unwrap_or(0)).full());
            if you {
                ui.weak("this PC");
            } else if st.remove_pc.as_deref() == Some(name.as_str()) {
                ui.horizontal(|ui| {
                    if ui.button("Yes, remove").clicked() {
                        st.btasks.start(link, &format!("remove {name}"), "pair.remove", json!({"name": name}));
                        st.remove_pc = None;
                        st.pcs.invalidate();
                    }
                    if ui.button("Cancel").clicked() {
                        st.remove_pc = None;
                    }
                });
            } else if ui.add_enabled(online, egui::Button::new("Remove...")).clicked() {
                st.remove_pc = Some(name.clone());
            }
            ui.end_row();
        }
    });
    if pcs.is_empty() && st.pcs.value.is_some() {
        ui.weak("None.");
    }
}
