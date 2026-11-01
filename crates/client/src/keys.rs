//! LWJGL 2 key codes (`Keyboard.KEY_*`), their names (`Keyboard.getKeyName`) and the mapping from winit's physical
//! keys. The game stores key bindings as these codes in options.txt, so they must match LWJGL exactly.

use winit::keyboard::KeyCode as K;

pub const ESCAPE: i32 = 1;
pub const BACK: i32 = 14;
pub const TAB: i32 = 15;
pub const RETURN: i32 = 28;
pub const F3: i32 = 61;
pub const F6: i32 = 64;
pub const F11: i32 = 87;
pub const NUMPADENTER: i32 = 156;
pub const HOME: i32 = 199;
pub const UP: i32 = 200;
pub const PRIOR: i32 = 201;
pub const LEFT: i32 = 203;
pub const RIGHT: i32 = 205;
pub const END: i32 = 207;
pub const DOWN: i32 = 208;
pub const NEXT: i32 = 209;
pub const DELETE: i32 = 211;

/// (LWJGL code, LWJGL name, winit key).
const TABLE: &[(i32, &str, K)] = &[
    (1, "ESCAPE", K::Escape),
    (2, "1", K::Digit1),
    (3, "2", K::Digit2),
    (4, "3", K::Digit3),
    (5, "4", K::Digit4),
    (6, "5", K::Digit5),
    (7, "6", K::Digit6),
    (8, "7", K::Digit7),
    (9, "8", K::Digit8),
    (10, "9", K::Digit9),
    (11, "0", K::Digit0),
    (12, "MINUS", K::Minus),
    (13, "EQUALS", K::Equal),
    (14, "BACK", K::Backspace),
    (15, "TAB", K::Tab),
    (16, "Q", K::KeyQ),
    (17, "W", K::KeyW),
    (18, "E", K::KeyE),
    (19, "R", K::KeyR),
    (20, "T", K::KeyT),
    (21, "Y", K::KeyY),
    (22, "U", K::KeyU),
    (23, "I", K::KeyI),
    (24, "O", K::KeyO),
    (25, "P", K::KeyP),
    (26, "LBRACKET", K::BracketLeft),
    (27, "RBRACKET", K::BracketRight),
    (28, "RETURN", K::Enter),
    (29, "LCONTROL", K::ControlLeft),
    (30, "A", K::KeyA),
    (31, "S", K::KeyS),
    (32, "D", K::KeyD),
    (33, "F", K::KeyF),
    (34, "G", K::KeyG),
    (35, "H", K::KeyH),
    (36, "J", K::KeyJ),
    (37, "K", K::KeyK),
    (38, "L", K::KeyL),
    (39, "SEMICOLON", K::Semicolon),
    (40, "APOSTROPHE", K::Quote),
    (41, "GRAVE", K::Backquote),
    (42, "LSHIFT", K::ShiftLeft),
    (43, "BACKSLASH", K::Backslash),
    (44, "Z", K::KeyZ),
    (45, "X", K::KeyX),
    (46, "C", K::KeyC),
    (47, "V", K::KeyV),
    (48, "B", K::KeyB),
    (49, "N", K::KeyN),
    (50, "M", K::KeyM),
    (51, "COMMA", K::Comma),
    (52, "PERIOD", K::Period),
    (53, "SLASH", K::Slash),
    (54, "RSHIFT", K::ShiftRight),
    (55, "MULTIPLY", K::NumpadMultiply),
    (56, "LMENU", K::AltLeft),
    (57, "SPACE", K::Space),
    (58, "CAPITAL", K::CapsLock),
    (59, "F1", K::F1),
    (60, "F2", K::F2),
    (61, "F3", K::F3),
    (62, "F4", K::F4),
    (63, "F5", K::F5),
    (64, "F6", K::F6),
    (65, "F7", K::F7),
    (66, "F8", K::F8),
    (67, "F9", K::F9),
    (68, "F10", K::F10),
    (69, "NUMLOCK", K::NumLock),
    (70, "SCROLL", K::ScrollLock),
    (71, "NUMPAD7", K::Numpad7),
    (72, "NUMPAD8", K::Numpad8),
    (73, "NUMPAD9", K::Numpad9),
    (74, "SUBTRACT", K::NumpadSubtract),
    (75, "NUMPAD4", K::Numpad4),
    (76, "NUMPAD5", K::Numpad5),
    (77, "NUMPAD6", K::Numpad6),
    (78, "ADD", K::NumpadAdd),
    (79, "NUMPAD1", K::Numpad1),
    (80, "NUMPAD2", K::Numpad2),
    (81, "NUMPAD3", K::Numpad3),
    (82, "NUMPAD0", K::Numpad0),
    (83, "DECIMAL", K::NumpadDecimal),
    (87, "F11", K::F11),
    (88, "F12", K::F12),
    (156, "NUMPADENTER", K::NumpadEnter),
    (157, "RCONTROL", K::ControlRight),
    (181, "DIVIDE", K::NumpadDivide),
    (184, "RMENU", K::AltRight),
    (197, "PAUSE", K::Pause),
    (199, "HOME", K::Home),
    (200, "UP", K::ArrowUp),
    (201, "PRIOR", K::PageUp),
    (203, "LEFT", K::ArrowLeft),
    (205, "RIGHT", K::ArrowRight),
    (207, "END", K::End),
    (208, "DOWN", K::ArrowDown),
    (209, "NEXT", K::PageDown),
    (210, "INSERT", K::Insert),
    (211, "DELETE", K::Delete),
    (219, "LMETA", K::SuperLeft),
    (220, "RMETA", K::SuperRight),
];

/// The LWJGL code of a winit key (0 = `KEY_NONE` for keys LWJGL 2 does not know).
pub fn lwjgl_code(key: K) -> i32 {
    TABLE.iter().find(|e| e.2 == key).map_or(0, |e| e.0)
}

/// `Keyboard.getKeyName(code)` (null for unknown codes; the game then shows "null").
pub fn name(code: i32) -> String {
    TABLE.iter().find(|e| e.0 == code).map_or("null".into(), |e| e.1.into())
}
