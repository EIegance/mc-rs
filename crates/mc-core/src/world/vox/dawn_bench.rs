//! A3-3 bench (runs only with the env `DAWN_BENCH=1`, and then ends by panicking with its result line, which is what `remote.py test --summary` prints;
//! `remote.py test --summary -- --profile release -p mc-core -k dawn_bench --env DAWN_BENCH=1`): villages of huts around a bell, the world ticked from the
//! night over the dawn of day 1 and the morning after. Prints the tick thread's user-space instructions (Linux, `perf_event_open`; needs
//! `kernel.perf_event_paranoid <= 2`, the bench tries `sudo -n sysctl` once) and the wall time per tick: steady (night, day) and the dawn window.

use super::*;
use crate::chunk::{Chunk, Section};
use crate::vox_ext::{VoxVillage, VoxWorld};

#[cfg(target_os = "linux")]
pub(in crate::world::vox) mod hw {
    use std::cell::Cell;
    extern "C" {
        fn syscall(num: i64, ...) -> i64;
    }
    thread_local!(static FD: Cell<Option<i32>> = const { Cell::new(None) });
    thread_local!(static TRIED: Cell<u8> = const { Cell::new(0) });

    fn open() -> i32 {
        let mut attr = [0u64; 14];
        attr[0] = 112u64 << 32; // type 0 = HARDWARE, size 112
        attr[1] = if std::env::var_os("TOWN_CYCLES").is_some() { 0 } else { 1 }; // 1 = INSTRUCTIONS, 0 = CPU_CYCLES (TOWN_CYCLES set)
        attr[5] = (1 << 5) | (1 << 6); // exclude_kernel, exclude_hv
        unsafe { syscall(298, attr.as_ptr(), 0i32, -1i32, -1i32, 8u64) as i32 }
    }

    #[repr(C)]
    struct Ts {
        s: i64,
        ns: i64,
    }
    extern "C" {
        fn clock_gettime(id: i32, ts: *mut Ts) -> i32;
    }

    /// The CPU time of this thread (CLOCK_THREAD_CPUTIME_ID): unlike the wall time it does not grow when the VM's cores are busy with other jobs.
    pub fn thread_cpu_ns() -> u128 {
        let mut t = Ts { s: 0, ns: 0 };
        unsafe { clock_gettime(3, &mut t) };
        t.s as u128 * 1_000_000_000 + t.ns as u128
    }

    pub fn instructions() -> Option<u64> {
        if FD.with(|f| f.get()).is_none() && TRIED.with(|t| t.get()) < 2 {
            if TRIED.with(|t| t.replace(t.get() + 1)) == 1 {
                let _ = std::process::Command::new("sudo").args(["-n", "sysctl", "-w", "kernel.perf_event_paranoid=1"]).output();
            }
            let fd = open();
            if fd >= 0 {
                FD.with(|f| f.set(Some(fd)));
            }
        }
        let fd = FD.with(|f| f.get())?;
        // (a perf event fd reads as one u64; the File must not close it)
        use std::io::Read;
        use std::os::fd::FromRawFd;
        let mut f = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(fd) });
        let mut buf = [0u8; 8];
        f.read_exact(&mut buf).ok().map(|()| u64::from_le_bytes(buf))
    }
}

#[cfg(not(target_os = "linux"))]
pub(in crate::world::vox) mod hw {
    pub fn instructions() -> Option<u64> {
        None
    }

    pub fn thread_cpu_ns() -> u128 {
        0
    }
}

pub(super) fn put(w: &mut World, x: i32, y: i32, z: i32, id: i32, meta: i32) {
    let c = w.chunks.get_mut(&(x >> 4, z >> 4)).expect("chunk");
    let s = c.sections[(y >> 4) as usize].get_or_insert_with(|| Box::new(Section::new((y >> 4) << 4, true)));
    s.set_block(x & 15, y & 15, z & 15, id);
    if meta != 0 {
        s.set_metadata(x & 15, y & 15, z & 15, meta);
    }
}

/// `n` villages in a row, 80 blocks apart, `per` villagers each: a hut with a door, a bed and a villager (every second one a mason at its stonecutter)
/// per villager, around a bell.
fn build(n: i32, per: i32) -> World {
    build_with(n, per, 6, 28, false)
}

/// `build` with `cols` huts per row (a free row across the plaza after four rows), the villages' radius and, with `bell`, the village heart block at each
/// village centre (the alarm look needs one; the dawn bench has none: its walk roots at the village centre).
pub(super) fn build_with(n: i32, per: i32, cols: i32, radius: i32, bell: bool) -> World {
    let mut w = World::new(true);
    let (hx, rows) = ((5 * cols + 10).max(40), (per + cols - 1) / cols + 1);
    let hz = (26 + 6 * rows + 10).max(40);
    let half = (n * 40 + hx + 30) / 16;
    for cx in -half..=half {
        for cz in -(hz / 16 + 2)..=(hz / 16 + 2) {
            w.insert_chunk(Chunk::empty(cx, cz));
        }
    }
    w.difficulty = 2;
    w.vox = Some(Box::new(VoxWorld::new(std::sync::Arc::new(VoxConfig::default()))));
    let mut id = 0;
    for k in 0..n {
        let (x0, z0) = ((k - (n - 1) / 2) * 80 - if n % 2 == 0 { 40 } else { 0 }, 0);
        for x in x0 - hx..x0 + hx {
            for z in z0 - hz..z0 + hz {
                put(&mut w, x, 60, z, 1, 0);
            }
        }
        if bell {
            put(&mut w, x0, 61, z0, i32::from(mc_backports::ids::BELL), 0);
        }
        let v = w.villages.new_village();
        w.villages.arena[v].center = (x0, 61, z0);
        w.villages.arena[v].radius = radius;
        w.villages.list.push(v);
        w.vox.as_mut().expect("VOX").villages.push(VoxVillage { id: k + 1, happiness: 50, last_day: -1, last_cycle: -1, center: (x0, 61, z0), radius, ..Default::default() });
        for i in 0..per {
            // (a free row across the plaza)
            let row = i / cols + i32::from(i / cols >= 4);
            let (ox, oz) = (x0 - 5 * cols + 10 * (i % cols), z0 - 26 + 6 * row);
            for x in -1..=4 {
                for z in -1..=3 {
                    for y in 61..=64 {
                        if y == 64 || x == -1 || x == 4 || z == -1 || z == 3 {
                            put(&mut w, ox + x, y, oz + z, 5, 0);
                        }
                    }
                }
            }
            put(&mut w, ox - 1, 61, oz + 1, 64, 0);
            put(&mut w, ox - 1, 62, oz + 1, 64, 8);
            put(&mut w, ox + 1, 61, oz + 1, 26, 8);
            // (A5-1: `TOWN_GUARDS=1` makes every fourth villager a guard with a post block, the duty system's cost in the bench)
            let guard = std::env::var_os("TOWN_GUARDS").is_some() && i % 4 == 1;
            let mason = i % 2 == 0 && !guard;
            if mason {
                put(&mut w, ox + 3, 61, oz + 2, 200, 0);
            }
            let mut m = w.new_villager(0, f64::from(ox) + 2.5, 61.0, f64::from(oz) + 1.5);
            World::set_position_and_angles(&mut m.base, &mut m.living, f64::from(ox) + 2.5, 61.0, f64::from(oz) + 1.5, 0.0, 0.0);
            let mut vv = VoxVillager::fresh(-1);
            if mason {
                vv.prof = Prof::Mason;
                vv.job = Some([ox + 3, 61, oz + 2]);
                vv.locked = true;
            }
            if guard {
                put(&mut w, ox + 3, 61, oz + 2, mc_backports::ids::GUARD_POST.into(), 0);
                vv.prof = Prof::Guard;
                vv.job = Some([ox + 3, 61, oz + 2]);
                vv.locked = true;
                vv.guard = Some(crate::world::vox::guards::new_guard(&VoxConfig::default(), 0));
            }
            m.vil.vox = Some(crate::world::vox::share(vv));
            w.add_entity_id(Entity::PathMob(Box::new(m))).expect("the chunk is loaded");
            id += 1;
        }
    }
    assert_eq!(id, n * per);
    w
}

fn bench(n: i32, per: i32) {
    if std::env::var_os("DAWN_BENCH").is_none() {
        return;
    }
    let mut w = build(n, per);
    // (the entity tick idles after 1200 ticks without a player position)
    w.players.push((0.0, 61.0, 0.0));
    let t0 = 22000i64;
    let mut rows: Vec<(i64, u64, u128)> = Vec::new();
    for t in t0..27600 {
        w.time = t;
        w.day_time = t;
        let i0 = hw::instructions();
        let c0 = std::time::Instant::now();
        w.vox_tick();
        w.tick_entities();
        let ns = c0.elapsed().as_nanos();
        let ins = match (i0, hw::instructions()) {
            (Some(a), Some(b)) => b - a,
            _ => 0,
        };
        rows.push((t, ins, ns));
    }
    let tod = |t: i64| t % 24000;
    let mean = |f: &dyn Fn(&(i64, u64, u128)) -> bool, g: &dyn Fn(&(i64, u64, u128)) -> f64| {
        let v: Vec<f64> = rows.iter().filter(|r| f(r)).map(g).collect();
        v.iter().sum::<f64>() / v.len().max(1) as f64
    };
    let night = |r: &(i64, u64, u128)| r.0 >= 22200 && r.0 < 23900;
    let dawn = |r: &(i64, u64, u128)| r.0 >= 24000 && tod(r.0) < 3000;
    let day = |r: &(i64, u64, u128)| r.0 >= 27200 && r.0 < 27600;
    let peak = rows.iter().filter(|r| dawn(r)).max_by_key(|r| (r.1, r.2)).copied().unwrap_or((0, 0, 0));
    let peak_ns = rows.iter().filter(|r| dawn(r)).map(|r| r.2).max().unwrap_or(0);
    let dawn_total: u64 = rows.iter().filter(|r| dawn(r)).map(|r| r.1).sum();
    let evaluated = w.entity_map.values().filter(|e| matches!(e, Entity::PathMob(m) if m.vil.vox.as_ref().is_some_and(|v| v.eval_day == 1))).count();
    let line = format!(
        "BENCH villages={n} villagers={} evaluated={evaluated}: night mean {:.0} instr {:.0} us | day mean {:.0} instr {:.0} us | dawn window total {} instr, mean {:.0} instr, peak {} instr at tod {} | max tick wall {:.3} ms",
        n * per,
        mean(&night, &|r| r.1 as f64),
        mean(&night, &|r| r.2 as f64 / 1000.0),
        mean(&day, &|r| r.1 as f64),
        mean(&day, &|r| r.2 as f64 / 1000.0),
        dawn_total,
        mean(&dawn, &|r| r.1 as f64),
        peak.1,
        tod(peak.0),
        peak_ns as f64 / 1e6,
    );
    // the five dearest ticks of the window (tod: instructions, ms), and the dearest from tod 40 on (where the dawn evaluations start)
    let mut top: Vec<&(i64, u64, u128)> = rows.iter().filter(|r| dawn(r)).collect();
    top.sort_by_key(|r| std::cmp::Reverse(r.1));
    let top5: Vec<String> = top.iter().take(5).map(|r| format!("{}:{}:{:.2}ms", tod(r.0), r.1, r.2 as f64 / 1e6)).collect();
    let evals = rows.iter().filter(|r| dawn(r) && tod(r.0) >= 40);
    let (peak_i, peak_t) = evals.fold((0u64, 0u128), |(a, b), r| (a.max(r.1), b.max(r.2)));
    let line = format!("{line}
  top5 {} | from tod 40: peak {peak_i} instr, {:.3} ms", top5.join(" "), peak_t as f64 / 1e6);
    panic!("{line}");
}

#[test]
fn dawn_bench_3_villages_of_30() {
    bench(3, 30);
}

#[test]
fn dawn_bench_200_villagers() {
    bench(4, 50);
}
