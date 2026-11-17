//! F1 (hide the HUD) and F2 (screenshots), as `Minecraft.runTick`'s keyboard loop and `Screenshot.take` (D182).
//!
//! F1 toggles `options.hideGui`; here it is the game's `hide_gui` (no HUD, hand or crosshair; the screens still
//! draw). F2 (`handleScreenshotKey`) saves `screenshots/YYYY-MM-DD_HH.MM.SS.png` in the game directory, with `_N`
//! suffixes when the name is taken, and tells the player `Saved screenshot as <name>` in the chat.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::game::Game;
use crate::time;

/// LWJGL key codes (`Keyboard.KEY_F1`, `KEY_F2`).
const KEY_F1: i32 = 59;
const KEY_F2: i32 = 60;
const KEY_F5: i32 = 63;

/// F2 was pressed since the last frame. `Screenshot.take` reads the framebuffer, so the picture is taken at the end
/// of the frame, before the buffers are swapped (`take_screenshot`).
static SCREENSHOT_PENDING: AtomicBool = AtomicBool::new(false);

/// F1 and F5 are in `Minecraft.tick`'s `screen == null` branch (a screen's `handleKeyboard` takes the key instead); F2 (the screenshot) is
/// outside it.
pub fn acts(code: i32, screen_open: bool) -> bool {
    !(screen_open && matches!(code, KEY_F1 | KEY_F5))
}

/// The vanilla F3 combinations of `Minecraft.tick` (the key goes on to its own binding as well): H toggles the advanced item tooltips (saved),
/// F steps the render distance (Shift: back), P toggles `pauseOnUnfocus` (saved), A reloads the world renderer. (F3 + S / T reload the
/// resources, F3 + B draws the hitboxes: elsewhere.) With `bp_modern_f3` the modern handler owns H and A (and prints its chat lines).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum F3Combo {
    AdvancedTooltips,
    RenderDistance { back: bool },
    PauseOnUnfocus,
    ReloadRenderer,
}

/// The combination `code` makes with F3 held (LWJGL key codes: A 30, F 33, H 35, P 25).
pub fn f3_combo(code: i32, shift: bool, modern_f3: bool) -> Option<F3Combo> {
    match code {
        35 if !modern_f3 => Some(F3Combo::AdvancedTooltips),
        30 if !modern_f3 => Some(F3Combo::ReloadRenderer),
        33 => Some(F3Combo::RenderDistance { back: shift }),
        25 => Some(F3Combo::PauseOnUnfocus),
        _ => None,
    }
}

/// A key press in `Minecraft.runTick`'s keyboard loop (`Keyboard.getEventKey()` with the key down). Screens get the
/// key as well, as in vanilla: this only toggles the HUD or asks for a screenshot. `shift`: Shift is held; `hires_key`: the binding of the
/// High-Res Screenshot key (`hires_shot`, Shift + F2 by default: Shift + F2 asks for that picture and not for F2's; `NO_KEY` outside the
/// parity menus' reach: the caller passes it only when the extension keys are live).
pub fn key_pressed(game: Option<&mut Game>, code: i32, screen_open: bool, shift: bool, hires_key: i32) {
    if !acts(code, screen_open) {
        return;
    }
    if let Some(crate::hires_shot::Shot::HiRes) = crate::hires_shot::shot_for(code, shift, hires_key) {
        crate::hires_shot::request(crate::hires_shot::Request::default());
        return;
    }
    match code {
        KEY_F1 => {
            if let Some(g) = game {
                g.hide_gui = !g.hide_gui;
            }
        }
        KEY_F2 => SCREENSHOT_PENDING.store(true, Ordering::Relaxed),
        // F5: `options.perspective` 0 -> 1 -> 2 -> 0 (D214)
        KEY_F5 => {
            if let Some(g) = game {
                g.cycle_perspective();
            }
        }
        _ => {}
    }
}

/// `handleScreenshotKey` at the end of a frame: when F2 was pressed, reads the back buffer (`w` x `h`) into
/// `<game_dir>/screenshots`; returns the line the result is reported with (`Minecraft.runTick` adds it to the chat, `addMessage`).
pub fn take_screenshot(game_dir: &Path, w: i32, h: i32) -> Option<String> {
    if !SCREENSHOT_PENDING.swap(false, Ordering::Relaxed) {
        return None;
    }
    let dir = game_dir.join("screenshots");
    // `var4.mkdir()` (its failure is left to the file write below, which reports it)
    let _ = std::fs::create_dir_all(&dir);
    let path = next_file(&dir, &file_stamp(time::now_ms()));
    let text = match crate::save_screenshot(&path, w, h) {
        Ok(()) => format!("Saved screenshot as {}", path.file_name().unwrap_or_default().to_string_lossy()),
        Err(e) => format!("Failed to save: {e}"),
    };
    Some(text)
}

/// `yyyy-MM-dd_HH.mm.ss` in local time (`Screenshot.DATE_FORMAT`).
pub(crate) fn file_stamp(now_ms: i64) -> String {
    let local = now_ms + time::local_offset_minutes() * 60_000;
    let (y, m, d, h, min) = time::civil(local);
    let s = local.div_euclid(1000).rem_euclid(60);
    format!("{y:04}-{m:02}-{d:02}_{h:02}.{min:02}.{s:02}")
}

/// `nextScreenshotFile`: the first of `<stamp>.png`, `<stamp>_2.png`, ... that does not exist yet.
pub(crate) fn next_file(dir: &Path, stamp: &str) -> PathBuf {
    let mut n = 1;
    loop {
        let name = if n == 1 { format!("{stamp}.png") } else { format!("{stamp}_{n}.png") };
        let path = dir.join(name);
        if !path.exists() {
            return path;
        }
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// PARITY-CLIENT 5: F1 (hide the HUD) and F5 (perspective) do nothing while a screen is open; F2 always works.
    #[test]
    fn f1_and_f5_need_no_screen() {
        assert!(acts(KEY_F1, false) && acts(KEY_F5, false));
        assert!(!acts(KEY_F1, true) && !acts(KEY_F5, true));
        assert!(acts(KEY_F2, true) && acts(KEY_F2, false));
        assert!(acts(1, true));
    }

    /// HIRES-SHOT: Shift + F2 asks for the high-res picture and not also for F2's; plain F2 asks for F2's only.
    #[test]
    fn shift_f2_is_the_high_res_picture_only_and_plain_f2_stays_vanilla() {
        use crate::hires_shot::{take_request, DEFAULT_KEY};
        // (the statics are the process's: this is the one test that presses F2)
        let _ = take_request();
        SCREENSHOT_PENDING.store(false, Ordering::Relaxed);
        key_pressed(None, KEY_F2, false, true, DEFAULT_KEY);
        assert!(take_request().is_some());
        assert!(!SCREENSHOT_PENDING.load(Ordering::Relaxed), "F2's picture was not asked for");
        key_pressed(None, KEY_F2, false, false, DEFAULT_KEY);
        assert!(take_request().is_none());
        assert!(SCREENSHOT_PENDING.swap(false, Ordering::Relaxed), "plain F2 asks for the vanilla picture");
        // a screen open does not matter, as for F2
        key_pressed(None, KEY_F2, true, true, DEFAULT_KEY);
        assert!(take_request().is_some());
    }

    /// PARITY-CLIENT 6: the vanilla F3 combinations.
    #[test]
    fn the_vanilla_f3_combinations() {
        assert_eq!(f3_combo(35, false, false), Some(F3Combo::AdvancedTooltips));
        assert_eq!(f3_combo(30, false, false), Some(F3Combo::ReloadRenderer));
        assert_eq!(f3_combo(33, false, false), Some(F3Combo::RenderDistance { back: false }));
        assert_eq!(f3_combo(33, true, true), Some(F3Combo::RenderDistance { back: true }));
        assert_eq!(f3_combo(25, false, false), Some(F3Combo::PauseOnUnfocus));
        // the modern debug screen owns H and A
        assert_eq!(f3_combo(35, false, true), None);
        assert_eq!(f3_combo(30, false, true), None);
        assert_eq!(f3_combo(1, false, false), None);
    }

    #[test]
    fn stamp_has_vanilla_shape() {
        let s = file_stamp(1_379_604_600_000);
        assert_eq!(s.len(), 19, "{s}");
        let b = s.as_bytes();
        assert_eq!((b[4], b[7], b[10], b[13], b[16]), (b'-', b'-', b'_', b'.', b'.'), "{s}");
    }

    #[test]
    fn names_get_suffixes_when_taken() {
        let dir = tempfile::tempdir().unwrap();
        let p = next_file(dir.path(), "2013-09-19_15.30.00");
        assert_eq!(p.file_name().unwrap(), "2013-09-19_15.30.00.png");
        std::fs::write(&p, b"").unwrap();
        let p2 = next_file(dir.path(), "2013-09-19_15.30.00");
        assert_eq!(p2.file_name().unwrap(), "2013-09-19_15.30.00_2.png");
        std::fs::write(&p2, b"").unwrap();
        let p3 = next_file(dir.path(), "2013-09-19_15.30.00");
        assert_eq!(p3.file_name().unwrap(), "2013-09-19_15.30.00_3.png");
    }
}
