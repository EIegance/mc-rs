//! MC_STUDIO_FRAMELOG=1: one line per second on stderr with the frames drawn, the time the UI code took per frame (split in laps),
//! the time between two UI passes (tessellation, painting, the buffer swap, waiting) and who asked for the repaints (the
//! `request_repaint*` call sites), so an app that repaints without cause or a frame that is too heavy shows up as a number.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use eframe::egui;

static ENABLED: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// The start of the current lap and the time each named lap took this second.
    static LAPS: RefCell<(Option<Instant>, BTreeMap<&'static str, f64>)> = const { RefCell::new((None, BTreeMap::new())) };
}

/// Ends the running lap under `name` (the UI code since the previous `lap` or the pass start). Free when the log is off.
pub fn lap(name: &'static str) {
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    LAPS.with(|l| {
        let mut l = l.borrow_mut();
        let now = Instant::now();
        if let Some(t) = l.0 {
            *l.1.entry(name).or_default() += (now - t).as_secs_f64() * 1000.0;
        }
        l.0 = Some(now);
    });
}

pub struct FrameLog {
    since: Instant,
    began: Option<Instant>,
    ended: Option<Instant>,
    frames: u32,
    total_ms: f64,
    max_ms: f64,
    gap_ms: f64,
    causes: BTreeMap<String, u32>,
}

impl FrameLog {
    /// `Some` when MC_STUDIO_FRAMELOG is set.
    pub fn from_env() -> Option<Self> {
        std::env::var_os("MC_STUDIO_FRAMELOG").filter(|v| !v.is_empty() && v != "0").map(|_| {
            ENABLED.store(true, Ordering::Relaxed);
            Self { since: Instant::now(), began: None, ended: None, frames: 0, total_ms: 0.0, max_ms: 0.0, gap_ms: 0.0, causes: BTreeMap::new() }
        })
    }

    pub fn begin(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        if let Some(e) = self.ended {
            self.gap_ms += (now - e).as_secs_f64() * 1000.0;
        }
        self.began = Some(now);
        LAPS.with(|l| l.borrow_mut().0 = Some(now));
        for c in ctx.repaint_causes() {
            *self.causes.entry(c.to_string()).or_default() += 1;
        }
    }

    pub fn end(&mut self) {
        lap("rest");
        let now = Instant::now();
        if let Some(b) = self.began.take() {
            let ms = (now - b).as_secs_f64() * 1000.0;
            self.frames += 1;
            self.total_ms += ms;
            self.max_ms = self.max_ms.max(ms);
        }
        self.ended = Some(now);
        let secs = self.since.elapsed().as_secs_f64();
        if secs >= 1.0 {
            let n = self.frames.max(1) as f64;
            let mut top: Vec<_> = self.causes.iter().collect();
            top.sort_by_key(|c| std::cmp::Reverse(*c.1));
            let top: Vec<String> = top.iter().take(4).map(|(k, n)| format!("{n}x {k}")).collect();
            let laps: Vec<String> = LAPS.with(|l| l.borrow_mut().1.iter_mut().map(|(k, v)| format!("{k} {:.2}", std::mem::take(v) / n)).collect());
            eprintln!(
                "framelog: {:.1} fps, ui {:.2} ms avg {:.2} max, between passes {:.2} ms avg [{}] causes: {}",
                self.frames as f64 / secs,
                self.total_ms / n,
                self.max_ms,
                self.gap_ms / n,
                laps.join(", "),
                if top.is_empty() { "-".into() } else { top.join(" | ") }
            );
            self.since = Instant::now();
            self.frames = 0;
            self.total_ms = 0.0;
            self.max_ms = 0.0;
            self.gap_ms = 0.0;
            self.causes.clear();
        }
    }
}
