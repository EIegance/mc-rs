//! The in-game Extensions screens (slice EXT-UI; **not vanilla**, an extension of the client): Options > "Extensions..." opens a menu of
//! sub-screens (Gameplay, Graphics, Performance, Single-Player World, Flight Recorder), the groups of the launcher's Extensions page. They are
//! in the style of the vanilla option screens (the dirt background, the option buttons and sliders, a Done button, the vanilla font) and are
//! reached one level below Options only, as the Rust Graphics screens are one level below Video Settings (`gfx_screens.rs`, which the Graphics
//! page links to: the graphics extensions stay there).
//!
//! Every button is a [`Row`] (`ext_rows.rs`): it reads and edits one key of the extensions file through `ext_options::edit`, which applies
//! what can change while the game runs at once and writes the file (the launcher reads it back). What waits for the next world or server
//! says so in its hover text; the performance layer waits for a restart and a line at the bottom says so.

use crate::ext_options;
use crate::ext_rows::{self as rows, Row};
use crate::gfx_screens::{draw_tooltip, wrap_paragraphs};
use crate::gui::{self, Button};
use crate::options_screens::wrap;
use crate::screen::{render_background, Action, Base, Screen};
use crate::Ctx;

const DONE: i32 = 200;
/// Button ids: the rows of a screen are `ROW_ID + index`, its other buttons `NAV_ID + index`.
const ROW_ID: i32 = 1000;
const NAV_ID: i32 = 2000;

/// The screens of the group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Hub,
    Gameplay,
    Graphics,
    Performance,
    World,
    Flight,
}

/// Where a button that is not a row leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Page(Page),
    /// The Rust Graphics screens.
    RustGraphics,
}

type Nav = (&'static str, Target, &'static str);

impl Page {
    pub fn title(self) -> &'static str {
        match self {
            Page::Hub => "Extensions",
            Page::Gameplay => "Gameplay",
            Page::Graphics => "Graphics",
            Page::Performance => "Performance",
            Page::World => "Single-Player World",
            Page::Flight => "Flight Recorder",
        }
    }

    /// The page named `name` (`--open ext:<name>`).
    pub fn parse(name: &str) -> Option<Page> {
        Some(match name.trim().to_ascii_lowercase().as_str() {
            "" | "hub" | "ext" | "extensions" => Page::Hub,
            "gameplay" => Page::Gameplay,
            "graphics" => Page::Graphics,
            "performance" => Page::Performance,
            "world" | "singleplayer" => Page::World,
            "flight" => Page::Flight,
            _ => return None,
        })
    }

    fn rows(self) -> &'static [Row] {
        match self {
            Page::Hub => &[],
            Page::Gameplay => rows::GAMEPLAY,
            Page::Graphics => rows::GRAPHICS,
            Page::Performance => rows::PERFORMANCE,
            Page::World => rows::WORLD,
            Page::Flight => rows::FLIGHT,
        }
    }

    /// The buttons after the rows that open another screen.
    fn navs(self) -> &'static [Nav] {
        match self {
            Page::Hub => &[
                ("Gameplay...", Target::Page(Page::Gameplay), "Ctrl to sprint, instant dimension travel, the statistics per world and sharing your skin."),
                ("Graphics...", Target::Page(Page::Graphics), "How far entities are drawn, skin transparency, leaf culling, and the way to the Rust Graphics screens."),
                ("Performance...", Target::Page(Page::Performance), "The performance layer, the chunk fill order, occlusion culling and the frame rate caps."),
                ("Single-Player World...", Target::Page(Page::World), "The simulation distance and the view distance of the single-player server."),
                ("Flight Recorder...", Target::Page(Page::Flight), "The recording of the last seconds that F3 + a key saves, for bug reports."),
            ],
            Page::Graphics => &[("Rust Graphics...", Target::RustGraphics, "The renderer, the frame rate, particles, details, lighting, textures and fog (the same screens as Options > Video Settings > Rust Graphics).")],
            _ => &[],
        }
    }

    /// The text under the buttons.
    fn notes(self) -> &'static [&'static str] {
        match self {
            Page::Hub => &["These settings belong to the Rust client; vanilla Minecraft has none of them. The launcher's Extensions tab shows the same values."],
            Page::Gameplay => &["Stats per World and Share My Skin apply when the next world or server is opened."],
            Page::World => &["Both apply when the next world is opened. In a server the server decides."],
            Page::Graphics => &["The other graphics extensions are on the Rust Graphics screens."],
            _ => &[],
        }
    }
}

enum Item {
    Row(usize),
    Nav(usize),
}

pub struct ExtScreen {
    base: Base,
    page: Page,
    items: Vec<Item>,
    /// The notes, wrapped to the screen's width.
    notes: Vec<String>,
}

impl ExtScreen {
    pub fn new(page: Page) -> Self {
        Self { base: Base::default(), page, items: Vec::new(), notes: Vec::new() }
    }

    /// Texts, states and knobs of the buttons from the options now.
    fn refresh(&mut self) {
        let cur = ext_options::current();
        for (i, row) in self.page.rows().iter().enumerate() {
            let b = self.base.button(ROW_ID + i as i32);
            b.message = row.text(&cur);
            b.active = row.enabled(&cur);
            if row.is_slider() && !b.dragging {
                b.slider = Some(row.slider_pos(&cur));
            }
        }
    }

    /// A slider row's knob moved: its value is set.
    fn slider_moved(&mut self, i: usize) {
        let row = &self.page.rows()[i];
        let Some(pos) = self.base.button(ROW_ID + i as i32).slider else { return };
        let Some(value) = row.slider_value(pos) else { return };
        if row.value(&ext_options::current()) != value {
            ext_options::edit(row.key, &value);
            self.refresh();
        }
    }

    /// The sliders being dragged follow the pointer (before they draw, so their text is the new value's).
    fn drive_sliders(&mut self, mouse_x: i32) {
        for i in 0..self.page.rows().len() {
            let b = self.base.button(ROW_ID + i as i32);
            if b.slider.is_some() && b.dragging {
                b.slider = Some(((mouse_x - (b.x + 4)) as f32 / (b.width - 8) as f32).clamp(0.0, 1.0));
                self.slider_moved(i);
            }
        }
    }

    fn open(&self, target: Target) -> Action {
        match target {
            Target::Page(p) => Action::Open(Box::new(ExtScreen::new(p))),
            Target::RustGraphics => Action::Open(Box::new(crate::gfx_screens::RustGraphicsScreen::new(crate::gfx_screens::Page::Hub))),
        }
    }

    /// The hover text of a button, if it has one.
    fn tip(&self, id: i32) -> Option<String> {
        if id >= NAV_ID {
            return self.page.navs().get((id - NAV_ID) as usize).map(|n| n.2.to_string());
        }
        if id >= ROW_ID {
            return self.page.rows().get((id - ROW_ID) as usize).map(|r| r.tooltip(&ext_options::current()));
        }
        None
    }

    /// The lines at the bottom: what waits for a restart.
    fn footer(&self) -> Vec<String> {
        let mut lines = Vec::new();
        let pending = ext_options::pending_restart();
        if !pending.is_empty() {
            let names: Vec<&str> = pending.iter().map(|k| rows::all_rows().find(|r| r.key == *k).map_or(*k, |r| r.label)).collect();
            lines.push(format!("\u{a7}eRestart the game to apply: {}", names.join(", ")));
        }
        lines
    }
}

impl Screen for ExtScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        let page = self.page;
        self.items.clear();
        let x0 = width / 2 - 155;
        let y0 = height / 6 - 12;
        for i in 0..page.rows().len() {
            self.items.push(Item::Row(i));
        }
        for j in 0..page.navs().len() {
            self.items.push(Item::Nav(j));
        }
        for (k, item) in self.items.iter().enumerate() {
            let (x, y) = (x0 + k as i32 % 2 * 160, y0 + 24 * (k as i32 >> 1));
            match item {
                Item::Row(i) => {
                    let row = &page.rows()[*i];
                    let id = ROW_ID + *i as i32;
                    self.base.buttons.push(if row.is_slider() { Button::slider(id, x, y, "", 0.0) } else { Button::option(id, x, y, "") });
                }
                Item::Nav(j) => self.base.buttons.push(Button::option(NAV_ID + *j as i32, x, y, page.navs()[*j].0)),
            }
        }
        self.base.buttons.push(Button::new(DONE, width / 2 - 100, height / 6 + 168, &ctx.lang.translate("gui.done")));
        self.notes = page.notes().iter().flat_map(|n| wrap(&ctx.font, n, width - 60)).collect();
        self.refresh();
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        render_background(ctx, self.base.width, self.base.height);
        gui::draw_centered_string(ctx, self.page.title(), self.base.width / 2, 20, 16777215);
        self.drive_sliders(mouse_x);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
        // the notes, under the last button
        let rows = (self.items.len() as i32 + 1) / 2;
        let mut y = self.base.height / 6 - 12 + 24 * rows + 4;
        for line in self.notes.clone() {
            gui::draw_centered_string(ctx, &line, self.base.width / 2, y, 10526880);
            y += 10;
        }
        // the lines above Done
        let footer: Vec<String> = self.footer().iter().flat_map(|l| wrap_paragraphs(&ctx.font, l, self.base.width - 40)).collect();
        let mut y = self.base.height / 6 + 168 - 4 - 10 * footer.len() as i32;
        for line in footer {
            gui::draw_centered_string(ctx, &line, self.base.width / 2, y, 16777215);
            y += 10;
        }
        // the hover text (also of a greyed button)
        let hovered = self.base.buttons.iter().find(|b| mouse_x >= b.x && mouse_y >= b.y && mouse_x < b.x + b.width && mouse_y < b.y + b.height).map(|b| b.id);
        if let Some(text) = hovered.and_then(|id| self.tip(id)) {
            draw_tooltip(ctx, &text, mouse_x, mouse_y, self.base.width, self.base.height);
        }
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        for id in self.base.clicked(ctx, mouse_x, mouse_y, button) {
            if id == DONE {
                return Action::Back;
            }
            if id >= NAV_ID {
                if let Some(nav) = self.page.navs().get((id - NAV_ID) as usize) {
                    return self.open(nav.1);
                }
            } else if id >= ROW_ID {
                let i = (id - ROW_ID) as usize;
                let row = &self.page.rows()[i];
                if row.is_slider() {
                    self.slider_moved(i);
                } else if let Some(value) = row.click(&ext_options::current()) {
                    ext_options::edit(row.key, &value);
                    self.refresh();
                }
            }
        }
        Action::None
    }

    fn mouse_released(&mut self, _ctx: &mut Ctx, _x: i32, _y: i32, button: i32) {
        self.base.released(button);
    }

    /// `--do screen:NAME` clicks the button whose text starts with NAME (any case); `NAME=0.5` puts a slider's knob there.
    fn script_screen(&mut self, ctx: &mut Ctx, what: &str) -> Option<Action> {
        let (name, pos) = match what.split_once('=') {
            Some((n, p)) => (n, p.trim().parse::<f32>().ok()),
            None => (what, None),
        };
        let lower = name.trim().to_ascii_lowercase();
        let Some((id, cx, cy)) = self.base.buttons.iter().find(|b| b.message.to_ascii_lowercase().starts_with(&lower)).map(|b| (b.id, b.x + b.width / 2, b.y + b.height / 2)) else {
            eprintln!("[client] screen:{what}: no such button on {}", self.page.title());
            return Some(Action::None);
        };
        if let (Some(pos), true) = (pos, (ROW_ID..NAV_ID).contains(&id)) {
            self.base.button(id).slider = Some(pos);
            self.slider_moved((id - ROW_ID) as usize);
            return Some(Action::None);
        }
        let action = self.mouse_clicked(ctx, cx, cy, 0);
        self.base.released(0);
        Some(action)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGES: [Page; 6] = [Page::Hub, Page::Gameplay, Page::Graphics, Page::Performance, Page::World, Page::Flight];

    #[test]
    fn every_page_has_a_name_and_the_open_names_find_it() {
        for p in PAGES {
            assert!(!p.title().is_empty());
        }
        for (name, page) in [("", Page::Hub), ("hub", Page::Hub), ("Gameplay", Page::Gameplay), (" graphics ", Page::Graphics), ("performance", Page::Performance), ("world", Page::World), ("flight", Page::Flight)] {
            assert_eq!(Page::parse(name), Some(page), "{name}");
        }
        assert_eq!(Page::parse("nope"), None);
    }

    #[test]
    fn the_hub_leads_to_every_group_of_the_launchers_page_and_every_row_is_on_a_page() {
        let targets: Vec<Page> = Page::Hub.navs().iter().filter_map(|n| if let Target::Page(p) = n.1 { Some(p) } else { None }).collect();
        assert_eq!(targets, [Page::Gameplay, Page::Graphics, Page::Performance, Page::World, Page::Flight]);
        assert!(Page::Hub.rows().is_empty());
        // the graphics extensions stay where they are: the Graphics page links to them
        assert_eq!(Page::Graphics.navs()[0].1, Target::RustGraphics);
        let on_pages: usize = PAGES.iter().map(|p| p.rows().len()).sum();
        assert_eq!(on_pages, rows::all_rows().count());
    }

    #[test]
    fn the_buttons_of_a_page_fit_the_screen_and_their_ids_do_not_clash() {
        for p in PAGES {
            let n = p.rows().len() + p.navs().len();
            // two columns from the first row at height / 6 - 12; the last row must end above Done (height / 6 + 168)
            let rows = (n as i32 + 1) / 2;
            assert!(-12 + 24 * (rows - 1) + 20 <= 168 - 24, "{p:?}: {rows} rows");
            assert!(ROW_ID + (p.rows().len() as i32) <= NAV_ID && NAV_ID + (p.navs().len() as i32) < 3000);
        }
        // (every id is clear of the options of the game: `Opt::by_id` would read them)
        assert!(crate::options::Opt::by_id(ROW_ID).is_none() && crate::options::Opt::by_id(NAV_ID).is_none() && crate::options::Opt::by_id(DONE).is_none());
    }
}
