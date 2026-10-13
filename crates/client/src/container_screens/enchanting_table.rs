//! `EnchantingTableScreen` (enchanting_table.png) over `EnchantingTableMenu`'s slots: the three enchantment buttons with
//! their costs and the phrase in the standard galactic alphabet (`EnchantingPhrases`, seeded with the menu's `seed`).
//! The book model (`EnchantingTableBookModel`) and its page animation are not drawn.

use crate::container::ContainerState;
use crate::player::SharedPlayer;
use crate::Ctx;
use mc_jvm::JavaRandom;
use render_gl::gl;

/// The item slot at (25, 47), then the player's inventory (1-27) and hotbar (28-36).
pub fn slot_pos(i: usize) -> (i32, i32) {
    if i == 0 {
        (25, 47)
    } else {
        super::player_part(i, 1, 84, 142)
    }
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

/// Which of the three buttons the mouse is over (`mouseX - (x + 60)` in 0..108, `mouseY - (y + 14 + 19 k)` in 0..19).
pub fn button_at(st: &ContainerState, mouse_x: i32, mouse_y: i32) -> Option<i32> {
    (0..3).find(|&k| {
        let (dx, dy) = (mouse_x - (st.x + 60), mouse_y - (st.y + 14 + 19 * k));
        dx >= 0 && dy >= 0 && dx < 108 && dy < 19
    })
}

pub fn render_background(ctx: &mut Ctx, st: &ContainerState, player: &SharedPlayer, phrases: &mut Phrases, mouse_x: i32, mouse_y: i32) {
    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
    ctx.bind("textures/gui/container/enchanting_table.png");
    let (x, y) = (st.x, st.y);
    crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, x, y, 0, 0, st.background_width, st.background_height);
    let (costs, seed, level, creative) = {
        let p = player.borrow();
        let m = &p.open.as_ref().expect("an open enchanting table menu").menu;
        (m.enchant.costs, m.enchant.seed, p.xp_level, p.creative)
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
        if level < cost && !creative {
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
