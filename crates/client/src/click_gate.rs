//! GUI-CLICK-LEAK: a click on a screen must not reach the game (vanilla 1.6.4, `Minecraft.runTick`).
//!
//! What vanilla does, and what this port did instead:
//! - While a screen is open, `Screen.handleInputs` takes every queued mouse and key event of the tick (`while (Mouse.next()) handleMouse()`), and the
//!   `KeyBinding.set` / `KeyBinding.click` of the mouse loop below it run only with no screen (`screen == null || screen.passEvents`; the events are gone
//!   by then). So a press that lands on a button (Back to game, a sign's Done, a click that closes the inventory) never becomes the attack key's "pressed";
//!   `openScreen(screen)` also ends with `unlockMouse()` -> `KeyBinding.releaseAll()`. The port set `ctx.mouse_down` / `mouse_right` from the window's
//!   events whatever the screen, so the button still held when the screen closed was a held attack: it swung, dug (a sign in front of the player,
//!   at once in creative) or used the item for the ticks the finger stayed down.
//! - The events of the tick the screen was open at the start of all go to that screen, also those after the one that closed it. The port sent them on
//!   to the game as they came, so a second press in the same tick was a click in the game.

/// What a button's held state becomes at a window event: a press with a screen open is the screen's (it is never held for the game); a release always
/// lets go.
#[inline]
pub fn held_after(pressed: bool, screen_open: bool) -> bool {
    pressed && !screen_open
}

/// `KeyBinding.releaseAll` when a screen opens (`openScreen` -> `unlockMouse`): the buttons held for the game are let go.
#[inline]
pub fn release_all(left: &mut bool, right: &mut bool, middle: &mut bool) {
    *left = false;
    *right = false;
    *middle = false;
}

/// The inputs of one tick: `Screen.handleInputs` drains the whole queue into the screen that was open when it began.
#[derive(Clone, Copy, Debug)]
pub struct Batch {
    screen_at_start: bool,
}

impl Batch {
    /// A tick's inputs begin with a screen open (`screen_open`) or not.
    pub fn new(screen_open: bool) -> Self {
        Self { screen_at_start: screen_open }
    }

    /// Whether the next input is lost: the batch began with a screen, which has closed meanwhile (the old screen takes the rest of the queue; the game
    /// sees none of it).
    #[inline]
    pub fn swallows(&self, screen_open_now: bool) -> bool {
        self.screen_at_start && !screen_open_now
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (0.7.5: `held_after` also blanked what the screens read, so the world and server lists, scroll bars and sliders never saw the button.)
    #[test]
    fn screens_read_the_button_itself_and_not_the_games_held_state() {
        for (name, src) in [
            ("widgets", include_str!("widgets.rs")),
            ("creative", include_str!("creative.rs")),
            ("inv_sort_pickers", include_str!("inv_sort_pickers.rs")),
            ("modern_stats", include_str!("modern_stats.rs")),
            ("stats_screens", include_str!("stats_screens.rs")),
            ("easel", include_str!("container_screens/easel.rs")),
            ("container_screens", include_str!("container_screens/mod.rs")),
            ("mouse_tweaks", include_str!("mouse_tweaks.rs")),
            ("container", include_str!("container.rs")),
        ] {
            assert!(!src.contains("ctx.mouse_down"), "{name} reads the game's held state");
        }
    }

    /// A model of the window's events and a tick, built from the same functions `main.rs` uses: what the game sees of a click that closes a screen.
    #[derive(Default)]
    struct Sim {
        screen: bool,
        left: bool,
        right: bool,
        middle: bool,
        /// Clicks the game was handed (`break_block` / `use_item`).
        game_clicks: Vec<i32>,
        /// Ticks the game ran with the attack held / the use key held.
        attack_ticks: u32,
        use_ticks: u32,
        queue: Vec<(i32, bool)>,
        /// Whether a button press closes the screen when it reaches it.
        closes_on_press: bool,
    }

    impl Sim {
        fn window_button(&mut self, button: i32, pressed: bool) {
            let held = held_after(pressed, self.screen);
            match button {
                0 => self.left = held,
                1 => self.right = held,
                _ => self.middle = held,
            }
            self.queue.push((button, pressed));
        }

        /// `App::tick`: the inputs, the release when a screen is open, the game's tick.
        fn tick(&mut self) {
            let batch = Batch::new(self.screen);
            for (button, pressed) in std::mem::take(&mut self.queue) {
                if batch.swallows(self.screen) {
                    continue;
                }
                if self.screen {
                    if pressed && self.closes_on_press {
                        self.screen = false;
                    }
                } else if pressed {
                    self.game_clicks.push(button);
                }
            }
            if self.screen {
                release_all(&mut self.left, &mut self.right, &mut self.middle);
            }
            if !self.screen {
                self.attack_ticks += u32::from(self.left);
                self.use_ticks += u32::from(self.right);
            }
        }
    }

    fn menu_open() -> Sim {
        Sim { screen: true, closes_on_press: true, ..Default::default() }
    }

    /// The Esc menu's Back to Game (the same for a sign's Done, the inventory closed by a click, the chat): the button held for a while after the
    /// click, then released.
    #[test]
    fn a_click_that_closes_a_screen_is_not_a_held_attack() {
        let mut s = menu_open();
        s.window_button(0, true);
        s.tick();
        assert!(!s.screen, "the press closed the screen");
        // the finger stays down for three more ticks
        for _ in 0..3 {
            s.tick();
        }
        s.window_button(0, false);
        s.tick();
        assert_eq!((s.attack_ticks, s.use_ticks), (0, 0), "no swing, no dig");
        assert!(s.game_clicks.is_empty(), "no click in the game: {:?}", s.game_clicks);
    }

    #[test]
    fn a_right_click_that_closes_a_screen_does_not_use_the_item() {
        let mut s = menu_open();
        s.window_button(1, true);
        s.tick();
        for _ in 0..4 {
            s.tick();
        }
        s.window_button(1, false);
        s.tick();
        assert_eq!((s.attack_ticks, s.use_ticks), (0, 0));
        assert!(s.game_clicks.is_empty());
    }

    /// Press and release inside the tick that closes the screen, and a second press of a quick double click in the same tick: all the screen's.
    #[test]
    fn the_rest_of_the_ticks_inputs_go_to_the_screen_that_was_open() {
        let mut s = menu_open();
        s.window_button(0, true);
        s.window_button(0, false);
        s.window_button(0, true);
        s.window_button(0, false);
        s.tick();
        s.tick();
        assert!(s.game_clicks.is_empty(), "{:?}", s.game_clicks);
        assert_eq!(s.attack_ticks, 0);
    }

    /// A button held in the game when a screen opens (the inventory key) is let go: after the screen closes it is not held until pressed again.
    #[test]
    fn a_button_held_when_a_screen_opens_is_let_go() {
        let mut s = Sim { closes_on_press: true, ..Default::default() };
        s.window_button(0, true);
        s.tick();
        assert_eq!(s.attack_ticks, 1, "held in the game: it digs");
        s.queue.clear();
        s.screen = true;
        s.tick();
        s.screen = false;
        s.tick();
        s.tick();
        assert_eq!(s.attack_ticks, 1, "let go by the screen's opening");
    }

    /// The game keeps working: a press with no screen is a click and a hold, and a tick that began without a screen swallows nothing.
    #[test]
    fn clicks_in_the_game_still_count() {
        let mut s = Sim::default();
        s.window_button(0, true);
        s.tick();
        s.tick();
        s.window_button(0, false);
        s.window_button(1, true);
        s.tick();
        assert_eq!(s.game_clicks, [0, 1]);
        assert_eq!(s.attack_ticks, 2);
        assert_eq!(s.use_ticks, 1);
        assert!(!Batch::new(false).swallows(false) && !Batch::new(false).swallows(true) && !Batch::new(true).swallows(true) && Batch::new(true).swallows(false));
    }
}
