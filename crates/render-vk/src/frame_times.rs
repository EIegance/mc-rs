//! Wall-clock time the renderer spends in its blocking calls, per kind, summed since the last [`take`] (the client's flight recorder reads them
//! once a frame, PERF-FLIGHT-1104). With `emu_thread` these run on the render thread; without it, on the game's thread. Four relaxed adds
//! and eight clock reads a frame; nothing here changes what is drawn.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

/// `vkWaitForFences` of the frame slot (the GPU is still on the frame that used the slot before), `vkAcquireNextImageKHR`, the submit
/// (recording the closing commands and `vkQueueSubmit`), `vkQueuePresentKHR`.
#[derive(Clone, Copy)]
pub enum Kind {
    Fence = 0,
    Acquire = 1,
    Submit = 2,
    Present = 3,
}

static NS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// Adds the time since `t0` to `kind`.
#[inline]
pub fn add(kind: Kind, t0: Instant) {
    NS[kind as usize].fetch_add(t0.elapsed().as_nanos() as u64, Ordering::Relaxed);
}

/// The microseconds per kind (fence wait, acquire, submit, present) since the last call.
pub fn take() -> [u64; 4] {
    std::array::from_fn(|i| NS[i].swap(0, Ordering::Relaxed) / 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_add_up_and_reset_on_take() {
        let _ = take();
        let t0 = Instant::now();
        std::thread::sleep(std::time::Duration::from_millis(3));
        add(Kind::Present, t0);
        add(Kind::Present, t0);
        let got = take();
        assert!(got[Kind::Present as usize] >= 6000, "{got:?}");
        assert_eq!(got[Kind::Fence as usize], 0);
        assert_eq!(take(), [0; 4]);
    }
}
