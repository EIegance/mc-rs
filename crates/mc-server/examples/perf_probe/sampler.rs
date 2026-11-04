//! A small in-process sampling profiler for Windows x64 (no admin rights, no extra crates): a thread suspends the
//! profiled thread every millisecond, reads its context and unwinds its stack with `RtlVirtualUnwind`; each sample is
//! weighted by the CPU cycles the thread used since the previous sample (`QueryThreadCycleTime`), so a thread that
//! waits for a core on a loaded machine is not over-counted. Symbols (with inlined frames) come from dbghelp and the
//! PDB next to the executable. Used only by the `perf_probe` example (feature `perf-probe`).

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

type Handle = *mut c_void;

#[repr(C, align(16))]
struct Context([u8; 1232]);

const CONTEXT_FULL: u32 = 0x0010_000B;
const OFF_FLAGS: usize = 0x30;
const OFF_RSP: usize = 0x98;
const OFF_RIP: usize = 0xF8;

impl Context {
    fn get(&self, off: usize) -> u64 {
        u64::from_le_bytes(self.0[off..off + 8].try_into().unwrap())
    }
    fn set(&mut self, off: usize, v: u64) {
        self.0[off..off + 8].copy_from_slice(&v.to_le_bytes());
    }
}

#[repr(C)]
struct SymbolInfoW {
    size_of_struct: u32,
    type_index: u32,
    reserved: [u64; 2],
    index: u32,
    size: u32,
    mod_base: u64,
    flags: u32,
    value: u64,
    address: u64,
    register: u32,
    scope: u32,
    tag: u32,
    name_len: u32,
    max_name_len: u32,
    name: [u16; 1],
}

#[repr(C)]
struct LineW64 {
    size_of_struct: u32,
    key: *mut c_void,
    line_number: u32,
    file_name: *mut u16,
    address: u64,
}

#[cfg_attr(windows, link(name = "kernel32"))]
extern "system" {
    fn GetCurrentThread() -> Handle;
    fn GetCurrentProcess() -> Handle;
    fn DuplicateHandle(sp: Handle, sh: Handle, tp: Handle, th: *mut Handle, access: u32, inherit: i32, options: u32) -> i32;
    fn SuspendThread(h: Handle) -> u32;
    fn ResumeThread(h: Handle) -> u32;
    fn GetThreadContext(h: Handle, ctx: *mut Context) -> i32;
    fn QueryThreadCycleTime(h: Handle, cycles: *mut u64) -> i32;
    fn RtlLookupFunctionEntry(pc: u64, image_base: *mut u64, history: *mut c_void) -> *mut c_void;
    fn RtlVirtualUnwind(
        handler_type: u32,
        image_base: u64,
        pc: u64,
        entry: *mut c_void,
        ctx: *mut Context,
        handler_data: *mut *mut c_void,
        establisher: *mut u64,
        ctx_ptrs: *mut c_void,
    ) -> *mut c_void;
}

#[cfg_attr(windows, link(name = "dbghelp"))]
extern "system" {
    fn SymSetOptions(o: u32) -> u32;
    fn SymInitializeW(p: Handle, path: *const u16, invade: i32) -> i32;
    fn SymFromAddrW(p: Handle, addr: u64, disp: *mut u64, sym: *mut SymbolInfoW) -> i32;
    fn SymAddrIncludeInlineTrace(p: Handle, addr: u64) -> u32;
    fn SymQueryInlineTrace(p: Handle, start: u64, start_ctx: u32, start_ret: u64, cur: u64, cur_ctx: *mut u32, cur_frame: *mut u32) -> i32;
    fn SymFromInlineContextW(p: Handle, addr: u64, ctx: u32, disp: *mut u64, sym: *mut SymbolInfoW) -> i32;
    fn SymGetLineFromAddrW64(p: Handle, addr: u64, disp: *mut u32, line: *mut LineW64) -> i32;
}

/// The phase the profiled thread is in (set by the harness), recorded with each sample.
pub static PHASE: AtomicU32 = AtomicU32::new(0);

/// While false the samplers only follow the thread's cycle counter (no sample): the client opens it at a bench tick (`MC_PROFILE_FROM`).
pub static GATE: AtomicBool = AtomicBool::new(true);

pub struct Sampler {
    stop: Arc<AtomicBool>,
    join: Option<std::thread::JoinHandle<Samples>>,
}

/// Raw samples: per sample (phase, weight in cycles, frame count), then the frames (return addresses, leaf first).
pub struct Samples {
    pub head: Vec<(u32, u64, u32)>,
    pub frames: Vec<u64>,
}

const MAX_FRAMES: usize = 160;

impl Sampler {
    /// Starts sampling the calling thread every `period_us` microseconds.
    pub fn start(period_us: u64) -> Self {
        let mut h: Handle = std::ptr::null_mut();
        unsafe {
            let ok = DuplicateHandle(GetCurrentProcess(), GetCurrentThread(), GetCurrentProcess(), &mut h, 0, 0, 2);
            assert!(ok != 0, "DuplicateHandle");
        }
        let target = h as usize;
        let stop = Arc::new(AtomicBool::new(false));
        let s2 = stop.clone();
        let join = std::thread::spawn(move || {
            let h = target as Handle;
            // preallocated: nothing allocates while the profiled thread is suspended (it may hold the heap lock)
            let mut head: Vec<(u32, u64, u32)> = Vec::with_capacity(4_000_000);
            let mut frames: Vec<u64> = Vec::with_capacity(200_000_000);
            let mut ctx = Box::new(Context([0; 1232]));
            let mut last = 0u64;
            unsafe { QueryThreadCycleTime(h, &mut last) };
            while !s2.load(Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_micros(period_us));
                if !GATE.load(Ordering::Relaxed) {
                    unsafe { QueryThreadCycleTime(h, &mut last) };
                    continue;
                }
                if head.len() == head.capacity() || frames.capacity() - frames.len() < MAX_FRAMES {
                    continue;
                }
                unsafe {
                    if SuspendThread(h) == u32::MAX {
                        break;
                    }
                    let mut cyc = 0u64;
                    QueryThreadCycleTime(h, &mut cyc);
                    let weight = cyc.saturating_sub(last);
                    last = cyc;
                    ctx.set(OFF_FLAGS, CONTEXT_FULL as u64);
                    // (ContextFlags is a u32 at 0x30; the u32 after it is MxCsr: rewrite it after the read)
                    let ok = GetThreadContext(h, &mut *ctx);
                    let phase = PHASE.load(Ordering::Relaxed);
                    let start = frames.len();
                    if ok != 0 {
                        let mut n = 0;
                        while n < MAX_FRAMES {
                            let pc = ctx.get(OFF_RIP);
                            if pc == 0 {
                                break;
                            }
                            frames.push(pc);
                            n += 1;
                            let mut base = 0u64;
                            let f = RtlLookupFunctionEntry(pc, &mut base, std::ptr::null_mut());
                            if f.is_null() {
                                // a leaf function: the return address is on top of the stack
                                let rsp = ctx.get(OFF_RSP);
                                let ret = *(rsp as *const u64);
                                ctx.set(OFF_RIP, ret);
                                ctx.set(OFF_RSP, rsp + 8);
                            } else {
                                let mut hd: *mut c_void = std::ptr::null_mut();
                                let mut est = 0u64;
                                RtlVirtualUnwind(0, base, pc, f, &mut *ctx, &mut hd, &mut est, std::ptr::null_mut());
                            }
                        }
                    }
                    ResumeThread(h);
                    if weight > 0 {
                        head.push((phase, weight, (frames.len() - start) as u32));
                    } else {
                        frames.truncate(start);
                    }
                }
            }
            Samples { head, frames }
        });
        Self { stop, join: Some(join) }
    }

    pub fn finish(mut self) -> Samples {
        self.stop.store(true, Ordering::Relaxed);
        self.join.take().unwrap().join().unwrap()
    }
}

/// Resolves addresses to (function, file:line) lists, inlined frames first (innermost first).
pub struct Symbols {
    cache: HashMap<u64, Vec<String>>,
}

impl Symbols {
    pub fn new() -> Self {
        unsafe {
            // SYMOPT_UNDNAME | SYMOPT_DEFERRED_LOADS | SYMOPT_LOAD_LINES
            SymSetOptions(0x2 | 0x4 | 0x10);
            // the executable's directory first (its PDB is next to it)
            let exe = std::env::current_exe().unwrap();
            let dir = exe.parent().unwrap().to_string_lossy().to_string();
            let w: Vec<u16> = dir.encode_utf16().chain(std::iter::once(0)).collect();
            if SymInitializeW(GetCurrentProcess(), w.as_ptr(), 1) == 0 {
                eprintln!("SymInitializeW failed: {}", std::io::Error::last_os_error());
            }
        }
        Self { cache: HashMap::new() }
    }

    /// The frames at an address (`ret`: a return address, resolved at the call instruction).
    pub fn resolve(&mut self, addr: u64, ret: bool) -> &[String] {
        let a = if ret { addr - 1 } else { addr };
        self.cache.entry(a).or_insert_with(|| unsafe { resolve_raw(a) })
    }
}

unsafe fn sym_name(sym: &SymbolInfoW) -> String {
    let p = sym.name.as_ptr();
    let s = std::slice::from_raw_parts(p, sym.name_len as usize);
    String::from_utf16_lossy(s)
}

unsafe fn resolve_raw(a: u64) -> Vec<String> {
    let p = GetCurrentProcess();
    let mut buf = vec![0u64; (std::mem::size_of::<SymbolInfoW>() + 2048 * 2) / 8 + 1];
    let sym = &mut *(buf.as_mut_ptr() as *mut SymbolInfoW);
    let mut out = Vec::new();
    let n = SymAddrIncludeInlineTrace(p, a);
    if n > 0 {
        let mut ctx = 0u32;
        let mut idx = 0u32;
        if SymQueryInlineTrace(p, a, 0, a, a, &mut ctx, &mut idx) != 0 {
            for i in 0..n {
                sym.size_of_struct = std::mem::size_of::<SymbolInfoW>() as u32;
                sym.max_name_len = 2048;
                let mut d = 0u64;
                if SymFromInlineContextW(p, a, ctx + i, &mut d, sym) != 0 {
                    out.push(sym_name(sym));
                }
            }
        }
    }
    sym.size_of_struct = std::mem::size_of::<SymbolInfoW>() as u32;
    sym.max_name_len = 2048;
    let mut d = 0u64;
    if SymFromAddrW(p, a, &mut d, sym) != 0 {
        out.push(sym_name(sym));
    } else {
        if std::env::var("PERF_SYMDEBUG").is_ok() {
            eprintln!("SymFromAddrW 0x{a:x}: {}", std::io::Error::last_os_error());
        }
        out.push(format!("0x{a:x}"));
    }
    out
}

/// `file:line` of an address (for the hottest leaves).
pub fn line_of(addr: u64) -> Option<String> {
    unsafe {
        let mut l = LineW64 { size_of_struct: std::mem::size_of::<LineW64>() as u32, key: std::ptr::null_mut(), line_number: 0, file_name: std::ptr::null_mut(), address: 0 };
        let mut d = 0u32;
        if SymGetLineFromAddrW64(GetCurrentProcess(), addr, &mut d, &mut l) == 0 || l.file_name.is_null() {
            return None;
        }
        let mut len = 0;
        while *l.file_name.add(len) != 0 {
            len += 1;
        }
        let f = String::from_utf16_lossy(std::slice::from_raw_parts(l.file_name, len));
        let short = f.rsplit(['\\', '/']).take(2).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("/");
        Some(format!("{short}:{}", l.line_number))
    }
}
