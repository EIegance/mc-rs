//! mc-launcher: a small Windows launcher for the 1.6.4 remake.
//!
//! Tabs: Play (offline profile, build selection - original / named / recompiled Java, Rust port - play, local
//! dedicated server with live logs), Profiles (offline profiles with a skin and a cape, texture packs), Worlds (import
//! worlds from folders or zips and player data, with a 1.6.4 compatibility report and what the Rust port can load;
//! open an import in the Rust port), NBT viewer. Later phases add instances, mods and the renderer choice
//! (docs/PROJECT_BRIEF.md Phase 7).

#![windows_subsystem = "windows"]

mod game;
mod packs;
mod profile_stats;
mod profiles;
mod profiles_tab;
mod rustreport;
mod tabs;
mod version;
mod worlds;

use eframe::egui;
use game::{Build, Layout, Running, Settings};
use profiles::ProfileStore;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(format!("Minecraft 1.6.4 Remake Launcher - {}", version::label()))
            .with_inner_size([860.0, 640.0])
            .with_min_inner_size([520.0, 360.0]),
        ..Default::default()
    };
    eframe::run_native("mc-launcher", options, Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)))))
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Tab {
    Play,
    Profiles,
    Worlds,
    Nbt,
}

struct App {
    tab: Tab,
    worlds: tabs::WorldsTab,
    nbt: tabs::NbtTab,
    profiles_tab: profiles_tab::ProfilesTab,
    layout: Result<Layout, String>,
    settings: Settings,
    /// The profiles (`run/profiles.json`).
    store: ProfileStore,
    /// The settings as last written, so only changes are saved.
    saved_settings: String,
    /// When the game's graphics file was last looked at (seconds of the egui clock).
    graphics_polled: f64,
    client: Option<Running>,
    server: Option<Running>,
    show_server_log: bool,
    error: Option<String>,
}

impl App {
    fn new(_ctx: &egui::Context) -> Self {
        let layout = Layout::discover();
        let mut settings: Settings = layout
            .as_ref()
            .ok()
            .and_then(|l| std::fs::read_to_string(l.settings_file()).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        let mut store = layout.as_ref().map(|l| ProfileStore::load(&l.run_dir())).unwrap_or_default();
        if let Ok(l) = &layout {
            // Profiles began as a username box: the existing name becomes the first profile.
            if store.profiles.is_empty() {
                let name = if profiles::validate_name(settings.username.trim()).is_ok() { settings.username.trim().to_string() } else { "Player".into() };
                let _ = store.create(&l.run_dir(), &name);
            }
            sync_profile(&mut settings, &store);
        }
        let saved_settings = serde_json::to_string(&settings).unwrap_or_default();
        Self {
            tab: Tab::Play,
            worlds: tabs::WorldsTab::default(),
            nbt: tabs::NbtTab::default(),
            profiles_tab: profiles_tab::ProfilesTab::default(),
            layout,
            settings,
            store,
            saved_settings,
            graphics_polled: f64::NEG_INFINITY,
            client: None,
            server: None,
            show_server_log: false,
            error: None,
        }
    }

    /// What the game's Rust Graphics screens saved in `rust-graphics.txt` becomes the launcher's graphics settings (at most twice a second).
    fn read_back_graphics(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        if now - self.graphics_polled < 0.5 {
            return;
        }
        self.graphics_polled = now;
        if let Ok(layout) = &self.layout {
            layout.adopt_game_graphics(&mut self.settings);
        }
    }

    /// Writes the settings when they changed since the last write.
    fn persist(&mut self) {
        let json = serde_json::to_string(&self.settings).unwrap_or_default();
        if json != self.saved_settings {
            self.save_settings();
            self.saved_settings = json;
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
        layout.adopt_game_graphics(&mut self.settings);
        let server_up = self.server.as_mut().is_some_and(|s| s.is_running());
        let connect = (self.settings.join_local_server && server_up).then(|| format!("localhost:{}", self.settings.server_port));
        let ctx2 = ctx.clone();
        let result = layout
            .client_command(self.settings.build, &self.settings, connect.as_deref(), None)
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

    /// Starts the Rust port on a save in its saves folder (`open` is `play:<folder>`).
    fn open_in_rust(&mut self, ctx: &egui::Context, open: &str) {
        let Ok(layout) = &self.layout else { return };
        layout.adopt_game_graphics(&mut self.settings);
        let ctx2 = ctx.clone();
        let title = format!("Client - Rust port ({})", open.trim_start_matches("play:"));
        let result = layout
            .client_command(Build::Rust, &self.settings, None, Some(open))
            .and_then(|cmd| Running::spawn(title, cmd, move || ctx2.request_repaint()));
        match result {
            Ok(r) => {
                self.client = Some(r);
                self.show_server_log = false;
                self.tab = Tab::Play;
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

/// The username is the selected profile's name. Keeps a selection that still exists; otherwise the first profile.
fn sync_profile(settings: &mut Settings, store: &ProfileStore) {
    if store.find(&settings.profile).is_none() {
        if let Some(first) = store.profiles.first() {
            settings.profile = first.name.clone();
        }
    }
    if store.find(&settings.profile).is_some() {
        settings.username = settings.profile.clone();
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let ctx = &ctx;
        let client_running = self.client.as_mut().is_some_and(|c| c.is_running());
        let server_running = self.server.as_mut().is_some_and(|s| s.is_running());
        self.read_back_graphics(ctx);

        egui::Panel::top("header").show(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.heading("Minecraft 1.6.4 Remake");
                ui.separator();
                ui.selectable_value(&mut self.tab, Tab::Play, "Play");
                ui.selectable_value(&mut self.tab, Tab::Profiles, "Profiles");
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
            let mut action = None;
            let layout = self.layout.as_ref().unwrap();
            let run = layout.run_dir();
            egui::CentralPanel::default().show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.tab {
                    Tab::Profiles => {
                        self.profiles_tab.show(ui, &run, &mut self.store, &mut self.settings);
                        sync_profile(&mut self.settings, &self.store);
                    }
                    Tab::Worlds => {
                        action = self.worlds.show(ui, layout, self.settings.build, self.settings.username.trim());
                    }
                    _ => self.nbt.show(ui),
                });
            });
            if let Some(tabs::WorldsAction::OpenInRust(folder)) = action {
                self.open_in_rust(ctx, &folder);
            }
            self.persist();
            if client_running || server_running {
                ctx.request_repaint_after(std::time::Duration::from_millis(500));
            }
            return;
        }

        egui::Panel::top("settings").show(ui, |ui| {
            egui::Grid::new("form").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                ui.label("Profile");
                let names: Vec<String> = self.store.profiles.iter().map(|p| p.name.clone()).collect();
                let mut chosen = None;
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("profile").selected_text(self.settings.profile.as_str()).show_ui(ui, |ui| {
                        for name in &names {
                            if ui.selectable_label(self.settings.profile == *name, name.as_str()).clicked() {
                                chosen = Some(name.clone());
                            }
                        }
                    });
                    ui.weak("Create or edit profiles on the Profiles tab");
                });
                if let Some(name) = chosen {
                    self.settings.profile = name;
                    sync_profile(&mut self.settings, &self.store);
                }
                ui.end_row();

                ui.label("Build");
                egui::ComboBox::from_id_salt("build").selected_text(self.settings.build.label()).show_ui(ui, |ui| {
                    for b in Build::ALL {
                        let r = ui.selectable_value(&mut self.settings.build, b, b.label());
                        if b == Build::Rust {
                            r.on_hover_text("Work in progress: the Rust client shows the title screen so far.");
                        }
                    }
                });
                ui.end_row();

                ui.label("Memory (MB)");
                ui.add(egui::DragValue::new(&mut self.settings.memory_mb).range(512..=8192).speed(64))
                    .on_hover_text("The Java builds' heap limit (-Xmx). The Rust client has no JVM heap, so this does not limit it.");
                ui.end_row();

                ui.label("Local server port");
                ui.add(egui::DragValue::new(&mut self.settings.server_port).range(1024..=65535));
                ui.end_row();
            });
            ui.checkbox(&mut self.settings.join_local_server, "Join the local server when playing");
            if self.settings.build == Build::Rust {
                ui.horizontal(|ui| {
                    let mut on = self.settings.background_fps > 0;
                    let r = ui.checkbox(&mut on, "Background FPS cap");
                    r.on_hover_text(
                        "Not vanilla: while the Rust client's window is unfocused it draws at most this many frames a                          second, and none while minimized. The game still ticks 20 times a second.",
                    );
                    if on && self.settings.background_fps == 0 {
                        self.settings.background_fps = 15;
                    } else if !on {
                        self.settings.background_fps = 0;
                    }
                    // (shown only when on: the range would clamp 0 = off up to 1)
                    if on {
                        ui.add(egui::DragValue::new(&mut self.settings.background_fps).range(1..=60).suffix(" fps"));
                    }
                });
                ui.checkbox(&mut self.settings.ctrl_sprint, "Ctrl to sprint (not vanilla)")
                    .on_hover_text("Not vanilla: holding Left Ctrl while moving forward starts the sprint, besides the double tap of forward (--ctrl-sprint, MC_CTRL_SPRINT=1). Takes effect at the next start.");
                ui.checkbox(&mut self.settings.instant_dimension_travel, "Instant dimension travel (not vanilla)")
                    .on_hover_text("Not vanilla: no \"Downloading terrain\" screen when you change dimension (the Nether, the End, the way out of the End); the new dimension is drawn at once and fills in as its chunks arrive. Off is vanilla's screen (--vanilla-dimension-screen, MC_INSTANT_TRAVEL=0). Takes effect at the next start.");
                ui.checkbox(&mut self.settings.stats_per_world, "Stats and achievements per world / server")
                    .on_hover_text("Not vanilla: each single-player world and each server keeps its own achievements map and statistics screen, stored in the profile's folder (run/profiles/<profile>/stats). The Profiles tab adds them up, leaving creative mode out. Off is vanilla 1.6.4: one record per user for every world (--stats-per-world on|off, MC_STATS_PER_WORLD). Takes effect at the next start.");
                ui.checkbox(&mut self.settings.share_skin, "Share my skin with other Rust players")
                    .on_hover_text("Not vanilla: 1.6.4 shows your skin to nobody on a server (it downloads skins by name from Mojang's skin server). With this on, the Rust client sends your profile's skin to the server, which hands it to the other Rust players; vanilla clients never see it. Off sends nothing (--no-share-skin). Takes effect at the next start.");
                ui.checkbox(&mut self.settings.uncapped_fps, "Uncapped frame rate (perf testing)")
                    .on_hover_text("Not vanilla: no vsync and no frame limit for the Rust client (MC_UNCAPPED_FPS=1). The game's own settings are unchanged. Takes effect at the next start.");
                ui.horizontal(|ui| {
                    ui.label("Entity render distance");
                    ui.add(egui::Slider::new(&mut self.settings.entity_distance_percent, game::ENTITY_DISTANCE_RANGE).suffix(" %"))
                        .on_hover_text("100 % is vanilla: the original draws a dropped item within 16 blocks, a pig within 58 and a chest within 64. Higher stretches every such limit (not vanilla; --entity-distance). Takes effect at the next start.");
                });
                ui.checkbox(&mut self.settings.occlusion_culling, "Occlusion culling (invisible-only)")
                    .on_hover_text("Not vanilla, but you cannot see it: entities and chests, signs and skulls that lie wholly behind terrain the frame draws are not drawn, which saves frame time with many mobs underground. Every frame is pixel-identical to rendering without it (--occlusion-culling on|off, MC_OCCLUSION_CULLING). Takes effect at the next start.");
                ui.separator();
                ui.label("Graphics (Rust client)");
                ui.label("The game edits these too (Options > Video Settings > Rust Graphics...); what it saves comes back here.");
                ui.horizontal(|ui| {
                    ui.label("Renderer");
                    let before = self.settings.graphics.renderer.clone();
                    egui::ComboBox::from_id_salt("graphics_renderer")
                        .selected_text(if before == "vulkan" { "Vulkan" } else { "OpenGL (vanilla)" })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.settings.graphics.renderer, "gl".to_string(), "OpenGL (vanilla)");
                            ui.selectable_value(&mut self.settings.graphics.renderer, "vulkan".to_string(), "Vulkan");
                        })
                        .response
                        .on_hover_text("Not vanilla. OpenGL is the original-exact renderer. Vulkan is the performance track's renderer: in this version it only opens a window that clears and presents (the game runs behind it, nothing is drawn yet). It needs a client build with Vulkan and a graphics card that supports Vulkan 1.2; otherwise the client says why in its log and starts OpenGL. Written to rust-graphics.txt (renderer=gl|vulkan). Takes effect at the next start.");
                    let after = self.settings.graphics.renderer.clone();
                    if after != before && self.settings.graphics.rod_fix == game::rod_fix_default(&before) {
                        // (the fishing-line fix defaults per renderer: it follows the choice unless it was set on purpose)
                        self.settings.graphics.rod_fix = game::rod_fix_default(&after);
                    }
                });
                ui.checkbox(&mut self.settings.graphics.particle_culling, "Particle frustum culling")
                    .on_hover_text("Not vanilla, but you cannot see it: particles whose picture lies wholly outside the view are not built. Every frame is pixel-identical to drawing them all; it saves frame time with many particles (smoke, explosions, block chips). Written to rust-graphics.txt (particle_culling=on|off). Takes effect at the next start.");
                ui.checkbox(&mut self.settings.graphics.gpu_culling, "GPU-driven terrain culling (Vulkan)")
                    .on_hover_text("Not vanilla, but you cannot see it: with the Vulkan renderer the native terrain's frustum and facing tests run in a compute shader, which writes the draw commands the opaque terrain is drawn with (vkCmdDrawIndexedIndirectCount); the CPU only hands over the list of sections. Every frame is pixel-identical to the CPU draw lists. It needs a graphics card with drawIndirectCount (Vulkan 1.2); otherwise the CPU lists are used. The translucent (water, glass) pass keeps the game's back-to-front order on the CPU. On by default. Written to rust-graphics.txt (gpu_culling=on|off). Takes effect at the next start.");
                ui.add_enabled_ui(self.settings.graphics.renderer == "vulkan", |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Render distance (Vulkan)");
                        ui.add(egui::Slider::new(&mut self.settings.graphics.render_distance, game::RENDER_DISTANCE_RANGE).custom_formatter(|v, _| format!("{} chunks", v as u32)))
                            .on_hover_text("Not vanilla: with the Vulkan renderer any number of chunks from 2 to 32, instead of the game's Far / Normal / Short / Tiny (16 / 8 / 4 / 2 chunks). In single player the integrated server sends as many chunks (over \"Server view distance\"); on a server the game draws what the server sends and never asks for more, so a server with a view distance of 10 shows 10 whatever this says. Larger values need more memory and a faster graphics card. The OpenGL renderer keeps the game's own option. Written to rust-graphics.txt (render_distance). Takes effect at the next start.");
                    });
                });
                ui.horizontal(|ui| {
                    // (VK-UI: the OpenGL renderer's own number of chunks; the in-game Render Distance slider writes it)
                    let mut follow = self.settings.graphics.render_distance_gl.is_none();
                    let hint = "The OpenGL renderer's render distance in chunks, 2 to 16 (16 is the game's Far), for a number that is not one of Far / Normal / Short / Tiny (16 / 8 / 4 / 2); a preset's number is the game's own Render Distance option in options.txt. On: the game's option decides (nothing is written). The in-game Render Distance slider (Options > Video Settings) sets this too. Written to rust-graphics.txt (render_distance_gl). Takes effect at the next start.";
                    if ui.checkbox(&mut follow, "OpenGL render distance: the game's option").on_hover_text(hint).changed() {
                        self.settings.graphics.render_distance_gl = if follow { None } else { Some(12) };
                    }
                    if let Some(gl) = self.settings.graphics.render_distance_gl.as_mut() {
                        ui.add(egui::Slider::new(gl, game::GL_RENDER_DISTANCE_RANGE).custom_formatter(|v, _| format!("{} chunks", v as u32))).on_hover_text(hint);
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Vulkan tier:");
                    let g = &mut self.settings.graphics;
                    egui::ComboBox::from_id_salt("vk_tier")
                        .selected_text(match g.vk_tier {
                            game::VkTier::Auto => "Auto",
                            game::VkTier::Baseline => "Baseline",
                            game::VkTier::Modern => "Modern",
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut g.vk_tier, game::VkTier::Auto, "Auto (modern where the card can)");
                            ui.selectable_value(&mut g.vk_tier, game::VkTier::Baseline, "Baseline (one batch per texture)");
                            ui.selectable_value(&mut g.vk_tier, game::VkTier::Modern, "Modern (bindless textures)");
                        })
                        .response
                        .on_hover_text("Not vanilla, but you cannot see it: with the Vulkan renderer the modern tier draws the model parts of mobs, players and block entities from one table of all their textures (descriptor indexing), so parts with different textures share a batch, instead of one batch per texture; every frame is pixel-identical to the baseline tier. Auto uses it wherever the graphics card has descriptor indexing (nearly every card since 2017) and falls back to the baseline otherwise; Baseline never uses it (comparison, debugging); Modern says so on the console when the card cannot. Written to rust-graphics.txt (vk_tier=auto|baseline|modern). Takes effect at the next start.");
                });
                ui.horizontal(|ui| {
                    ui.label("Vulkan paths:");
                    let g = &mut self.settings.graphics;
                    for (id, label, slot, hint) in [
                        ("terrain_path", "Terrain", &mut g.terrain_path, "Native: the Vulkan renderer's own terrain pass. Emulated: the game's display lists through the GL emulator (debugging, comparison). The picture is the same. terrain_path in rust-graphics.txt. Takes effect at the next start."),
                        ("particle_path", "Particles", &mut g.particle_path, "Native: instanced billboards drawn by the Vulkan renderer. Emulated: the game's immediate mode through the GL emulator (debugging, comparison). The picture is the same. particle_path in rust-graphics.txt. Takes effect at the next start."),
                        ("entity_path", "Entities", &mut g.entity_path, "Native: the model parts of mobs, players and block entities as instances of device meshes. Emulated: one display list per part through the GL emulator (debugging, comparison). The picture is the same. entity_path in rust-graphics.txt. Takes effect at the next start."),
                    ] {
                        egui::ComboBox::from_id_salt(id)
                            .selected_text(format!("{label}: {}", slot.key()))
                            .show_ui(ui, |ui| {
                                ui.selectable_value(slot, game::DrawPath::Native, "Native");
                                ui.selectable_value(slot, game::DrawPath::Emulated, "Emulated (debug)");
                            })
                            .response
                            .on_hover_text(hint);
                    }
                });
                ui.checkbox(&mut self.settings.graphics.client_relight, "Client relight (lights the dark patches)")
                    .on_hover_text("Not vanilla: vanilla leaves some light values stale after the world is generated (unlit lava lakes and caves, shadows under overhangs, trees that grew after their chunk was sent) until a block change nearby makes the game recompute them. With this on the client recomputes the light of the loaded chunks from the blocks with vanilla's own rule, for drawing only (terrain, mobs, particles); the server and the game's own light are untouched, and levels and shading are vanilla's. Works with every renderer, in servers and single-player. Written to rust-graphics.txt (client_relight=on|off). Takes effect at the next start. Off: the vanilla look.");
                ui.checkbox(&mut self.settings.graphics.rod_fix, "Fishing line from the rod's tip")
                    .on_hover_text("Not vanilla (off = exactly the original): the fishing line leaves the tip of the rod as it is drawn - first person (any FOV, view bobbing, swing), third person (sneaking, riding, swing) and other players' rods - instead of vanilla's approximate place. Written to rust-graphics.txt (rod_fix=on|off); the default is off with the OpenGL renderer and on with the Vulkan one. Takes effect at the next start.");
                // VK-F: the frame rate limit and the limiter that holds it
                ui.horizontal(|ui| {
                    let mut follow = self.settings.graphics.fps_limit.is_none();
                    ui.checkbox(&mut follow, "Max FPS from the game")
                        .on_hover_text("On: the frame rate limit follows the game's own Performance option (Max FPS: none, Balanced: 120, Power saver: 35); nothing is written. Off: the slider decides (fps_limit in rust-graphics.txt). Takes effect at the next start.");
                    if follow {
                        self.settings.graphics.fps_limit = None;
                    } else {
                        let mut notch = match self.settings.graphics.fps_limit {
                            Some(0) => game::FPS_LIMIT_UNLIMITED_NOTCH,
                            Some(n) => n.clamp(*game::FPS_LIMIT_RANGE.start(), *game::FPS_LIMIT_RANGE.end()),
                            None => 120,
                        };
                        ui.add(egui::Slider::new(&mut notch, *game::FPS_LIMIT_RANGE.start()..=game::FPS_LIMIT_UNLIMITED_NOTCH).step_by(10.0).custom_formatter(|v, _| {
                            if v as u32 >= game::FPS_LIMIT_UNLIMITED_NOTCH {
                                "Unlimited".to_string()
                            } else {
                                format!("{} fps", v as u32)
                            }
                        }))
                        .on_hover_text("10 to 260 frames per second, or Unlimited at the right end. With vsync on, a limit at or above the display's refresh rate does nothing. The background cap and the title screen's 35 still apply. Takes effect at the next start.");
                        self.settings.graphics.fps_limit = Some(if notch >= game::FPS_LIMIT_UNLIMITED_NOTCH { 0 } else { notch });
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Frame limiter");
                    let g = &mut self.settings.graphics;
                    egui::ComboBox::from_id_salt("frame_limiter")
                        .selected_text(match g.frame_limiter {
                            game::FrameLimiter::Smooth => "Smooth",
                            game::FrameLimiter::Vanilla => "Vanilla",
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut g.frame_limiter, game::FrameLimiter::Smooth, "Smooth (flat frame times)");
                            ui.selectable_value(&mut g.frame_limiter, game::FrameLimiter::Vanilla, "Vanilla (Display.sync)");
                        })
                        .response
                        .on_hover_text("Smooth: absolute-deadline pacing on a high-resolution timer with a short spin at the end, like NVIDIA's or RTSS's limiter - a flat frame-time line, no pixel changes. Vanilla: the original's Thread.sleep sync (frame times wobble by several ms). frame_limiter in rust-graphics.txt. Takes effect at the next start.");
                    ui.label("waits");
                    egui::ComboBox::from_id_salt("limiter_point")
                        .selected_text(match g.limiter_point {
                            game::LimiterPoint::BeforeInput => "Before input",
                            game::LimiterPoint::AfterPresent => "After present",
                            game::LimiterPoint::BeforePresent => "Before present",
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut g.limiter_point, game::LimiterPoint::BeforePresent, "Before present (flat frame times)");
                            ui.selectable_value(&mut g.limiter_point, game::LimiterPoint::BeforeInput, "Before input (freshest input)");
                            ui.selectable_value(&mut g.limiter_point, game::LimiterPoint::AfterPresent, "After present");
                        })
                        .response
                        .on_hover_text("Where the smooth limiter waits. Before present (default): right before the buffer swap, so the swaps - what a frame-time graph shows - are evenly spaced, at the cost of input up to one frame older (RTSS's and NVIDIA's place). Before input: at the start of the frame, before the queued mouse and keyboard input is read, so the frame uses the freshest input; the frame starts are even but the swaps follow the drawing time. After present: right after the buffer swap. limiter_point in rust-graphics.txt. Takes effect at the next start.");
                });
                ui.collapsing("Particles (not vanilla; 100 % and on = vanilla)", |ui| {
                    for (i, (_, label)) in game::PARTICLE_AMOUNTS.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(*label);
                            ui.add(egui::Slider::new(&mut self.settings.graphics.particle_amounts[i], 0..=100).suffix(" %"))
                                .on_hover_text("Not vanilla: the share of the particles of this group that are kept. A dropped particle is still made, so the game's random numbers and everything else stay vanilla's; it is simply not drawn. Written to rust-graphics.txt (particle_amount_<group>=0..100). Takes effect at the next start.");
                        });
                    }
                    ui.checkbox(&mut self.settings.graphics.potion_particles, "Potion swirls of mobs and witches")
                        .on_hover_text("Not vanilla: off draws no potion swirls around mobs and witches (potion_particles=on|off). Takes effect at the next start.");
                    ui.checkbox(&mut self.settings.graphics.far_block_particles, "Block-break particles beyond 8 blocks")
                        .on_hover_text("Not vanilla: off draws no block-break or mining chips farther than 8 blocks from the camera (far_block_particles=on|off). On is vanilla. Takes effect at the next start.");
                });
                ui.collapsing("Fog (Rust client, not vanilla)", |ui| {
                    let f = &mut self.settings.graphics.fog;
                    ui.horizontal(|ui| {
                        ui.label("Fog mode");
                        let label = game::FOG_MODES.iter().find(|(k, _)| *k == f.mode).map_or(game::FOG_MODES[0].1, |(_, l)| *l);
                        egui::ComboBox::from_id_salt("fog_mode")
                            .selected_text(label)
                            .show_ui(ui, |ui| {
                                for (key, label) in game::FOG_MODES {
                                    ui.selectable_value(&mut f.mode, key.to_string(), label);
                                }
                            })
                            .response
                            .on_hover_text("Vanilla (default): the original's fog, linear from a quarter of the render distance to its end. Preset: OptiFine's Fog Start, see below. Custom curve: your own fog curve, drawn by the Vulkan renderer only (the GL renderer draws vanilla fog in this mode). Only the fog over the render distance of the overworld changes (clouds included); the fog in water, lava, under Blindness, in the Nether and in the End is the game's. fog_mode in rust-graphics.txt. Takes effect at the next start.");
                    });
                    ui.add_enabled_ui(f.mode == "preset", |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Fog start");
                            let label = game::FOG_STARTS.iter().find(|(k, _)| *k == f.start).map_or(game::FOG_STARTS[1].1, |(_, l)| *l);
                            egui::ComboBox::from_id_salt("fog_start")
                                .selected_text(label)
                                .show_ui(ui, |ui| {
                                    for (key, label) in game::FOG_STARTS {
                                        ui.selectable_value(&mut f.start, key.to_string(), label);
                                    }
                                })
                                .response
                                .on_hover_text("Preset mode, as OptiFine 1.6.4's Fog Start: where the fog begins, as a share of where it ends (the render distance). 0.8 starts late (thin fog), 0.2 starts early (the thickest fog); Off draws no fog over the render distance. Works with both renderers. fog_start in rust-graphics.txt. Takes effect at the next start.");
                        });
                    });
                    ui.add_enabled_ui(f.mode == "curve", |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Fog curve");
                            ui.add(egui::TextEdit::singleline(&mut f.curve).desired_width(260.0))
                                .on_hover_text("Vulkan renderer only. Points x:y separated by commas: x is the distance from the player as a share of the end of the render distance (0 to 1), y the fog amount (0 none, 1 full thickness). 2 to 16 points, x increasing, straight lines between them; before the first point the amount of the first, after the last that of the last. 0.25:0,1:1 is vanilla's fog; 0.5:0,0.9:0.2,1:1 is thick only near the edge. The game has a graphical editor for it: Options > Video Settings > Rust Graphics... > Fog > Edit Fog Curve... (the values come back here). fog_curve in rust-graphics.txt. Takes effect at the next start.");
                            if ui.small_button("Vanilla").on_hover_text("Reset to vanilla's linear fog (0.25:0,1:1).").clicked() {
                                f.curve = game::FOG_CURVE_DEFAULT.to_string();
                            }
                        });
                        if let Some(e) = game::fog_curve_error(&f.curve) {
                            ui.colored_label(egui::Color32::LIGHT_RED, format!("Not a valid curve ({e}); vanilla's fog curve is used instead."));
                        }
                    });
                });
                ui.collapsing("Details (Rust client)", |ui| {
                    let d = &mut self.settings.graphics.details;
                    ui.horizontal(|ui| {
                        ui.label("Fog distance");
                        ui.add(egui::Slider::new(&mut d.fog_scale_percent, game::FOG_SCALE_PERCENT_RANGE).suffix(" %"))
                            .on_hover_text("Not vanilla unless 100 %: where the fog starts and ends, as a share of the render distance's own (vanilla: starts at a quarter of it, ends at it). Below 100 the world fades out nearer, above it the fog ends beyond the loaded chunks. The fog in water, lava and under Blindness is not changed. Written to rust-graphics.txt (fog_scale). Takes effect at the next start.");
                    });
                    ui.checkbox(&mut d.sky, "Sky").on_hover_text("Off: the sky planes, the dark disc at the horizon and the sunrise glow are not drawn (the fog colour fills the background). Written to rust-graphics.txt (sky=on|off). Takes effect at the next start.");
                    ui.checkbox(&mut d.stars, "Stars").on_hover_text("Off: the night sky's stars are not drawn (stars=on|off). Takes effect at the next start.");
                    ui.checkbox(&mut d.sun_moon, "Sun and moon").on_hover_text("Off: the sun and the moon are not drawn (sun_moon=on|off). Takes effect at the next start.");
                    ui.checkbox(&mut d.clouds, "Clouds").on_hover_text("Off: the clouds are not drawn and their work is skipped, whatever the video option says (clouds=on|off). Takes effect at the next start.");
                    ui.checkbox(&mut d.animated_textures, "Animated textures").on_hover_text("Off: water, lava, fire, the nether portal, the compass and the clock keep their first frame and are not updated (a small frame-time saver) (animated_textures=on|off). Takes effect at the next start.");
                    ui.checkbox(&mut d.name_tags, "Name tags").on_hover_text("Off: the names over players and named mobs are not drawn (name_tags=on|off). Takes effect at the next start.");
                    ui.checkbox(&mut d.beacon_beam, "Beacon beam").on_hover_text("Off: the beam over an active beacon is not drawn (beacon_beam=on|off). Takes effect at the next start.");
                    ui.checkbox(&mut d.fps_overlay, "FPS counter").on_hover_text("Not vanilla: a small frames-per-second counter at the top left of the screen, in the game's own font; off by default (fps_overlay=on|off). Takes effect at the next start.");
                    let a = &mut self.settings.graphics.aa;
                    ui.horizontal(|ui| {
                        ui.label("Anti-aliasing (Vulkan)");
                        let label = game::ANTIALIASING_CHOICES.iter().find(|(k, _)| *k == a.mode).map_or(game::ANTIALIASING_CHOICES[0].1, |(_, l)| *l);
                        egui::ComboBox::from_id_salt("antialiasing")
                            .selected_text(label)
                            .show_ui(ui, |ui| {
                                for (key, label) in game::ANTIALIASING_CHOICES {
                                    ui.selectable_value(&mut a.mode, key.to_string(), label);
                                }
                            })
                            .response
                            .on_hover_text("Not vanilla (the original has none): smooths the jagged edges of the world, never the menus and the HUD. MSAA draws the world with 2, 4 or 8 samples per pixel (the graphics card's limit lowers the count; leaves, grass and glass panes get soft edges too) and costs frame time and video memory; FXAA filters the finished picture, cheap and a little soft. antialiasing in rust-graphics.txt. The OpenGL renderer ignores it. Takes effect at the next start.");
                    });
                    let m = &mut self.settings.graphics.mip;
                    ui.horizontal(|ui| {
                        ui.label("Mipmaps (Vulkan)");
                        let label = game::MIPMAP_LEVELS.iter().find(|(k, _)| *k == m.levels).map_or(game::MIPMAP_LEVELS[0].1, |(_, l)| *l);
                        egui::ComboBox::from_id_salt("mipmap_levels")
                            .selected_text(label)
                            .show_ui(ui, |ui| {
                                for (key, label) in game::MIPMAP_LEVELS {
                                    ui.selectable_value(&mut m.levels, key.to_string(), label);
                                }
                            })
                            .response
                            .on_hover_text("Not vanilla (1.6.4 has no mipmaps): the Vulkan renderer gives the terrain's texture atlas smaller copies, made tile by tile so a texture never bleeds into its neighbour and leaves and grass keep their coverage, and distant blocks use them: far ground and foliage shimmer less. Close up the pixels stay sharp. 1 to 4 levels. mipmap_levels in rust-graphics.txt. The OpenGL renderer ignores it. Takes effect at the next start.");
                    });
                    ui.add_enabled_ui(m.levels != "0", |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Anisotropic filter (Vulkan)");
                            let label = game::ANISOTROPIC_CHOICES.iter().find(|(k, _)| *k == m.anisotropic).map_or(game::ANISOTROPIC_CHOICES[0].1, |(_, l)| *l);
                            egui::ComboBox::from_id_salt("anisotropic")
                                .selected_text(label)
                                .show_ui(ui, |ui| {
                                    for (key, label) in game::ANISOTROPIC_CHOICES {
                                        ui.selectable_value(&mut m.anisotropic, key.to_string(), label);
                                    }
                                })
                                .response
                                .on_hover_text("Not vanilla: keeps ground and walls seen at a shallow angle sharp. It works on the mipmaps, so it does nothing while Mipmaps is Off. The graphics card's limit caps it. anisotropic in rust-graphics.txt. The OpenGL renderer ignores it. Takes effect at the next start.");
                        });
                    });
                });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Simulation distance");
                    ui.add(
                        egui::Slider::new(&mut self.settings.simulation_distance, game::SIMULATION_DISTANCE_RANGE).custom_formatter(|v, _| {
                            if v as u32 == game::VANILLA_SIMULATION_DISTANCE {
                                format!("Vanilla ({})", game::VANILLA_SIMULATION_DISTANCE)
                            } else {
                                format!("{} chunks", v as u32)
                            }
                        }),
                    )
                    .on_hover_text("Single-player only. Vanilla 1.6.4 has no such setting: crops, fire, ice and leaves tick within 7 chunks of the player and mobs spawn within 8 (the view distance only decides which chunks are sent). This sets the first radius; the spawn radius is one more. Not vanilla unless 7. Takes effect at the next world load (MC_SIMULATION_DISTANCE).");
                });
                ui.horizontal(|ui| {
                    ui.label("Server view distance");
                    ui.add(egui::Slider::new(&mut self.settings.server_view_distance, game::SERVER_VIEW_DISTANCE_RANGE).custom_formatter(|v, _| {
                        if v as u32 == game::VANILLA_SERVER_VIEW_DISTANCE {
                            format!("Vanilla ({})", game::VANILLA_SERVER_VIEW_DISTANCE)
                        } else {
                            format!("{} chunks", v as u32)
                        }
                    }))
                    .on_hover_text("Single-player only: how many chunks around the player the integrated server sends (vanilla 10, whatever the render distance in the game's options). Takes effect at the next world load (MC_INTEGRATED_VIEW).");
                });
                ui.checkbox(&mut self.settings.perf_layer, "Performance layer (multithreaded; same game behaviour)")
                    .on_hover_text("Off sets MC_PERF_LAYER=0 for the Rust client: chunk generation, saving and meshing then run on one thread, as in the faithful core. Takes effect at the next start.");
                ui.horizontal(|ui| {
                    ui.label("Chunk fill order");
                    ui.selectable_value(&mut self.settings.fast_chunk_fill, false, "Vanilla-like");
                    ui.selectable_value(&mut self.settings.fast_chunk_fill, true, "Fastest");
                })
                .response
                .on_hover_text("With the performance layer on, new chunks are meshed faster than they arrive. Vanilla-like keeps vanilla's order: the nearest first, what you look at first, so the world grows as a disc round you. Fastest meshes every section as its chunk arrives, which shows the server's square spiral as strips and finishes a fraction of a second sooner. The picture once filled is the same (MC_FILL_ORDER). Takes effect at the next start.");
                ui.weak("The Rust port shows the profile's skin and cape, and the selected texture pack.");
            } else {
                ui.weak("Java builds show the texture pack only; skins and capes need Mojang's skin server.");
            }

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let can_play = !client_running && self.store.find(&self.settings.profile).is_some();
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
        self.persist();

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
