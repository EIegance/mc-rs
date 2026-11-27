//! The studio's window (ST-VK): a winit event loop that runs egui and paints it with the Vulkan host of `render_vk::studio` (replaces eframe and its OpenGL).
//!
//! `egui_winit` turns the window's events into egui input and the platform output (cursor, clipboard) back into window calls; each frame the app's
//! `ui` runs inside `Context::run_ui`, egui's output is tessellated and converted to the plain data the host takes ([`convert`]), and the renderer's frame
//! (`begin_frame` ... `end_frame`) records it. Nothing is redrawn while nothing changes: the loop sleeps until an event, a requested repaint or the repaint
//! delay egui reports. The UI state that outlives a session lives in a small key/value file ([`Storage`]).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{epaint::Primitive, ViewportCommand, ViewportEvent, ViewportId};
use render_vk::studio::{FrameWork, StudioGpu, TexSet, UiDraw, UiFrame, UiVertex, ViewportReq, VIEW_KEY_BASE};
use render_vk::{PresentWant, Renderer, RendererOptions};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use winit::window::{Window, WindowId};

use crate::vk3d::ViewCallback;

// ------------------------------------------------------------------ the session file

/// The strings the app keeps between sessions (the former eframe storage).
#[derive(Default, Debug, Clone, PartialEq)]
pub struct Storage {
    map: HashMap<String, String>,
}

impl Storage {
    pub fn get_string(&self, key: &str) -> Option<String> {
        self.map.get(key).cloned()
    }

    pub fn set_string(&mut self, key: &str, value: String) {
        self.map.insert(key.to_string(), value);
    }

    /// `key<TAB>value` per line, the value with `\`, newline and tab escaped.
    pub fn to_text(&self) -> String {
        let mut keys: Vec<&String> = self.map.keys().collect();
        keys.sort();
        let mut out = String::new();
        for k in keys {
            let v = self.map[k].replace('\\', "\\\\").replace('\n', "\\n").replace('\t', "\\t").replace('\r', "\\r");
            out.push_str(&format!("{k}\t{v}\n"));
        }
        out
    }

    pub fn from_text(text: &str) -> Storage {
        let mut map = HashMap::new();
        for line in text.lines() {
            let Some((k, v)) = line.split_once('\t') else { continue };
            let mut value = String::new();
            let mut chars = v.chars();
            while let Some(c) = chars.next() {
                if c != '\\' {
                    value.push(c);
                    continue;
                }
                match chars.next() {
                    Some('n') => value.push('\n'),
                    Some('t') => value.push('\t'),
                    Some('r') => value.push('\r'),
                    Some(other) => value.push(other),
                    None => {}
                }
            }
            map.insert(k.to_string(), value);
        }
        Storage { map }
    }

    /// Where the file lives: next to the other per-user data of the program.
    pub fn path() -> Option<PathBuf> {
        let base = std::env::var_os("APPDATA").map(PathBuf::from).or_else(|| std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from)).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
        Some(base.join("mc-world-studio").join("state.txt"))
    }

    pub fn load() -> Storage {
        Self::path().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| Self::from_text(&t)).unwrap_or_default()
    }

    pub fn save(&self) {
        if let Some(p) = Self::path() {
            if let Some(dir) = p.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(p, self.to_text());
        }
    }
}

// ------------------------------------------------------------------ frame errors

/// What a failed frame leads to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameErrorAction {
    /// Log it; the next frame may work.
    Log,
    /// The GPU is gone for good: keep the work as a draft, say so, and exit.
    SaveAndExit,
}

/// S2: a lost device cannot draw again, so the Studio saves a draft and exits; every other error is only logged.
pub fn frame_error_action(device_lost: bool) -> FrameErrorAction {
    if device_lost {
        FrameErrorAction::SaveAndExit
    } else {
        FrameErrorAction::Log
    }
}

// ------------------------------------------------------------------ the app

/// What the window runs.
pub trait StudioApp {
    /// One frame of the UI.
    fn ui(&mut self, ui: &mut egui::Ui);
    /// Called now and then and at the end: put what outlives the session into `storage`.
    fn save(&mut self, storage: &mut Storage);
    /// S2: the GPU is lost and the window is about to close: write the work as a recovery draft; `true` when something was kept.
    fn emergency_save(&mut self) -> bool {
        false
    }
    /// Input the hooks of the screenshot runs add.
    fn raw_input_hook(&mut self, _ctx: &egui::Context, _raw_input: &mut egui::RawInput) {}
}

// ------------------------------------------------------------------ egui output -> the host's plain data

fn texture_key(id: egui::TextureId) -> u64 {
    match id {
        egui::TextureId::Managed(n) => n,
        egui::TextureId::User(n) => n | (1 << 61),
    }
}

/// egui's tessellated output as the host's frame: the meshes, the texture changes and the 3D views the paint callbacks asked for.
pub fn convert(ctx: &egui::Context, full: &mut egui::FullOutput) -> FrameWork {
    let ppp = full.pixels_per_point;
    let screen = ctx.content_rect();
    let mut ui = UiFrame { pixels_per_point: ppp, size_points: [screen.width(), screen.height()], ..UiFrame::default() };
    for (id, deltas) in &full.textures_delta.set {
        for delta in deltas {
            let egui::ImageData::Color(img) = &delta.image;
            let rgba: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
            ui.tex_sets.push(TexSet {
                id: texture_key(*id),
                pos: delta.pos.map(|p| [p[0] as u32, p[1] as u32]),
                size: [img.width() as u32, img.height() as u32],
                rgba,
                linear: delta.options.magnification == egui::TextureFilter::Linear,
            });
        }
    }
    ui.tex_frees = full.textures_delta.free.iter().map(|id| texture_key(*id)).collect();
    let shapes = std::mem::take(&mut full.shapes);
    let mut views: Vec<ViewportReq> = Vec::new();
    for prim in ctx.tessellate(shapes, ppp) {
        let clip = [prim.clip_rect.min.x, prim.clip_rect.min.y, prim.clip_rect.max.x, prim.clip_rect.max.y];
        match prim.primitive {
            Primitive::Mesh(mesh) => {
                if mesh.indices.is_empty() {
                    continue;
                }
                let base = ui.vertices.len() as u32;
                ui.vertices.extend(mesh.vertices.iter().map(|v| UiVertex { pos: [v.pos.x, v.pos.y], uv: [v.uv.x, v.uv.y], color: v.color.to_array() }));
                let start = ui.indices.len() as u32;
                ui.indices.extend(mesh.indices.iter().map(|i| i + base));
                ui.draws.push(UiDraw { clip, texture: texture_key(mesh.texture_id), index_start: start, index_count: mesh.indices.len() as u32 });
            }
            Primitive::Callback(cb) => {
                let Some(view) = cb.callback.downcast_ref::<ViewCallback>() else { continue };
                let key = VIEW_KEY_BASE + view.id;
                let (w, h) = ((cb.rect.width() * ppp).round().max(1.0) as u32, (cb.rect.height() * ppp).round().max(1.0) as u32);
                if views.iter().any(|v| v.key == key) {
                    continue;
                }
                views.push(ViewportReq { key, size: [w, h], queue: view.queue.clone(), params: view.params.clone() });
                let r = cb.rect;
                let white = [255u8; 4];
                let base = ui.vertices.len() as u32;
                ui.vertices.extend([(r.min.x, r.min.y, 0.0, 0.0), (r.max.x, r.min.y, 1.0, 0.0), (r.max.x, r.max.y, 1.0, 1.0), (r.min.x, r.max.y, 0.0, 1.0)].map(|(x, y, u, v)| UiVertex { pos: [x, y], uv: [u, v], color: white }));
                let start = ui.indices.len() as u32;
                ui.indices.extend([0, 1, 2, 0, 2, 3].map(|i| i + base));
                ui.draws.push(UiDraw { clip, texture: key, index_start: start, index_count: 6 });
            }
        }
    }
    FrameWork { ui, views, clear: [0.07, 0.075, 0.09, 1.0] }
}

// ------------------------------------------------------------------ the window loop

enum UserEvent {
    Repaint(Duration),
}

struct Running {
    // (the renderer goes before the window: it holds the surface)
    renderer: Renderer,
    gpu: Arc<StudioGpu>,
    state: egui_winit::State,
    window: Window,
    app: Box<dyn StudioApp>,
    viewport_info: egui::ViewportInfo,
    first_frame: bool,
    screenshot: Option<egui::UserData>,
    last_save: Instant,
    frames: Frames,
}

/// MC_STUDIO_GPU_TIME / MC_STUDIO_FRAMELOG: GPU and host timings, one line a second on stderr.
struct Frames {
    on: bool,
    since: Instant,
    n: u64,
    ui_us: u64,
    gpu_us: u64,
}

type MakeApp = Box<dyn FnOnce(&egui::Context, &Storage) -> Box<dyn StudioApp>>;

struct Host {
    ctx: egui::Context,
    viewport: egui::ViewportBuilder,
    storage: Storage,
    make: Option<MakeApp>,
    running: Option<Running>,
    next_repaint: Option<Instant>,
    failed: Option<String>,
}

/// Runs the studio window until it closes. `fresh`: ignore the session file (the screenshot runs start from the defaults).
pub fn run(viewport: egui::ViewportBuilder, fresh: bool, make: impl FnOnce(&egui::Context, &Storage) -> Box<dyn StudioApp> + 'static) -> Result<(), String> {
    let event_loop = EventLoop::<UserEvent>::with_user_event().build().map_err(|e| format!("the window system: {e}"))?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let ctx = egui::Context::default();
    let proxy: EventLoopProxy<UserEvent> = event_loop.create_proxy();
    ctx.set_request_repaint_callback(move |info| {
        let _ = proxy.send_event(UserEvent::Repaint(info.delay));
    });
    let storage = if fresh { Storage::default() } else { Storage::load() };
    let mut host = Host { ctx, viewport, storage, make: Some(Box::new(make)), running: None, next_repaint: None, failed: None };
    event_loop.run_app(&mut host).map_err(|e| format!("the window loop: {e}"))?;
    match host.failed {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

impl Host {
    fn start(&mut self, el: &ActiveEventLoop) -> Result<Running, String> {
        let window = egui_winit::create_window(&self.ctx, el, &self.viewport).map_err(|e| format!("could not create the window: {e}"))?;
        let size = window.inner_size();
        let display = window.display_handle().map_err(|e| format!("display handle: {e}"))?.as_raw();
        let handle = window.window_handle().map_err(|e| format!("window handle: {e}"))?.as_raw();
        let timing = std::env::var_os("MC_STUDIO_GPU_TIME").is_some() || std::env::var_os("MC_STUDIO_FRAMELOG").is_some_and(|v| v != "0" && !v.is_empty());
        let want = if std::env::var_os("MC_STUDIO_UNCAPPED").is_some() { PresentWant::Uncapped } else { PresentWant::Vsync };
        let options = RendererOptions { validation: std::env::var_os("MC_STUDIO_VK_VALIDATION").is_some(), gpu_timer: timing, want, hdr: false };
        let mut renderer = Renderer::new_windowed(display, handle, (size.width.max(1), size.height.max(1)), &options).map_err(|e| format!("Vulkan is not available: {e}"))?;
        let gpu = StudioGpu::new(renderer.device(), renderer.frames_in_flight()).map_err(|e| format!("the Vulkan renderer: {e}"))?;
        renderer.set_client(gpu.clone());
        let state = egui_winit::State::new(self.ctx.clone(), ViewportId::ROOT, &window, Some(window.scale_factor() as f32), window.theme(), None);
        let make = self.make.take().ok_or("the app was made already")?;
        let app = make(&self.ctx, &self.storage);
        Ok(Running {
            renderer,
            gpu,
            state,
            window,
            app,
            viewport_info: egui::ViewportInfo::default(),
            first_frame: true,
            screenshot: None,
            last_save: Instant::now(),
            frames: Frames { on: timing, since: Instant::now(), n: 0, ui_us: 0, gpu_us: 0 },
        })
    }

    fn redraw(&mut self, el: &ActiveEventLoop) {
        let Some(r) = self.running.as_mut() else { return };
        let size = r.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        let started = Instant::now();
        egui_winit::update_viewport_info(&mut r.viewport_info, &self.ctx, &r.window, r.first_frame);
        let mut raw = r.state.take_egui_input(&r.window);
        raw.viewports.insert(ViewportId::ROOT, r.viewport_info.clone());
        r.viewport_info.events.clear();
        r.app.raw_input_hook(&self.ctx, &mut raw);
        let close_requested = raw.viewport().close_requested();
        let app = &mut r.app;
        let mut full = self.ctx.run_ui(raw, |ui| app.ui(ui));
        r.state.handle_platform_output(&r.window, std::mem::take(&mut full.platform_output));
        let out = full.viewport_output.get(&ViewportId::ROOT);
        let delay = out.map_or(Duration::MAX, |o| o.repaint_delay);
        let commands: Vec<ViewportCommand> = out.map(|o| o.commands.clone()).unwrap_or_default();
        let mut actions = Vec::new();
        egui_winit::process_viewport_commands(&self.ctx, &mut r.viewport_info, commands.iter().cloned(), &r.window, &mut actions);
        let mut close = commands.contains(&ViewportCommand::Close);
        let mut device_lost = false;
        if close_requested && !commands.contains(&ViewportCommand::CancelClose) {
            close = true;
        }
        for a in actions {
            match a {
                egui_winit::ActionRequested::Screenshot(data) => r.screenshot = Some(data),
                egui_winit::ActionRequested::Cut => r.state.egui_input_mut().events.push(egui::Event::Cut),
                egui_winit::ActionRequested::Copy => r.state.egui_input_mut().events.push(egui::Event::Copy),
                egui_winit::ActionRequested::Paste => {
                    if let Some(text) = r.state.clipboard_text() {
                        let text = text.replace("\r\n", "\n");
                        if !text.is_empty() {
                            r.state.egui_input_mut().events.push(egui::Event::Paste(text));
                        }
                    }
                }
            }
        }
        let work = convert(&self.ctx, &mut full);
        let ui_us = started.elapsed().as_micros() as u64;
        r.gpu.submit(work);
        match r.renderer.begin_frame() {
            Ok(true) => {
                if let Some(data) = r.screenshot.take() {
                    match r.renderer.read_frame() {
                        Ok(f) => {
                            let image = egui::ColorImage::from_rgba_unmultiplied([f.width as usize, f.height as usize], &f.rgba);
                            r.state.egui_input_mut().events.push(egui::Event::Screenshot { viewport_id: ViewportId::ROOT, user_data: data, image: Arc::new(image) });
                            // the screenshot run reads the event on the next frame
                            self.ctx.request_repaint();
                        }
                        Err(e) => eprintln!("screenshot: {e}"),
                    }
                }
                if let Err(e) = r.renderer.end_frame() {
                    eprintln!("present: {e}");
                    device_lost |= frame_error_action(e.is_device_lost()) == FrameErrorAction::SaveAndExit;
                }
            }
            Ok(false) => {}
            Err(e) => {
                eprintln!("frame: {e}");
                device_lost |= frame_error_action(e.is_device_lost()) == FrameErrorAction::SaveAndExit;
            }
        }
        if device_lost {
            let kept = r.app.emergency_save();
            let text = if kept {
                "The graphics card stopped answering, so World Studio has to close. Your unsaved work was kept as a recovery draft: start World Studio again and press Restore."
            } else {
                "The graphics card stopped answering, so World Studio has to close. There was no unsaved work to keep."
            };
            rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title("World Studio").set_description(text).show();
            self.finish(el);
            return;
        }
        if let Some(e) = r.gpu.take_error() {
            eprintln!("studio renderer: {e}");
        }
        r.first_frame = false;
        if r.frames.on {
            r.frames.n += 1;
            r.frames.ui_us += ui_us;
            r.frames.gpu_us += r.renderer.take_gpu_us();
            if r.frames.since.elapsed() >= Duration::from_secs(1) {
                let (n, rec) = (r.frames.n.max(1), r.gpu.take_stats());
                eprintln!(
                    "vk-host: {} frames, ui {:.2} ms, record {:.2} ms, gpu {:.2} ms per frame",
                    r.frames.n,
                    r.frames.ui_us as f64 / n as f64 / 1000.0,
                    rec.record_us as f64 / rec.frames.max(1) as f64 / 1000.0,
                    r.frames.gpu_us as f64 / n as f64 / 1000.0
                );
                r.frames = Frames { on: true, since: Instant::now(), n: 0, ui_us: 0, gpu_us: 0 };
            }
        }
        if r.last_save.elapsed() > Duration::from_secs(30) {
            r.last_save = Instant::now();
            r.app.save(&mut self.storage);
            self.storage.save();
        }
        if close {
            self.finish(el);
            return;
        }
        if delay.is_zero() {
            r.window.request_redraw();
        } else if delay != Duration::MAX {
            let at = Instant::now() + delay;
            self.next_repaint = Some(self.next_repaint.map_or(at, |n| n.min(at)));
        }
    }

    fn finish(&mut self, el: &ActiveEventLoop) {
        if let Some(r) = self.running.as_mut() {
            r.app.save(&mut self.storage);
            self.storage.save();
        }
        // (the app and the renderer go before the window)
        self.running = None;
        el.exit();
    }
}

impl ApplicationHandler<UserEvent> for Host {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.running.is_some() || self.failed.is_some() {
            return;
        }
        match self.start(el) {
            Ok(r) => {
                r.window.request_redraw();
                self.running = Some(r);
            }
            Err(e) => {
                eprintln!("{e}");
                let _ = rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title("World Studio").set_description(format!("The World Studio draws with Vulkan and could not start it.\n\n{e}")).show();
                self.failed = Some(e);
                el.exit();
            }
        }
    }

    fn user_event(&mut self, _el: &ActiveEventLoop, ev: UserEvent) {
        let UserEvent::Repaint(delay) = ev;
        let Some(r) = self.running.as_ref() else { return };
        if delay.is_zero() {
            r.window.request_redraw();
        } else if delay != Duration::MAX {
            let at = Instant::now() + delay;
            self.next_repaint = Some(self.next_repaint.map_or(at, |n| n.min(at)));
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if matches!(event, WindowEvent::RedrawRequested) {
            self.redraw(el);
            return;
        }
        let Some(r) = self.running.as_mut() else { return };
        match &event {
            WindowEvent::CloseRequested => r.viewport_info.events.push(ViewportEvent::Close),
            WindowEvent::Resized(s) if s.width > 0 && s.height > 0 => r.renderer.resize(s.width, s.height),
            _ => {}
        }
        let resp = r.state.on_window_event(&r.window, &event);
        if resp.repaint || matches!(event, WindowEvent::CloseRequested) {
            r.window.request_redraw();
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let Some(r) = self.running.as_ref() else { return };
        match self.next_repaint {
            Some(at) if at <= Instant::now() => {
                self.next_repaint = None;
                r.window.request_redraw();
                el.set_control_flow(ControlFlow::Wait);
            }
            Some(at) => el.set_control_flow(ControlFlow::WaitUntil(at)),
            None => el.set_control_flow(ControlFlow::Wait),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// S2: a lost GPU saves and exits; other frame errors are logged.
    #[test]
    fn a_lost_device_saves_and_exits() {
        assert_eq!(frame_error_action(true), FrameErrorAction::SaveAndExit);
        assert_eq!(frame_error_action(false), FrameErrorAction::Log);
    }

    #[test]
    fn the_session_file_round_trips_every_value() {
        let mut s = Storage::default();
        s.set_string("plain", "a=b;c".into());
        s.set_string("lines", "one\ntwo\r\nthree\tTab \\ slash".into());
        s.set_string("empty", String::new());
        let back = Storage::from_text(&s.to_text());
        assert_eq!(back, s);
        // a broken line is skipped
        let t = Storage::from_text("no tab here\nkey\tvalue\n");
        assert_eq!(t.get_string("key").as_deref(), Some("value"));
        assert_eq!(t.get_string("no tab here"), None);
    }

    #[test]
    fn the_egui_output_becomes_flat_meshes_textures_and_views() {
        let ctx = egui::Context::default();
        let queue_owner = crate::vk3d::Renderer::new();
        let mut full = ctx.run_ui(egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(300.0, 200.0))), ..Default::default() }, |ui| {
            ui.label("hello");
            let (rect, _) = ui.allocate_exact_size(egui::vec2(100.0, 50.0), egui::Sense::hover());
            let cam = crate::camera::Camera::framing(crate::camera::CamMode::Orbit, 256.0);
            let params = crate::vk3d::FrameParams::with_far(&cam, 2.0, (0, 0), crate::vk3d::ViewLook::default(), false, false, 0.0);
            ui.painter().add(queue_owner.callback(rect, params));
        });
        let work = convert(&ctx, &mut full);
        // the first frame sets the font texture
        assert!(!work.ui.tex_sets.is_empty());
        let font = &work.ui.tex_sets[0];
        assert_eq!(font.rgba.len(), font.size[0] as usize * font.size[1] as usize * 4);
        // the label's glyph mesh and the view's quad; indices point into the flat vertex array
        assert!(!work.ui.draws.is_empty());
        assert!(work.ui.indices.iter().all(|i| (*i as usize) < work.ui.vertices.len()));
        assert_eq!(work.views.len(), 1);
        assert_eq!(work.views[0].size, [100, 50]);
        let quad = work.ui.draws.iter().find(|d| d.texture >= VIEW_KEY_BASE).expect("the view's quad");
        assert_eq!(quad.texture, work.views[0].key);
        assert_eq!(quad.index_count, 6);
        // the draws cover the index buffer without overlap
        let mut end = 0;
        for d in &work.ui.draws {
            assert_eq!(d.index_start, end);
            end += d.index_count;
        }
        assert_eq!(end as usize, work.ui.indices.len());
    }
}
