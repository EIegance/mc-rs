//! KEYBIND-MOUSE: every key binding can be a mouse button (vanilla 1.6.4: `code = button - 100`).
//!
//! `Minecraft.runTick`'s mouse loop does `KeyBinding.setKeyBindState(button - 100, state)` and, on a press, `KeyBinding.onTick(button - 100)`; the keyboard
//! loop does the same with the key code. Both run with no screen open only (`screen == null || screen.passEvents`; a screen's `handleInputs` took the
//! events before). `attack`, `use` and `pickItem` are ordinary bindings too: they can be keyboard keys. The port keeps the held keys in
//! `ctx.keys_down`; a mouse button is held there as `button - 100`, and the attack / use flags (`ctx.mouse_down` / `mouse_right`) follow the bindings.

use std::collections::HashSet;

/// `GameSettings` code of a mouse button (`0` left, `1` right, `2` middle, `3` / `4` back / forward ...).
#[inline]
pub const fn code_of(button: i32) -> i32 {
    button - 100
}

/// Whether `code` is a mouse binding code (negative).
#[inline]
pub const fn is_mouse_code(code: i32) -> bool {
    code < 0
}

/// A mouse button event on the held keys: a press with a screen open is the screen's and is never held for the game; a release always lets go.
/// Returns the new held state of the binding code (`true` only for a press with no screen).
pub fn window_button(keys_down: &mut HashSet<i32>, button: i32, pressed: bool, screen_open: bool) -> bool {
    let code = code_of(button);
    let held = crate::click_gate::held_after(pressed, screen_open);
    if held {
        keys_down.insert(code);
    } else if !pressed {
        keys_down.remove(&code);
    }
    held
}

/// `KeyBinding.releaseAll` for the mouse bindings (a screen opened, the window lost the focus): no button stays held for the game.
pub fn release_buttons(keys_down: &mut HashSet<i32>) {
    keys_down.retain(|c| !is_mouse_code(*c));
}

/// What a change of the binding `code` (keyboard key or mouse button) does to the attack / use flags: each flag follows its binding.
/// `held` is false for a release and for a press that a screen took.
pub fn attack_use_flags(attack_code: i32, use_code: i32, code: i32, held: bool, attack: &mut bool, use_flag: &mut bool) {
    if code == attack_code {
        *attack = held;
    }
    if code == use_code {
        *use_flag = held;
    }
}

/// The world actions of a press of a binding code: attack (`clickMouse(0)`), use (`clickMouse(1)`), pick block (`clickMiddleMouse`), in that order,
/// each when its binding is the code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    Attack,
    Use,
    Pick,
}

pub fn clicks_of(attack_code: i32, use_code: i32, pick_code: i32, code: i32) -> Vec<Click> {
    let mut v = Vec::new();
    if code == attack_code {
        v.push(Click::Attack);
    }
    if code == use_code {
        v.push(Click::Use);
    }
    if code == pick_code {
        v.push(Click::Pick);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The window's events and a tick, with the bindings of a test: what the game sees. Built from the functions `main.rs` uses.
    struct Sim {
        keys: HashSet<i32>,
        attack_code: i32,
        use_code: i32,
        pick_code: i32,
        attack: bool,
        use_flag: bool,
        screen: bool,
        /// The press edges the dispatch handed to the game (binding codes).
        pressed: Vec<i32>,
        clicks: Vec<Click>,
    }

    impl Sim {
        fn new() -> Self {
            Self { keys: HashSet::new(), attack_code: -100, use_code: -99, pick_code: -98, attack: false, use_flag: false, screen: false, pressed: vec![], clicks: vec![] }
        }
        fn mouse(&mut self, button: i32, pressed: bool) {
            let held = window_button(&mut self.keys, button, pressed, self.screen);
            attack_use_flags(self.attack_code, self.use_code, code_of(button), held, &mut self.attack, &mut self.use_flag);
            // the tick's dispatch: a press with no screen is a key press of `button - 100`
            if pressed && !self.screen {
                self.dispatch(code_of(button));
            }
        }
        fn key(&mut self, code: i32, pressed: bool) {
            if pressed {
                self.keys.insert(code);
            } else {
                self.keys.remove(&code);
            }
            let held = pressed && !self.screen;
            attack_use_flags(self.attack_code, self.use_code, code, held, &mut self.attack, &mut self.use_flag);
            if pressed && !self.screen {
                self.dispatch(code);
            }
        }
        fn dispatch(&mut self, code: i32) {
            self.pressed.push(code);
            self.clicks.extend(clicks_of(self.attack_code, self.use_code, self.pick_code, code));
        }
        fn open_screen(&mut self) {
            self.screen = true;
            release_buttons(&mut self.keys);
            self.attack = false;
            self.use_flag = false;
        }
    }

    #[test]
    fn button_codes_are_button_minus_100() {
        assert_eq!((code_of(0), code_of(1), code_of(2), code_of(3), code_of(15)), (-100, -99, -98, -97, -85));
        assert!(is_mouse_code(-85) && !is_mouse_code(0) && !is_mouse_code(57));
    }

    /// Every mouse button 0..=15 holds its code in the key set while it is down and lets go on the release (the held bindings: movement, sneak,
    /// sprint, zoom, push-to-talk all read `keys_down`).
    #[test]
    fn held_binding_on_every_mouse_button() {
        for b in 0..16 {
            let mut s = Sim::new();
            s.mouse(b, true);
            assert!(s.keys.contains(&(b - 100)), "button {b} held");
            s.mouse(b, false);
            assert!(s.keys.is_empty(), "button {b} released");
        }
    }

    /// A press binding (ragdoll, light overlay, orbit, drop, hi-res shot ... bound to mouse 4) fires once per press, not on release, not while held.
    #[test]
    fn press_binding_on_mouse_4_fires_once() {
        let mut s = Sim::new();
        s.mouse(4, true);
        s.mouse(4, false);
        assert_eq!(s.pressed, vec![-96]);
        s.mouse(4, true);
        s.mouse(4, false);
        assert_eq!(s.pressed, vec![-96, -96]);
    }

    /// A press that lands on a screen is the screen's: not held, no edge; a release after the screen closed is harmless.
    #[test]
    fn screen_open_does_not_fire() {
        let mut s = Sim::new();
        s.screen = true;
        s.mouse(3, true);
        assert!(s.keys.is_empty() && s.pressed.is_empty());
        s.screen = false;
        s.mouse(3, false);
        assert!(s.keys.is_empty() && s.pressed.is_empty());
        // a button held for the game when a screen opens is let go
        s.mouse(4, true);
        assert!(s.keys.contains(&-96));
        s.open_screen();
        assert!(s.keys.is_empty());
        s.mouse(4, false);
        assert!(s.keys.is_empty());
    }

    /// The release of a held mouse binding is never lost, also with a screen open (the screen opened between the press and the release).
    #[test]
    fn release_with_a_screen_open_still_lets_go() {
        let mut keys = HashSet::new();
        assert!(window_button(&mut keys, 5, true, false));
        assert!(!window_button(&mut keys, 5, false, true));
        assert!(keys.is_empty());
    }

    /// Release of focus: the mouse bindings go, the keyboard ones are the window's (`keys_down.clear()`).
    #[test]
    fn release_buttons_keeps_keyboard_keys() {
        let mut keys: HashSet<i32> = [-100, -96, 17, 57].into_iter().collect();
        release_buttons(&mut keys);
        let mut left: Vec<i32> = keys.into_iter().collect();
        left.sort();
        assert_eq!(left, vec![17, 57]);
    }

    /// Attack / use / pick are bindings like any other: the defaults are the mouse buttons, and a keyboard key works.
    #[test]
    fn defaults_left_right_middle() {
        let mut s = Sim::new();
        s.mouse(0, true);
        assert!(s.attack && !s.use_flag);
        s.mouse(0, false);
        assert!(!s.attack);
        s.mouse(1, true);
        assert!(s.use_flag);
        s.mouse(1, false);
        s.mouse(2, true);
        assert_eq!(s.clicks, vec![Click::Attack, Click::Use, Click::Pick]);
    }

    #[test]
    fn attack_and_use_on_keyboard_keys() {
        let mut s = Sim::new();
        s.attack_code = 33; // F
        s.use_code = 34; // G
        s.pick_code = 35; // H
        s.key(33, true);
        assert!(s.attack, "held attack: mining goes on");
        s.key(33, false);
        assert!(!s.attack);
        s.key(34, true);
        assert!(s.use_flag);
        s.key(34, false);
        s.key(35, true);
        assert_eq!(s.clicks, vec![Click::Attack, Click::Use, Click::Pick]);
        // the left button is no longer the attack
        s.mouse(0, true);
        assert!(!s.attack);
        assert_eq!(s.clicks.len(), 3);
        // a screen takes the key: no hold, no click
        s.mouse(0, false);
        s.screen = true;
        s.key(33, true);
        assert!(!s.attack);
        assert_eq!(s.clicks.len(), 3);
    }

    #[test]
    fn attack_on_mouse_4_and_use_on_a_key() {
        let mut s = Sim::new();
        s.attack_code = code_of(4);
        s.use_code = 45; // X
        s.mouse(4, true);
        assert!(s.attack);
        s.mouse(4, false);
        assert!(!s.attack);
        s.key(45, true);
        assert!(s.use_flag);
        assert_eq!(s.clicks, vec![Click::Attack, Click::Use]);
    }

    /// The Controls screen shows a mouse binding as vanilla does (`getKeyName`: "Button N", N = code + 101), and the options file keeps it.
    #[test]
    fn controls_display_and_file_round_trip() {
        let lang = crate::lang::Lang::load(b"key.mouseButton=Button %d\n");
        assert_eq!(crate::options::GameOptions::key_name(code_of(0), &lang), "Button 1");
        assert_eq!(crate::options::GameOptions::key_name(code_of(3), &lang), "Button 4");
        assert_eq!(crate::options::GameOptions::key_name(code_of(4), &lang), "Button 5");
        let dir = std::env::temp_dir().join(format!("mcr-mouse-bind-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut o = crate::options::GameOptions::new(&dir);
        o.keys[crate::ragdoll::KEY_INDEX].code = code_of(3);
        o.keys[0].code = 33;
        o.save();
        let back = crate::options::GameOptions::new(&dir);
        assert_eq!(back.keys[crate::ragdoll::KEY_INDEX].code, -97);
        assert_eq!(back.keys[0].code, 33);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Every binding of the options (the vanilla ones and the extensions') can hold every mouse code: no list of "keyboard only" keys is left.
    #[test]
    fn every_binding_takes_every_button() {
        let dir = std::env::temp_dir().join(format!("mcr-mouse-bind-all-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut o = crate::options::GameOptions::new(&dir);
        let n = o.keys.len();
        for i in 0..n {
            o.keys[i].code = code_of(i as i32 % 16);
        }
        o.save();
        let back = crate::options::GameOptions::new(&dir);
        for i in 0..n {
            assert_eq!(back.keys[i].code, code_of(i as i32 % 16), "{}", back.keys[i].name);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Two bindings on one button both act (vanilla `onTick` raises each binding with that code).
    #[test]
    fn a_shared_code_triggers_each_binding() {
        assert_eq!(clicks_of(-96, -96, -98, -96), vec![Click::Attack, Click::Use]);
        assert_eq!(clicks_of(-100, -99, -98, 5), vec![]);
    }
}
