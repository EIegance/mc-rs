//! ST-ONBOARD: the guided tour. Six coach marks on a first start (start screen -> pick a preset -> layers -> regions -> preview -> problems ->
//! export), skippable at any time, re-opened from Help > Tour. The state machine ([`Tour`]) is pure and saved with the session; [`Tour::show`] draws
//! the card. A step may ask the app to show the thing it talks about (a page, the map, the Problems panel): [`Tour::take_go`].

use egui::{self, RichText};

use crate::schema::Page;
use crate::theme::Palette;

/// What the app is asked to bring on screen when a step opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// The start screen (preset gallery).
    StartScreen,
    Page(Page),
    /// The seed map.
    Map,
    /// The bottom panel on its Problems tab.
    Problems,
    /// The Pack page (export).
    Pack,
}

pub struct TourStep {
    pub title: &'static str,
    pub text: &'static str,
    pub target: Target,
}

/// The six steps. Plain words; no step needs a document to be open (the tour can run on the start screen).
pub const STEPS: [TourStep; 6] = [
    TourStep {
        title: "Start from a preset",
        text: "Every card is a finished recipe: Chalk Coasts, Grand Range, Volcanoes and more. Click one to open it. You can change anything afterwards, and Undo (Ctrl+Z) takes every change back.",
        target: Target::StartScreen,
    },
    TourStep {
        title: "Layers shape the ground",
        text: "The land of a biome is a stack of layers, like an image editor: noise makes hills, a curve reshapes them, masks decide where. Click a layer to see its numbers, the eye turns it off, and the ? after a number shows what a lower and a higher value would do.",
        target: Target::Page(Page::Vertical),
    },
    TourStep {
        title: "Regions are rare places",
        text: "A region is a rare area made of several biomes: a mountain range, a volcano. Spacing and chance say how rare. The seed map outlines every region, and the Place tool (P) drops one anywhere so you can look at it.",
        target: Target::Page(Page::Surface),
    },
    TourStep {
        title: "Watch the preview",
        text: "The map and the 3D view follow every edit. Pick the Probe tool (I) and click the map: it tells you the biome, the region, the height and which layers shaped that spot. The Ruler (L) measures distances and heights.",
        target: Target::Map,
    },
    TourStep {
        title: "Problems and one-click fixes",
        text: "Things that look wrong collect here: a region you will never find, a mask that hides everything, a mountain with grass on its cliffs. Most come with a Fix button, and Undo takes a fix back.",
        target: Target::Problems,
    },
    TourStep {
        title: "Export or apply",
        text: "When you like it: File > Export pack writes a file you can share, and Apply to this world (Generate menu) puts it into a world you opened. Help > Tour shows this again.",
        target: Target::Pack,
    },
];

/// Something the user did that a step may be waiting for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// A preset card was clicked on the start screen.
    PresetPicked,
}

/// Where the tour is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Tour {
    /// The step showing, or `None` (not running).
    step: Option<usize>,
    /// The tour has been finished or skipped once: it does not start by itself again.
    done: bool,
    /// The app is to bring `target` of the step on screen (set whenever a step opens).
    go: bool,
}

impl Tour {
    /// The first start: the tour opens at step 0 (the caller does this only when nothing is saved).
    pub fn begin(&mut self) {
        self.step = Some(0);
        self.go = true;
    }

    /// Help > Tour: from the top, whatever was saved.
    pub fn restart(&mut self) {
        self.begin();
    }

    pub fn running(&self) -> bool {
        self.step.is_some()
    }

    #[cfg(test)]
    pub fn done(&self) -> bool {
        self.done
    }

    #[cfg(test)]
    pub fn step(&self) -> Option<usize> {
        self.step
    }

    pub fn current(&self) -> Option<&'static TourStep> {
        self.step.and_then(|i| STEPS.get(i))
    }

    pub fn next(&mut self) {
        match self.step {
            Some(i) if i + 1 < STEPS.len() => {
                self.step = Some(i + 1);
                self.go = true;
            }
            Some(_) => self.finish(),
            None => {}
        }
    }

    pub fn back(&mut self) {
        if let Some(i) = self.step {
            if i > 0 {
                self.step = Some(i - 1);
                self.go = true;
            }
        }
    }

    /// Ends the tour (finished or skipped): it does not come back by itself.
    pub fn finish(&mut self) {
        self.step = None;
        self.done = true;
        self.go = false;
    }

    /// The user did something: a step that waits for it moves on.
    pub fn on_event(&mut self, ev: Event) {
        if ev == Event::PresetPicked && self.step == Some(0) {
            self.next();
        }
    }

    /// What the app should bring on screen now, once per step.
    pub fn take_go(&mut self) -> Option<Target> {
        if !self.go {
            return None;
        }
        self.go = false;
        self.current().map(|s| s.target)
    }

    /// `step=2` / `done=1` / `step=none;done=0`: the session storage form.
    pub fn to_text(self) -> String {
        format!("step={};done={}", self.step.map_or("none".to_string(), |i| i.to_string()), u8::from(self.done))
    }

    /// Reads [`Self::to_text`]; anything broken is the finished state (never start a tour from garbage).
    pub fn from_text(text: &str) -> Self {
        let mut t = Self { step: None, done: true, go: false };
        for part in text.split(';') {
            match part.split_once('=') {
                Some(("step", v)) => t.step = v.parse::<usize>().ok().filter(|i| *i < STEPS.len()),
                Some(("done", "1")) => t.done = true,
                Some(("done", "0")) => t.done = false,
                _ => {}
            }
        }
        if t.step.is_some() {
            t.go = true;
        }
        t
    }

    /// The coach card, floating over the lower right of the window. Returns nothing: the buttons change the state.
    pub fn show(&mut self, ctx: &egui::Context, p: Palette) {
        let Some(i) = self.step else { return };
        let s = &STEPS[i];
        let mut act = None;
        egui::Area::new(egui::Id::new("tour-card")).anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-18.0, -42.0)).order(egui::Order::Foreground).show(ctx, |ui| {
            egui::Frame::NONE.fill(p.raised).stroke(egui::Stroke::new(1.5, p.accent)).corner_radius(6.0).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
                ui.set_width(340.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("Tour  {} / {}", i + 1, STEPS.len())).small().color(p.accent));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Skip tour").on_hover_text("Close the tour. Help > Tour opens it again.").clicked() {
                            act = Some(Act::Skip);
                        }
                    });
                });
                ui.label(RichText::new(s.title).strong().size(15.0).color(p.text));
                ui.add_space(2.0);
                ui.label(RichText::new(s.text).color(p.text));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    for n in 0..STEPS.len() {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                        ui.painter().circle_filled(r.center(), if n == i { 4.0 } else { 3.0 }, if n == i { p.accent } else { p.border });
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let last = i + 1 == STEPS.len();
                        if ui.button(if last { "Done" } else { "Next" }).clicked() {
                            act = Some(Act::Next);
                        }
                        if i > 0 && ui.button("Back").clicked() {
                            act = Some(Act::Back);
                        }
                    });
                });
            });
        });
        match act {
            Some(Act::Next) => self.next(),
            Some(Act::Back) => self.back(),
            Some(Act::Skip) => self.finish(),
            None => {}
        }
    }
}

enum Act {
    Next,
    Back,
    Skip,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_first_start_walks_the_six_steps_and_never_comes_back_by_itself() {
        let mut t = Tour::default();
        assert!(!t.running() && !t.done());
        t.begin();
        assert_eq!(t.step(), Some(0));
        assert_eq!(t.take_go(), Some(Target::StartScreen));
        assert_eq!(t.take_go(), None, "a step asks once");
        for (want, step) in STEPS.iter().enumerate().skip(1) {
            t.next();
            assert_eq!(t.step(), Some(want));
            assert_eq!(t.take_go(), Some(step.target));
        }
        t.next();
        assert!(!t.running() && t.done(), "the last Next finishes");
        assert_eq!(t.take_go(), None);
        t.next();
        t.back();
        assert!(!t.running(), "nothing moves a finished tour");
    }

    #[test]
    fn back_stops_at_the_first_step_and_skip_ends_it_at_any_step() {
        let mut t = Tour::default();
        t.begin();
        t.back();
        assert_eq!(t.step(), Some(0));
        t.next();
        t.next();
        t.back();
        assert_eq!(t.step(), Some(1));
        t.finish();
        assert!(!t.running() && t.done());
    }

    #[test]
    fn picking_a_preset_moves_only_the_first_step_on() {
        let mut t = Tour::default();
        t.on_event(Event::PresetPicked);
        assert!(!t.running(), "a tour that is not running ignores it");
        t.begin();
        t.next();
        t.on_event(Event::PresetPicked);
        assert_eq!(t.step(), Some(1), "step 1 does not wait for a preset");
        let mut t = Tour::default();
        t.begin();
        t.on_event(Event::PresetPicked);
        assert_eq!(t.step(), Some(1));
    }

    #[test]
    fn help_restarts_a_finished_tour_from_the_top() {
        let mut t = Tour::default();
        t.begin();
        t.finish();
        t.restart();
        assert_eq!(t.step(), Some(0));
        assert_eq!(t.take_go(), Some(Target::StartScreen));
    }

    #[test]
    fn the_state_is_saved_and_read_back_and_garbage_means_finished() {
        for (step, done) in [(None, false), (None, true), (Some(0), false), (Some(3), false), (Some(5), true)] {
            let t = Tour { step, done, go: false };
            let back = Tour::from_text(&t.to_text());
            assert_eq!((back.step(), back.done()), (step, done), "{}", t.to_text());
        }
        // a saved running tour asks the app to show its step again
        let mut t = Tour::from_text("step=2;done=0");
        assert_eq!(t.take_go(), Some(STEPS[2].target));
        for junk in ["", "nonsense", "step=99", "step=x;done=maybe", ";;;"] {
            let t = Tour::from_text(junk);
            assert!(!t.running() && t.done(), "{junk:?}");
        }
    }

    #[test]
    fn every_step_has_words_and_the_steps_cover_the_flow() {
        for s in &STEPS {
            assert!(s.title.len() >= 8 && s.text.split_whitespace().count() >= 15, "{}", s.title);
        }
        let targets: Vec<Target> = STEPS.iter().map(|s| s.target).collect();
        assert_eq!(targets.first(), Some(&Target::StartScreen));
        assert!(targets.contains(&Target::Page(Page::Vertical)), "layers");
        assert!(targets.contains(&Target::Page(Page::Surface)), "regions");
        assert!(targets.contains(&Target::Map), "preview");
        assert_eq!(targets.last(), Some(&Target::Pack), "export is last");
    }
}
