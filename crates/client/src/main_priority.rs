//! The render thread's priority (load-hitch): with the performance layer on, the client runs many busy threads next to the frame loop (terrain
//! generation, region reads, zlib, mesh-ahead, the chunk decoder, the integrated server). On a machine with few free cores they all share the
//! cores with equal priority, so the frame thread waits a scheduler quantum (15 to 30 ms) for a core while chunks stream in: frames of 30 to 80 ms
//! with 5 ms of work. The frame thread is therefore run one step above normal (`THREAD_PRIORITY_ABOVE_NORMAL`). It changes only when the
//! thread gets a core, never what it computes; the other threads (and the threads the client starts) keep the normal priority, the mesh-ahead
//! workers below it. Windows only (other systems keep the scheduler's choice); `MC_MAIN_PRIO=0` leaves the priority alone; a single-core machine
//! is left alone too (the server thread could starve behind a frame loop that never sleeps).

/// The `SetThreadPriority` level for the frame thread, None to leave it at normal.
pub fn level(layer_on: bool, cores: usize, env: Option<&str>) -> Option<i32> {
    (layer_on && cores >= 2 && env != Some("0")).then_some(1)
}

/// Raises the calling thread (the frame thread: call once, at the start of `main`) when [`level`] says so.
pub fn apply(layer_on: bool) {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let env = std::env::var("MC_MAIN_PRIO").ok();
    let Some(level) = level(layer_on && cfg!(feature = "perf-layer"), cores, env.as_deref()) else { return };
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentThread() -> *mut std::ffi::c_void;
            fn SetThreadPriority(h: *mut std::ffi::c_void, priority: i32) -> i32;
        }
        // (a failure leaves the priority as it was)
        unsafe { SetThreadPriority(GetCurrentThread(), level) };
    }
    #[cfg(not(windows))]
    let _ = level;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frame_thread_is_raised_with_the_layer_on_and_two_cores() {
        assert_eq!(level(true, 2, None), Some(1));
        assert_eq!(level(true, 16, Some("1")), Some(1));
    }

    #[test]
    fn it_is_left_alone_with_the_layer_off_on_one_core_or_with_the_switch_off() {
        assert_eq!(level(false, 8, None), None);
        assert_eq!(level(true, 1, None), None);
        assert_eq!(level(true, 8, Some("0")), None);
    }
}
