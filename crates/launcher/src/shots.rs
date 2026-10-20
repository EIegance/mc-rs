//! Screenshot mode, for reviewing the launcher's look: with `MC_LAUNCHER_SHOTS=<folder>` the launcher shows each page in
//! turn, saves `<page>.png` at the normal window size and `<page>-full.png` in a window as tall as the page asks, then
//! closes. The window geometry is not remembered in this mode; nothing else differs. Each run also appends the time from
//! `main` to the first frame to `startup-ms.txt`; with `MC_LAUNCHER_STARTUP_ONLY=1` it closes right after that.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Instant;

use eframe::egui;

/// The window width and the normal height of the captures, and the suffix of the tall one.
const WIDTH: f32 = 860.0;
const HEIGHT: f32 = 640.0;
const SIZES: [&str; 2] = ["", "-full"];
/// Frames drawn after a page or size change before the capture (layout, resize, textures).
const SETTLE_FRAMES: u32 = 12;

static START: OnceLock<Instant> = OnceLock::new();

/// Called first thing in `main`: the start of the startup time.
pub fn mark_start() {
    START.get_or_init(Instant::now);
}

pub struct Shots {
    dir: PathBuf,
    first_frame_done: bool,
    /// The capture being made: page index * SIZES.len() + size index.
    step: usize,
    frames: u32,
    waiting: bool,
}

impl Shots {
    pub fn from_env() -> Option<Self> {
        let dir = PathBuf::from(std::env::var_os("MC_LAUNCHER_SHOTS")?);
        let _ = std::fs::create_dir_all(&dir);
        Some(Self { dir, first_frame_done: false, step: 0, frames: 0, waiting: false })
    }

    /// Drives the captures; returns the page (index into `pages`: name, height of the tall capture) to show this frame.
    pub fn frame(&mut self, ctx: &egui::Context, pages: &[(&str, f32)]) -> usize {
        if !self.first_frame_done {
            self.first_frame_done = true;
            let ms = START.get().map_or(0.0, |t| t.elapsed().as_secs_f64() * 1000.0);
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(self.dir.join("startup-ms.txt")) {
                let _ = writeln!(f, "{ms:.1}");
            }
            if std::env::var_os("MC_LAUNCHER_STARTUP_ONLY").is_some() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return 0;
            }
        }
        let page = (self.step / SIZES.len()).min(pages.len().saturating_sub(1));
        let suffix = SIZES[self.step % SIZES.len()];
        let size = [WIDTH, if suffix.is_empty() { HEIGHT } else { pages[page].1 }];
        let name = format!("{}{suffix}", pages[page].0);
        if self.step >= pages.len() * SIZES.len() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return page;
        }
        if self.frames == 0 {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size.into()));
        }
        let shot = ctx.input(|i| {
            i.raw.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(image) = shot.filter(|_| self.waiting) {
            let path = self.dir.join(format!("{name}.png"));
            if let Err(e) = save_png(&path, &image) {
                eprintln!("{}: {e}", path.display());
            }
            self.waiting = false;
            self.frames = 0;
            self.step += 1;
        } else if !self.waiting {
            self.frames += 1;
            if self.frames > SETTLE_FRAMES {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
                self.waiting = true;
            }
        }
        ctx.request_repaint();
        page
    }
}

fn save_png(path: &std::path::Path, image: &egui::ColorImage) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), image.size[0] as u32, image.size[1] as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(|e| e.to_string())?;
    let bytes: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_array()).collect();
    w.write_image_data(&bytes).map_err(|e| e.to_string())
}
