//! `MC_GPU_TIMER=1` (not vanilla, perf tests; slice Q19): the GPU time of each frame's drawing (`GL_TIME_ELAPSED` round the frame, results read
//! a few frames later so nothing stalls), counted in the frame log as `#gpu_us`. Off unless the variable is set; needs `GL_ARB_timer_query`.

use render_gl::gl;
use std::cell::RefCell;

const RING: usize = 6;

struct Timer {
    ids: [u32; RING],
    /// The query slot the next frame uses, and whether each slot has a result to read.
    next: usize,
    pending: [bool; RING],
}

thread_local! {
    static TIMER: RefCell<Option<Option<Timer>>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Timer) -> R) -> Option<R> {
    TIMER.with(|t| {
        let mut t = t.borrow_mut();
        let slot = t.get_or_insert_with(|| {
            if std::env::var_os("MC_GPU_TIMER").is_none() || !gl::GenQueries::is_loaded() || !gl::QueryCounter::is_loaded() {
                return None;
            }
            let mut ids = [0u32; RING];
            unsafe { gl::GenQueries(RING as i32, ids.as_mut_ptr()) };
            Some(Timer { ids, next: 0, pending: [false; RING] })
        });
        slot.as_mut().map(f)
    })
}

/// Starts timing the frame's GPU work.
pub fn begin() {
    with(|t| unsafe {
        if !t.pending[t.next] {
            gl::BeginQuery(gl::TIME_ELAPSED, t.ids[t.next]);
        }
    });
}

/// Ends the frame's timing and returns the finished results (microseconds, summed) of the earlier frames.
pub fn end() -> u64 {
    with(|t| unsafe {
        let mut total = 0u64;
        if !t.pending[t.next] {
            gl::EndQuery(gl::TIME_ELAPSED);
            t.pending[t.next] = true;
        }
        for i in 0..RING {
            if !t.pending[i] || i == t.next {
                continue;
            }
            let mut ready = 0i32;
            gl::GetQueryObjectiv(t.ids[i], gl::QUERY_RESULT_AVAILABLE, &mut ready);
            if ready != 0 {
                let mut ns = 0u64;
                gl::GetQueryObjectui64v(t.ids[i], gl::QUERY_RESULT, &mut ns);
                total += ns / 1000;
                t.pending[i] = false;
            }
        }
        t.next = (t.next + 1) % RING;
        total
    })
    .unwrap_or(0)
}
