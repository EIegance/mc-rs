//! mc-launcher: a small Windows launcher for the 1.6.4 remake.
//!
//! Tabs: Play (offline username, build selection - original / named / recompiled Java, Rust port once
//! playable - play, local dedicated server with live logs), Worlds (import worlds from folders or zips and
//! player data, with a 1.6.4 compatibility report), NBT viewer. Later phases add instances, mods and the
//! renderer choice (docs/PROJECT_BRIEF.md Phase 7).

#![windows_subsystem = "windows"]

mod game;
mod tabs;
mod worlds;

use eframe::egui;
use game::{Build, Layout, Running, Settings};

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Minecraft 1.6.4 Remake Launcher")
            .with_inner_size([860.0, 640.0])
            .with_min_inner_size([520.0, 360.0]),
        ..Default::default()
    };
    eframe::run_native("mc-launcher", options, Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)))))
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Tab {
    Play,
    Worlds,
    Nbt,
}

struct App {
    tab: Tab,
    worlds: tabs::WorldsTab,
    nbt: tabs::NbtTab,
    layout: Result<Layout, String>,
    settings: Settings,
    client: Option<Running>,
    server: Option<Running>,
    show_server_log: bool,
    error: Option<String>,
}

impl App {
    fn new(_ctx: &egui::Context) -> Self {
        let layout = Layout::discover();
        let settings = layout
            .as_ref()
            .ok()
            .and_then(|l| std::fs::read_to_string(l.settings_file()).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        Self {
            tab: Tab::Play,
            worlds: tabs::WorldsTab::default(),
            nbt: tabs::NbtTab::default(),
            layout,
            settings,
            client: None,
            server: None,
            show_server_log: false,
            error: None,
        }
    }

    fn save_settings(&self) {
        if let Ok(layout) = &self.layout {
            let _ = std::fs::create_dir_all(layout.root.join("run"));
            if let Ok(json) = serde_json::to_string_pretty(&self.settings) {
                let _ = std::fs::write(layout.settings_file(), json);
            }
        }
    }

    fn play(&mut self, ctx: &egui::Context) {
        let Ok(layout) = &self.layout else { return };
        let server_up = self.server.as_mut().is_some_and(|s| s.is_running());
        let connect = (self.settings.join_local_server && server_up).then(|| format!("localhost:{}", self.settings.server_port));
        let ctx2 = ctx.clone();
        let result = layout
            .client_command(self.settings.build, &self.settings, connect.as_deref())
            .and_then(|cmd| Running::spawn(format!("Client - {}", self.settings.build.label()), cmd, move || ctx2.request_repaint()));
        match result {
            Ok(r) => {
                self.client = Some(r);
                self.show_server_log = false;
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }

    fn start_server(&mut self, ctx: &egui::Context) {
        let Ok(layout) = &self.layout else { return };
        let ctx2 = ctx.clone();
        let result = layout
            .server_command(self.settings.build, &self.settings)
            .and_then(|cmd| Running::spawn(format!("Server - {}", self.settings.build.label()), cmd, move || ctx2.request_repaint()));
        match result {
            Ok(r) => {
                self.server = Some(r);
                self.show_server_log = true;
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let ctx = &ctx;
        let client_running = self.client.as_mut().is_some_and(|c| c.is_running());
        let server_running = self.server.as_mut().is_some_and(|s| s.is_running());

        egui::Panel::top("header").show(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.heading("Minecraft 1.6.4 Remake");
                ui.separator();
                ui.selectable_value(&mut self.tab, Tab::Play, "Play");
                ui.selectable_value(&mut self.tab, Tab::Worlds, "Worlds");
                ui.selectable_value(&mut self.tab, Tab::Nbt, "NBT viewer");
            });
            if let Err(e) = &self.layout {
                ui.colored_label(egui::Color32::LIGHT_RED, e);
            }
            ui.add_space(4.0);
        });
        if self.layout.is_err() {
            return;
        }
        if self.tab != Tab::Play {
            egui::CentralPanel::default().show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.tab {
                    Tab::Worlds => {
                        let layout = self.layout.as_ref().unwrap();
                        self.worlds.show(ui, layout, self.settings.build, self.settings.username.trim());
                    }
                    _ => self.nbt.show(ui),
                });
            });
            if client_running || server_running {
                ctx.request_repaint_after(std::time::Duration::from_millis(500));
            }
            return;
        }

        egui::Panel::top("settings").show(ui, |ui| {
            let before = self.settings.clone();
            egui::Grid::new("form").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                ui.label("Username (offline)");
                ui.text_edit_singleline(&mut self.settings.username);
                ui.end_row();

                ui.label("Build");
                egui::ComboBox::from_id_salt("build").selected_text(self.settings.build.label()).show_ui(ui, |ui| {
                    for b in Build::ALL {
                        let enabled = b != Build::Rust;
                        ui.add_enabled_ui(enabled, |ui| {
                            ui.selectable_value(&mut self.settings.build, b, b.label())
                                .on_disabled_hover_text("Not playable yet: the port is verified slice by slice first.");
                        });
                    }
                });
                ui.end_row();

                ui.label("Memory (MB)");
                ui.add(egui::DragValue::new(&mut self.settings.memory_mb).range(512..=8192).speed(64));
                ui.end_row();

                ui.label("Local server port");
                ui.add(egui::DragValue::new(&mut self.settings.server_port).range(1024..=65535));
                ui.end_row();
            });
            ui.checkbox(&mut self.settings.join_local_server, "Join the local server when playing");
            if before.username != self.settings.username
                || before.build != self.settings.build
                || before.memory_mb != self.settings.memory_mb
                || before.server_port != self.settings.server_port
                || before.join_local_server != self.settings.join_local_server
            {
                self.save_settings();
            }

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let can_play = !client_running && !self.settings.username.trim().is_empty();
                if ui.add_enabled(can_play, egui::Button::new("▶ Play").min_size([110.0, 32.0].into())).clicked() {
                    self.play(ctx);
                }
                if server_running {
                    if ui.add(egui::Button::new("■ Stop server").min_size([130.0, 32.0].into())).clicked() {
                        if let Some(s) = self.server.as_mut() {
                            s.send_command("stop");
                        }
                    }
                } else if ui.add(egui::Button::new("Start server").min_size([130.0, 32.0].into())).clicked() {
                    self.start_server(ctx);
                }
                ui.separator();
                ui.selectable_value(&mut self.show_server_log, false, "Client log");
                ui.selectable_value(&mut self.show_server_log, true, "Server log");
            });
            if let Some(e) = &self.error {
                ui.colored_label(egui::Color32::LIGHT_RED, e);
            }
            ui.add_space(4.0);
        });

        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(if client_running { "Client: running" } else { "Client: stopped" });
                ui.separator();
                ui.label(if server_running {
                    format!("Server: running on port {}", self.settings.server_port)
                } else {
                    "Server: stopped".into()
                });
            });
        });

        egui::CentralPanel::default().show(ui, |ui| {
            let proc = if self.show_server_log { self.server.as_ref() } else { self.client.as_ref() };
            match proc {
                None => {
                    ui.weak("No output yet.");
                }
                Some(p) => {
                    ui.strong(&p.title);
                    let lines = p.log.lock().unwrap().clone();
                    egui::ScrollArea::vertical().stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
                        for line in &lines {
                            ui.monospace(line);
                        }
                    });
                }
            }
        });

        // Poll process state while something is running.
        if client_running || server_running {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_settings();
        // Stop the server cleanly so the world is saved; give it a moment, then make sure it is gone.
        if let Some(s) = self.server.as_mut() {
            s.send_command("stop");
            for _ in 0..50 {
                if !s.is_running() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            s.kill();
        }
    }
}
