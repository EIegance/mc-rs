//! The fog curve editor (slice VK-UI; **not vanilla**, an extension): Options > Extensions... > Video... > Fog... > Edit Fog Curve...
//!
//! A graph in the style of the vanilla screens (a dark panel with a grey frame, a grid, the vanilla font): the horizontal axis is the distance from
//! the player to the end of the render distance (0 to 1), the vertical axis the fog amount (0 none to 1.0 full). The curve is the line through the
//! points. Click on an empty place adds a point, dragging a point moves it, right-click removes it (the two end points stay and only move up and
//! down). Every change is applied at once: the world behind the screen is not dimmed and shows the fog as the Vulkan renderer draws it now.
//! The operations are in `fog_curve_edit.rs`.

use crate::fog_curve_edit::{AddError, CurveEdit, Graph};
use crate::fog_options::MAX_CURVE_POINTS;
use crate::gfx_options;
use crate::settings_model as model;
use crate::gui::{self, Button};
use crate::screen::{render_background, Action, Base, Screen};
use crate::Ctx;

const RESET: i32 = 1;
const MODE: i32 = 2;
const DONE: i32 = 200;
/// How near the pointer must be to a point to take it, in GUI pixels.
const GRAB_RADIUS: f32 = 5.0;

pub struct FogCurveScreen {
    base: Base,
    edit: CurveEdit,
    graph: Graph,
    /// The point being dragged.
    dragging: Option<usize>,
    /// A line for the user: what the last click did.
    status: String,
}

impl FogCurveScreen {
    pub fn new() -> Self {
        Self { base: Base::default(), edit: CurveEdit::vanilla(), graph: Graph { x: 0, y: 0, w: 1, h: 1 }, dragging: None, status: String::new() }
    }

    /// The curve changed: it goes to the options (the file, the shaders). A first edit also switches the fog mode to the custom curve, which is
    /// the one thing that makes the edit visible.
    fn commit(&mut self) {
        let text = self.edit.curve().to_string();
        let switch = gfx_options::current().fog.mode != crate::fog_options::FogMode::Curve;
        if switch {
            self.status = "Fog Mode is now Custom Curve.".to_string();
            gfx_options::edit_many(&[("fog_curve", Some(&text)), ("fog_mode", Some("curve"))]);
        } else {
            gfx_options::edit("fog_curve", Some(&text));
        }
    }

    fn mode_text() -> String {
        let values = crate::settings_screens::snapshot();
        model::text(mc_settings::setting("fog_mode").expect("the Fog Mode row"), crate::settings_screens::env(), &values)
    }

    fn pixel_of(&self) -> impl Fn(f32, f32) -> (f32, f32) {
        let g = self.graph;
        move |x, y| g.pixel_of(x, y)
    }

    fn point_at(&self, mx: i32, my: i32) -> Option<usize> {
        self.edit.nearest(mx as f32, my as f32, GRAB_RADIUS, &self.pixel_of())
    }

    /// A left click on the graph: grabs the point under the pointer or adds one there.
    fn press(&mut self, mx: i32, my: i32) {
        if let Some(i) = self.point_at(mx, my) {
            self.dragging = Some(i);
            return;
        }
        let (x, y) = self.graph.point_at(mx, my);
        match self.edit.add(x, y) {
            Ok(i) => {
                self.dragging = Some(i);
                self.commit();
            }
            Err(AddError::Full) => self.status = format!("\u{a7}cThe curve has {MAX_CURVE_POINTS} points at most."),
            Err(AddError::TooClose(_)) => self.status = "\u{a7}7Too close to another point.".to_string(),
        }
    }

    /// A right click on the graph: removes the point under the pointer.
    fn remove_at(&mut self, mx: i32, my: i32) {
        if let Some(i) = self.point_at(mx, my) {
            if self.edit.remove(i) {
                self.commit();
            } else {
                self.status = "\u{a7}7The end points stay (and so do the last two).".to_string();
            }
        }
    }

    fn reset(&mut self) {
        self.edit = CurveEdit::vanilla();
        self.dragging = None;
        self.commit();
        self.status = "Reset to vanilla's fog.".to_string();
    }

    fn cycle_mode(&mut self) {
        if let Some(v) = model::next_choice("fog_mode", &crate::settings_screens::snapshot()) {
            gfx_options::edit("fog_mode", Some(&v));
        }
        self.base.button(MODE).message = Self::mode_text();
    }

    /// The labels, the line under the graph.
    fn read_out(&self, ctx: &Ctx, mouse: (i32, i32)) -> String {
        let blocks = ctx.options.render_distance_blocks() as f32;
        let describe = |x: f32, y: f32| format!("distance {:.0}% ({:.0} blocks), fog {:.2}", x * 100.0, x * blocks, y);
        if let Some(i) = self.dragging.or_else(|| self.point_at(mouse.0, mouse.1)) {
            let (x, y) = self.edit.floats()[i];
            return format!("\u{a7}ePoint {} of {}: {}", i + 1, self.edit.len(), describe(x, y));
        }
        if self.graph.contains(mouse.0, mouse.1) {
            let (x, _) = self.graph.point_at(mouse.0, mouse.1);
            return format!("\u{a7}7On the curve: {}", describe(x, self.edit.amount(x)));
        }
        if self.status.is_empty() {
            "\u{a7}7Click: add a point. Drag: move it. Right-click: remove it.".to_string()
        } else {
            self.status.clone()
        }
    }
}

impl Default for FogCurveScreen {
    fn default() -> Self {
        Self::new()
    }
}

/// Fills the rectangle (x1, y1) to (x2, y2) with an ARGB colour.
fn rect(ctx: &mut Ctx, x1: i32, y1: i32, x2: i32, y2: i32, argb: u32) {
    gui::fill(&mut ctx.tess, x1, y1, x2, y2, argb as i32);
}

impl Screen for FogCurveScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        // (a reopened screen — a resize — keeps the points being edited)
        if self.edit == CurveEdit::vanilla() || self.edit.len() < 2 {
            self.edit = CurveEdit::new(&gfx_options::fog_curve());
        }
        let gw = (width - 90).clamp(100, 330);
        let gh = (height - 40 - 62).clamp(60, 220);
        self.graph = Graph { x: (width - gw) / 2 + 12, y: 40, w: gw, h: gh };
        let by = height - 28;
        let x0 = width / 2 - 150;
        self.base.buttons.push(Button::sized(RESET, x0, by, 80, 20, "Reset"));
        self.base.buttons.push(Button::sized(MODE, x0 + 85, by, 130, 20, &Self::mode_text()));
        self.base.buttons.push(Button::sized(DONE, x0 + 220, by, 80, 20, &ctx.lang.translate("gui.done")));
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        // (in a world the picture behind stays as it is: it shows the fog; the menu's dirt background otherwise)
        if !ctx.in_world {
            render_background(ctx, self.base.width, self.base.height);
        }
        let (w, g) = (self.base.width, self.graph);
        gui::draw_centered_string(ctx, "Fog Curve", w / 2, 6, 16777215);
        // the panel: a grey frame round a dark field
        rect(ctx, g.x - 2, g.y - 2, g.x + g.w + 2, g.y - 1, 0xFF8B8B8B);
        rect(ctx, g.x - 2, g.y + g.h + 1, g.x + g.w + 2, g.y + g.h + 2, 0xFF8B8B8B);
        rect(ctx, g.x - 2, g.y - 1, g.x - 1, g.y + g.h + 1, 0xFF8B8B8B);
        rect(ctx, g.x + g.w + 1, g.y - 1, g.x + g.w + 2, g.y + g.h + 1, 0xFF8B8B8B);
        rect(ctx, g.x - 1, g.y - 1, g.x + g.w + 1, g.y + g.h + 1, 0xD0101010);
        // the grid: a line each quarter, the middle ones brighter
        for q in 0..=4 {
            let (gx, gy) = (g.x + g.w * q / 4, g.y + g.h * q / 4);
            let c = if q == 2 { 0x58FFFFFF } else { 0x30FFFFFF };
            if q > 0 && q < 4 {
                rect(ctx, gx, g.y, gx + 1, g.y + g.h, c);
                rect(ctx, g.x, gy, g.x + g.w, gy + 1, c);
            }
        }
        // the area under the curve, then the line
        let curve = self.edit.curve();
        let py = |amount: f32| g.y + ((1.0 - amount) * g.h as f32).round() as i32;
        for c in 0..g.w {
            let (a, b) = (py(curve.amount(c as f32 / g.w as f32)), py(curve.amount((c + 1) as f32 / g.w as f32)));
            rect(ctx, g.x + c, a.min(b), g.x + c + 1, g.y + g.h, 0x28FFFFFF);
            rect(ctx, g.x + c, a.min(b), g.x + c + 1, a.max(b) + 1, 0xFFFFFFFF);
        }
        // the points: black square, white inside (yellow under the pointer or being dragged)
        let hot = self.dragging.or_else(|| self.point_at(mouse_x, mouse_y));
        for (i, (x, y)) in self.edit.floats().into_iter().enumerate() {
            let (px, py) = g.pixel_of(x, y);
            let (px, py) = (px.round() as i32, py.round() as i32);
            rect(ctx, px - 3, py - 3, px + 4, py + 4, 0xFF000000);
            rect(ctx, px - 2, py - 2, px + 3, py + 3, if Some(i) == hot { 0xFFFFFF55 } else { 0xFFFFFFFF });
        }
        // the axes
        let blocks = ctx.options.render_distance_blocks();
        for (text, y) in [("1.0", g.y - 4), ("0.5", g.y + g.h / 2 - 4), ("0", g.y + g.h - 4)] {
            let tw = ctx.font.width(text);
            gui::draw_string(ctx, text, g.x - 6 - tw, y, 10526880);
        }
        let fw = ctx.font.width("Fog");
        gui::draw_string(ctx, "Fog", g.x - 6 - fw, g.y - 12, 16777215);
        let ty = g.y + g.h + 5;
        gui::draw_string(ctx, "0", g.x - 2, ty, 10526880);
        gui::draw_centered_string(ctx, "Distance", g.x + g.w / 2, ty, 16777215);
        let end = format!("{blocks} blocks");
        let ew = ctx.font.width(&end);
        gui::draw_string(ctx, &end, g.x + g.w - ew + 2, ty, 10526880);
        // what is under the pointer
        let line = self.read_out(ctx, (mouse_x, mouse_y));
        gui::draw_centered_string(ctx, &line, w / 2, ty + 14, 16777215);
        if !ctx.in_world {
            let note = "Open a world to see the fog while you edit.";
            gui::draw_centered_string(ctx, note, w / 2, 18, 8421504);
        } else if !gfx_options::vulkan_running() {
            gui::draw_centered_string(ctx, "OpenGL draws vanilla fog: the curve shows with the Vulkan renderer.", w / 2, 18, 16733525);
        }
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        if let Some(&id) = self.base.clicked(ctx, mouse_x, mouse_y, button).first() {
            match id {
                DONE => {
                    ctx.options.save();
                    return Action::Back;
                }
                RESET => self.reset(),
                MODE => self.cycle_mode(),
                _ => {}
            }
            return Action::None;
        }
        if self.graph.contains(mouse_x, mouse_y) {
            self.status.clear();
            match button {
                0 => self.press(mouse_x, mouse_y),
                1 => self.remove_at(mouse_x, mouse_y),
                _ => {}
            }
        }
        Action::None
    }

    fn mouse_dragged(&mut self, _ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) {
        if let (Some(i), 0) = (self.dragging, button) {
            let (x, y) = self.graph.point_at(mouse_x, mouse_y);
            let before = self.edit.points()[i];
            if self.edit.move_to(i, x, y) != before {
                self.commit();
            }
        }
    }

    fn mouse_released(&mut self, _ctx: &mut Ctx, _x: i32, _y: i32, button: i32) {
        if button == 0 {
            self.dragging = None;
        }
        self.base.released(button);
    }

    fn removed(&mut self) {
        gfx_options::save_if_dirty();
    }

    /// `--do screen:WHAT`: `add:x,y` (a point, both 0 to 1), `move:i,x,y` (point i, from 0), `remove:i`, `reset`, `mode`, `done` — the
    /// operations of the mouse, for scripted runs and tests.
    fn script_screen(&mut self, ctx: &mut Ctx, what: &str) -> Option<Action> {
        let (name, args) = what.split_once(':').unwrap_or((what, ""));
        let n: Vec<f32> = args.split(',').filter_map(|v| v.trim().parse().ok()).collect();
        let arg = |i: usize| n.get(i).copied().unwrap_or(0.0);
        match name.trim().to_ascii_lowercase().as_str() {
            "add" => match self.edit.add(arg(0), arg(1)) {
                Ok(_) => self.commit(),
                Err(e) => eprintln!("[client] fog curve: add {e:?}"),
            },
            "move" => {
                let i = arg(0) as usize;
                if i < self.edit.len() {
                    self.edit.move_to(i, arg(1), arg(2));
                    self.commit();
                }
            }
            "remove" => {
                if self.edit.remove(arg(0) as usize) {
                    self.commit();
                }
            }
            "reset" => self.reset(),
            "mode" => self.cycle_mode(),
            "done" => {
                ctx.options.save();
                return Some(Action::Back);
            }
            other => eprintln!("[client] screen:{other}: the fog curve editor has no such step"),
        }
        Some(Action::None)
    }
}
