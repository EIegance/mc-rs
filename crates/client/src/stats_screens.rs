//! `AchievementsScreen` (the scrolling map of the achievements) and `StatsScreen` (General / Blocks / Items), both opened from the
//! game menu. They read `Minecraft.stats`, the open record of [`crate::client_stats::ClientStats`].

use crate::client_stats::ClientStats;
use crate::container::draw_sprite;
use crate::gui::{self, Button};
use crate::item_render::{lighting, ItemRenderer, RESCALE_NORMAL};
use crate::screen::{render_background, Action, Base, Screen};
use crate::widgets::ListWidget;
use crate::Ctx;
use mc_core::stats::{self, Achievement, PlayerStats, ACHIEVEMENTS};
use render_gl::gl;
use std::cell::RefCell;
use std::rc::Rc;

// ---- AchievementsScreen

/// `AchievementsScreen.MIN_COLUMN` ...: the scroll limits from the achievements' columns and rows.
fn scroll_limits() -> (i32, i32, i32, i32) {
    let (min_c, min_r, max_c, max_r) = stats::achievement_bounds();
    (min_c * 24 - 112, min_r * 24 - 112, max_c * 24 - 77, max_r * 24 - 77)
}

/// The block whose sprite fills the tile at `row` (the world's depth) of the background: `Random(1234 + column)` and the row decide
/// (sand at the top, dirt, stone with coal / iron / redstone / diamond ore, bedrock at the bottom).
pub fn background_tile(random: &mut mc_jvm::JavaRandom, column: i32, row: i32) -> &'static str {
    random.set_seed((1234 + column) as i64);
    random.next_int();
    let n = random.next_int_bounded(1 + row) + row / 2;
    if n > 37 || row == 35 {
        "bedrock"
    } else if n == 22 {
        if random.next_int_bounded(2) == 0 {
            "diamond_ore"
        } else {
            "redstone_ore"
        }
    } else if n == 10 {
        "iron_ore"
    } else if n == 8 {
        "coal_ore"
    } else if n > 4 {
        "stone"
    } else if n > 0 {
        "dirt"
    } else {
        "sand"
    }
}

pub struct AchievementsScreen {
    base: Base,
    icon_width: i32,
    icon_height: i32,
    prev_mouse_x: i32,
    prev_mouse_y: i32,
    mouse_x: f64,
    mouse_y: f64,
    scaled_mouse_dx: f64,
    scaled_mouse_dy: f64,
    scroll_x: f64,
    scroll_y: f64,
    scroll: i32,
    random: mc_jvm::JavaRandom,
}

impl Default for AchievementsScreen {
    fn default() -> Self {
        Self::new()
    }
}

impl AchievementsScreen {
    pub fn new() -> Self {
        let (var2, var3) = (141, 141);
        let x = (ACHIEVEMENTS[0].column * 24 - var2 / 2 - 12) as f64;
        let y = (ACHIEVEMENTS[0].row * 24 - var3 / 2) as f64;
        Self {
            base: Base::default(),
            icon_width: 256,
            icon_height: 202,
            prev_mouse_x: 0,
            prev_mouse_y: 0,
            mouse_x: x,
            mouse_y: y,
            scaled_mouse_dx: x,
            scaled_mouse_dy: y,
            scroll_x: x,
            scroll_y: y,
            scroll: 0,
            random: mc_jvm::JavaRandom::new(0),
        }
    }

    /// The part of `render` that moves the map with the mouse (a press inside the window drags it).
    fn drag(&mut self, ctx: &Ctx, mouse_x: i32, mouse_y: i32) {
        let (min_c, min_r, max_c, max_r) = scroll_limits();
        if ctx.ui_mouse_down {
            let var4 = (self.base.width - self.icon_width) / 2;
            let var5 = (self.base.height - self.icon_height) / 2;
            let var6 = var4 + 8;
            let var7 = var5 + 17;
            if (self.scroll == 0 || self.scroll == 1) && mouse_x >= var6 && mouse_x < var6 + 224 && mouse_y >= var7 && mouse_y < var7 + 155 {
                if self.scroll == 0 {
                    self.scroll = 1;
                } else {
                    self.scaled_mouse_dx -= (mouse_x - self.prev_mouse_x) as f64;
                    self.scaled_mouse_dy -= (mouse_y - self.prev_mouse_y) as f64;
                    self.mouse_x = self.scaled_mouse_dx;
                    self.scroll_x = self.scaled_mouse_dx;
                    self.mouse_y = self.scaled_mouse_dy;
                    self.scroll_y = self.scaled_mouse_dy;
                }
                self.prev_mouse_x = mouse_x;
                self.prev_mouse_y = mouse_y;
            }
            if self.scroll_x < min_c as f64 {
                self.scroll_x = min_c as f64;
            }
            if self.scroll_y < min_r as f64 {
                self.scroll_y = min_r as f64;
            }
            if self.scroll_x >= max_c as f64 {
                self.scroll_x = (max_c - 1) as f64;
            }
            if self.scroll_y >= max_r as f64 {
                self.scroll_y = (max_r - 1) as f64;
            }
        } else {
            self.scroll = 0;
        }
    }

    /// `renderIcons(mouseX, mouseY, tickDelta)`.
    fn render_icons(&mut self, ctx: &mut Ctx, stats: &PlayerStats, mouse_x: i32, mouse_y: i32, delta: f32) {
        let (min_c, min_r, max_c, max_r) = scroll_limits();
        let mut var4 = (self.mouse_x + (self.scaled_mouse_dx - self.mouse_x) * delta as f64).floor() as i32;
        let mut var5 = (self.mouse_y + (self.scaled_mouse_dy - self.mouse_y) * delta as f64).floor() as i32;
        if var4 < min_c {
            var4 = min_c;
        }
        if var5 < min_r {
            var5 = min_r;
        }
        if var4 >= max_c {
            var4 = max_c - 1;
        }
        if var5 >= max_r {
            var5 = max_r - 1;
        }
        let var6 = (self.base.width - self.icon_width) / 2;
        let var7 = (self.base.height - self.icon_height) / 2;
        let var8 = var6 + 16;
        let var9 = var7 + 17;
        unsafe {
            gl::DepthFunc(gl::GEQUAL);
            gl::PushMatrix();
            gl::Translatef(0.0, 0.0, -200.0);
            gl::Enable(gl::TEXTURE_2D);
            gl::Disable(gl::LIGHTING);
            gl::Enable(RESCALE_NORMAL);
            gl::Enable(gl::COLOR_MATERIAL);
        }
        let var10 = (var4 + 288) >> 4;
        let var11 = (var5 + 288) >> 4;
        let var12 = (var4 + 288) % 16;
        let var13 = (var5 + 288) % 16;
        let mut var20 = 0;
        while var20 * 16 - var13 < 155 {
            let var21 = 0.6f32 - (var11 + var20) as f32 / 25.0f32 * 0.3f32;
            unsafe { gl::Color4f(var21, var21, var21, 1.0) };
            let mut var22 = 0;
            while var22 * 16 - var12 < 224 {
                let name = background_tile(&mut self.random, var10 + var22, var11 + var20);
                let uv = ctx.bind_atlas_sprite(0, Some(name));
                draw_sprite(var8 + var22 * 16 - var12, var9 + var20 * 16 - var13, 16, 16, 0.0, uv);
                var22 += 1;
            }
            var20 += 1;
        }
        unsafe {
            gl::Enable(gl::DEPTH_TEST);
            gl::DepthFunc(gl::LEQUAL);
            gl::Disable(gl::TEXTURE_2D);
        }
        let time = ctx.time_ms();
        let pulse = ((time % 600) as f64 / 600.0 * std::f64::consts::PI * 2.0).sin();
        for a in ACHIEVEMENTS.iter() {
            let Some(p) = a.parent else { continue };
            let parent = &ACHIEVEMENTS[p];
            let var34 = a.column * 24 - var4 + 11 + var8;
            let var37 = a.row * 24 - var5 + 11 + var9;
            let var40 = parent.column * 24 - var4 + 11 + var8;
            let var25 = parent.row * 24 - var5 + 11 + var9;
            let taken = stats.has_achievement(a.id());
            let parent_ok = stats.has_parent_achievement(a);
            let var28 = if pulse > 0.6 { 255 } else { 130 };
            let mut var29 = -16777216;
            if taken {
                var29 = -9408400;
            } else if parent_ok {
                var29 = 65280i32.wrapping_add(var28 << 24);
            }
            self.draw_horizontal_line(ctx, var34, var40, var37, var29);
            self.draw_vertical_line(ctx, var40, var37, var25, var29);
        }
        let mut hovered: Option<&'static Achievement> = None;
        let mut items = ItemRenderer::default();
        lighting::turn_on_gui();
        unsafe {
            gl::Disable(gl::LIGHTING);
            gl::Enable(RESCALE_NORMAL);
            gl::Enable(gl::COLOR_MATERIAL);
        }
        for a in ACHIEVEMENTS.iter() {
            let var41 = a.column * 24 - var4;
            let var43 = a.row * 24 - var5;
            if var41 >= -24 && var43 >= -24 && var41 <= 224 && var43 <= 155 {
                if stats.has_achievement(a.id()) {
                    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
                } else if stats.has_parent_achievement(a) {
                    let v = if pulse < 0.6 { 0.6f32 } else { 0.8f32 };
                    unsafe { gl::Color4f(v, v, v, 1.0) };
                } else {
                    unsafe { gl::Color4f(0.3, 0.3, 0.3, 1.0) };
                }
                ctx.bind("textures/gui/achievement/achievement_background.png");
                let var48 = var8 + var41;
                let var51 = var9 + var43;
                if a.challenge {
                    gui::draw_texture(&mut ctx.tess, 0.0, var48 - 2, var51 - 2, 26, 202, 26, 26);
                } else {
                    gui::draw_texture(&mut ctx.tess, 0.0, var48 - 2, var51 - 2, 0, 202, 26, 26);
                }
                if !stats.has_parent_achievement(a) {
                    unsafe { gl::Color4f(0.1, 0.1, 0.1, 1.0) };
                    items.apply_color_tint = false;
                }
                unsafe {
                    gl::Enable(gl::LIGHTING);
                    gl::Enable(gl::CULL_FACE);
                }
                let icon = mc_core::item::ItemStack::new(a.icon, 1, 0);
                items.render_gui_item_with_glint(ctx, Some(&icon), var48 + 3, var51 + 3);
                unsafe { gl::Disable(gl::LIGHTING) };
                if !stats.has_parent_achievement(a) {
                    items.apply_color_tint = true;
                }
                unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
                if mouse_x >= var8 && mouse_y >= var9 && mouse_x < var8 + 224 && mouse_y < var9 + 155 && mouse_x >= var48 && mouse_x <= var48 + 22 && mouse_y >= var51 && mouse_y <= var51 + 22 {
                    hovered = Some(a);
                }
            }
        }
        unsafe {
            gl::Disable(gl::DEPTH_TEST);
            gl::Enable(gl::BLEND);
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
        }
        ctx.bind("textures/gui/achievement/achievement_background.png");
        gui::draw_texture(&mut ctx.tess, 0.0, var6, var7, 0, 0, self.icon_width, self.icon_height);
        unsafe {
            gl::PopMatrix();
            gl::DepthFunc(gl::LEQUAL);
            gl::Disable(gl::DEPTH_TEST);
            gl::Enable(gl::TEXTURE_2D);
        }
        self.base.render_buttons(ctx, mouse_x, mouse_y);
        if let Some(h) = hovered {
            self.render_tooltip(ctx, stats, h, mouse_x, mouse_y);
        }
        unsafe {
            gl::Enable(gl::DEPTH_TEST);
            gl::Enable(gl::LIGHTING);
        }
        lighting::turn_off();
    }

    fn render_tooltip(&self, ctx: &mut Ctx, stats: &PlayerStats, a: &Achievement, mouse_x: i32, mouse_y: i32) {
        let name = ctx.lang.translate(&a.key());
        let description = crate::client_stats::achievement_description(a, &ctx.lang, &ctx.options);
        let (var42, var44) = (mouse_x + 12, mouse_y - 4);
        let parent_ok = stats.has_parent_achievement(a);
        if parent_ok {
            let var49 = ctx.font.width(&name).max(120);
            let mut var52 = ctx.font.split_and_get_height(&description, var49);
            if stats.has_achievement(a.id()) {
                var52 += 12;
            }
            gui::fill_gradient(&mut ctx.tess, 0.0, var42 - 3, var44 - 3, var42 + var49 + 3, var44 + var52 + 3 + 12, -1073741824, -1073741824);
            ctx.font.split_and_draw(&mut ctx.res, &mut ctx.tess, &description, var42, var44 + 12, var49, -6250336);
            if stats.has_achievement(a.id()) {
                let taken = ctx.lang.translate("achievement.taken");
                ctx.font.draw_with_shadow(&mut ctx.res, &mut ctx.tess, &taken, var42, var44 + var52 + 4, -7302913);
            }
        } else {
            let var50 = ctx.font.width(&name).max(120);
            let parent = &ACHIEVEMENTS[a.parent.expect("a locked achievement has a parent")];
            let parent_name = ctx.lang.translate(&parent.key());
            let requires = ctx.lang.translate_format("achievement.requires", &[&parent_name]);
            let var55 = ctx.font.split_and_get_height(&requires, var50);
            gui::fill_gradient(&mut ctx.tess, 0.0, var42 - 3, var44 - 3, var42 + var50 + 3, var44 + var55 + 12 + 3, -1073741824, -1073741824);
            ctx.font.split_and_draw(&mut ctx.res, &mut ctx.tess, &requires, var42, var44 + 12, var50, -9416624);
        }
        let color = if parent_ok {
            if a.challenge {
                -128
            } else {
                -1
            }
        } else if a.challenge {
            -8355776
        } else {
            -8355712
        };
        ctx.font.draw_with_shadow(&mut ctx.res, &mut ctx.tess, &name, var42, var44, color);
    }

    /// `GuiElement.drawHorizontalLine(x1, x2, y, color)`.
    fn draw_horizontal_line(&self, ctx: &mut Ctx, mut x1: i32, mut x2: i32, y: i32, color: i32) {
        if x2 < x1 {
            std::mem::swap(&mut x1, &mut x2);
        }
        gui::fill(&mut ctx.tess, x1, y, x2 + 1, y + 1, color);
    }

    /// `GuiElement.drawVerticalLine(x, y1, y2, color)`.
    fn draw_vertical_line(&self, ctx: &mut Ctx, x: i32, mut y1: i32, mut y2: i32, color: i32) {
        if y2 < y1 {
            std::mem::swap(&mut y1, &mut y2);
        }
        gui::fill(&mut ctx.tess, x, y1 + 1, x + 1, y2, color);
    }
}

impl Screen for AchievementsScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.base.buttons.push(Button::sized(1, width / 2 + 24, height / 2 + 74, 80, 20, &ctx.lang.translate("gui.done")));
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, delta: f32) {
        self.drag(ctx, mouse_x, mouse_y);
        render_background(ctx, self.base.width, self.base.height);
        let hub = ctx.stats.clone();
        {
            let h = hub.borrow();
            self.render_icons(ctx, h.store.stats(), mouse_x, mouse_y, delta);
        }
        unsafe {
            gl::Disable(gl::LIGHTING);
            gl::Disable(gl::DEPTH_TEST);
        }
        // setTitle()
        let (x, y) = ((self.base.width - self.icon_width) / 2, (self.base.height - self.icon_height) / 2);
        ctx.font.draw(&mut ctx.res, &mut ctx.tess, "Achievements", x + 15, y + 5, 4210752, false);
        unsafe {
            gl::Enable(gl::LIGHTING);
            gl::Enable(gl::DEPTH_TEST);
        }
    }

    fn tick(&mut self, _ctx: &mut Ctx) {
        self.mouse_x = self.scaled_mouse_dx;
        self.mouse_y = self.scaled_mouse_dy;
        let var1 = self.scroll_x - self.scaled_mouse_dx;
        let var3 = self.scroll_y - self.scaled_mouse_dy;
        if var1 * var1 + var3 * var3 < 4.0 {
            self.scaled_mouse_dx += var1;
            self.scaled_mouse_dy += var3;
        } else {
            self.scaled_mouse_dx += var1 * 0.85;
            self.scaled_mouse_dy += var3 * 0.85;
        }
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        if self.base.clicked(ctx, mouse_x, mouse_y, button).contains(&1) {
            Action::ResumeGame
        } else {
            Action::None
        }
    }

    fn mouse_released(&mut self, _ctx: &mut Ctx, _x: i32, _y: i32, button: i32) {
        self.base.released(button);
    }

    fn key_pressed(&mut self, ctx: &mut Ctx, _chr: char, key: i32) -> Action {
        if key == ctx.options.keys[9].code || key == crate::keys::ESCAPE {
            Action::ResumeGame
        } else {
            Action::None
        }
    }
}

// ---- StatsScreen

/// Which of the three lists is shown.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Which {
    General,
    Blocks,
    Items,
}

/// The entries and sort state of an item or block list (`AbstractStatsListWidget`).
struct ListState {
    /// `ItemStat.getItem()` of each entry.
    entries: Vec<i32>,
    clicked_icon: i32,
    selected_tab: i32,
    sort_order: i32,
    /// The blocks list (mined) or the items list (used).
    blocks: bool,
}

struct ItemList {
    list: ListWidget,
    st: ListState,
}

impl ItemList {
    fn build(stats: &PlayerStats, blocks: bool, width: i32, height: i32) -> Self {
        let mut entries = Vec::new();
        if blocks {
            for &b in stats::mined_list() {
                // (the entry's own statistic: the one registered for the block, even where the array points elsewhere)
                let shown = stats.get(stats::BLOCKS_MINED_BASE + b) > 0
                    || stats::used_stat(b).is_some_and(|s| stats.get(s) > 0)
                    || stats::crafted_stat(b).is_some_and(|s| stats.get(s) > 0);
                if shown {
                    entries.push(b);
                }
            }
        } else {
            for &i in stats::used_list() {
                let shown = stats.get(stats::ITEMS_USED_BASE + i) > 0
                    || stats::broken_stat(i).is_some_and(|s| stats.get(s) > 0)
                    || stats::crafted_stat(i).is_some_and(|s| stats.get(s) > 0);
                if shown {
                    entries.push(i);
                }
            }
        }
        let mut list = ListWidget::new(width, height, 32, height - 64, 20);
        list.header_height = 20;
        Self { list, st: ListState { entries, clicked_icon: -1, selected_tab: -1, sort_order: 0, blocks } }
    }
}

impl ListState {
    /// The statistics of the three columns for an item: the items list shows broken, crafted, used; the blocks list crafted, used, mined.
    fn columns(&self, item: i32) -> [Option<i32>; 3] {
        if self.blocks {
            [stats::crafted_stat(item), stats::used_stat(item), Some(stats::BLOCKS_MINED_BASE + item)]
        } else {
            [stats::broken_stat(item), stats::crafted_stat(item), Some(stats::ITEMS_USED_BASE + item)]
        }
    }

    /// The statistic the comparator reads for the selected tab (the arrays are indexed by the entry's item).
    fn sort_stat(&self, item: i32) -> Option<i32> {
        if self.selected_tab < 0 {
            return None;
        }
        if self.blocks {
            match self.selected_tab {
                2 => stats::mined_stat(item),
                0 => stats::crafted_stat(item),
                _ => stats::used_stat(item),
            }
        } else {
            match self.selected_tab {
                0 => stats::broken_stat(item),
                1 => stats::crafted_stat(item),
                _ => stats::used_stat(item),
            }
        }
    }

    /// `click(buttonDownTime)`: the sort by a column, then the other order, then none; the entries are sorted again.
    fn click(&mut self, column: i32, stats: &PlayerStats) {
        if column != self.selected_tab {
            self.selected_tab = column;
            self.sort_order = -1;
        } else if self.sort_order == -1 {
            self.sort_order = 1;
        } else {
            self.selected_tab = -1;
            self.sort_order = 0;
        }
        let order = self.sort_order;
        let mut entries = std::mem::take(&mut self.entries);
        entries.sort_by(|&a, &b| {
            let (sa, sb) = (self.sort_stat(a), self.sort_stat(b));
            let cmp: i32 = match (sa, sb) {
                (None, None) => a - b,
                (None, _) => 1,
                (_, None) => -1,
                (Some(sa), Some(sb)) => {
                    let (va, vb) = (stats.get(sa), stats.get(sb));
                    if va != vb {
                        va.wrapping_sub(vb).wrapping_mul(order)
                    } else {
                        a - b
                    }
                }
            };
            cmp.cmp(&0)
        });
        self.entries = entries;
    }

    fn column_header(&self, column: i32) -> &'static str {
        if self.blocks {
            match column {
                0 => "stat.crafted",
                1 => "stat.used",
                _ => "stat.mined",
            }
        } else {
            match column {
                1 => "stat.crafted",
                2 => "stat.used",
                _ => "stat.depleted",
            }
        }
    }
}

pub struct StatsScreen {
    base: Base,
    title: String,
    general: ListWidget,
    items: Option<ItemList>,
    blocks: Option<ItemList>,
    which: Which,
    /// The list shown at `init` (`selectedStatsList = generalStats` unless a scene picks another one).
    start: Which,
}

impl Default for StatsScreen {
    fn default() -> Self {
        Self::new()
    }
}

impl StatsScreen {
    pub fn new() -> Self {
        Self { base: Base::default(), title: "Select world".into(), general: ListWidget::new(0, 0, 0, 0, 10), items: None, blocks: None, which: Which::General, start: Which::General }
    }

    /// The statistics screen that opens on the `general`, `blocks` or `items` list (a scene's `screen=stats:<tab>`).
    pub fn with_tab(tab: &str) -> Self {
        let mut s = Self::new();
        s.start = match tab {
            "blocks" => Which::Blocks,
            "items" => Which::Items,
            _ => Which::General,
        };
        s
    }

    /// `renderSlot(x, y, u, v)`: a square of the stats icons sheet.
    pub(crate) fn render_slot(ctx: &mut Ctx, x: i32, y: i32, u: i32, v: i32) {
        unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
        ctx.bind("textures/gui/container/stats_icons.png");
        let s = 0.0078125f32;
        let t = &mut ctx.tess;
        t.begin();
        t.vertex_uv(x as f64, (y + 18) as f64, 0.0, (u as f32 * s) as f64, ((v + 18) as f32 * s) as f64);
        t.vertex_uv((x + 18) as f64, (y + 18) as f64, 0.0, ((u + 18) as f32 * s) as f64, ((v + 18) as f32 * s) as f64);
        t.vertex_uv((x + 18) as f64, y as f64, 0.0, ((u + 18) as f32 * s) as f64, (v as f32 * s) as f64);
        t.vertex_uv(x as f64, y as f64, 0.0, (u as f32 * s) as f64, (v as f32 * s) as f64);
        t.end();
    }

    /// `renderStatIcon(x, y, icon)`: the slot and the item.
    pub(crate) fn render_stat_icon(ctx: &mut Ctx, x: i32, y: i32, icon: i32) {
        Self::render_slot(ctx, x + 1, y + 1, 0, 0);
        unsafe { gl::Enable(RESCALE_NORMAL) };
        lighting::turn_on_gui();
        let items = ItemRenderer::default();
        items.render_gui_item(ctx, &mc_core::item::ItemStack::new(icon, 1, 0), x + 2, y + 2);
        lighting::turn_off();
        unsafe { gl::Disable(RESCALE_NORMAL) };
    }

    /// `renderStat(stat, x, y, isRowEven)`.
    fn render_stat(ctx: &mut Ctx, stats: &PlayerStats, stat: Option<i32>, x: i32, y: i32, even: bool) {
        let text = match stat {
            Some(s) => stats::Formatter::Number.format(stats.get(s)),
            None => "-".to_string(),
        };
        let w = ctx.font.width(&text);
        gui::draw_string(ctx, &text, x - w, y + 5, if even { 16777215 } else { 9474192 });
    }

    /// `renderHeader(x, y)` of an item list: the column slots (a pressed one is one pixel down and right), the sort mark, the icons.
    fn render_header(ctx: &mut Ctx, st: &ListState, x: i32, y: i32) {
        for (c, dx) in [(0, 115), (1, 165), (2, 215)] {
            if st.clicked_icon == c {
                Self::render_slot(ctx, x + dx - 18, y + 1, 0, 0);
            } else {
                Self::render_slot(ctx, x + dx - 18, y + 1, 0, 18);
            }
        }
        if st.selected_tab != -1 {
            let mut var4 = 79;
            let mut var5 = 18;
            if st.selected_tab == 1 {
                var4 = 129;
            } else if st.selected_tab == 2 {
                var4 = 179;
            }
            if st.sort_order == 1 {
                var5 = 36;
            }
            Self::render_slot(ctx, x + var4, y + 1, var5, 0);
        }
        let icons: [i32; 3] = if st.blocks { [18, 36, 54] } else { [72, 18, 36] };
        for (c, dx) in [(0, 115), (1, 165), (2, 215)] {
            let off = i32::from(st.clicked_icon == c);
            Self::render_slot(ctx, x + dx - 18 + off, y + 1 + off, icons[c as usize], 18);
        }
    }

    /// `renderDecorations(mouseX, mouseY)`: the item name over an icon, the column name over a header icon. `entry`: the entry under the
    /// mouse (`getEntryAt`), `bounds` the list's `(minY, maxY)`.
    fn render_decorations(ctx: &mut Ctx, st: &ListState, entry: Option<usize>, bounds: (i32, i32), width: i32, mouse_x: i32, mouse_y: i32) {
        if mouse_y < bounds.0 || mouse_y > bounds.1 {
            return;
        }
        let var4 = width / 2 - 92 - 16;
        let text = if let Some(i) = entry {
            if mouse_x < var4 + 40 || mouse_x > var4 + 40 + 20 {
                return;
            }
            crate::item_render::hover_name(&mc_core::item::ItemStack::new(st.entries[i], 1, 0), &ctx.lang)
        } else {
            let column = if mouse_x >= var4 + 115 - 18 && mouse_x <= var4 + 115 {
                0
            } else if mouse_x >= var4 + 165 - 18 && mouse_x <= var4 + 165 {
                1
            } else if mouse_x >= var4 + 215 - 18 && mouse_x <= var4 + 215 {
                2
            } else {
                return;
            };
            ctx.lang.translate(st.column_header(column))
        };
        let text = text.trim().to_string();
        if !text.is_empty() {
            let (x, y) = (mouse_x + 12, mouse_y - 12);
            let w = ctx.font.width(&text);
            gui::fill_gradient(&mut ctx.tess, 0.0, x - 3, y - 3, x + w + 3, y + 8 + 3, -1073741824, -1073741824);
            ctx.font.draw_with_shadow(&mut ctx.res, &mut ctx.tess, &text, x, y, -1);
        }
    }

    /// `ListWidget.render` of the items or blocks list.
    fn render_item_list(ctx: &mut Ctx, stats: &PlayerStats, l: &mut ItemList, size: (i32, i32), mouse_x: i32, mouse_y: i32) {
        render_background(ctx, size.0, size.1);
        let count = l.st.entries.len();
        let content = count as i32 * 20 + 20;
        let _ = l.list.input(ctx, mouse_x, mouse_y, count, content);
        // (`renderHeader` forgets the pressed icon when the button is up)
        if !ctx.ui_mouse_down {
            l.st.clicked_icon = -1;
        }
        if let Some((x, _y)) = l.list.header_click.take() {
            // headerClicked(x, y)
            l.st.clicked_icon = -1;
            if (79..115).contains(&x) {
                l.st.clicked_icon = 0;
            } else if (129..165).contains(&x) {
                l.st.clicked_icon = 1;
            } else if (179..215).contains(&x) {
                l.st.clicked_icon = 2;
            }
            if l.st.clicked_icon >= 0 {
                let c = l.st.clicked_icon;
                l.st.click(c, stats);
                crate::sound::click();
            }
        }
        let count = l.st.entries.len();
        let under = l.list.entry_at(mouse_x, mouse_y, count);
        let bounds = (l.list.min_y, l.list.max_y);
        let st = &l.st;
        let mut header = |ctx: &mut Ctx, x: i32, y: i32| Self::render_header(ctx, st, x, y);
        let mut entry = |ctx: &mut Ctx, index: usize, x: i32, y: i32, _h: i32| {
            let item = st.entries[index];
            Self::render_stat_icon(ctx, x + 40, y, item);
            let even = index.is_multiple_of(2);
            let cols = st.columns(item);
            Self::render_stat(ctx, stats, cols[0], x + 115, y, even);
            Self::render_stat(ctx, stats, cols[1], x + 165, y, even);
            Self::render_stat(ctx, stats, cols[2], x + 215, y, even);
        };
        let mut decor = |ctx: &mut Ctx| Self::render_decorations(ctx, st, under, bounds, size.0, mouse_x, mouse_y);
        l.list.draw_ext(ctx, count, content, None, Some(&mut header), &mut entry, Some(&mut decor));
    }
}

/// The statistics screen the Statistics button (and a scene's `screen=stats:<tab>`) opens: vanilla's `StatsScreen`, or with the extension
/// `modern_stats_screen` on the modern-style one (`modern_stats.rs`). The parity mode `vanilla_menus` always gets vanilla's.
pub fn open(tab: &str) -> Box<dyn Screen> {
    if crate::ext_options::current().modern_stats_screen && !crate::options::vanilla_menus() {
        Box::new(crate::modern_stats::ModernStatsScreen::with_tab(crate::modern_stats::Tab::from_scene(tab)))
    } else {
        Box::new(StatsScreen::with_tab(tab))
    }
}

impl Screen for StatsScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.title = ctx.lang.translate("gui.stats");
        let hub = ctx.stats.clone();
        let h = hub.borrow();
        let stats = h.store.stats();
        self.general = ListWidget::new(width, height, 32, height - 64, 10);
        self.items = Some(ItemList::build(stats, false, width, height));
        self.blocks = Some(ItemList::build(stats, true, width, height));
        self.which = self.start;
        let t = |k: &str| ctx.lang.translate(k);
        self.base.buttons.push(Button::sized(0, width / 2 + 4, height - 28, 150, 20, &t("gui.done")));
        self.base.buttons.push(Button::sized(1, width / 2 - 154, height - 52, 100, 20, &t("stat.generalButton")));
        self.base.buttons.push(Button::sized(2, width / 2 - 46, height - 52, 100, 20, &t("stat.blocksButton")));
        self.base.buttons.push(Button::sized(3, width / 2 + 62, height - 52, 100, 20, &t("stat.itemsButton")));
        if self.blocks.as_ref().is_some_and(|l| l.st.entries.is_empty()) {
            self.base.button(2).active = false;
        }
        if self.items.as_ref().is_some_and(|l| l.st.entries.is_empty()) {
            self.base.button(3).active = false;
        }
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        let hub: Rc<RefCell<ClientStats>> = ctx.stats.clone();
        let h = hub.borrow();
        let stats = h.store.stats();
        let width = self.base.width;
        match self.which {
            Which::General => {
                render_background(ctx, width, self.base.height);
                let size = stats::GENERAL.len();
                let content = size as i32 * 10;
                let _ = self.general.input(ctx, mouse_x, mouse_y, size, content);
                let mut entry = |ctx: &mut Ctx, index: usize, x: i32, y: i32, _h: i32| {
                    let g = &stats::GENERAL[index];
                    let color = if index.is_multiple_of(2) { 16777215 } else { 9474192 };
                    let name = ctx.lang.translate(g.key);
                    gui::draw_string(ctx, &name, x + 2, y + 1, color);
                    let value = g.formatter.format(stats.get(g.id));
                    let w = ctx.font.width(&value);
                    gui::draw_string(ctx, &value, x + 2 + 213 - w, y + 1, color);
                };
                self.general.draw(ctx, size, content, None, &mut entry);
            }
            Which::Items => {
                if let Some(mut l) = self.items.take() {
                    Self::render_item_list(ctx, stats, &mut l, (width, self.base.height), mouse_x, mouse_y);
                    self.items = Some(l);
                }
            }
            Which::Blocks => {
                if let Some(mut l) = self.blocks.take() {
                    Self::render_item_list(ctx, stats, &mut l, (width, self.base.height), mouse_x, mouse_y);
                    self.blocks = Some(l);
                }
            }
        }
        let title = self.title.clone();
        gui::draw_centered_string(ctx, &title, width / 2, 20, 16777215);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        for id in self.base.clicked(ctx, mouse_x, mouse_y, button) {
            match id {
                0 => return Action::Back,
                1 => self.which = Which::General,
                3 => self.which = Which::Items,
                2 => self.which = Which::Blocks,
                _ => {}
            }
        }
        Action::None
    }

    fn mouse_released(&mut self, _ctx: &mut Ctx, _x: i32, _y: i32, button: i32) {
        self.base.released(button);
    }

    /// Escape: `openScreen(null)` (the screen's parent is not restored).
    fn key_pressed(&mut self, _ctx: &mut Ctx, _chr: char, key: i32) -> Action {
        if key == crate::keys::ESCAPE {
            Action::Close
        } else {
            Action::None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::stats::*;

    #[test]
    fn the_scroll_limits_follow_the_achievement_grid() {
        assert_eq!(scroll_limits(), (-4 * 24 - 112, -5 * 24 - 112, 8 * 24 - 77, 13 * 24 - 77));
    }

    #[test]
    fn the_background_has_the_layers_of_the_original() {
        let mut r = mc_jvm::JavaRandom::new(0);
        // the top is sand / dirt, the bottom row 35 is bedrock whatever the draw
        for column in 0..40 {
            assert_eq!(background_tile(&mut r, column, 35), "bedrock");
        }
        let tiles: Vec<&str> = (0..60).map(|c| background_tile(&mut r, c, 0)).collect();
        assert!(tiles.iter().all(|t| *t == "sand"), "{tiles:?}");
        // row 3 is dirt (n = nextInt(4) + 1 is 1 to 4)
        assert!((0..60).all(|c| background_tile(&mut r, c, 3) == "dirt"));
        // the stone layers have stone and the ores over a few thousand columns, the deep rows bedrock
        let layers: std::collections::HashSet<&str> = (0..3000).flat_map(|c| (6..32).map(move |row| (c, row))).map(|(c, row)| background_tile(&mut r, c, row)).collect();
        for t in ["stone", "coal_ore", "iron_ore", "redstone_ore", "diamond_ore", "bedrock"] {
            assert!(layers.contains(t), "{t} never drawn: {layers:?}");
        }
        // the same column and row always draw the same tile (seeded with 1234 + column)
        let a = background_tile(&mut r, 7, 19);
        assert_eq!(a, background_tile(&mut r, 7, 19));
    }

    fn stats_with(values: &[(i32, i32)]) -> PlayerStats {
        let mut s = PlayerStats::new();
        for (k, v) in values {
            s.increment(*k, *v);
        }
        s
    }

    #[test]
    fn the_item_list_has_what_was_used_broken_or_crafted() {
        let stats = stats_with(&[(ITEMS_USED_BASE + 276, 3), (ITEMS_BROKEN_BASE + 257, 1), (ITEMS_CRAFTED_BASE + 258, 4), (ITEMS_USED_BASE + 1, 9)]);
        let l = ItemList::build(&stats, false, 400, 300);
        // 276 used, 257 broken, 258 crafted (a block's use is the blocks list's: 1 is below 256)
        assert_eq!(l.st.entries, vec![257, 258, 276]);
        let b = ItemList::build(&stats, true, 400, 300);
        assert_eq!(b.st.entries, vec![1], "stone: used 9 times");
    }

    #[test]
    fn clicking_a_column_sorts_descending_then_ascending_then_by_id() {
        let stats = stats_with(&[(ITEMS_USED_BASE + 260, 5), (ITEMS_USED_BASE + 270, 50), (ITEMS_USED_BASE + 280, 20)]);
        let mut l = ItemList::build(&stats, false, 400, 300);
        assert_eq!(l.st.entries, vec![260, 270, 280]);
        // column 2 (used): the first click is order -1 (most first)
        l.st.click(2, &stats);
        assert_eq!((l.st.selected_tab, l.st.sort_order), (2, -1));
        assert_eq!(l.st.entries, vec![270, 280, 260]);
        l.st.click(2, &stats);
        assert_eq!(l.st.sort_order, 1);
        assert_eq!(l.st.entries, vec![260, 280, 270]);
        l.st.click(2, &stats);
        assert_eq!((l.st.selected_tab, l.st.sort_order), (-1, 0));
        assert_eq!(l.st.entries, vec![260, 270, 280], "back to the item ids");
        // the broken column: only the pickaxe can break, the items without a statistic there sort last (ties by item id)
        l.st.click(0, &stats);
        assert_eq!(l.st.entries, vec![270, 260, 280]);
    }

    #[test]
    fn the_blocks_list_uses_the_merged_mined_statistics() {
        // grass is mined as dirt (BLOCKS_MINED[2] is the dirt statistic)
        let stats = stats_with(&[(BLOCKS_MINED_BASE + 3, 4)]);
        let b = ItemList::build(&stats, true, 400, 300);
        assert_eq!(b.st.entries, vec![3]);
        let both = stats_with(&[(BLOCKS_MINED_BASE + 3, 4), (BLOCKS_MINED_BASE + 1, 9)]);
        let mut b = ItemList::build(&both, true, 400, 300);
        b.st.click(2, &both);
        assert_eq!(b.st.entries, vec![1, 3], "most mined first");
    }
}
