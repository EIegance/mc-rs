//! RM-9: a test control channel for the real window (MC_MANAGER_CTL=<dir>), so an agent can click through the Manager without focus, keyboard or
//! mouse of the user's PC. The program polls `<dir>/cmd.txt`; every command becomes egui input events (the window need not be in front).
//!
//! Commands, one per line (coordinates in egui points, the window's top-left is 0 0; `ppp` in `ctl.log` converts screenshot pixels):
//! `click X Y` / `rclick X Y` / `dclick X Y` / `move X Y` / `text STRING` / `key [ctrl+|shift+]NAME` / `scroll X Y DY` / `wait SECONDS` /
//! `shot NAME` (writes `<dir>/NAME.png`) / `quit`. When the file is finished it is deleted and `<dir>/done` appears.
//! `<dir>/pick.txt` answers the next native file dialog (one path per line, consumed one at a time).

use eframe::egui;
use std::collections::VecDeque;
use std::path::PathBuf;

#[derive(Debug, Clone)]
enum Cmd {
    Click(egui::Pos2, egui::PointerButton, bool),
    Move(egui::Pos2),
    Text(String),
    Key(egui::Key, egui::Modifiers),
    Scroll(egui::Pos2, f32),
    Wait(f64),
    Shot(String),
    Quit,
}

pub struct Ctl {
    dir: PathBuf,
    queue: VecDeque<Cmd>,
    /// A click is two frames (press, release); a double click four.
    release: Vec<(egui::Pos2, egui::PointerButton)>,
    wait_until: f64,
    shot: Option<String>,
    shot_requested: bool,
    announced: bool,
    wrote_ppp: bool,
}

/// The control directory, when the window is under test.
pub fn dir() -> Option<PathBuf> {
    std::env::var_os("MC_MANAGER_CTL").map(PathBuf::from)
}

impl Ctl {
    pub fn from_env() -> Option<Ctl> {
        let dir = dir()?;
        let _ = std::fs::create_dir_all(&dir);
        Some(Ctl { dir, queue: VecDeque::new(), release: Vec::new(), wait_until: 0.0, shot: None, shot_requested: false, announced: false, wrote_ppp: false })
    }

    fn log(&self, s: &str) {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(self.dir.join("ctl.log")) {
            let _ = writeln!(f, "{s}");
        }
    }

    fn load(&mut self) {
        let p = self.dir.join("cmd.txt");
        let Ok(text) = std::fs::read_to_string(&p) else { return };
        let _ = std::fs::remove_file(&p);
        let _ = std::fs::remove_file(self.dir.join("done"));
        self.announced = false;
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            match parse(line) {
                Some(c) => self.queue.push_back(c),
                None => self.log(&format!("bad command: {line}")),
            }
        }
    }

    /// Called from `App::raw_input_hook`: turns the next command into events for this frame.
    pub fn inject(&mut self, raw: &mut egui::RawInput) {
        let now = raw.time.unwrap_or(0.0);
        let mods = egui::Modifiers::NONE;
        // the release half of a click
        for (pos, button) in self.release.drain(..) {
            raw.events.push(egui::Event::PointerButton { pos, button, pressed: false, modifiers: mods });
        }
        if self.queue.is_empty() && self.shot.is_none() {
            self.load();
        }
        if now < self.wait_until || self.shot.is_some() {
            return;
        }
        let Some(cmd) = self.queue.pop_front() else {
            if !self.announced {
                self.announced = true;
                let _ = std::fs::write(self.dir.join("done"), "ok");
            }
            return;
        };
        match cmd {
            Cmd::Move(p) => raw.events.push(egui::Event::PointerMoved(p)),
            Cmd::Click(p, button, double) => {
                raw.events.push(egui::Event::PointerMoved(p));
                raw.events.push(egui::Event::PointerButton { pos: p, button, pressed: true, modifiers: mods });
                self.release.push((p, button));
                if double {
                    // press / release again two frames later
                    self.queue.push_front(Cmd::Click(p, button, false));
                    self.queue.push_front(Cmd::Wait(0.05));
                }
                self.wait_until = now + 0.06;
            }
            Cmd::Text(s) => raw.events.push(egui::Event::Text(s)),
            Cmd::Key(key, modifiers) => {
                raw.modifiers = modifiers;
                raw.events.push(egui::Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers });
                raw.events.push(egui::Event::Key { key, physical_key: Some(key), pressed: false, repeat: false, modifiers });
                self.wait_until = now + 0.06;
            }
            Cmd::Scroll(p, dy) => {
                raw.events.push(egui::Event::PointerMoved(p));
                raw.events.push(egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, dy), modifiers: mods });
                self.wait_until = now + 0.1;
            }
            Cmd::Wait(s) => self.wait_until = now + s,
            Cmd::Shot(name) => {
                self.shot = Some(name);
                self.shot_requested = false;
            }
            Cmd::Quit => {
                self.log("quit");
                std::process::exit(0);
            }
        }
    }

    /// Called every frame from `App::ui`: keeps the window repainting and takes the screenshot a `shot` command asked for.
    pub fn frame(&mut self, ctx: &egui::Context) {
        ctx.request_repaint_after(std::time::Duration::from_millis(60));
        if !self.wrote_ppp {
            self.wrote_ppp = true;
            let (ppp, size) = ctx.input(|i| (i.pixels_per_point(), i.content_rect().size()));
            self.log(&format!("ppp {ppp} size {} {}", size.x, size.y));
        }
        let Some(name) = self.shot.clone() else { return };
        let got = ctx.input(|i| i.events.iter().find_map(|e| if let egui::Event::Screenshot { image, .. } = e { Some(image.clone()) } else { None }));
        if let Some(img) = got {
            let rgba: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
            let path = self.dir.join(format!("{name}.png"));
            if let Ok(f) = std::fs::File::create(&path) {
                let mut enc = png::Encoder::new(std::io::BufWriter::new(f), img.width() as u32, img.height() as u32);
                enc.set_color(png::ColorType::Rgba);
                enc.set_depth(png::BitDepth::Eight);
                if let Ok(mut w) = enc.write_header() {
                    let _ = w.write_image_data(&rgba);
                }
            }
            self.log(&format!("shot {name} {}x{}", img.width(), img.height()));
            self.shot = None;
        } else if !self.shot_requested {
            self.shot_requested = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
    }
}

fn parse(line: &str) -> Option<Cmd> {
    let (verb, rest) = line.split_once(' ').unwrap_or((line, ""));
    let nums = |s: &str| -> Vec<f32> { s.split_whitespace().filter_map(|t| t.parse().ok()).collect() };
    let n = nums(rest);
    let pos = || (n.len() >= 2).then(|| egui::pos2(n[0], n[1]));
    match verb {
        "click" => Some(Cmd::Click(pos()?, egui::PointerButton::Primary, false)),
        "dclick" => Some(Cmd::Click(pos()?, egui::PointerButton::Primary, true)),
        "rclick" => Some(Cmd::Click(pos()?, egui::PointerButton::Secondary, false)),
        "move" => Some(Cmd::Move(pos()?)),
        "text" => Some(Cmd::Text(rest.to_string())),
        "key" => {
            let mut m = egui::Modifiers::NONE;
            let mut name = rest.trim();
            loop {
                if let Some(r) = name.strip_prefix("ctrl+") {
                    m.ctrl = true;
                    m.command = true;
                    name = r;
                } else if let Some(r) = name.strip_prefix("shift+") {
                    m.shift = true;
                    name = r;
                } else {
                    break;
                }
            }
            Some(Cmd::Key(egui::Key::from_name(name)?, m))
        }
        "scroll" => (n.len() >= 3).then(|| Cmd::Scroll(egui::pos2(n[0], n[1]), n[2])),
        "wait" => Some(Cmd::Wait(n.first().copied()? as f64)),
        "shot" => Some(Cmd::Shot(rest.trim().to_string())),
        "quit" => Some(Cmd::Quit),
        _ => None,
    }
}

/// The path the test script left for the next native file dialog (`<dir>/pick.txt`), or None (the real dialog opens).
pub fn pick() -> Option<PathBuf> {
    let d = dir()?;
    let p = d.join("pick.txt");
    let text = std::fs::read_to_string(&p).ok()?;
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let first = lines.next()?.trim().to_string();
    let rest: Vec<&str> = lines.collect();
    if rest.is_empty() {
        let _ = std::fs::remove_file(&p);
    } else {
        let _ = std::fs::write(&p, rest.join("\n"));
    }
    Some(PathBuf::from(first))
}
