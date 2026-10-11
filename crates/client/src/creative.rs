//! The sandbox's inventory: the hotbar, the creative item list and its screen. Not a port of `GuiContainerCreative`
//! (no tabs, search or item NBT yet): a plain grid of every block the port can place, plus a few tools.

use crate::gui;
use crate::render_world::{self, AtlasLayout, Colormaps, Icon};
use crate::screen::{Action, Screen};
use crate::Ctx;
use mc_core::block;
use mc_core::world::World;
use render_gl::gl;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

/// What a hotbar slot holds.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Stack {
    Block { id: i32, meta: i32 },
    FlintAndSteel,
    WaterBucket,
    LavaBucket,
}

impl Stack {
    /// The sprite of a tool (`textures/items/`), None for blocks.
    pub fn tool_sprite(self) -> Option<&'static str> {
        match self {
            Stack::Block { .. } => None,
            Stack::FlintAndSteel => Some("textures/items/flint_and_steel.png"),
            Stack::WaterBucket => Some("textures/items/bucket_water.png"),
            Stack::LavaBucket => Some("textures/items/bucket_lava.png"),
        }
    }

    pub fn name(self, ctx: &Ctx) -> String {
        match self {
            Stack::FlintAndSteel => ctx.lang.translate("item.flintAndSteel.name"),
            Stack::WaterBucket => format!("{} ({})", ctx.lang.translate("item.bucket.name"), ctx.lang.translate("tile.water.name")),
            Stack::LavaBucket => format!("{} ({})", ctx.lang.translate("item.bucket.name"), ctx.lang.translate("tile.lava.name")),
            Stack::Block { id, meta } => {
                let Some(p) = block::by_id(id) else { return format!("Block {id}") };
                let base = match p.key {
                    Some(k) => {
                        let name = ctx.lang.translate(&format!("tile.{k}.name"));
                        if name.starts_with("tile.") { k.to_string() } else { name }
                    }
                    None => format!("Block {id}"),
                };
                if meta != 0 || has_variants(id) {
                    format!("{base} [{id}:{meta}]")
                } else {
                    format!("{base} [{id}]")
                }
            }
        }
    }
}

/// Nine slots and the selected one.
pub struct Hotbar {
    pub slots: [Option<Stack>; 9],
    pub selected: usize,
    /// Ticks the selected item's name stays on screen.
    pub label: i32,
}

pub type SharedHotbar = Rc<RefCell<Hotbar>>;

impl Hotbar {
    pub fn new() -> Self {
        let b = |id| Some(Stack::Block { id, meta: 0 });
        Self {
            slots: [b(46), b(33), b(29), b(152), Some(Stack::FlintAndSteel), Some(Stack::WaterBucket), Some(Stack::LavaBucket), b(12), b(1)],
            selected: 0,
            label: 40,
        }
    }

    pub fn current(&self) -> Option<Stack> {
        self.slots[self.selected]
    }

    pub fn select(&mut self, i: usize) {
        self.selected = i.min(8);
        self.label = 40;
    }
}

/// Blocks with subtypes in their metadata: how many.
fn variants(id: i32) -> i32 {
    match id {
        5 | 6 | 17 | 18 | 98 | 125 | 126 => 4,
        24 => 3,
        35 | 159 | 171 => 16,
        43 | 44 => 8,
        155 => 3,
        _ => 1,
    }
}

fn has_variants(id: i32) -> bool {
    variants(id) > 1
}

/// Blocks that need more than a block to be placed or that make no sense as an item.
const EXCLUDED: [i32; 24] = [8, 9, 10, 11, 26, 34, 36, 55, 60, 63, 64, 68, 71, 74, 90, 92, 94, 104, 105, 117, 118, 119, 127, 140];

/// Every block the port can place and the preview can draw, with its subtypes, then the tools.
pub fn entries(colors: &Colormaps) -> Vec<Stack> {
    let mut v = Vec::new();
    for id in 1..=173 {
        if EXCLUDED.contains(&id) || !World::can_place_id(id) || render_world::icon_of(id, 0, colors).is_none() {
            continue;
        }
        let (first, n) = if id == 31 { (1, 2) } else { (0, variants(id)) };
        for meta in first..first + n {
            v.push(Stack::Block { id, meta });
        }
    }
    // redstone dust, repeaters and the like need more than a block: dust is the one that works as a plain block
    v.push(Stack::Block { id: 55, meta: 0 });
    v.push(Stack::FlintAndSteel);
    v.push(Stack::WaterBucket);
    v.push(Stack::LavaBucket);
    v
}

/// A 16x16 sprite from a PNG, drawn at (x, y) `size` pixels wide.
pub fn draw_sprite(ctx: &mut Ctx, path: &str, x: i32, y: i32, size: i32) {
    ctx.bind(path);
    let (x, y, s) = (x as f32, y as f32, size as f32);
    unsafe {
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
        gl::Begin(gl::QUADS);
        gl::TexCoord2f(0.0, 0.0);
        gl::Vertex2f(x, y);
        gl::TexCoord2f(0.0, 1.0);
        gl::Vertex2f(x, y + s);
        gl::TexCoord2f(1.0, 1.0);
        gl::Vertex2f(x + s, y + s);
        gl::TexCoord2f(1.0, 0.0);
        gl::Vertex2f(x + s, y);
        gl::End();
    }
}

/// What the icon drawers need from the running world.
#[derive(Clone)]
pub struct IconSheet {
    pub atlas: u32,
    pub layout: AtlasLayout,
    pub colors: Arc<Colormaps>,
}

impl IconSheet {
    /// Draws a stack as an icon at (x, y), 16 pixels wide.
    pub fn draw(&self, ctx: &mut Ctx, stack: Stack, x: i32, y: i32) {
        unsafe {
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
            gl::Enable(gl::ALPHA_TEST);
            gl::AlphaFunc(gl::GREATER, 0.1);
            gl::Enable(gl::TEXTURE_2D);
        }
        match stack {
            Stack::Block { id, meta } => {
                if let Some(icon) = render_world::icon_of(id, meta, &self.colors) {
                    unsafe { gl::BindTexture(gl::TEXTURE_2D, self.atlas) };
                    let size = if matches!(icon, Icon::Cube { .. }) { 16.0 } else { 14.0 };
                    let off = (16.0 - size) / 2.0;
                    render_world::draw_icon(&self.layout, &icon, x as f32 + off, y as f32 + off, size);
                }
            }
            tool => {
                if let Some(path) = tool.tool_sprite() {
                    draw_sprite(ctx, path, x, y, 16);
                }
            }
        }
        unsafe {
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
            gl::Disable(gl::BLEND);
        }
    }
}

const COLS: i32 = 9;
const ROWS: i32 = 5;
const CELL: i32 = 18;

/// The creative inventory: pick a block or tool into the selected hotbar slot.
pub struct CreativeScreen {
    width: i32,
    height: i32,
    hotbar: SharedHotbar,
    entries: Vec<Stack>,
    icons: IconSheet,
    page: i32,
    /// The cell under the mouse as an index into `entries`, from the last render.
    hover: Option<usize>,
    hover_slot: Option<usize>,
}

impl CreativeScreen {
    pub fn new(hotbar: SharedHotbar, icons: IconSheet) -> Self {
        let entries = entries(&icons.colors);
        Self { width: 0, height: 0, hotbar, entries, icons, page: 0, hover: None, hover_slot: None }
    }

    fn pages(&self) -> i32 {
        ((self.entries.len() as i32 + COLS * ROWS - 1) / (COLS * ROWS)).max(1)
    }

    fn origin(&self) -> (i32, i32) {
        (self.width / 2 - COLS * CELL / 2, self.height / 2 - (ROWS * CELL + 66) / 2 + 14)
    }

    fn cell_at(&self, mx: i32, my: i32) -> Option<usize> {
        let (ox, oy) = self.origin();
        let (cx, cy) = ((mx - ox).div_euclid(CELL), (my - oy).div_euclid(CELL));
        if (0..COLS).contains(&cx) && (0..ROWS).contains(&cy) && mx >= ox && my >= oy {
            let i = (self.page * COLS * ROWS + cy * COLS + cx) as usize;
            (i < self.entries.len()).then_some(i)
        } else {
            None
        }
    }

    fn slot_at(&self, mx: i32, my: i32) -> Option<usize> {
        let (ox, oy) = self.origin();
        let y = oy + ROWS * CELL + 14;
        let cx = (mx - ox).div_euclid(CELL);
        (mx >= ox && (0..COLS).contains(&cx) && (y..y + CELL).contains(&my)).then_some(cx as usize)
    }
}

impl Screen for CreativeScreen {
    fn init(&mut self, _ctx: &mut Ctx, width: i32, height: i32) {
        self.width = width;
        self.height = height;
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        for d in std::mem::take(&mut ctx.wheel) {
            self.page = (self.page + if d < 0 { 1 } else { -1 }).clamp(0, self.pages() - 1);
        }
        gui::fill_gradient(&mut ctx.tess, 0.0, 0, 0, self.width, self.height, -1072689136, -804253680);
        let (ox, oy) = self.origin();
        let (pw, ph) = (COLS * CELL + 16, ROWS * CELL + 66);
        gui::fill(&mut ctx.tess, ox - 8, oy - 22, ox - 8 + pw, oy - 22 + ph + 14, 0xE0C6C6C6u32 as i32);
        gui::fill(&mut ctx.tess, ox - 6, oy - 20, ox - 8 + pw - 2, oy - 22 + ph + 12, 0xFF8B8B8Bu32 as i32);
        let title = format!("Creative inventory   page {}/{}", self.page + 1, self.pages());
        gui::draw_string(ctx, &title, ox - 4, oy - 17, 0x404040);
        self.hover = self.cell_at(mouse_x, mouse_y);
        self.hover_slot = self.slot_at(mouse_x, mouse_y);
        // the grid
        for row in 0..ROWS {
            for col in 0..COLS {
                let (x, y) = (ox + col * CELL, oy + row * CELL);
                let i = (self.page * COLS * ROWS + row * COLS + col) as usize;
                gui::fill(&mut ctx.tess, x, y, x + CELL - 1, y + CELL - 1, 0xFF373737u32 as i32);
                gui::fill(&mut ctx.tess, x + 1, y + 1, x + CELL - 1, y + CELL - 1, 0xFF8B8B8Bu32 as i32);
                if let Some(&stack) = self.entries.get(i) {
                    self.icons.draw(ctx, stack, x + 1, y + 1);
                }
                if self.hover == Some(i) {
                    gui::fill(&mut ctx.tess, x + 1, y + 1, x + CELL - 1, y + CELL - 1, 0x80FFFFFFu32 as i32);
                }
            }
        }
        // the hotbar
        let hy = oy + ROWS * CELL + 14;
        let (selected, slots) = {
            let h = self.hotbar.borrow();
            (h.selected, h.slots)
        };
        for (i, slot) in slots.iter().enumerate() {
            let x = ox + i as i32 * CELL;
            let edge = if i == selected { 0xFFFFFFFFu32 } else { 0xFF373737u32 };
            gui::fill(&mut ctx.tess, x, hy, x + CELL - 1, hy + CELL - 1, edge as i32);
            gui::fill(&mut ctx.tess, x + 1, hy + 1, x + CELL - 2, hy + CELL - 2, 0xFF8B8B8Bu32 as i32);
            if let Some(stack) = slot {
                self.icons.draw(ctx, *stack, x + 1, hy + 1);
            }
            if self.hover_slot == Some(i) {
                gui::fill(&mut ctx.tess, x + 1, hy + 1, x + CELL - 2, hy + CELL - 2, 0x80FFFFFFu32 as i32);
            }
        }
        gui::draw_string(ctx, "Click: into the selected slot   1-9: into that slot", ox - 4, hy + CELL + 4, 0x404040);
        gui::draw_string(ctx, "Wheel / arrows: page   E or Esc: close", ox - 4, hy + CELL + 14, 0x404040);
        // the tooltip
        let tip = self.hover.map(|i| self.entries[i]).or_else(|| self.hover_slot.and_then(|i| slots[i]));
        if let Some(stack) = tip {
            let text = stack.name(ctx);
            let w = ctx.font.width(&text);
            gui::fill(&mut ctx.tess, mouse_x + 8, mouse_y - 16, mouse_x + 14 + w, mouse_y - 3, 0xF0100010u32 as i32);
            gui::draw_string(ctx, &text, mouse_x + 11, mouse_y - 14, 0xFFFFFF);
        }
    }

    fn mouse_clicked(&mut self, _ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        if let Some(i) = self.cell_at(mouse_x, mouse_y) {
            let mut h = self.hotbar.borrow_mut();
            let s = h.selected;
            h.slots[s] = Some(self.entries[i]);
        } else if let Some(i) = self.slot_at(mouse_x, mouse_y) {
            let mut h = self.hotbar.borrow_mut();
            if button == 1 {
                h.slots[i] = None;
            } else {
                h.select(i);
            }
        }
        Action::None
    }

    fn key_pressed(&mut self, _ctx: &mut Ctx, _chr: char, key: i32) -> Action {
        match key {
            crate::keys::ESCAPE | 18 => return Action::Close,
            2..=10 => {
                let slot = (key - 2) as usize;
                let mut h = self.hotbar.borrow_mut();
                match self.hover {
                    Some(i) => h.slots[slot] = Some(self.entries[i]),
                    None => h.select(slot),
                }
            }
            crate::keys::LEFT => self.page = (self.page - 1).max(0),
            crate::keys::RIGHT => self.page = (self.page + 1).min(self.pages() - 1),
            _ => {}
        }
        Action::None
    }
}
