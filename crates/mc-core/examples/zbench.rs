#![cfg_attr(not(windows), allow(dead_code, unused_imports))]
//! zbench DIR [ROUNDS]: the region writes' zlib (level 6) over every chunk of the region files in DIR, timed in thread
//! CPU, and a hash of all output bytes (two builds must print the same hash). A scratch tool for PERF.md 10.5.
use std::io::Read;

fn cpu() -> f64 {
    #[cfg_attr(windows, link(name = "kernel32"))]
    extern "system" {
        fn GetCurrentThread() -> *mut std::ffi::c_void;
        fn GetThreadTimes(h: *mut std::ffi::c_void, c: *mut u64, e: *mut u64, k: *mut u64, u: *mut u64) -> i32;
    }
    let (mut c, mut e, mut k, mut u) = (0, 0, 0, 0);
    unsafe { GetThreadTimes(GetCurrentThread(), &mut c, &mut e, &mut k, &mut u) };
    (k + u) as f64 / 1e7
}

#[cfg(not(windows))]
fn main() {
    eprintln!("zbench measures thread CPU time with Win32: Windows only");
}

#[cfg(windows)]
fn main() {
    let dir = std::env::args().nth(1).expect("DIR");
    let rounds: usize = std::env::args().nth(2).map_or(5, |s| s.parse().unwrap());
    let mut chunks: Vec<Vec<u8>> = Vec::new();
    for f in std::fs::read_dir(&dir).unwrap() {
        let data = std::fs::read(f.unwrap().path()).unwrap();
        for i in 0..1024 {
            let off = u32::from_be_bytes(data[i * 4..i * 4 + 4].try_into().unwrap());
            if off == 0 {
                continue;
            }
            let base = (off >> 8) as usize * 4096;
            let len = u32::from_be_bytes(data[base..base + 4].try_into().unwrap()) as usize;
            let mut out = Vec::new();
            flate2::read::ZlibDecoder::new(&data[base + 5..base + 4 + len]).read_to_end(&mut out).unwrap();
            chunks.push(out);
        }
    }
    let total: usize = chunks.iter().map(|c| c.len()).sum();
    let mut times = Vec::new();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for r in 0..rounds {
        let t = cpu();
        for c in &chunks {
            let z = mc_core::compression::zlib_compress(c);
            if r == 0 {
                for b in z {
                    h = (h ^ b as u64).wrapping_mul(0x100_0000_01b3);
                }
            }
        }
        times.push(cpu() - t);
    }
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!("{} chunks, {:.1} MB in; cpu per round min {:.3} median {:.3} s; output hash {h:016x}", chunks.len(), total as f64 / 1e6, times[0], times[times.len() / 2]);
}
