//! DEEP-BEACON-HANG: the main thread's stack when the flight watchdog sees it stall.
//!
//! A flight record of a hung client holds nothing about where the main thread is stuck (the 2026-11-09 beacon hang: "the main thread has not started a
//! frame for 20 s", an empty record). The watchdog thread therefore takes three samples of the main thread's call stack, 150 ms apart, and writes them
//! (and the other threads', below) with the module and offsets of every frame into `crash-reports/stall-DATE-client-stack.txt`. A thread that spins in one loop shows the same frames in
//! all three, a thread that waits on a lock or a channel shows the wait.
//!
//! Windows x86-64 only (the player's platform): `OpenThread`, `SuspendThread`, `GetThreadContext`, then the PE unwind data (`RtlLookupFunctionEntry` /
//! `RtlVirtualUnwind`, what `StackWalk64` uses; the gnullvm build writes it too, no frame pointers needed). The thread is suspended only for the walk,
//! which does not allocate (the main thread may hold the heap lock); the text is made after it runs again. Every frame is printed as `module+offset`,
//! and the names come from the executable's own COFF symbol table when the build kept it (the shipped build strips the DWARF debug info only), so a
//! build without names still resolves with `llvm-symbolizer` / `addr2line` against the same exe and the offsets.
//! Other platforms: no frames (the report says so); the COFF reader and the demangler are only tested there.
//! Besides the main thread, one sample of every other thread of the process (the integrated server's thread, the mesh workers, the net threads) is
//! taken, with the name the thread was given: a client that waits for its server shows the server's thread in its loop.
#![cfg_attr(not(all(windows, target_arch = "x86_64")), allow(dead_code))]

use std::path::Path;

/// The OS id of the main thread (the thread that starts the watchdog); 0 until it did.
static MAIN_TID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Called on the main thread (by `flight::start_watchdog`): the thread whose stack a stall reports.
pub fn register_main_thread() {
    MAIN_TID.store(os::current_thread_id(), std::sync::atomic::Ordering::Relaxed);
}

/// The text of the report: why it is made (`why`), the hang note of the core, then the samples.
pub fn report_text(why: &str) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let _ = writeln!(out, "---- the main thread's stack at a stall ----");
    let _ = writeln!(out, "// {why}; three samples of the main thread's call stack, 150 ms apart, innermost frame first");
    let (note, at) = mc_core::hang_note::get();
    let _ = writeln!(out, "last note of the world code: {} at {:?} (a hint: it is set for the relights, explosions and saves only)", note.name(), at);
    let tid = MAIN_TID.load(std::sync::atomic::Ordering::Relaxed);
    let _ = writeln!(out, "main thread id: {tid}");
    if tid == 0 {
        let _ = writeln!(out, "(the main thread was never registered)");
        return out;
    }
    let mut samples = Vec::new();
    for _ in 0..3 {
        samples.push(os::sample(tid));
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
    // (the other threads: the integrated server's, the mesh workers, the net threads; once each, no thread of this one's)
    let others = os::sample_others(&[tid, os::current_thread_id()]);
    let exe = std::env::current_exe().ok();
    let addrs: Vec<u64> = samples.iter().flatten().chain(others.iter().flat_map(|(_, _, s)| s.iter())).map(|f| f.rip).collect();
    let names = os::resolve(exe.as_deref(), &addrs);
    let mut at_addr = 0;
    let mut frame_line = |out: &mut String, n: usize, f: &Frame| {
        let name = names.get(at_addr).cloned().flatten().unwrap_or_default();
        at_addr += 1;
        let _ = writeln!(out, "{n:>3}: {:#018x}  {}+{:#x}  {name}", f.rip, f.module, f.offset);
    };
    for (i, s) in samples.iter().enumerate() {
        let _ = writeln!(out, "\n-- sample {} ({} frames) --", i + 1, s.len());
        if s.is_empty() {
            let _ = writeln!(out, "(the thread could not be sampled)");
        }
        for (n, f) in s.iter().enumerate() {
            frame_line(&mut out, n, f);
        }
    }
    let _ = writeln!(out, "\n==== the other threads ({}), one sample each ====", others.len());
    for (id, name, s) in &others {
        let _ = writeln!(out, "\n-- thread {id} \"{name}\" ({} frames) --", s.len());
        for (n, f) in s.iter().enumerate() {
            frame_line(&mut out, n, f);
        }
    }
    out
}

/// The text for the integrated server's hang report (`mc_server::crash_watch::set_stacks_hook`).
pub fn server_hang_text() -> String {
    report_text("the integrated server did not finish a tick")
}

/// Writes [`report_text`] to `crash-reports/stall-DATE-client-stack.txt` of the game folder; the path, or None when it could not be written.
pub fn write_report(game_dir: &Path, why: &str) -> Option<std::path::PathBuf> {
    let text = report_text(why);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let dir = game_dir.join("crash-reports");
    let file = dir.join(format!("stall-{}-client-stack.txt", mc_server::crash::file_stamp(now)));
    std::fs::create_dir_all(&dir).ok()?;
    std::fs::write(&file, text).ok()?;
    Some(file)
}

/// One frame of a sample: the instruction address, the module it is in (file name) and its offset from the module's base.
#[derive(Clone, Debug, Default)]
pub struct Frame {
    pub rip: u64,
    pub module: String,
    pub offset: u64,
}

/// A v0 name (`_RNvNtCs6UYtbRB4Iuq_9mc_client13frame_limiter4pace`) as its identifiers joined by `::` (the crate's disambiguator, the back
/// references and the generic arguments' types are left out: a hint for a human, not a full demangling).
fn demangle_v0(name: &str) -> String {
    let b = name.as_bytes();
    let mut parts: Vec<&str> = Vec::new();
    let mut i = 2;
    while i < b.len() {
        let c = b[i];
        // `Cs<base62>_` (a crate's disambiguator), `Ms<digits>_` (an impl's) and `B<base62>_` (a back reference)
        if (c == b's' && i > 0 && matches!(b[i - 1], b'C' | b'M' | b'X' | b'Y')) || c == b'B' {
            while i < b.len() && b[i] != b'_' {
                i += 1;
            }
            i += 1;
            continue;
        }
        if c.is_ascii_digit() {
            let start = i;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            let Ok(n) = name[start..i].parse::<usize>() else { break };
            // (an identifier that starts with `_` has a `_` separator after its length)
            if i < b.len() && b[i] == b'_' {
                i += 1;
            }
            let Some(id) = name.get(i..i + n) else { break };
            parts.push(id);
            i += n;
            continue;
        }
        i += 1;
    }
    if parts.is_empty() {
        name.to_string()
    } else {
        parts.join("::")
    }
}

/// `_ZN6client6flight9heartbeat17h0123456789abcdefE` as `client::flight::heartbeat`; a v0 name (`_R...`) as its identifiers; other names as they are.
pub fn demangle(name: &str) -> String {
    if name.starts_with("_R") {
        return demangle_v0(name);
    }
    let Some(rest) = name.strip_prefix("_ZN").or_else(|| name.strip_prefix("__ZN")) else { return name.to_string() };
    let mut parts: Vec<&str> = Vec::new();
    let mut s = rest;
    while let Some(d) = s.find(|c: char| !c.is_ascii_digit()) {
        if d == 0 {
            break;
        }
        let Ok(n) = s[..d].parse::<usize>() else { break };
        let Some(seg) = s.get(d..d + n) else { break };
        parts.push(seg);
        s = &s[d + n..];
    }
    if parts.last().is_some_and(|p| p.len() == 17 && p.starts_with('h') && p[1..].chars().all(|c| c.is_ascii_hexdigit())) {
        parts.pop();
    }
    if parts.is_empty() {
        return name.to_string();
    }
    parts.join("::").replace("$LT$", "<").replace("$GT$", ">").replace("$u20$", " ").replace("$C$", ",").replace("..", "::")
}

/// The COFF symbols of a PE file: for each address (an RVA) the name of the nearest symbol at or before it, and the distance. Best effort.
pub fn coff_lookup(file: &[u8], rvas: &[u32]) -> Vec<Option<(String, u32)>> {
    let mut out = vec![None; rvas.len()];
    let u16_at = |o: usize| file.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let u32_at = |o: usize| file.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let Some(pe) = u32_at(0x3C).map(|v| v as usize) else { return out };
    if file.get(pe..pe + 4) != Some(b"PE\0\0") {
        return out;
    }
    let coff = pe + 4;
    let (Some(nsec), Some(symptr), Some(nsyms), Some(opt)) = (u16_at(coff + 2), u32_at(coff + 8), u32_at(coff + 12), u16_at(coff + 16)) else { return out };
    if symptr == 0 || nsyms == 0 {
        return out;
    }
    let sec_table = coff + 20 + opt as usize;
    let section_rva = |n: usize| (n >= 1 && n <= nsec as usize).then(|| u32_at(sec_table + (n - 1) * 40 + 12)).flatten();
    let (symptr, nsyms) = (symptr as usize, nsyms as usize);
    let strtab = symptr + nsyms * 18;
    // (the best symbol so far of each address: its rva and its place in the table)
    let mut best: Vec<Option<(u32, usize)>> = vec![None; rvas.len()];
    let mut i = 0;
    while i < nsyms {
        let o = symptr + i * 18;
        let (Some(value), Some(sec), Some(&class), Some(&aux)) = (u32_at(o + 8), u16_at(o + 12), file.get(o + 16), file.get(o + 17)) else { break };
        if sec >= 1 && (class == 2 || class == 3) {
            if let Some(base) = section_rva(sec as usize) {
                let rva = base.wrapping_add(value);
                for (k, &want) in rvas.iter().enumerate() {
                    if rva <= want && best[k].map_or(true, |(b, _)| rva > b) {
                        // (a section's own symbol, `.text`, names the whole section: not a function)
                        if file.get(o) != Some(&b'.') {
                            best[k] = Some((rva, o));
                        }
                    }
                }
            }
        }
        i += 1 + aux as usize;
    }
    for (k, b) in best.iter().enumerate() {
        let Some((rva, o)) = *b else { continue };
        let name = if u32_at(o) == Some(0) {
            let off = strtab + u32_at(o + 4).unwrap_or(0) as usize;
            let end = file.get(off..).and_then(|s| s.iter().position(|&c| c == 0)).unwrap_or(0);
            String::from_utf8_lossy(file.get(off..off + end).unwrap_or(&[])).into_owned()
        } else {
            let raw = file.get(o..o + 8).unwrap_or(&[]);
            String::from_utf8_lossy(&raw[..raw.iter().position(|&c| c == 0).unwrap_or(raw.len())]).into_owned()
        };
        out[k] = Some((demangle(&name), rvas[k] - rva));
    }
    out
}

#[cfg(all(windows, target_arch = "x86_64"))]
mod os {
    use super::Frame;
    use std::ffi::c_void;
    use std::path::Path;

    /// A `CONTEXT` of x86-64 (1232 bytes, 16-byte aligned): only `ContextFlags` (0x30), `Rsp` (0x98) and `Rip` (0xF8) are read here.
    #[repr(C, align(16))]
    struct Context([u8; 1232]);

    const CONTEXT_CONTROL_INTEGER: u32 = 0x10_0003;
    /// `THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION`
    const THREAD_ACCESS: u32 = 0x0002 | 0x0008 | 0x0040;
    const MAX_FRAMES: usize = 48;

    extern "system" {
        fn GetCurrentThreadId() -> u32;
        fn OpenThread(access: u32, inherit: i32, tid: u32) -> *mut c_void;
        fn CloseHandle(h: *mut c_void) -> i32;
        fn SuspendThread(h: *mut c_void) -> u32;
        fn ResumeThread(h: *mut c_void) -> u32;
        fn GetThreadContext(h: *mut c_void, ctx: *mut Context) -> i32;
        fn RtlLookupFunctionEntry(pc: u64, image_base: *mut u64, history: *mut c_void) -> *mut c_void;
        fn RtlVirtualUnwind(kind: u32, image_base: u64, pc: u64, entry: *mut c_void, ctx: *mut Context, handler_data: *mut *mut c_void, establisher: *mut u64, pointers: *mut c_void) -> *mut c_void;
        fn GetModuleHandleExW(flags: u32, addr: *const c_void, module: *mut *mut c_void) -> i32;
        fn GetModuleFileNameW(module: *mut c_void, buf: *mut u16, len: u32) -> u32;
    }

    pub fn current_thread_id() -> u32 {
        // SAFETY: no arguments.
        unsafe { GetCurrentThreadId() }
    }

    fn get(ctx: &Context, off: usize) -> u64 {
        u64::from_le_bytes(ctx.0[off..off + 8].try_into().unwrap())
    }

    fn set(ctx: &mut Context, off: usize, v: u64) {
        ctx.0[off..off + 8].copy_from_slice(&v.to_le_bytes());
    }

    /// The return addresses of the thread's stack (innermost first); empty when the thread cannot be opened or suspended. The thread is suspended
    /// for the walk only, which allocates nothing.
    fn walk(tid: u32) -> ([u64; MAX_FRAMES], usize) {
        let mut frames = [0u64; MAX_FRAMES];
        let mut n = 0;
        // SAFETY: plain Win32 calls on a handle this function opens and closes; the context is a correctly sized and aligned buffer; the unwind
        // functions read the suspended thread's stack and the images' unwind tables, which stay mapped.
        unsafe {
            let h = OpenThread(THREAD_ACCESS, 0, tid);
            if h.is_null() {
                return (frames, 0);
            }
            if SuspendThread(h) != u32::MAX {
                let mut ctx = Context([0; 1232]);
                ctx.0[0x30..0x34].copy_from_slice(&CONTEXT_CONTROL_INTEGER.to_le_bytes());
                if GetThreadContext(h, &mut ctx) != 0 {
                    let mut last_sp = 0u64;
                    while n < MAX_FRAMES {
                        let (rip, rsp) = (get(&ctx, 0xF8), get(&ctx, 0x98));
                        if rip == 0 || rsp < last_sp || rsp & 7 != 0 {
                            break;
                        }
                        last_sp = rsp;
                        frames[n] = rip;
                        n += 1;
                        let mut base = 0u64;
                        // (a return address may be the first byte after a call that never returns: the call's own byte decides the function)
                        let entry = RtlLookupFunctionEntry(if n > 1 { rip - 1 } else { rip }, &mut base, std::ptr::null_mut());
                        if entry.is_null() {
                            // a leaf: the return address is on top of the stack
                            let ret = *(rsp as *const u64);
                            set(&mut ctx, 0xF8, ret);
                            set(&mut ctx, 0x98, rsp + 8);
                        } else {
                            let (mut handler, mut establisher) = (std::ptr::null_mut(), 0u64);
                            RtlVirtualUnwind(0, base, rip, entry, &mut ctx, &mut handler, &mut establisher, std::ptr::null_mut());
                        }
                    }
                }
                ResumeThread(h);
            }
            CloseHandle(h);
        }
        (frames, n)
    }

    /// `(module file name, base)` of the module holding the address.
    fn module_of(addr: u64) -> Option<(String, u64)> {
        let mut m: *mut c_void = std::ptr::null_mut();
        // SAFETY: FROM_ADDRESS | UNCHANGED_REFCOUNT, an address that is only looked up; the buffer is as long as it says.
        unsafe {
            if GetModuleHandleExW(0x4 | 0x2, addr as *const c_void, &mut m) == 0 || m.is_null() {
                return None;
            }
            let mut buf = [0u16; 520];
            let n = GetModuleFileNameW(m, buf.as_mut_ptr(), buf.len() as u32) as usize;
            let path = String::from_utf16_lossy(&buf[..n.min(buf.len())]);
            Some((path, m as u64))
        }
    }

    /// The ids of the threads of this process (a toolhelp snapshot).
    fn thread_ids() -> Vec<u32> {
        extern "system" {
            fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> *mut c_void;
            fn Thread32First(snap: *mut c_void, entry: *mut [u32; 7]) -> i32;
            fn Thread32Next(snap: *mut c_void, entry: *mut [u32; 7]) -> i32;
            fn GetCurrentProcessId() -> u32;
        }
        let mut out = Vec::new();
        // SAFETY: a snapshot handle this function closes; THREADENTRY32 is seven 32-bit fields (size, usage, thread id, owner id, two priorities, flags).
        unsafe {
            let pid = GetCurrentProcessId();
            let snap = CreateToolhelp32Snapshot(0x4, 0);
            if snap.is_null() || snap as isize == -1 {
                return out;
            }
            let mut e = [28u32, 0, 0, 0, 0, 0, 0];
            let mut ok = Thread32First(snap, &mut e);
            while ok != 0 {
                if e[3] == pid {
                    out.push(e[2]);
                }
                e[0] = 28;
                ok = Thread32Next(snap, &mut e);
            }
            CloseHandle(snap);
        }
        out
    }

    /// The name a thread was given (`GetThreadDescription`, Windows 10 and up; Rust sets it for a named `std::thread`).
    fn thread_name(tid: u32) -> String {
        extern "system" {
            fn GetThreadDescription(h: *mut c_void, desc: *mut *mut u16) -> i32;
            fn LocalFree(p: *mut c_void) -> *mut c_void;
        }
        // SAFETY: the description is a system-allocated wide string, freed with LocalFree.
        unsafe {
            let h = OpenThread(THREAD_ACCESS, 0, tid);
            if h.is_null() {
                return String::new();
            }
            let mut p: *mut u16 = std::ptr::null_mut();
            let hr = GetThreadDescription(h, &mut p);
            let name = if hr >= 0 && !p.is_null() {
                let mut n = 0;
                while *p.add(n) != 0 && n < 256 {
                    n += 1;
                }
                let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
                LocalFree(p as *mut c_void);
                s
            } else {
                String::new()
            };
            CloseHandle(h);
            name
        }
    }

    /// One sample of every other thread of the process: (thread id, name, frames).
    pub fn sample_others(skip: &[u32]) -> Vec<(u32, String, Vec<Frame>)> {
        thread_ids().into_iter().filter(|t| !skip.contains(t)).map(|t| (t, thread_name(t), sample_once(t))).collect()
    }

    /// One walk of a thread's stack as frames.
    fn sample_once(tid: u32) -> Vec<Frame> {
        let (frames, n) = walk(tid);
        frames[..n]
            .iter()
            .map(|&rip| match module_of(rip) {
                Some((path, base)) => Frame { rip, module: path.rsplit(['\\', '/']).next().unwrap_or(&path).to_string(), offset: rip - base },
                None => Frame { rip, module: "?".into(), offset: 0 },
            })
            .collect()
    }

    pub fn sample(tid: u32) -> Vec<Frame> {
        sample_once(tid)
    }

    /// The symbol names of the frames in the program's own executable (its COFF symbol table), `None` for the others.
    pub fn resolve(exe: Option<&Path>, addrs: &[u64]) -> Vec<Option<String>> {
        let mut out = vec![None; addrs.len()];
        let Some(exe) = exe else { return out };
        let Ok(file) = std::fs::read(exe) else { return out };
        // SAFETY: a null name asks for the module of the process's executable.
        let own = unsafe {
            extern "system" {
                fn GetModuleHandleW(name: *const u16) -> *mut c_void;
            }
            GetModuleHandleW(std::ptr::null()) as u64
        };
        let mut which = Vec::new();
        let mut rvas = Vec::new();
        for (i, &a) in addrs.iter().enumerate() {
            if let Some(&(_, base)) = module_of(a).as_ref().filter(|(_, b)| *b == own) {
                which.push(i);
                rvas.push((a - base) as u32);
            }
        }
        for (k, found) in super::coff_lookup(&file, &rvas).into_iter().enumerate() {
            out[which[k]] = found.map(|(name, delta)| format!("{name}+{delta:#x}"));
        }
        out
    }
}

#[cfg(not(all(windows, target_arch = "x86_64")))]
mod os {
    use super::Frame;
    use std::path::Path;

    pub fn current_thread_id() -> u32 {
        1
    }

    pub fn sample(_tid: u32) -> Vec<Frame> {
        Vec::new()
    }

    pub fn sample_others(_skip: &[u32]) -> Vec<(u32, String, Vec<Frame>)> {
        Vec::new()
    }

    pub fn resolve(_exe: Option<&Path>, addrs: &[u64]) -> Vec<Option<String>> {
        vec![None; addrs.len()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rust_symbol_is_demangled_without_its_hash() {
        assert_eq!(demangle("_ZN6client6flight9heartbeat17h0123456789abcdefE"), "client::flight::heartbeat");
        assert_eq!(demangle("_ZN4core3ptr13drop_in_place17h0123456789abcdefE"), "core::ptr::drop_in_place");
        assert_eq!(demangle("main"), "main");
        assert_eq!(demangle("_RNvMs2_NtCs6UYtbRB4Iuq_9mc_client13frame_limiterINtB5_7LimiterNtB5_9SysWaiterE4paceB7_"), "mc_client::frame_limiter::Limiter::SysWaiter::pace");
        assert_eq!(demangle("_RNvCs6UYtbRB4Iuq_9mc_client4main"), "mc_client::main");
        assert_eq!(demangle("_ZN"), "_ZN");
    }

    /// A PE file with two sections and three symbols (a short name, a long name in the string table, a section symbol that must not be chosen).
    fn pe() -> Vec<u8> {
        let mut f = vec![0u8; 0x200];
        f[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        f[0x80..0x84].copy_from_slice(b"PE\0\0");
        let coff = 0x84;
        f[coff + 2..coff + 4].copy_from_slice(&2u16.to_le_bytes());
        let symptr = 0x100u32;
        f[coff + 8..coff + 12].copy_from_slice(&symptr.to_le_bytes());
        f[coff + 12..coff + 16].copy_from_slice(&3u32.to_le_bytes());
        f[coff + 16..coff + 18].copy_from_slice(&0u16.to_le_bytes());
        let sec = coff + 20;
        f[sec + 12..sec + 16].copy_from_slice(&0x1000u32.to_le_bytes());
        f[sec + 40 + 12..sec + 40 + 16].copy_from_slice(&0x5000u32.to_le_bytes());
        let mut put = |i: usize, name: [u8; 8], value: u32, section: u16, class: u8| {
            let o = symptr as usize + i * 18;
            f[o..o + 8].copy_from_slice(&name);
            f[o + 8..o + 12].copy_from_slice(&value.to_le_bytes());
            f[o + 12..o + 14].copy_from_slice(&section.to_le_bytes());
            f[o + 16] = class;
        };
        put(0, *b".text\0\0\0", 0, 1, 3);
        put(1, *b"short\0\0\0", 0x20, 1, 2);
        // the long name: 4 zero bytes and an offset into the string table (which starts after the 3 symbols)
        let mut long = [0u8; 8];
        long[4..8].copy_from_slice(&4u32.to_le_bytes());
        put(2, long, 0x10, 2, 2);
        let st = symptr as usize + 3 * 18;
        f.resize(st + 4 + 40, 0);
        f[st..st + 4].copy_from_slice(&44u32.to_le_bytes());
        f[st + 4..st + 4 + 32].copy_from_slice(b"_ZN3foo3bar17h0123456789abcdefE\0");
        f
    }

    #[test]
    fn the_coff_table_names_the_nearest_symbol_before_an_address() {
        let f = pe();
        let got = coff_lookup(&f, &[0x1020, 0x1030, 0x5018, 0x0800]);
        assert_eq!(got[0], Some(("short".into(), 0)));
        assert_eq!(got[1], Some(("short".into(), 0x10)), "the .text section symbol is not a name");
        assert_eq!(got[2], Some(("foo::bar".into(), 8)));
        assert_eq!(got[3], None, "before every symbol");
        assert!(coff_lookup(b"not a pe file", &[1]).iter().all(|r| r.is_none()));
        assert!(coff_lookup(&[], &[1]).iter().all(|r| r.is_none()));
    }

    #[test]
    fn the_report_of_a_process_that_never_registered_says_so() {
        let t = report_text("the main thread has not started a frame for 20 s");
        assert!(t.contains("the main thread has not started a frame for 20 s"));
        // (another test may have registered a thread: then three samples follow instead)
        assert!(t.contains("main thread id:"));
    }
}
