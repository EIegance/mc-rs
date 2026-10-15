//! `Screen.getClipboard()` / `Screen.setClipboard(text)`: the system clipboard as text (`Toolkit.getSystemClipboard`).
//!
//! On Windows the real clipboard (`CF_UNICODETEXT` through user32 / kernel32); elsewhere (and in this crate's tests, so that a
//! test run never touches the user's clipboard) a process-local string. A failure reads as "" and writes nothing, as the
//! `catch (Exception)` of the originals.

use std::sync::Mutex;

/// The process-local fallback.
#[allow(dead_code)]
static LOCAL: Mutex<String> = Mutex::new(String::new());

/// `Screen.getClipboard()`.
#[cfg(all(windows, not(test)))]
pub fn get() -> String {
    sys::get().unwrap_or_default()
}

/// `Screen.getClipboard()`.
#[cfg(not(all(windows, not(test))))]
pub fn get() -> String {
    LOCAL.lock().map(|s| s.clone()).unwrap_or_default()
}

/// `Screen.setClipboard(text)`.
#[cfg(all(windows, not(test)))]
pub fn set(text: &str) {
    let _ = sys::set(text);
}

/// `Screen.setClipboard(text)`.
#[cfg(not(all(windows, not(test))))]
pub fn set(text: &str) {
    if let Ok(mut s) = LOCAL.lock() {
        *s = text.to_string();
    }
}

#[cfg(windows)]
#[allow(dead_code)]
mod sys {
    use std::ffi::c_void;

    type Handle = *mut c_void;
    const CF_UNICODETEXT: u32 = 13;
    const GMEM_MOVEABLE: u32 = 2;

    #[link(name = "user32")]
    extern "system" {
        fn OpenClipboard(owner: Handle) -> i32;
        fn CloseClipboard() -> i32;
        fn EmptyClipboard() -> i32;
        fn GetClipboardData(format: u32) -> Handle;
        fn SetClipboardData(format: u32, mem: Handle) -> Handle;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalAlloc(flags: u32, bytes: usize) -> Handle;
        fn GlobalFree(mem: Handle) -> Handle;
        fn GlobalLock(mem: Handle) -> *mut c_void;
        fn GlobalUnlock(mem: Handle) -> i32;
    }

    /// Opens the clipboard (another program may hold it for a moment: a few tries).
    fn open() -> bool {
        for _ in 0..10 {
            // SAFETY: a null owner window attaches the clipboard to the current task, as `OpenClipboard(NULL)`.
            if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        false
    }

    pub fn get() -> Option<String> {
        if !open() {
            return None;
        }
        // SAFETY: the clipboard is open; the global memory block of CF_UNICODETEXT is a NUL-terminated UTF-16 string that stays valid
        // while it is locked, and is only read here.
        let text = unsafe {
            let mem = GetClipboardData(CF_UNICODETEXT);
            if mem.is_null() {
                None
            } else {
                let p = GlobalLock(mem) as *const u16;
                if p.is_null() {
                    None
                } else {
                    let mut n = 0;
                    while *p.add(n) != 0 {
                        n += 1;
                    }
                    let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
                    GlobalUnlock(mem);
                    Some(s)
                }
            }
        };
        // SAFETY: closes what `open` opened.
        unsafe { CloseClipboard() };
        text
    }

    pub fn set(text: &str) -> bool {
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        if !open() {
            return false;
        }
        let mut ok = false;
        // SAFETY: the clipboard is open; the block is sized for `wide`, filled while locked and handed to the clipboard (which then
        // owns it) only when `SetClipboardData` succeeds, else freed here.
        unsafe {
            EmptyClipboard();
            let mem = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2);
            if !mem.is_null() {
                let p = GlobalLock(mem) as *mut u16;
                if p.is_null() {
                    GlobalFree(mem);
                } else {
                    std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
                    GlobalUnlock(mem);
                    if SetClipboardData(CF_UNICODETEXT, mem).is_null() {
                        GlobalFree(mem);
                    } else {
                        ok = true;
                    }
                }
            }
            CloseClipboard();
        }
        ok
    }
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    use super::sys;

    // (the process-local string is shared by the tests that copy: `widgets::tests` does the set / get round trip)

    /// The real Windows clipboard (changes the user's clipboard: run by hand with `--ignored`).
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn the_system_clipboard_round_trips() {
        assert!(sys::set("mc164 clipboard \u{e9}\u{4e2d}"));
        assert_eq!(sys::get().as_deref(), Some("mc164 clipboard \u{e9}\u{4e2d}"));
    }
}
