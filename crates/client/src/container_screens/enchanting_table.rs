//! `EnchantingTableScreen` (enchanting_table.png) over `EnchantingTableMenu`'s slots: the three enchantment buttons with
//! their costs and the phrase in the standard galactic alphabet (`EnchantingPhrases`, seeded with the menu's `seed`).
//! The book model (`EnchantingTableBookModel`) is drawn in its own 320 x 240 viewport with the page animation of
//! `tickEnchantingScreen` (`BookState`).

use crate::container::ContainerState;
use crate::player::SharedPlayer;
use crate::Ctx;
use mc_core::item::ItemStack;
use mc_jvm::JavaRandom;
use render_gl::gl;

const GL_PROJECTION: u32 = 0x1701;
const GL_MODELVIEW: u32 = 0x1700;

/// The item slot at (25, 47), then the player's inventory (1-27) and hotbar (28-36).
pub fn slot_pos(i: usize) -> (i32, i32) {
    if i == 0 {
        (25, 47)
    } else {
        super::player_part(i, 1, 84, 142)
    }
}

/// The menu slot of the rework's lapis slot (after the hotbar).
pub const LAPIS_SLOT: usize = 37;

/// The rework's layout (design 6.2, 1.8 style on the 1.6.4 texture): the item slot moves to (15, 47), the lapis slot is at (35, 47).
pub fn slot_pos_lapis(i: usize) -> (i32, i32) {
    match i {
        0 => (15, 47),
        LAPIS_SLOT => (35, 47),
        _ => slot_pos(i),
    }
}

/// Lapis lazuli: the dye with damage 4.
pub fn is_lapis(s: &ItemStack) -> bool {
    s.id == 351 && s.metadata == 4
}

/// The hover text of an option of the rework's table (design 6.2): `10 levels, 3 Lapis Lazuli` in grey, the part the player lacks in
/// red with what they have: `3 Lapis Lazuli (you have 1)`; an offer needs its own level held (`10 levels, needs level 30 (you
/// have 12)`) though only the cost is taken. A creative player pays neither.
pub fn option_tooltip(c: &mc_core::ench_ext::table::OptionCheck, lapis_name: &str) -> String {
    if c.creative {
        return "\u{a7}7No cost in creative mode".to_string();
    }
    let levels = format!("{} level{}", c.levels, if c.levels == 1 { "" } else { "s" });
    let levels = if c.levels_ok() {
        format!("\u{a7}7{levels}")
    } else if c.required > c.levels {
        format!("\u{a7}c{levels}, needs level {} (you have {})", c.required, c.have_levels)
    } else {
        format!("\u{a7}c{levels} (you have {})", c.have_levels)
    };
    let lapis = format!("{} {lapis_name}", c.lapis);
    let lapis = if c.lapis_ok() { format!("\u{a7}7{lapis}") } else { format!("\u{a7}c{lapis} (you have {})", c.have_lapis) };
    format!("{levels}\u{a7}7, {lapis}")
}

/// `EnchantingPhrases.words`.
const WORDS: &str = "the elder scrolls klaatu berata niktu xyzzy bless curse light darkness fire air earth water hot dry cold wet ignite snuff embiggen twist shorten stretch fiddle destroy imbue galvanize enchant free limited range of towards inside sphere cube self other ball mental physical grow shrink demon elemental spirit animal creature beast humanoid undead fresh stale";

/// `EnchantingPhrases`: its own Random (unseeded in vanilla; the screen seeds it with the menu's seed before drawing).
pub struct Phrases {
    random: JavaRandom,
    words: Vec<&'static str>,
}

impl Phrases {
    pub fn new() -> Self {
        Self { random: JavaRandom::new(0), words: WORDS.split(' ').collect() }
    }

    pub fn set_seed(&mut self, seed: i64) {
        self.random.set_seed(seed);
    }

    /// `getRandomPhrase()`: three or four words.
    pub fn random_phrase(&mut self) -> String {
        let n = self.random.next_int_bounded(2) + 3;
        let mut s = String::new();
        for i in 0..n {
            if i > 0 {
                s.push(' ');
            }
            s.push_str(self.words[self.random.next_int_bounded(self.words.len() as i32) as usize]);
        }
        s
    }
}

impl Default for Phrases {
    fn default() -> Self {
        Self::new()
    }
}

/// `ItemStack.matches(a, b)`: both empty, or the same size, id, metadata and tag.
fn stacks_match(a: Option<&ItemStack>, b: Option<&ItemStack>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            a.size == b.size
                && a.id == b.id
                && a.metadata == b.metadata
                && match (&a.nbt, &b.nbt) {
                    (None, None) => true,
                    (Some(x), Some(y)) => format!("{x:?}") == format!("{y:?}"),
                    _ => false,
                }
        }
        _ => false,
    }
}

/// A scene's pinned book animation (`pageAngle`, `nextPageAngle`, `turningSpeed`, `nextTurningSpeed`): the screen does not tick it.
static PINNED_BOOK: std::sync::Mutex<Option<[f32; 4]>> = std::sync::Mutex::new(None);

/// `enchbook=` of a scene: the next screen made has these animation fields and keeps them.
pub fn pin_book(v: Option<[f32; 4]>) {
    *PINNED_BOOK.lock().unwrap() = v;
}

/// The page animation fields of `EnchantingTableScreen` (and its own `new Random()`).
pub struct BookState {
    pinned: bool,
    random: JavaRandom,
    pub ticks_open: i32,
    pub next_page_angle: f32,
    pub page_angle: f32,
    pub approximate_page_angle: f32,
    pub page_rotation_speed: f32,
    pub next_turning_speed: f32,
    pub turning_speed: f32,
    item_to_enchant: Option<ItemStack>,
}

#[allow(clippy::manual_clamp)] // (the vanilla `if` chain, kept as written)
impl BookState {
    pub fn new() -> Self {
        let pin = *PINNED_BOOK.lock().unwrap();
        let mut b = Self {
            pinned: pin.is_some(),
            random: JavaRandom::new(crate::clock_seed()),
            ticks_open: 0,
            next_page_angle: 0.0,
            page_angle: 0.0,
            approximate_page_angle: 0.0,
            page_rotation_speed: 0.0,
            next_turning_speed: 0.0,
            turning_speed: 0.0,
            item_to_enchant: None,
        };
        if let Some([page, next_page, turning, next_turning]) = pin {
            b.page_angle = page;
            b.next_page_angle = next_page;
            b.turning_speed = turning;
            b.next_turning_speed = next_turning;
        }
        b
    }

    /// `tickEnchantingScreen()`: `slot0` is the table's item, `costs` the three offered levels.
    pub fn tick(&mut self, slot0: Option<ItemStack>, costs: [i32; 3]) {
        if self.pinned {
            return;
        }
        if !stacks_match(slot0.as_ref(), self.item_to_enchant.as_ref()) {
            self.item_to_enchant = slot0;
            loop {
                let a = self.random.next_int_bounded(4);
                let b = self.random.next_int_bounded(4);
                self.approximate_page_angle += (a - b) as f32;
                if !(self.next_page_angle <= self.approximate_page_angle + 1.0 && self.next_page_angle >= self.approximate_page_angle - 1.0) {
                    break;
                }
            }
        }
        self.ticks_open += 1;
        self.page_angle = self.next_page_angle;
        self.turning_speed = self.next_turning_speed;
        let any = costs.iter().any(|&c| c != 0);
        if any {
            self.next_turning_speed += 0.2;
        } else {
            self.next_turning_speed -= 0.2;
        }
        if self.next_turning_speed < 0.0 {
            self.next_turning_speed = 0.0;
        }
        if self.next_turning_speed > 1.0 {
            self.next_turning_speed = 1.0;
        }
        let mut var5 = (self.approximate_page_angle - self.next_page_angle) * 0.4;
        let var4 = 0.2f32;
        if var5 < -var4 {
            var5 = -var4;
        }
        if var5 > var4 {
            var5 = var4;
        }
        self.page_rotation_speed += (var5 - self.page_rotation_speed) * 0.9;
        self.next_page_angle += self.page_rotation_speed;
    }

    /// `renderMenuBackground`'s book: the model in the 320 x 240 viewport centred in the window, lit by `Lighting.turnOn()`.
    pub fn render(&self, ctx: &mut Ctx, tick_delta: f32) {
        use crate::item_render::lighting;
        // `Window`: the GUI scale and the scaled size
        // (HIRES-SHOT: a high-res picture measures the GUI on the window's size and has `px` pixels to a window pixel)
        let (w, h) = crate::hires_shot::gui_base(ctx.display_width, ctx.display_height);
        let px = crate::hires_shot::pixel_scale();
        let max = if ctx.options.gui_scale == 0 { 1000 } else { ctx.options.gui_scale };
        let mut scale = 1;
        while scale < max && w / (scale + 1) >= 320 && h / (scale + 1) >= 240 {
            scale += 1;
        }
        let sw = (w as f64 / scale as f64).ceil() as i32;
        let sh = (h as f64 / scale as f64).ceil() as i32;
        unsafe {
            gl::PushMatrix();
            gl::MatrixMode(GL_PROJECTION);
            gl::PushMatrix();
            gl::LoadIdentity();
            let at = |n: i32| (f64::from(n) * px).round() as i32;
            gl::Viewport(at((sw - 320) / 2 * scale), at((sh - 240) / 2 * scale), at(320 * scale), at(240 * scale));
            gl::Translatef(-0.34, 0.23, 0.0);
        }
        render_gl::glu_perspective(90.0, 1.3333334, 9.0, 80.0);
        let var7 = 1.0f32;
        unsafe {
            gl::MatrixMode(GL_MODELVIEW);
            gl::LoadIdentity();
        }
        lighting::turn_on();
        unsafe {
            gl::Translatef(0.0, 3.3, -16.0);
            gl::Scalef(var7, var7, var7);
            let var8 = 5.0f32;
            gl::Scalef(var8, var8, var8);
            gl::Rotatef(180.0, 0.0, 0.0, 1.0);
        }
        ctx.bind("textures/entity/enchanting_table_book.png");
        let var9 = self.turning_speed + (self.next_turning_speed - self.turning_speed) * tick_delta;
        unsafe {
            gl::Rotatef(20.0, 1.0, 0.0, 0.0);
            gl::Translatef((1.0 - var9) * 0.2, (1.0 - var9) * 0.1, (1.0 - var9) * 0.25);
            gl::Rotatef(-(1.0 - var9) * 90.0 - 90.0, 0.0, 1.0, 0.0);
            gl::Rotatef(180.0, 1.0, 0.0, 0.0);
        }
        let fast_floor = |x: f32| mc_core::math_helper::fast_floor(x as f64) as f32;
        let var10 = self.page_angle + (self.next_page_angle - self.page_angle) * tick_delta + 0.25;
        let var11 = self.page_angle + (self.next_page_angle - self.page_angle) * tick_delta + 0.75;
        let mut var20 = (var10 - fast_floor(var10)) * 1.6 - 0.3;
        let mut var21 = (var11 - fast_floor(var11)) * 1.6 - 0.3;
        if var20 < 0.0 {
            var20 = 0.0;
        }
        if var21 < 0.0 {
            var21 = 0.0;
        }
        if var20 > 1.0 {
            var20 = 1.0;
        }
        if var21 > 1.0 {
            var21 = 1.0;
        }
        unsafe { gl::Enable(crate::item_render::RESCALE_NORMAL) };
        crate::block_entity_render::BookModel::render_kept(0.0, var20, var21, var9, 0.0625);
        unsafe { gl::Disable(crate::item_render::RESCALE_NORMAL) };
        lighting::turn_off();
        unsafe {
            gl::MatrixMode(GL_PROJECTION);
            gl::Viewport(0, 0, ctx.display_width, ctx.display_height);
            gl::PopMatrix();
            gl::MatrixMode(GL_MODELVIEW);
            gl::PopMatrix();
        }
        lighting::turn_off();
    }
}

impl Default for BookState {
    fn default() -> Self {
        Self::new()
    }
}

/// Which of the three buttons the mouse is over (`mouseX - (x + 60)` in 0..108, `mouseY - (y + 14 + 19 k)` in 0..19).
pub fn button_at(st: &ContainerState, mouse_x: i32, mouse_y: i32) -> Option<i32> {
    (0..3).find(|&k| {
        let (dx, dy) = (mouse_x - (st.x + 60), mouse_y - (st.y + 14 + 19 * k));
        dx >= 0 && dy >= 0 && dx < 108 && dy < 19
    })
}

#[allow(clippy::too_many_arguments)]
pub fn render_background(ctx: &mut Ctx, st: &ContainerState, player: &SharedPlayer, phrases: &mut Phrases, book: &BookState, lapis: bool, tick_delta: f32, mouse_x: i32, mouse_y: i32) {
    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
    ctx.bind("textures/gui/container/enchanting_table.png");
    let (x, y) = (st.x, st.y);
    crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, x, y, 0, 0, st.background_width, st.background_height);
    if lapis {
        // (the rework: the vanilla item slot's frame is covered with the texture's own plain background, then the two frames are
        // blitted from that same frame: no new art)
        crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, x + 24, y + 46, 8, 26, 18, 18);
        crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, x + 14, y + 46, 24, 46, 18, 18);
        crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, x + 34, y + 46, 24, 46, 18, 18);
    }
    book.render(ctx, tick_delta);
    let (costs, seed, level, creative, checks) = {
        let p = player.borrow();
        let m = &p.open.as_ref().expect("an open enchanting table menu").menu;
        (m.enchant.costs, m.enchant.seed, p.xp_level, p.creative, [p.ench_option(0), p.ench_option(1), p.ench_option(2)])
    };
    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
    phrases.set_seed(seed);
    for (k, &cost) in costs.iter().enumerate() {
        let k = k as i32;
        let phrase = phrases.random_phrase();
        ctx.bind("textures/gui/container/enchanting_table.png");
        unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
        let top = y + 14 + 19 * k;
        if cost == 0 {
            crate::gui::draw_texture(&mut ctx.tess, 0.0, x + 60, top, 0, 185, 108, 19);
            continue;
        }
        let text = cost.to_string();
        let mut color = 6839882;
        // (the rework: the option is too dear when the player lacks the levels it costs or its lapis; the green number stays the offer level)
        let too_dear = match checks[k as usize] {
            Some(c) => !c.ok(),
            None => level < cost && !creative,
        };
        if too_dear {
            // too dear: the dark button, the phrase dimmed, the cost in red
            crate::gui::draw_texture(&mut ctx.tess, 0.0, x + 60, top, 0, 185, 108, 19);
            ctx.galactic.split_and_draw(&mut ctx.res, &mut ctx.tess, &phrase, x + 62, y + 16 + 19 * k, 104, (color & 16711422) >> 1);
            let w = ctx.font.width(&text);
            ctx.font.draw_with_shadow(&mut ctx.res, &mut ctx.tess, &text, x + 62 + 104 - w, y + 16 + 19 * k + 7, 4226832);
        } else {
            if button_at(st, mouse_x, mouse_y) == Some(k) {
                crate::gui::draw_texture(&mut ctx.tess, 0.0, x + 60, top, 0, 204, 108, 19);
                color = 16777088;
            } else {
                crate::gui::draw_texture(&mut ctx.tess, 0.0, x + 60, top, 0, 166, 108, 19);
            }
            ctx.galactic.split_and_draw(&mut ctx.res, &mut ctx.tess, &phrase, x + 62, y + 16 + 19 * k, 104, color);
            let w = ctx.font.width(&text);
            ctx.font.draw_with_shadow(&mut ctx.res, &mut ctx.tess, &text, x + 62 + 104 - w, y + 16 + 19 * k + 7, 8453920);
        }
    }
}

/// The table's name (translated unless it is a custom name) at (12, 5) and "Inventory" at (8, backgroundHeight - 96 + 2).
pub fn render_labels(ctx: &mut Ctx, st: &ContainerState, title: &str) {
    ctx.font.draw(&mut ctx.res, &mut ctx.tess, title, 12, 5, 4210752, false);
    let t = ctx.lang.translate("container.inventory");
    ctx.font.draw(&mut ctx.res, &mut ctx.tess, &t, 8, st.background_height - 96 + 2, 4210752, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `getRandomPhrase()`: three or four words of the list, the same for the same seed.
    #[test]
    fn phrases_follow_the_seed() {
        let mut a = Phrases::new();
        let mut b = Phrases::new();
        a.set_seed(12345);
        b.set_seed(12345);
        for _ in 0..20 {
            let (x, y) = (a.random_phrase(), b.random_phrase());
            assert_eq!(x, y);
            assert!((3..=4).contains(&x.split(' ').count()), "{x}");
            assert!(x.split(' ').all(|w| WORDS.split(' ').any(|k| k == w)));
        }
    }

    /// `tickEnchantingScreen`: the book opens by 0.2 a tick while a cost is offered and closes by 0.2 without one (clamped to 0..1); a changed
    /// item moves the approximate page angle at least 1 away from the page angle (the `do ... while` loop); the page turn speed is capped at 0.2.
    #[test]
    fn the_book_opens_and_turns_pages() {
        let mut b = BookState::new();
        b.tick(None, [0, 0, 0]);
        assert_eq!((b.next_turning_speed, b.ticks_open), (0.0, 1));
        let sword = Some(ItemStack::new(276, 1, 0));
        b.tick(sword.clone(), [5, 15, 30]);
        assert_eq!((b.turning_speed, b.next_turning_speed), (0.0, 0.2));
        assert!(b.approximate_page_angle.abs() > 1.0);
        for _ in 0..10 {
            b.tick(sword.clone(), [5, 15, 30]);
            assert!(b.page_rotation_speed.abs() <= 0.2);
        }
        assert_eq!((b.turning_speed, b.next_turning_speed), (1.0, 1.0));
        // the same item again: the page angle is not moved; no costs: the book closes
        let approx = b.approximate_page_angle;
        for _ in 0..7 {
            b.tick(sword.clone(), [0, 0, 0]);
        }
        assert_eq!(b.approximate_page_angle, approx);
        assert_eq!(b.next_turning_speed, 0.0);
        // the page turn: speed 0.4 of the distance (here under the 0.2 cap), eased in by 0.9; then the angle follows the speed
        let mut turn = BookState::new();
        turn.item_to_enchant = None;
        turn.approximate_page_angle = 0.25;
        turn.tick(None, [0, 0, 0]);
        assert_eq!(turn.page_rotation_speed, (0.25f32 * 0.4 - 0.0) * 0.9);
        assert_eq!(turn.next_page_angle, turn.page_rotation_speed);
        // a bigger stack is another item (`ItemStack.matches` compares the size too); one offered cost is enough to open the book
        b.tick(Some(ItemStack::new(276, 2, 0)), [0, 0, 0]);
        assert_eq!(b.item_to_enchant.as_ref().map(|s| s.size), Some(2));
        let mut one = BookState::new();
        one.tick(None, [5, 0, 0]);
        assert_eq!(one.next_turning_speed, 0.2);
        // a pinned book (a scene) does not move
        pin_book(Some([1.5, 1.7, 1.0, 1.0]));
        let mut p = BookState::new();
        pin_book(None);
        p.tick(None, [0, 0, 0]);
        assert_eq!((p.page_angle, p.next_page_angle, p.turning_speed, p.next_turning_speed, p.ticks_open), (1.5, 1.7, 1.0, 1.0, 0));
    }

    /// The rework's layout (design 6.2): the item slot at (15, 47), the lapis slot at (35, 47), everything else as vanilla.
    #[test]
    fn the_lapis_layout() {
        assert_eq!((slot_pos_lapis(0), slot_pos_lapis(LAPIS_SLOT)), ((15, 47), (35, 47)));
        for i in 1..=36 {
            assert_eq!(slot_pos_lapis(i), slot_pos(i));
        }
        assert!(is_lapis(&ItemStack::new(351, 5, 4)) && !is_lapis(&ItemStack::new(351, 1, 3)) && !is_lapis(&ItemStack::new(22, 1, 0)));
    }

    /// The hover text of an option: grey when payable, the missing part red with what the player has, free in creative mode.
    #[test]
    fn the_option_tooltip() {
        use mc_core::ench_ext::table::OptionCheck;
        let c = OptionCheck { levels: 10, required: 30, lapis: 3, have_levels: 30, have_lapis: 3, creative: false };
        assert_eq!(option_tooltip(&c, "Lapis Lazuli"), "\u{a7}710 levels\u{a7}7, \u{a7}73 Lapis Lazuli");
        // a level 30 offer costs 10 levels but needs level 30
        let short = OptionCheck { have_levels: 12, ..c };
        assert_eq!(option_tooltip(&short, "Lapis Lazuli"), "\u{a7}c10 levels, needs level 30 (you have 12)\u{a7}7, \u{a7}73 Lapis Lazuli");
        let c = OptionCheck { have_lapis: 1, ..c };
        assert_eq!(option_tooltip(&c, "Lapis Lazuli"), "\u{a7}710 levels\u{a7}7, \u{a7}c3 Lapis Lazuli (you have 1)");
        let c = OptionCheck { levels: 1, required: 1, have_levels: 0, lapis: 1, have_lapis: 9, creative: false };
        assert_eq!(option_tooltip(&c, "Lapis Lazuli"), "\u{a7}c1 level (you have 0)\u{a7}7, \u{a7}71 Lapis Lazuli");
        assert_eq!(option_tooltip(&OptionCheck { creative: true, ..c }, "Lapis Lazuli"), "\u{a7}7No cost in creative mode");
    }

    /// The buttons are 108 x 19 at (60, 14 + 19 k) of the panel.
    #[test]
    fn buttons_are_hit_by_position() {
        let mut st = ContainerState::new();
        st.init(320, 240);
        assert_eq!(button_at(&st, st.x + 60, st.y + 14), Some(0));
        assert_eq!(button_at(&st, st.x + 167, st.y + 14 + 19 + 18), Some(1));
        assert_eq!(button_at(&st, st.x + 100, st.y + 14 + 38), Some(2));
        assert_eq!(button_at(&st, st.x + 168, st.y + 14), None);
        assert_eq!(button_at(&st, st.x + 100, st.y + 14 + 57), None);
        assert_eq!(button_at(&st, st.x + 59, st.y + 20), None);
    }
}
