//! F1 (hide the HUD) and F2 (screenshots), as `Minecraft.runTick`'s keyboard loop and `Screenshot.take` (D182).
//!
//! F1 toggles `options.hideGui`; here it is the game's `hide_gui` (no HUD, hand or crosshair; the screens still
//! draw). F2 (`handleScreenshotKey`) saves `screenshots/YYYY-MM-DD_HH.MM.SS.png` in the game directory, with `_N`
//! suffixes when the name is taken, and tells the player `Saved screenshot as <name>` (the message line: the port
//! has no chat yet).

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

/// A key press in `Minecraft.runTick`'s keyboard loop (`Keyboard.getEventKey()` with the key down). Screens get the
/// key as well, as in vanilla: this only toggles the HUD or asks for a screenshot.
pub fn key_pressed(game: Option<&mut Game>, code: i32) {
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
/// `<game_dir>/screenshots` and reports the result on the game's message line.
pub fn take_screenshot(game_dir: &Path, game: Option<&mut Game>, w: i32, h: i32) {
    if !SCREENSHOT_PENDING.swap(false, Ordering::Relaxed) {
        return;
    }
    let dir = game_dir.join("screenshots");
    // `var4.mkdir()` (its failure is left to the file write below, which reports it)
    let _ = std::fs::create_dir_all(&dir);
    let path = next_file(&dir, &file_stamp(time::now_ms()));
    let text = match crate::save_screenshot(&path, w, h) {
        Ok(()) => format!("Saved screenshot as {}", path.file_name().unwrap_or_default().to_string_lossy()),
        Err(e) => format!("Failed to save: {e}"),
    };
    match game {
        Some(g) => g.say(text),
        None => eprintln!("[screenshot] {text}"),
    }
}

/// `yyyy-MM-dd_HH.mm.ss` in local time (`Screenshot.DATE_FORMAT`).
fn file_stamp(now_ms: i64) -> String {
    let local = now_ms + time::local_offset_minutes() * 60_000;
    let (y, m, d, h, min) = time::civil(local);
    let s = local.div_euclid(1000).rem_euclid(60);
    format!("{y:04}-{m:02}-{d:02}_{h:02}.{min:02}.{s:02}")
}

/// `nextScreenshotFile`: the first of `<stamp>.png`, `<stamp>_2.png`, ... that does not exist yet.
fn next_file(dir: &Path, stamp: &str) -> PathBuf {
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
