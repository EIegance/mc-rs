//! SAVE-FIX F7: a Windows log-off, shutdown or restart (Windows Update) ends the client without the console events `shutdown_signal` listens for: a
//! process that loaded user32 gets `WM_QUERYENDSESSION` / `WM_ENDSESSION` instead, and winit does not pass them on. A hidden top-level window on its own
//! thread answers them: it gives Windows a reason to wait ("Saving the world"), saves the open single-player world ([`crate::exit_save::save_open_world`])
//! and lets the session end. Other systems: nothing.

#![cfg_attr(not(windows), allow(dead_code))] // (only the Windows window thread uses the handler; the tests run everywhere)

const WM_QUERYENDSESSION: u32 = 0x0011;
const WM_ENDSESSION: u32 = 0x0016;

/// The answer to a window message of the session ending, with the save injected: `Some(result)` for the two messages that matter, `None` for any other
/// (the window procedure then calls `DefWindowProc`). `QUERYENDSESSION` saves and answers TRUE (the session may end: the world is written, whatever the
/// result); `ENDSESSION` with `wparam != 0` (the session does end) saves again if the first save was cut short (a world already saved is gone from the
/// slot: nothing to do) and answers 0.
pub fn on_session_message(msg: u32, wparam: usize, save: &mut dyn FnMut() -> bool) -> Option<isize> {
    match msg {
        WM_QUERYENDSESSION => {
            save();
            Some(1)
        }
        WM_ENDSESSION => {
            if wparam != 0 {
                save();
            }
            Some(0)
        }
        _ => None,
    }
}

/// Starts the window thread (Windows only; best effort, a failure is printed).
pub fn watch() {
    #[cfg(windows)]
    win::start();
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::ffi::c_void;

    type Wndproc = unsafe extern "system" fn(isize, u32, usize, isize) -> isize;

    #[repr(C)]
    struct WndClassW {
        style: u32,
        wnd_proc: Option<Wndproc>,
        cls_extra: i32,
        wnd_extra: i32,
        instance: isize,
        icon: isize,
        cursor: isize,
        background: isize,
        menu_name: *const u16,
        class_name: *const u16,
    }

    #[repr(C)]
    struct Msg {
        hwnd: isize,
        message: u32,
        wparam: usize,
        lparam: isize,
        time: u32,
        pt_x: i32,
        pt_y: i32,
        private: u32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassW(class: *const WndClassW) -> u16;
        fn CreateWindowExW(ex: u32, class: *const u16, name: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: isize, menu: isize, instance: isize, param: *mut c_void) -> isize;
        fn GetMessageW(msg: *mut Msg, hwnd: isize, min: u32, max: u32) -> i32;
        fn TranslateMessage(msg: *const Msg) -> i32;
        fn DispatchMessageW(msg: *const Msg) -> isize;
        fn DefWindowProcW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
        fn ShutdownBlockReasonCreate(hwnd: isize, reason: *const u16) -> i32;
        fn ShutdownBlockReasonDestroy(hwnd: isize) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> isize;
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe extern "system" fn window_proc(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize {
        let reason = wide("Saving the Minecraft world");
        // SAFETY: plain calls with a window handle of this thread and a NUL-terminated string that outlives them
        let handled = on_session_message(msg, wparam, &mut || {
            if msg == WM_QUERYENDSESSION {
                unsafe { ShutdownBlockReasonCreate(hwnd, reason.as_ptr()) };
            }
            eprintln!("[client] the Windows session is ending: saving the world");
            let saved = std::panic::catch_unwind(|| crate::exit_save::save_open_world(crate::exit_save::SAVE_WAIT)).unwrap_or(false);
            if msg == WM_QUERYENDSESSION {
                unsafe { ShutdownBlockReasonDestroy(hwnd) };
            }
            saved
        });
        match handled {
            Some(r) => r,
            None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    pub fn start() {
        let spawned = std::thread::Builder::new().name("end-session".into()).spawn(|| {
            let class = wide("McRsEndSession");
            let title = wide("Minecraft RS session watcher");
            // SAFETY: the standard registration of a window class and a hidden pop-up window, then its message loop; the structures match the Win32 ones
            unsafe {
                let instance = GetModuleHandleW(std::ptr::null());
                let wc = WndClassW {
                    style: 0,
                    wnd_proc: Some(window_proc),
                    cls_extra: 0,
                    wnd_extra: 0,
                    instance,
                    icon: 0,
                    cursor: 0,
                    background: 0,
                    menu_name: std::ptr::null(),
                    class_name: class.as_ptr(),
                };
                if RegisterClassW(&wc) == 0 {
                    eprintln!("[client] the session watcher window class could not be registered");
                    return;
                }
                // WS_POPUP, never shown: a top-level window gets the end-session messages, a message-only window does not
                let hwnd = CreateWindowExW(0, class.as_ptr(), title.as_ptr(), 0x8000_0000, 0, 0, 0, 0, 0, 0, instance, std::ptr::null_mut());
                if hwnd == 0 {
                    eprintln!("[client] the session watcher window could not be created");
                    return;
                }
                let mut msg: Msg = std::mem::zeroed();
                while GetMessageW(&mut msg, 0, 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        });
        if let Err(e) = spawned {
            eprintln!("[client] the session watcher thread could not start: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_query_end_session_saves_and_lets_the_session_end() {
        let mut saves = 0;
        let r = on_session_message(WM_QUERYENDSESSION, 0, &mut || {
            saves += 1;
            true
        });
        assert_eq!(r, Some(1), "the session may end");
        assert_eq!(saves, 1);
        // a failed save still lets the session end (the player is not held hostage)
        assert_eq!(on_session_message(WM_QUERYENDSESSION, 0, &mut || false), Some(1));
    }

    #[test]
    fn an_end_session_saves_only_when_it_does_end() {
        let mut saves = 0;
        assert_eq!(on_session_message(WM_ENDSESSION, 0, &mut || { saves += 1; true }), Some(0), "cancelled: no save");
        assert_eq!(saves, 0);
        assert_eq!(on_session_message(WM_ENDSESSION, 1, &mut || { saves += 1; true }), Some(0));
        assert_eq!(saves, 1);
        assert_eq!(on_session_message(0x000F, 0, &mut || true), None, "other messages go to DefWindowProc");
    }
}
