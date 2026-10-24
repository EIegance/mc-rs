//! The in-game Rust graphics screens (slice VK-UI; **not vanilla**, an extension of the client): Options > Video Settings > "Rust Graphics..."
//! opens a menu of sub-screens (Renderer, Performance, Details, Lighting, Textures, Fog, Render Distance; Performance has the Particle Amounts below it and
//! Fog the fog curve editor, `fog_curve_screen.rs`). They are in the style of the vanilla option screens (the dirt background, the option buttons
//! and sliders, a Done button, the vanilla font) and are reached one level below Video Settings only.
//!
//! Every button is a [`Row`] (`gfx_rows.rs`): it reads and edits one key of the options file through `gfx_options::edit_many`. What can change
//! while the game runs does at once; what needs a restart says so in its hover text and in a line at the bottom. The options file is written when
//! a screen closes (`removed`) and when the game saves its options (`gfx_options::save_if_dirty`); the launcher reads it back.
//! The Vulkan-only rows are greyed while the OpenGL renderer runs.

use crate::gfx_options;
use crate::gfx_rows::{self as rows, Edit, Row};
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
    Renderer,
    Performance,
    Terrain,
    Particles,
    Details,
    Lighting,
    /// EXT-CTM: connected textures.
    Textures,
    Fog,
    /// The light level overlay (EXT-LIGHTOV).
    LightOverlay,
    /// The zoom key and what the zoom does (EXT-ZOOM2).
    Zoom,
    /// Options > "Music & Sounds..." (EXT-SND): not below the hub, opened from the Options screen.
    Sounds,
}

/// Where a button that is not a row leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Page(Page),
    Curve,
}

type Nav = (&'static str, Target, &'static str);

impl Page {
    pub fn title(self) -> &'static str {
        match self {
            Page::Hub => "Rust Graphics",
            Page::Renderer => "Renderer",
            Page::Performance => "Performance",
            Page::Terrain => "Terrain",
            Page::Particles => "Particle Amounts",
            Page::Details => "Details",
            Page::Lighting => "Lighting",
            Page::Textures => "Textures",
            Page::Fog => "Fog",
            Page::LightOverlay => "Light Overlay",
            Page::Zoom => "Zoom",
            Page::Sounds => "Music & Sounds",
        }
    }

    /// The page named `name` (`--open rustgfx:<name>`).
    pub fn parse(name: &str) -> Option<Page> {
        Some(match name.trim().to_ascii_lowercase().as_str() {
            "" | "hub" | "rustgfx" => Page::Hub,
            "renderer" => Page::Renderer,
            "performance" => Page::Performance,
            "terrain" => Page::Terrain,
            "particles" => Page::Particles,
            "details" => Page::Details,
            "lighting" => Page::Lighting,
            "textures" => Page::Textures,
            "fog" => Page::Fog,
            "lightoverlay" | "light_overlay" | "light" => Page::LightOverlay,
            "zoom" => Page::Zoom,
            "sounds" | "sound" | "music" => Page::Sounds,
            _ => return None,
        })
    }

    fn rows(self) -> &'static [Row] {
        match self {
            Page::Hub => &[],
            Page::Renderer => rows::RENDERER,
            Page::Performance => rows::PERFORMANCE,
            Page::Terrain => rows::TERRAIN,
            Page::Particles => rows::PARTICLES,
            Page::Details => rows::DETAILS,
            Page::Lighting => rows::LIGHTING,
            Page::Textures => rows::TEXTURES,
            Page::Fog => rows::FOG,
            Page::LightOverlay => rows::LIGHT_OVERLAY,
            Page::Zoom => rows::ZOOM,
            Page::Sounds => rows::SOUNDS,
        }
    }

    /// The buttons after the rows that open another screen.
    fn navs(self) -> &'static [Nav] {
        match self {
            Page::Hub => &[
                ("Renderer...", Target::Page(Page::Renderer), "The renderer (OpenGL or Vulkan) and the paths the Vulkan renderer draws with."),
                ("Performance...", Target::Page(Page::Performance), "Particle culling, the frame rate limit and the particle amounts."),
                ("Terrain...", Target::Page(Page::Terrain), "How the Vulkan terrain is made and drawn: the GPU-made translucent pass, nearest-first regions, the early depth test, compact vertices. The picture is the same."),
                ("Details...", Target::Page(Page::Details), "Sky, stars, sun and moon, clouds, animated textures, name tags, beacon beams, the FPS counter, the fog's reach and the fishing line."),
                ("Lighting...", Target::Page(Page::Lighting), "The shading beside half blocks."),
                ("Textures...", Target::Page(Page::Textures), "Connected textures for glass, glass panes and iron bars, and from resource packs."),
                ("Fog...", Target::Page(Page::Fog), "Fog presets and your own fog curve."),
                ("Light Overlay...", Target::Page(Page::LightOverlay), ""),
                ("Zoom...", Target::Page(Page::Zoom), ""),
            ],
            Page::Performance => &[("Particle Amounts...", Target::Page(Page::Particles), "How many of each kind of particle are kept, and the switches for potion swirls and far block chips.")],
            Page::Fog => &[("Edit Fog Curve...", Target::Curve, "A graph of the fog against the distance: click to add a point, drag to move it, right-click to remove it. Vulkan renderer only.")],
            _ => &[],
        }
    }

    /// The text under the buttons.
    fn notes(self) -> &'static [&'static str] {
        match self {
            Page::Hub => &["These settings belong to the Rust client; vanilla Minecraft has none of them. The render distance and the frame rate limit are sliders on Video Settings."],
            Page::Renderer => &["The renderer and the paths take effect after the next start of the game."],
            Page::Lighting => &[
                "Slab Shading Fix lights the faces beside a top slab or an upside-down stair with the light of the open half under it, so ceilings of slabs get no black band along the walls. The setting applies after the next start of the game.",
            ],
            Page::Textures => &["Connected Textures makes seamless glass walls and floors, and panes and bars that join without a frame, and uses the connected-texture files of the resource pack. Off is the original picture. A change loads the textures again."],
            Page::Sounds => &["Every level multiplies the Music and Sound sliders of Options; 100% everywhere is vanilla. Changes apply at once."],
            Page::Fog => &["Custom Curve is drawn by the Vulkan renderer only; the OpenGL renderer draws vanilla fog in that mode. Only the fog over the render distance changes."],
            _ => &[],
        }
    }
}

enum Item {
    Row(usize),
    Nav(usize),
}

pub struct RustGraphicsScreen {
    base: Base,
    page: Page,
    items: Vec<Item>,
    /// The notes, wrapped to the screen's width.
    notes: Vec<String>,
}

impl RustGraphicsScreen {
    pub fn new(page: Page) -> Self {
        Self { base: Base::default(), page, items: Vec::new(), notes: Vec::new() }
    }

    /// Texts, states and knobs of the buttons from the options now.
    fn refresh(&mut self) {
        let cur = gfx_options::current();
        let running = gfx_options::vulkan_running();
        let built = gfx_options::vulkan_built();
        for (i, row) in self.page.rows().iter().enumerate() {
            let b = self.base.button(ROW_ID + i as i32);
            b.message = row.text(&cur);
            b.active = row.enabled(running, built);
            if row.is_slider() && !b.dragging {
                b.slider = Some(row.slider_pos(&cur));
            }
        }
        for (j, nav) in self.page.navs().iter().enumerate() {
            // (the curve editor is the Vulkan renderer's: greyed while OpenGL runs)
            self.base.button(NAV_ID + j as i32).active = nav.1 != Target::Curve || running;
        }
    }

    fn apply(key: &str, edit: &Edit) {
        eprintln!("[client] graphics option {key} = {}", edit.value().unwrap_or("(removed)"));
        gfx_options::edit_many(&[(key, edit.value())]);
    }

    /// A slider row's knob moved: its value is set.
    fn slider_moved(&mut self, i: usize) {
        let row = &self.page.rows()[i];
        let Some(pos) = self.base.button(ROW_ID + i as i32).slider else { return };
        let Some(edit) = row.slider_edit(pos) else { return };
        if row.value(&gfx_options::current()) != edit.value().map(str::to_string) {
            Self::apply(row.key, &edit);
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
            Target::Page(p) => Action::Open(Box::new(RustGraphicsScreen::new(p))),
            Target::Curve => Action::Open(Box::new(crate::fog_curve_screen::FogCurveScreen::new())),
        }
    }

    /// The hover text of a button, if it has one.
    fn tip(&self, id: i32) -> Option<String> {
        let running = gfx_options::vulkan_running();
        let built = gfx_options::vulkan_built();
        if id >= NAV_ID {
            let nav = self.page.navs().get((id - NAV_ID) as usize)?;
            let mut t = nav.2.to_string();
            if nav.1 == Target::Curve && !running {
                t.push_str("\n\u{a7}cNeeds the Vulkan renderer; the OpenGL renderer is running.");
            }
            return Some(t).filter(|t| !t.is_empty());
        }
        if id >= ROW_ID {
            // (a row without hover text, EXT-ZOOM2 and EXT-DEPTHFOG, shows no box)
            return self.page.rows().get((id - ROW_ID) as usize).map(|r| r.tooltip(running, built)).filter(|t| !t.is_empty());
        }
        None
    }

    /// The lines at the bottom: what waits for a restart, and that nothing is written without an options file.
    fn footer(&self) -> Vec<String> {
        let mut lines = Vec::new();
        let vulkan_only = self.page.rows().iter().any(|r| r.vulkan_only) || self.page.navs().iter().any(|n| n.1 == Target::Curve);
        if vulkan_only && !gfx_options::vulkan_running() {
            lines.push("\u{a7}cGreyed options need the Vulkan renderer; the OpenGL renderer is running.".to_string());
        }
        let pending = gfx_options::pending_restart();
        if !pending.is_empty() {
            lines.push(format!("\u{a7}eRestart the game to apply: {}", pending.join(", ")));
        }
        if !gfx_options::has_file() {
            lines.push("\u{a7}7No options file (the game was not started by the launcher): changes last until the game closes.".to_string());
        }
        lines
    }
}

impl Screen for RustGraphicsScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        let page = self.page;
        self.items.clear();
        let x0 = width / 2 - 155;
        let y0 = height / 6 - 12;
        let mut k = 0;
        for i in 0..page.rows().len() {
            self.items.push(Item::Row(i));
        }
        for j in 0..page.navs().len() {
            self.items.push(Item::Nav(j));
        }
        for item in &self.items {
            let (x, y) = (x0 + k % 2 * 160, y0 + 24 * (k >> 1));
            k += 1;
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
        if let Some(text) = hovered.and_then(|id| self.tip(id)).filter(|t| !t.is_empty()) {
            draw_tooltip(ctx, &text, mouse_x, mouse_y, self.base.width, self.base.height);
        }
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        for id in self.base.clicked(ctx, mouse_x, mouse_y, button) {
            if id == DONE {
                ctx.options.save();
                return Action::Back;
            }
            if id >= NAV_ID {
                ctx.options.save();
                if let Some(nav) = self.page.navs().get((id - NAV_ID) as usize) {
                    return self.open(nav.1);
                }
            } else if id >= ROW_ID {
                let i = (id - ROW_ID) as usize;
                let row = &self.page.rows()[i];
                if row.is_slider() {
                    self.slider_moved(i);
                } else if let Some(edit) = row.click(&gfx_options::current(), gfx_options::vulkan_built()) {
                    Self::apply(row.key, &edit);
                    self.refresh();
                }
            }
        }
        Action::None
    }

    fn mouse_released(&mut self, _ctx: &mut Ctx, _x: i32, _y: i32, button: i32) {
        self.base.released(button);
    }

    fn removed(&mut self) {
        gfx_options::save_if_dirty();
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

/// `text` wrapped to `width` pixels: `\n` starts a paragraph, and a colour code (`\u{a7}x`) that opens a paragraph colours each of its lines.
pub fn wrap_paragraphs(font: &crate::font::TextRenderer, text: &str, width: i32) -> Vec<String> {
    let mut lines = Vec::new();
    for para in text.split('\n') {
        let (prefix, body) = if para.starts_with('\u{a7}') && para.chars().count() > 2 {
            let split = para.char_indices().nth(2).map_or(para.len(), |(i, _)| i);
            (&para[..split], &para[split..])
        } else {
            ("", para)
        };
        for l in wrap(font, body, width) {
            lines.push(format!("{prefix}{l}"));
        }
    }
    lines
}

/// A tooltip in the style of the item tooltips (`GuiContainer.renderTooltip`): a dark box with a purple border; `text` is wrapped, `\n` starts a
/// paragraph and a leading `\u{a7}x` colours the paragraph. Placed at the pointer, kept on the screen.
pub fn draw_tooltip(ctx: &mut Ctx, text: &str, mouse_x: i32, mouse_y: i32, width: i32, height: i32) {
    let lines = wrap_paragraphs(&ctx.font, text, (width / 2).clamp(120, 200));
    let w = lines.iter().map(|l| ctx.font.width(l)).max().unwrap_or(0);
    let h = 8 + (lines.len() as i32 - 1) * 10;
    let mut tx = mouse_x + 12;
    let mut ty = mouse_y - 12;
    if tx + w + 4 > width {
        tx = (mouse_x - 16 - w).max(4);
    }
    if ty < 4 {
        ty = 4;
    }
    if ty + h + 6 > height {
        ty = (height - h - 6).max(4);
    }
    let bg = -267386864;
    let fill = |ctx: &mut Ctx, x1: i32, y1: i32, x2: i32, y2: i32, c1: i32, c2: i32| gui::fill_gradient(&mut ctx.tess, 0.0, x1, y1, x2, y2, c1, c2);
    fill(ctx, tx - 3, ty - 4, tx + w + 3, ty - 3, bg, bg);
    fill(ctx, tx - 3, ty + h + 3, tx + w + 3, ty + h + 4, bg, bg);
    fill(ctx, tx - 3, ty - 3, tx + w + 3, ty + h + 3, bg, bg);
    fill(ctx, tx - 4, ty - 3, tx - 3, ty + h + 3, bg, bg);
    fill(ctx, tx + w + 3, ty - 3, tx + w + 4, ty + h + 3, bg, bg);
    let b1 = 1347420415;
    let b2 = (b1 & 16711422) >> 1 | b1 & 0xFF000000u32 as i32;
    fill(ctx, tx - 3, ty - 3 + 1, tx - 3 + 1, ty + h + 3 - 1, b1, b2);
    fill(ctx, tx + w + 2, ty - 3 + 1, tx + w + 3, ty + h + 3 - 1, b1, b2);
    fill(ctx, tx - 3, ty - 3, tx + w + 3, ty - 3 + 1, b1, b1);
    fill(ctx, tx - 3, ty + h + 2, tx + w + 3, ty + h + 3, b2, b2);
    for (i, l) in lines.iter().enumerate() {
        gui::draw_string(ctx, l, tx, ty + 10 * i as i32, -1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGES: [Page; 12] = [Page::Hub, Page::Renderer, Page::Performance, Page::Terrain, Page::Particles, Page::Details, Page::Lighting, Page::Textures, Page::Fog, Page::Zoom, Page::LightOverlay, Page::Sounds];

    #[test]
    fn every_page_has_a_name_and_the_scene_and_open_names_find_it() {
        for p in PAGES {
            assert!(!p.title().is_empty());
        }
        for (name, page) in [("", Page::Hub), ("hub", Page::Hub), ("Renderer", Page::Renderer), (" performance ", Page::Performance), ("terrain", Page::Terrain), ("particles", Page::Particles), ("details", Page::Details), ("lighting", Page::Lighting), ("textures", Page::Textures), ("fog", Page::Fog), ("zoom", Page::Zoom), ("Light_Overlay", Page::LightOverlay), ("Sounds", Page::Sounds)] {
            assert_eq!(Page::parse(name), Some(page), "{name}");
        }
        assert_eq!(Page::parse("curve"), None, "the curve editor is not a page of rows");
        assert_eq!(Page::parse("nope"), None);
    }

    #[test]
    fn the_hub_leads_to_every_group_and_nothing_else_has_a_row_on_it() {
        let hub = Page::Hub.navs();
        let targets: Vec<Page> = hub.iter().filter_map(|n| if let Target::Page(p) = n.1 { Some(p) } else { None }).collect();
        assert_eq!(targets, [Page::Renderer, Page::Performance, Page::Terrain, Page::Details, Page::Lighting, Page::Textures, Page::Fog, Page::LightOverlay, Page::Zoom]);
        assert!(Page::Hub.rows().is_empty());
        // the particle amounts are one level below Performance, the curve editor below Fog
        assert_eq!(Page::Performance.navs().len(), 1);
        assert_eq!(Page::Fog.navs()[0].1, Target::Curve);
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
