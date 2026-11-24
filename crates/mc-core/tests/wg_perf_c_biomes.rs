//! WG-PERF-C #10: the biome layer stack of the presets with regions / Size rules, timed (ms and user-space instructions per 16 x 16 area, medians of rounds) with a
//! hash of every id: the hash must be the same before and after a change of the layers, the time is the number. Only the stable public API is used, so the file
//! also runs on the commit before the change (copy it there untracked).
//!
//!   python -I tools/scripts/remote.py test --vm ovh --no-goldens --summary -- --profile release -p mc-core -k wg_perf_c_biomes --env WG_PERF_C_BENCH=1

use mc_core::overworld::OverworldGenerator;
use std::sync::Arc;
use std::time::Instant;

#[cfg(target_os = "linux")]
fn instructions() -> Option<u64> {
    use std::cell::Cell;
    thread_local! { static FD: Cell<Option<i32>> = const { Cell::new(None) }; static TRIED: Cell<bool> = const { Cell::new(false) }; }
    extern "C" {
        fn syscall(num: i64, ...) -> i64;
        fn read(fd: i32, buf: *mut std::ffi::c_void, n: usize) -> isize;
    }
    if FD.with(|f| f.get()).is_none() && !TRIED.with(|t| t.replace(true)) {
        let mut attr = [0u64; 14];
        attr[0] = 112u64 << 32;
        attr[1] = 1;
        attr[5] = (1 << 5) | (1 << 6);
        let fd = unsafe { syscall(298, attr.as_ptr(), 0i32, -1i32, -1i32, 8u64) } as i32;
        if fd >= 0 {
            FD.with(|f| f.set(Some(fd)));
        }
    }
    let fd = FD.with(|f| f.get())?;
    let mut v = 0u64;
    (unsafe { read(fd, (&mut v as *mut u64).cast(), 8) } == 8).then_some(v)
}
#[cfg(not(target_os = "linux"))]
fn instructions() -> Option<u64> {
    None
}

#[test]
fn wg_perf_c_biomes_bench_on_request() {
    if std::env::var_os("WG_PERF_C_BENCH").is_none() {
        return;
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| {
            let rounds: usize = std::env::var("WG_PERF_C_ROUNDS").ok().and_then(|s| s.parse().ok()).unwrap_or(7);
            let (mut tot_ms, mut tot_ins) = (0.0, 0.0);
            let mut all = 0xcbf2_9ce4_8422_2325u64;
            for id in mc_worldgen_config::preset_ids() {
                let cfg = mc_worldgen_config::preset(id).unwrap();
                if cfg.gen.layers.regions.is_empty() || cfg.gen.beta.is_some() {
                    continue;
                }
                let mut g = OverworldGenerator::with_config(4242, Arc::new(cfg.gen.clone()));
                let (mut ms, mut ins) = (Vec::new(), Vec::new());
                let mut hash = 0xcbf2_9ce4_8422_2325u64;
                for round in 0..rounds + 1 {
                    let (i0, t0) = (instructions(), Instant::now());
                    let mut h = 0xcbf2_9ce4_8422_2325u64;
                    for k in 0..300i32 {
                        // (areas spread over a few thousand blocks, the same in every round: the region placements and layer caches are warm after round 0)
                        let (x, z) = ((k * 613) % 6000 - 3000, (k * 389) % 6000 - 3000);
                        for b in g.biome_source.get_biomes(x, z, 16, 16) {
                            h = (h ^ b as u64).wrapping_mul(0x100_0000_01b3);
                        }
                    }
                    let d = t0.elapsed().as_secs_f64() * 1000.0;
                    let di = match (i0, instructions()) {
                        (Some(a), Some(b)) => (b - a) as f64 / 1e6,
                        _ => 0.0,
                    };
                    hash = h;
                    if round > 0 {
                        ms.push(d);
                        ins.push(di);
                    }
                }
                ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
                ins.sort_by(|a, b| a.partial_cmp(b).unwrap());
                println!("PERFC10 {id} median {:.2} ms {:.1} Minstr hash {hash:016x}", ms[ms.len() / 2], ins[ins.len() / 2]);
                tot_ms += ms[ms.len() / 2];
                tot_ins += ins[ins.len() / 2];
                all = (all ^ hash).wrapping_mul(0x100_0000_01b3);
            }
            println!("PERFC10 TOTAL {tot_ms:.1} ms {tot_ins:.1} Minstr hash {all:016x}");
        })
        .unwrap()
        .join()
        .unwrap();
}
