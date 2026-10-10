//! The Rust client of the 1.6.4 remake (`mc-client`). So far: the window, the main loop (`Minecraft.runGameLoop`
//! timing: 20 ticks per second, input handled at tick rate), and the title screen, drawn with the original-style
//! GL renderer. Resources come from the user's own `client.jar` (`--jar`).
//!
//! Usage: `mc-client --jar <client.jar> [--username NAME] [--width 854] [--height 480]`

mod font;
mod gui;
mod lang;
mod resources;
mod timer;
mod title;

use glutin::config::ConfigTemplateBuilder;
use glutin::context::{ContextApi, ContextAttributesBuilder, GlProfile, NotCurrentGlContext, PossiblyCurrentContext, Version};
use glutin::display::{GetGlDisplay, GlDisplay};
use glutin::surface::{GlSurface, Surface, SwapInterval, WindowSurface};
use glutin_winit::{DisplayBuilder, GlWindow};
use raw_window_handle::HasWindowHandle;
use render_gl::{gl, Image, Tesselator, Texture};
use std::collections::HashMap;
use std::ffi::CString;
use std::num::NonZeroU32;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Fullscreen, Window, WindowId};

/// What the GUI code needs: resources, the tesselator, the font, translations, textures, the timer and the
/// display size.
pub struct Ctx {
    pub res: resources::Resources,
    pub tess: Tesselator,
    pub font: font::TextRenderer,
    pub lang: lang::Lang,
    textures: HashMap<String, Texture>,
    pub timer: timer::TickTimer,
    pub display_width: i32,
    pub display_height: i32,
}

impl Ctx {
    /// `TextureManager.bind(Identifier)`: loaded on first use; a missing texture becomes the magenta and black
    /// "missing" checkerboard.
    pub fn bind(&mut self, path: &str) {
        if let Some(t) = self.textures.get(path) {
            t.bind();
            return;
        }
        let tex = match self.res.get(path).and_then(|b| Image::decode_png(&b)) {
            Ok(img) => Texture::upload(&img),
            Err(e) => {
                eprintln!("Failed to load texture {path}: {e}");
                let mut rgba = Vec::with_capacity(16 * 16 * 4);
                for i in 0..256 {
                    let magenta = (i / 16 < 8) == (i % 16 < 8);
                    rgba.extend_from_slice(if magenta { &[248, 0, 248, 255] } else { &[0, 0, 0, 255] });
                }
                Texture::upload(&Image { width: 16, height: 16, rgba })
            }
        };
        tex.bind();
        self.textures.insert(path.to_string(), tex);
    }
}

/// `Window` (the GUI scale): the largest scale keeping at least 320x240 (GUI scale option "auto").
fn scaled(width: i32, height: i32) -> (i32, i32, f64, f64) {
    let gui_scale = 1000;
    let mut scale = 1;
    while scale < gui_scale && width / (scale + 1) >= 320 && height / (scale + 1) >= 240 {
        scale += 1;
    }
    let sw = width as f64 / scale as f64;
    let sh = height as f64 / scale as f64;
    (sw.ceil() as i32, sh.ceil() as i32, sw, sh)
}

/// An LWJGL mouse or keyboard event, queued until the next tick (`Screen.handleInputs`).
enum Input {
    Button { x: i32, y: i32, button: i32, pressed: bool },
    Key { key: KeyCode },
}

struct Gl {
    window: Window,
    surface: Surface<WindowSurface>,
    context: PossiblyCurrentContext,
}

struct App {
    jar: std::path::PathBuf,
    size: (u32, u32),
    gl: Option<Gl>,
    ctx: Option<Ctx>,
    screen: Option<title::TitleScreen>,
    /// The cursor in LWJGL coordinates (origin bottom-left).
    mouse: (i32, i32),
    inputs: Vec<Input>,
    fullscreen: bool,
    /// `TitleScreen.RANDOM` (a static `new Random()`): seeded from the clock.
    random: mc_jvm::JavaRandom,
    /// `--screenshot <png> [--frames N]`: save the framebuffer after N frames and exit (tests, screenshot diffs).
    screenshot: Option<(std::path::PathBuf, u32)>,
    frames: u32,
}

fn clock_seed() -> i64 {
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    (n as i64) ^ 8682522807148012
}

impl App {
    /// The GL state `Minecraft.startGame` sets.
    fn init_gl_state() {
        unsafe {
            gl::Enable(gl::TEXTURE_2D);
            gl::ShadeModel(gl::SMOOTH);
            gl::ClearDepth(1.0);
            gl::Enable(gl::DEPTH_TEST);
            gl::DepthFunc(gl::LEQUAL);
            gl::Enable(gl::ALPHA_TEST);
            gl::AlphaFunc(gl::GREATER, 0.1);
            gl::CullFace(gl::BACK);
            gl::MatrixMode(gl::PROJECTION);
            gl::LoadIdentity();
            gl::MatrixMode(gl::MODELVIEW);
        }
    }

    fn open_title(&mut self) {
        let ctx = self.ctx.as_mut().unwrap();
        let mut screen = title::TitleScreen::new(ctx, &self.random);
        let (w, h, _, _) = scaled(ctx.display_width, ctx.display_height);
        screen.init(ctx, w, h);
        self.screen = Some(screen);
    }

    /// `Minecraft.resize`: the screen is initialised again for the new scaled size.
    fn resized(&mut self, width: u32, height: u32) {
        let (Some(ctx), Some(g)) = (self.ctx.as_mut(), self.gl.as_ref()) else { return };
        let (w, h) = (width.max(1), height.max(1));
        g.surface.resize(&g.context, NonZeroU32::new(w).unwrap(), NonZeroU32::new(h).unwrap());
        ctx.display_width = w as i32;
        ctx.display_height = h as i32;
        let (sw, sh, _, _) = scaled(ctx.display_width, ctx.display_height);
        if let Some(s) = self.screen.as_mut() {
            s.init(ctx, sw, sh);
        }
    }

    /// One tick of `Minecraft.tick()` with a screen open: `screen.handleInputs()`, then `screen.tick()`.
    fn tick(&mut self, event_loop: &ActiveEventLoop) {
        let ctx = self.ctx.as_mut().unwrap();
        let (sw, sh, _, _) = scaled(ctx.display_width, ctx.display_height);
        let (dw, dh) = (ctx.display_width, ctx.display_height);
        for input in std::mem::take(&mut self.inputs) {
            match input {
                Input::Button { x, y, button, pressed } => {
                    // Screen.handleMouse: scaled coordinates
                    let mx = x * sw / dw;
                    let my = sh - y * sh / dh - 1;
                    if pressed {
                        let ids = self.screen.as_mut().map(|s| s.mouse_clicked(mx, my, button)).unwrap_or_default();
                        for id in ids {
                            match id {
                                4 => event_loop.exit(),
                                0 => eprintln!("[client] Options... is not ported yet"),
                                5 => eprintln!("[client] Language is not ported yet"),
                                1 => eprintln!("[client] Singleplayer is not ported yet"),
                                2 => eprintln!("[client] Multiplayer is not ported yet"),
                                _ => {}
                            }
                        }
                    }
                }
                Input::Key { key } => {
                    if key == KeyCode::F11 {
                        // Minecraft.toggleFullscreen (borderless here)
                        self.fullscreen = !self.fullscreen;
                        let g = self.gl.as_ref().unwrap();
                        g.window.set_fullscreen(if self.fullscreen { Some(Fullscreen::Borderless(None)) } else { None });
                    }
                    // TitleScreen.keyPressed does nothing (Escape included)
                }
            }
        }
        if let Some(s) = self.screen.as_mut() {
            s.tick();
        }
    }

    /// `runGameLoop`: advance the timer, run the ticks, render (`GameRenderer.render` without a world), swap.
    fn frame(&mut self, event_loop: &ActiveEventLoop) {
        let ticks = {
            let ctx = self.ctx.as_mut().unwrap();
            ctx.timer.advance();
            ctx.timer.ticks_this_frame
        };
        for _ in 0..ticks {
            self.tick(event_loop);
        }
        let ctx = self.ctx.as_mut().unwrap();
        let partial = ctx.timer.partial_tick;
        let (dw, dh) = (ctx.display_width, ctx.display_height);
        let (sw, sh, sw_f, sh_f) = scaled(dw, dh);
        let mouse_x = self.mouse.0 * sw / dw;
        let mouse_y = sh - self.mouse.1 * sh / dh - 1;
        unsafe {
            gl::PushMatrix();
            gl::Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
            gl::Enable(gl::TEXTURE_2D);
            // GameRenderer.render, no world
            gl::Viewport(0, 0, dw, dh);
            gl::MatrixMode(gl::PROJECTION);
            gl::LoadIdentity();
            gl::MatrixMode(gl::MODELVIEW);
            gl::LoadIdentity();
            // setupGuiState
            gl::Clear(gl::DEPTH_BUFFER_BIT);
            gl::MatrixMode(gl::PROJECTION);
            gl::LoadIdentity();
            gl::Ortho(0.0, sw_f, sh_f, 0.0, 1000.0, 3000.0);
            gl::MatrixMode(gl::MODELVIEW);
            gl::LoadIdentity();
            gl::Translatef(0.0, 0.0, -2000.0);
            // screen != null
            gl::Clear(gl::DEPTH_BUFFER_BIT);
        }
        if let Some(s) = self.screen.as_mut() {
            s.render(ctx, mouse_x, mouse_y, partial);
        }
        unsafe {
            gl::PopMatrix();
            gl::Flush();
        }
        self.frames += 1;
        if let Some((path, after)) = self.screenshot.clone() {
            if self.frames >= after {
                save_screenshot(&path, dw, dh);
                event_loop.exit();
                return;
            }
        }
        let g = self.gl.as_ref().unwrap();
        let _ = g.surface.swap_buffers(&g.context);
    }
}

/// Reads the back buffer (bottom-up rows) and writes it as an RGB PNG.
fn save_screenshot(path: &std::path::Path, w: i32, h: i32) {
    let mut px = vec![0u8; (w * h * 3) as usize];
    unsafe {
        gl::PixelStorei(gl::PACK_ALIGNMENT, 1);
        gl::ReadPixels(0, 0, w, h, gl::RGB, gl::UNSIGNED_BYTE, px.as_mut_ptr() as *mut _);
    }
    let mut flipped = Vec::with_capacity(px.len());
    for row in (0..h).rev() {
        flipped.extend_from_slice(&px[(row * w * 3) as usize..((row + 1) * w * 3) as usize]);
    }
    let file = std::fs::File::create(path).unwrap_or_else(|e| fatal(&format!("{}: {e}", path.display())));
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().unwrap();
    writer.write_image_data(&flipped).unwrap();
    eprintln!("mc-client: screenshot saved to {}", path.display());
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gl.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("Minecraft 1.6.4")
            .with_inner_size(winit::dpi::PhysicalSize::new(self.size.0, self.size.1));
        let template = ConfigTemplateBuilder::new().with_depth_size(24).with_alpha_size(8);
        let (window, config) = DisplayBuilder::new()
            .with_window_attributes(Some(attrs))
            .build(event_loop, template, |mut configs| configs.next().expect("no OpenGL config"))
            .unwrap_or_else(|e| fatal(&format!("could not create the window: {e}")));
        let window = window.unwrap_or_else(|| fatal("no window"));
        let raw = window.window_handle().expect("window handle").as_raw();
        let display = config.display();
        let attributes = ContextAttributesBuilder::new()
            .with_profile(GlProfile::Compatibility)
            .with_context_api(ContextApi::OpenGl(Some(Version::new(2, 1))))
            .build(Some(raw));
        let context = unsafe { display.create_context(&config, &attributes) }
            .unwrap_or_else(|e| fatal(&format!("could not create an OpenGL 2.1 context: {e}")));
        let surface_attrs = window.build_surface_attributes(Default::default()).expect("surface attributes");
        let surface = unsafe { display.create_window_surface(&config, &surface_attrs) }.expect("surface");
        let context = context.make_current(&surface).expect("make current");
        let _ = surface.set_swap_interval(&context, SwapInterval::Wait(NonZeroU32::new(1).unwrap()));
        render_gl::load(|s| {
            let c = CString::new(s).unwrap();
            display.get_proc_address(&c) as *const _
        });
        Self::init_gl_state();
        let size = window.inner_size();
        let mut res = resources::Resources::open(&self.jar).unwrap_or_else(|e| fatal(&e));
        let font = font::TextRenderer::new(&mut res, clock_seed()).unwrap_or_else(|e| fatal(&e));
        let lang = lang::Lang::load(&res.get("lang/en_US.lang").unwrap_or_default());
        self.ctx = Some(Ctx {
            res,
            tess: Tesselator::new(),
            font,
            lang,
            textures: HashMap::new(),
            timer: timer::TickTimer::new(20.0),
            display_width: size.width.max(1) as i32,
            display_height: size.height.max(1) as i32,
        });
        self.gl = Some(Gl { window, surface, context });
        self.open_title();
        event_loop.set_control_flow(ControlFlow::Poll);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => self.resized(size.width, size.height),
            WindowEvent::CursorMoved { position, .. } => {
                let h = self.ctx.as_ref().map_or(1, |c| c.display_height);
                self.mouse = (position.x as i32, h - 1 - position.y as i32);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let b = match button {
                    MouseButton::Left => 0,
                    MouseButton::Right => 1,
                    MouseButton::Middle => 2,
                    _ => return,
                };
                self.inputs.push(Input::Button { x: self.mouse.0, y: self.mouse.1, button: b, pressed: state == ElementState::Pressed });
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed && !event.repeat {
                    if let PhysicalKey::Code(key) = event.physical_key {
                        self.inputs.push(Input::Key { key });
                    }
                }
            }
            WindowEvent::RedrawRequested => self.frame(event_loop),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(g) = self.gl.as_ref() {
            g.window.request_redraw();
        }
    }
}

fn fatal(msg: &str) -> ! {
    eprintln!("mc-client: {msg}");
    std::process::exit(1);
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let jar = arg("--jar").unwrap_or_else(|| fatal("usage: mc-client --jar <client.jar> [--username NAME] [--width W] [--height H]"));
    let width = arg("--width").and_then(|s| s.parse().ok()).unwrap_or(854);
    let height = arg("--height").and_then(|s| s.parse().ok()).unwrap_or(480);
    let event_loop = EventLoop::new().unwrap_or_else(|e| fatal(&e.to_string()));
    let mut app = App {
        jar: jar.into(),
        size: (width, height),
        gl: None,
        ctx: None,
        screen: None,
        mouse: (0, 0),
        inputs: Vec::new(),
        fullscreen: false,
        random: mc_jvm::JavaRandom::new(clock_seed()),
        screenshot: arg("--screenshot").map(|p| (p.into(), arg("--frames").and_then(|s| s.parse().ok()).unwrap_or(60))),
        frames: 0,
    };
    if let Err(e) = event_loop.run_app(&mut app) {
        fatal(&e.to_string());
    }
}
