//! "Graphics Card Test..." (GPU-MICROBENCH, MB-2; `Control::Editor("gpu_bench")`, Vulkan only): what the micro-bench measured on this card, the class it
//! comes to, what Auto picks for each option that has it (with the milliseconds it is predicted to cost), and the buttons Test Again (the whole bench
//! again, between frames), Copy Report (the numbers as text on the clipboard; nothing is sent anywhere) and Done.

use mc_settings::gpu_profile::{GpuEntry, Metric};
use mc_settings::gpu_tiers::Pick;

use crate::gpu_bench;
use crate::gui::{self, Button};
use crate::screen::{render_background, Action, Base, Screen};
use crate::Ctx;

const TEST_AGAIN: i32 = 0;
const COPY_REPORT: i32 = 1;
const DONE: i32 = 2;

/// The label of a picked option and of its word, from the registry (a key it does not know shows as it is).
fn label_of(key: &str) -> String {
    match (mc_settings::setting(key), key) {
        (Some(s), _) => s.label.to_string(),
        // (the row of the render thread's wait comes with MB-3)
        (None, "vk_spin") => "Render Thread Wait".to_string(),
        (None, k) => k.to_string(),
    }
}

fn word_label(key: &str, word: &str) -> String {
    match mc_settings::setting(key).map(|s| s.control) {
        Some(mc_settings::Control::Choice(list)) => list.iter().find(|(w, _)| *w == word).map_or(word, |(_, l)| *l).to_string(),
        _ => match word {
            "on" => "On".to_string(),
            "off" => "Off".to_string(),
            "spin" => "Spin".to_string(),
            "park" => "Park".to_string(),
            w => w.to_string(),
        },
    }
}

/// The lines of the screen (the model; `None`: nothing is known, the OpenGL renderer or a start before the bench).
pub fn lines(entry: Option<&GpuEntry>, picks: &[Pick]) -> Vec<String> {
    let Some(e) = entry else { return vec!["The graphics card has not been tested.".to_string()] };
    let mut v = vec![format!("{} ({})", e.name, e.kind.word())];
    if e.measured.is_empty() {
        v.push("Not measured yet.".to_string());
    } else {
        let how = e.bench_ms.map_or(String::new(), |ms| format!(", {ms} ms, {} clock", e.clock.word()));
        v.push(format!("Measured {}{how}", e.measured.replace('T', " ").trim_end_matches('Z')));
    }
    v.push(format!("Class: {}", gpu_bench::class_label(e)));
    if let Some(f) = &e.failed {
        v.push(format!("The test did not finish ({f}): the options use what suits the card type."));
    }
    let shown: Vec<String> = Metric::ALL
        .iter()
        .filter_map(|m| {
            e.metric(*m).map(|x| {
                let name = match m {
                    Metric::Fill => "Fill",
                    Metric::Blend => "Blend",
                    Metric::Tex => "Texture",
                    Metric::Aniso => "Aniso 16x",
                    Metric::Alu => "Compute",
                    Metric::Bw => "Memory",
                };
                if *m == Metric::Aniso {
                    format!("{name} keeps {:.0} %", x * 100.0)
                } else {
                    format!("{name} {} {}", trim(x), m.unit())
                }
            })
        })
        .collect();
    for pair in shown.chunks(2) {
        v.push(pair.join("   "));
    }
    if !picks.is_empty() {
        v.push("Auto picks:".to_string());
        for p in picks {
            let cost = if p.ms > 0.0 { format!(" ({:.2} ms)", p.ms) } else { String::new() };
            v.push(format!("  {}: {}{cost}", label_of(p.key), word_label(p.key, p.word)));
        }
    }
    v
}

fn trim(x: f32) -> String {
    let s = if x >= 100.0 { format!("{x:.0}") } else if x >= 10.0 { format!("{x:.1}") } else { format!("{x:.2}") };
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    }
}

/// Where a Test Again is: asked for, its message drawn in a frame, run on the next tick.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Asked,
    Drawn,
}

pub struct GpuBenchScreen {
    base: Base,
    lines: Vec<String>,
    phase: Phase,
    /// Ticks since the test was asked for: a screen that is not drawn (a scripted run) runs it after a few ticks anyway.
    asked_ticks: u32,
    note: String,
}

impl GpuBenchScreen {
    pub fn new() -> Self {
        let mut s = GpuBenchScreen { base: Base::default(), lines: Vec::new(), phase: Phase::Idle, asked_ticks: 0, note: String::new() };
        s.refresh();
        s
    }

    fn refresh(&mut self) {
        self.lines = lines(gpu_bench::profile().as_ref(), &gpu_bench::picks());
    }
}

impl Default for GpuBenchScreen {
    fn default() -> Self {
        Self::new()
    }
}

impl Screen for GpuBenchScreen {
    fn init(&mut self, _ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        let y = height - 52;
        self.base.buttons.push(Button::sized(TEST_AGAIN, width / 2 - 155, y, 150, 20, "Test Again"));
        self.base.buttons.push(Button::sized(COPY_REPORT, width / 2 + 5, y, 150, 20, "Copy Report"));
        self.base.buttons.push(Button::new(DONE, width / 2 - 100, height - 28, "Done"));
        let have = gpu_bench::profile().is_some();
        self.base.button(TEST_AGAIN).active = have && self.phase == Phase::Idle;
        self.base.button(COPY_REPORT).active = have;
    }

    fn tick(&mut self, _ctx: &mut Ctx) {
        if self.phase == Phase::Asked {
            self.asked_ticks += 1;
            if self.asked_ticks >= 3 {
                self.phase = Phase::Drawn;
            }
        }
        if self.phase == Phase::Drawn {
            self.phase = Phase::Idle;
            self.note = match gpu_bench::retest() {
                Ok(()) => "Tested again.".to_string(),
                Err(e) => format!("Could not test: {e}"),
            };
            self.refresh();
            self.base.button(TEST_AGAIN).active = true;
        }
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        render_background(ctx, self.base.width, self.base.height);
        let (w, h) = (self.base.width, self.base.height);
        gui::draw_centered_string(ctx, "Graphics Card Test", w / 2, 12, 16777215);
        let room = ((h - 52 - 14 - 28) / 11).max(1) as usize;
        let lines = self.lines.clone();
        for (i, line) in lines.iter().take(room).enumerate() {
            gui::draw_centered_string(ctx, line, w / 2, 28 + 11 * i as i32, 0xE0E0E0);
        }
        let status = match self.phase {
            Phase::Idle => self.note.clone(),
            _ => "Testing the graphics card...".to_string(),
        };
        if !status.is_empty() {
            gui::draw_centered_string(ctx, &status, w / 2, h - 52 - 12, 0xFFFF55);
        }
        self.base.render_buttons(ctx, mouse_x, mouse_y);
        if self.phase == Phase::Asked {
            // (the frame with the message is on screen now: the next tick runs the bench, which holds the game for a moment)
            self.phase = Phase::Drawn;
        }
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        let hit = self.base.clicked(ctx, mouse_x, mouse_y, button);
        match hit.first() {
            Some(&TEST_AGAIN) if self.phase == Phase::Idle => {
                self.phase = Phase::Asked;
                self.asked_ticks = 0;
                self.note.clear();
                self.base.button(TEST_AGAIN).active = false;
                Action::None
            }
            Some(&COPY_REPORT) => {
                match gpu_bench::profile() {
                    Some(e) => {
                        crate::clipboard::set(&e.report());
                        self.note = "Copied the report to the clipboard.".to_string();
                    }
                    None => self.note = "Nothing to copy yet.".to_string(),
                }
                Action::None
            }
            Some(&DONE) => Action::Back,
            _ => Action::None,
        }
    }

    fn key_pressed(&mut self, _ctx: &mut Ctx, _chr: char, key: i32) -> Action {
        if key == crate::keys::ESCAPE && self.phase == Phase::Idle {
            Action::Back
        } else {
            Action::None
        }
    }
}
