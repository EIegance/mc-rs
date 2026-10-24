//! `MC_GPU_PASS=1` (perf harness, `docs/research/SODIUM_GAPS.md`; needs `MC_FRAME_LOG`): the GPU time of each frame-log lap, counted in the
//! frame log as `#g_<lap>` (µs; the GPU time from the previous mark to the end of the lap's commands). GL: `glQueryCounter(GL_TIMESTAMP)`
//! read back a few frames later; Vulkan: `render_vk::emu::marks`. Off unless the variable is set; nothing is drawn differently.

use render_gl::gl;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

const RING: usize = 8;
const MAX: usize = 48;
const GL_TIMESTAMP: u32 = 0x8E28;

pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("MC_GPU_PASS").is_some_and(|v| !v.is_empty() && v != "0"))
}

struct GlMarks {
    ids: Vec<u32>,
    names: [[&'static str; MAX]; RING],
    n: [usize; RING],
    cur: usize,
    open: bool,
}

thread_local! {
    static GL: RefCell<Option<GlMarks>> = const { RefCell::new(None) };
}

/// The frame log's counter name for a mark.
fn counter(name: &'static str) -> &'static str {
    static NAMES: Mutex<Option<HashMap<&'static str, &'static str>>> = Mutex::new(None);
    let mut g = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    g.get_or_insert_with(HashMap::new).entry(name).or_insert_with(|| Box::leak(format!("#g_{name}").into_boxed_str()))
}

fn vulkan() -> bool {
    #[cfg(feature = "vulkan")]
    {
        render_vk::emu::active().is_some()
    }
    #[cfg(not(feature = "vulkan"))]
    {
        false
    }
}

fn gl_collect(m: &mut GlMarks, slot: usize, out: &mut Vec<(&'static str, u64)>) {
    let n = m.n[slot];
    m.n[slot] = 0;
    if n < 2 {
        return;
    }
    unsafe {
        let mut ready = 0i32;
        gl::GetQueryObjectiv(m.ids[slot * MAX + n - 1], gl::QUERY_RESULT_AVAILABLE, &mut ready);
        if ready == 0 {
            return;
        }
        let mut prev = 0u64;
        for k in 0..n {
            let mut t = 0u64;
            gl::GetQueryObjectui64v(m.ids[slot * MAX + k], gl::QUERY_RESULT, &mut t);
            if k > 0 {
                out.push((m.names[slot][k], t.saturating_sub(prev) / 1000));
            }
            prev = t;
        }
    }
}

/// The start of a frame's drawing (after the renderer began the frame).
pub fn begin() {
    if !enabled() {
        return;
    }
    if vulkan() {
        mark("start");
        return;
    }
    let mut out = Vec::new();
    GL.with(|g| {
        let mut g = g.borrow_mut();
        if g.is_none() {
            if !gl::QueryCounter::is_loaded() {
                return;
            }
            let mut ids = vec![0u32; RING * MAX];
            unsafe { gl::GenQueries((RING * MAX) as i32, ids.as_mut_ptr()) };
            *g = Some(GlMarks { ids, names: [[""; MAX]; RING], n: [0; RING], cur: 0, open: false });
        }
        let m = g.as_mut().unwrap();
        m.cur = (m.cur + 1) % RING;
        let slot = m.cur;
        gl_collect(m, slot, &mut out);
        m.open = true;
    });
    for (name, us) in out {
        crate::frame_log::count(counter(name), us);
    }
    mark("start");
}

/// A named point of the frame: the GPU time since the previous mark is charged to `name`.
pub fn mark(name: &'static str) {
    if !enabled() {
        return;
    }
    if vulkan() {
        #[cfg(feature = "vulkan")]
        render_vk::emu::marks::mark(name);
        return;
    }
    GL.with(|g| {
        let mut g = g.borrow_mut();
        let Some(m) = g.as_mut().filter(|m| m.open) else { return };
        let (slot, k) = (m.cur, m.n[m.cur]);
        if k < MAX {
            unsafe { gl::QueryCounter(m.ids[slot * MAX + k], GL_TIMESTAMP) };
            m.names[slot][k] = name;
            m.n[slot] = k + 1;
        }
    });
}

/// The end of the frame's drawing (before the swap): closes the frame and counts what the read-back frames gave (Vulkan).
pub fn end() {
    if !enabled() {
        return;
    }
    mark("g_end");
    GL.with(|g| {
        if let Some(m) = g.borrow_mut().as_mut() {
            m.open = false;
        }
    });
    #[cfg(feature = "vulkan")]
    for (name, us) in render_vk::emu::marks::take() {
        crate::frame_log::count(counter(name), us);
    }
}
