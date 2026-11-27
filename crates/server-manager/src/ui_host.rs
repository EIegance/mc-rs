//! RM-5: the "Add Linux host" dialog and the Host tab (status, the agent's key fingerprint, Unpair). The vanilla-looking Manager style: plain labels,
//! buttons and one window, like the "New server" dialog.

use crate::remote::link::{HostLink, LinkState};
use crate::remote::PairRequest;
use crate::{ERR, OK, WARN};
use eframe::egui::{self, Color32, RichText};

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
}

impl Default for AddHost {
    fn default() -> Self {
        AddHost { open: false, address: String::new(), port: DEFAULT_PORT.to_string(), code: String::new(), name: String::new(), error: None, pending: false }
    }
}

const INSTALL_TEXT: &str = "1. Copy the file linux/mc-agent from this install's folder to the machine (WinSCP, scp).\n2. On the machine run:  chmod +x mc-agent && sudo ./mc-agent install\n   It starts the service, prints the pair code and the agent's key fingerprint.\n3. Type the machine's address and the code above, then press Pair.\nA code is valid 30 minutes and works once; `sudo mc-agent pair` prints a new one.";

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
        egui::CollapsingHeader::new("How to install").show(ui, |ui| {
            ui.label(INSTALL_TEXT);
            if ui.small_button("Copy the install command").clicked() {
                ui.ctx().copy_text("chmod +x mc-agent && sudo ./mc-agent install".to_string());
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

/// The Host tab. `confirm` is the "really unpair?" step.
pub fn host_page(ui: &mut egui::Ui, link: &HostLink, confirm: &mut bool) -> HostAction {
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
            ui.label("Server build");
            ui.label(&i.build_version);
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
    ui.separator();
    ui.horizontal(|ui| {
        if ui.button("Reconnect now").clicked() {
            action = HostAction::ReconnectNow;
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
