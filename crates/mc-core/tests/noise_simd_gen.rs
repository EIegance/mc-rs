//! The SIMD noise through the whole terrain generator: chunks generated with the scalar noise and with the best SIMD
//! implementation are byte-identical (blocks, biomes), and, on request (`NOISE_BENCH` set), the generation time and the
//! thread's user-space instructions of both:
//!
//!   python -I tools/scripts/remote.py test --vm oracle -- --profile release -p mc-core -k noise_simd_gen --env NOISE_BENCH=1
//!
//! One test function: it switches the process-wide noise mode.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::noise::{detect_best, set_simd_mode, NoiseSimd};
use mc_core::overworld::OverworldGenerator;

#[cfg(target_os = "linux")]
mod hw {
    use std::cell::Cell;
    thread_local! { static FD: Cell<Option<i32>> = const { Cell::new(None) }; static TRIED: Cell<bool> = const { Cell::new(false) }; }
    extern "C" {
        fn syscall(num: i64, ...) -> i64;
    }
    /// User-space instructions so far on the calling thread (`perf_event_open`); `None` without a PMU.
    pub fn instructions() -> Option<u64> {
        if FD.with(|f| f.get()).is_none() && !TRIED.with(|t| t.replace(true)) {
            let mut attr = [0u64; 14];
            attr[0] = 112u64 << 32; // HARDWARE, size 112
            attr[1] = 1; // INSTRUCTIONS
            attr[5] = (1 << 5) | (1 << 6); // exclude_kernel, exclude_hv
            let fd = unsafe { syscall(298, attr.as_ptr(), 0i32, -1i32, -1i32, 8u64) } as i32;
            if fd >= 0 {
                FD.with(|f| f.set(Some(fd)));
            }
        }
        let fd = FD.with(|f| f.get())?;
        use std::io::Read;
        use std::os::fd::FromRawFd;
        let mut f = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(fd) });
        let mut buf = [0u8; 8];
        f.read_exact(&mut buf).ok().map(|()| u64::from_le_bytes(buf))
    }
}

#[cfg(not(target_os = "linux"))]
mod hw {
    pub fn instructions() -> Option<u64> {
        None
    }
}

/// FNV-1a over the blocks and biomes of the `n` x `n` chunks around the origin; (hash, instructions, ms).
fn gen_area(seed: i64, n: i32) -> (u64, Option<u64>, f64) {
    let mut g = OverworldGenerator::new(seed, WorldGeneratorType::Default);
    let i0 = hw::instructions();
    let t = std::time::Instant::now();
    let mut chunks = Vec::new();
    for cx in -n / 2..n - n / 2 {
        for cz in -n / 2..n - n / 2 {
            chunks.push(g.generate(cx, cz));
        }
    }
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    let ins = match (i0, hw::instructions()) {
        (Some(a), Some(b)) => Some(b - a),
        _ => None,
    };
    let mut h = 0xcbf29ce484222325u64;
    for c in &chunks {
        for &b in c.blocks.iter().chain(c.biomes.iter()) {
            h = (h ^ b as u64).wrapping_mul(0x100000001b3);
        }
    }
    (h, ins, ms)
}

#[test]
fn simd_noise_generates_identical_chunks() {
    let best = detect_best();
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            for seed in [12345i64, -987654321, 1] {
                set_simd_mode(NoiseSimd::Scalar);
                let (want, ..) = gen_area(seed, 6);
                set_simd_mode(best);
                let (got, ..) = gen_area(seed, 6);
                assert_eq!(want, got, "seed {seed}: chunks differ between the scalar noise and {best:?}");
            }
            if std::env::var_os("NOISE_BENCH").is_none() {
                return;
            }
            let n = 16;
            for seed in [12345i64, 42] {
                let mut line = format!("seed {seed} ({n}x{n} chunks):");
                for round in 0..3 {
                    let mut per_mode = Vec::new();
                    for mode in [NoiseSimd::Scalar, best] {
                        set_simd_mode(mode);
                        let (h, ins, ms) = gen_area(seed, n);
                        per_mode.push((mode, h, ins, ms));
                    }
                    assert_eq!(per_mode[0].1, per_mode[1].1);
                    for (mode, _, ins, ms) in per_mode {
                        line += &format!(" | r{round} {mode:?} {ms:.0} ms {} Minsn", ins.map_or("n/a".into(), |i| (i / 1_000_000).to_string()));
                    }
                }
                println!("{line}");
            }
        })
        .unwrap()
        .join()
        .unwrap();
}
