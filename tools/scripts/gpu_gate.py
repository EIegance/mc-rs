"""The GPU gate rig (GP-0, docs/extensions/perf/GPU-PLAN.md): GPU milliseconds per pass at fixed cameras on the bench world, A/B interleaved.

    python -I tools/scripts/gpu_gate.py run --run off@EXE@lod=on --run ring8@EXE@lod=on,lod_ring=on,lod_ring_chunks=8 [--views 16,24,32]
                                            [--size 1920x1080] [--proxy 4k] [--rounds 2] [--warm 900] [--spin 400]
    python -I tools/scripts/gpu_gate.py lock-help          what to run (as administrator) to lock the RTX's clocks for a proxy run

Each `--run LABEL@EXE@KEY=VAL,KEY=VAL` (`@`: a Windows path has colons) is one side: the client at EXE with those `rust-graphics.txt` keys. The sides run interleaved (round, view, side), so
both meet the same machine load. A run copies the bench world once per view (the LOD cache is kept between runs of a view: the first run of a cold cache
fills it during `--warm`), stands the camera at the spawn for `--warm` ticks while the world and the cache fill, then looks all the way round for `--spin`
ticks (`bench.rs`; the pitch swings): the frames of the spin are the measured window. The game runs with `MC_FRAME_LOG` and `MC_GPU_TIMER=1`; the frame log has
`#gpu_us` (the whole frame's GPU time) and, from GP-0, `#gp_terrain`, `#gp_lod`, `#gp_water`, `#gp_ent`, `#gp_part` (the GPU time of each pass; a pair of
timestamps round the pass, no extra flush). The rest (sky, clouds, GUI, post, present) is `gpu` minus them. The passes are read back eight frames late: the
medians over the window compare, single frames do not.

The device is the one `MC_VK_DEVICE` names (an iGPU when the PC has one; the RTX 4060 Ti is all this PC has). **The proxy** for a weak iGPU (user 2026-11-06, D1: no
iGPU machine; clocks are not locked unless the user does it): `--proxy 4k` runs at 3840x2160, four times the pixels of 1080p, which makes the RTX GPU-bound
in the pixel work the way an iGPU is at 1080p (the terrain's vertex work does not grow with it). Say which proxy a number comes from: the output header and the
JSON name it (`proxy`, the size, the GPU clocks `nvidia-smi` reports, the other clients and the CPU load seen). Results: `<MC_SEAM_DIR>/results/gate-<time>.json`.
"""
import argparse
import json
import os
import shutil
import statistics
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
WORK = Path(os.environ.get("MC_SEAM_DIR", "U:/mcwt/agent-a75ff05a546223829-bench"))
os.environ.setdefault("MC_CI_DIR", str(WORK))
import chunk_insert_bench as cb  # noqa: E402
import perf_bench as pb  # noqa: E402
import setup_reference as s  # noqa: E402

PASSES = ["#gp_terrain", "#gp_lod", "#gp_water", "#gp_ent", "#gp_part"]
# CLIENT-PERF-6: the frame thread's and the render thread's CPU (ms) and the spans of the world stage the work moves (medians; the frame log's span columns are ms)
CPU_SPANS = ["cull", "t_vis", "t_render", "t_sink", "t_wsort"]
SETTLE = 40

LOCK_HELP = """Locking the RTX's clocks (needs an administrator shell; this script never does it):
    nvidia-smi --query-supported-clocks=gr --format=csv        the clocks the card accepts
    nvidia-smi --lock-gpu-clocks=1000,1000                     e.g. 1000 MHz (about 1/3 of the boost clock); also: --lock-memory-clocks=5001,5001
    ... run the gate ...
    nvidia-smi --reset-gpu-clocks ; nvidia-smi --reset-memory-clocks
Pass --proxy locked (and say the numbers) when you ran it that way. The proxy reproduces "GPU-bound", not an iGPU's shared memory bandwidth."""


def query_gpu():
    try:
        out = subprocess.run(["nvidia-smi", "--query-gpu=name,clocks.gr,clocks.max.gr,clocks.mem", "--format=csv,noheader"], capture_output=True, text=True, timeout=20).stdout.strip()
    except Exception as e:  # noqa: BLE001
        out = f"(nvidia-smi: {e})"
    return out


def cpu_load():
    try:
        out = subprocess.run(["wmic", "cpu", "get", "loadpercentage"], capture_output=True, text=True, timeout=20).stdout.split()
        return int(out[-1])
    except Exception:  # noqa: BLE001
        return -1


def parse_run(text):
    parts = text.split("@", 2)
    label, exe = parts[0], parts[1]
    keys = dict(kv.split("=", 1) for kv in (parts[2].split(",") if len(parts) > 2 and parts[2] else []))
    return label, exe, keys


def one(a, label, exe, keys, view, rnd):
    import lod_seam_shots as ss  # the fresh world of every run, the LOD cache kept

    g = WORK / f"game-gate-{label}-{view}"  # (a game folder a side: builds of another LOD cache format must not share a cache)
    pb.write_options(g, {"viewDistance": "0"})
    ss.fresh_world(g)
    gfx = {"renderer": "vulkan", "render_distance": str(view), "lod_distance": str(min(256, view + 24)), "client_relight": "off", "terrain_path": "native"}
    gfx.update(keys)
    (g / "rust-graphics.txt").write_text("".join(f"{k}={v}\n" for k, v in gfx.items()), encoding="utf-8")
    x, z = cb.spawn()
    spec = WORK / f"spec-gate-{label}-{view}.txt"
    spec.write_text(f"x={x}\ny=80\nz={z}\nwarm={a.warm}\nspin={0 if a.still else a.spin}\nfly=0\ntail={a.spin if a.still else 0}\n")
    frames = cb.RESULTS / f"gate-{label}-{view}-{rnd}.frames"
    cb.RESULTS.mkdir(parents=True, exist_ok=True)
    frames.unlink(missing_ok=True)
    w, h = a.size
    env = cb.env_for(spec, frames, view, [f"MC_INTEGRATED_VIEW={view}", "MC_GPU_TIMER=1"])
    env.update(dict(kv.split("=", 1) for kv in a.env))
    cmd = [exe, "--jar", str(s.GAME / "client.jar"), "--gameDir", str(g), "--integrated", str(g / "saves" / "bench"), "--graphics", str(g / "rust-graphics.txt"),
           "--username", "Bench", "--no-tips", "--width", str(w), "--height", str(h)]
    load = cpu_load()
    cb.run_client(cmd, env, cb.RESULTS / f"gate-{label}-{view}-{rnd}.log", g, a.timeout)
    if not frames.exists():
        print(f"  {label} rd{view}: no frame log")
        return None
    rows = [(wall, c) for wall, c in cb.read_frames(frames) if a.warm <= c.get("#bt", 0) <= a.warm + a.spin]
    if len(rows) < 30:
        print(f"  {label} rd{view}: only {len(rows)} frames in the window")
        return None
    walls = [wl for wl, _ in rows]
    col = lambda k: [c.get(k, 0.0) / 1000.0 for _, c in rows]  # noqa: E731  (microseconds -> ms)
    gpu = col("#gpu_us")
    r = {"frames": len(rows), "fps": 1000.0 / statistics.mean(walls), "wall_p50": cb.q(walls, 0.5), "wall_p99": cb.q(walls, 0.99),
         "gpu_p50": cb.q(gpu, 0.5), "gpu_p99": cb.q(gpu, 0.99), "cpu_p50": cb.q([c.get("cpu_total", 0.0) for _, c in rows], 0.5), "cpu_load_before": load}
    for k in PASSES:
        r[k] = cb.q(col(k), 0.5)
    r["main_cpu"] = r["cpu_p50"]
    r["rt_cpu"] = cb.q([c.get("emu_worker_cpu", 0.0) for _, c in rows], 0.5)
    for k in CPU_SPANS:
        r[k] = cb.q([c.get(k, 0.0) for _, c in rows], 0.5)
    r["rest"] = max(0.0, r["gpu_p50"] - sum(r[k] for k in PASSES))
    return r


def run(a):
    a.size = tuple(int(v) for v in a.size.split("x"))
    if a.proxy == "4k":
        a.size = (3840, 2160)
    sides = [parse_run(t) for t in a.run]
    head = {"proxy": a.proxy, "size": f"{a.size[0]}x{a.size[1]}", "gpu": query_gpu(), "device_env": os.environ.get("MC_VK_DEVICE", "(default)"), "warm": a.warm, "spin": a.spin,
            "rounds": a.rounds, "sides": [(l, e, k) for l, e, k in sides], "other_clients_at_start": cb.clients_running(), "cpu_load_at_start": cpu_load()}
    print("gate:", json.dumps(head))
    out = {}
    for rnd in range(a.rounds):
        for view in map(int, a.views.split(",")):
            for label, exe, keys in sides:
                cb.wait_idle(120)
                r = one(a, label, exe, keys, view, rnd)
                if r:
                    out.setdefault((label, view), []).append(r)
                    print(f"  round {rnd} {label:10} rd{view:2d}: {r['fps']:6.0f} fps  gpu p50 {r['gpu_p50']:6.2f} p99 {r['gpu_p99']:6.2f} ms  "
                          + " ".join(f"{k[4:]} {r[k]:.2f}" for k in PASSES) + f"  rest {r['rest']:.2f}  cpu p50 {r['cpu_p50']:.2f}  (cpu load {r['cpu_load_before']} %)", flush=True)
    table(head, out, [l for l, _, _ in sides])
    cpu_table(out, [l for l, _, _ in sides])
    res = cb.RESULTS / f"gate-{time.strftime('%Y%m%d-%H%M%S')}.json"
    res.write_text(json.dumps({"head": head, "runs": {f"{l}/{v}": rs for (l, v), rs in out.items()}}, indent=1), encoding="utf-8")
    print("results:", res)


def table(head, out, labels):
    print(f"\nGPU gate, proxy {head['proxy']} at {head['size']}, {head['gpu']}; medians over {head['rounds']} round(s); ms")
    print(f"{'rd':>3} {'side':10} {'fps':>6} {'gpu p50':>8} {'p99':>6} {'terrain':>8} {'lod':>6} {'water':>6} {'ent':>6} {'part':>6} {'rest':>6} {'cpu p50':>8}")
    views = sorted({v for (_, v) in out})
    for v in views:
        for l in labels:
            rs = out.get((l, v))
            if not rs:
                continue
            m = lambda k: statistics.median(r[k] for r in rs)  # noqa: E731
            print(f"{v:3d} {l:10} {m('fps'):6.0f} {m('gpu_p50'):8.2f} {m('gpu_p99'):6.2f} {m('#gp_terrain'):8.2f} {m('#gp_lod'):6.2f} {m('#gp_water'):6.2f} {m('#gp_ent'):6.2f} {m('#gp_part'):6.2f} {m('rest'):6.2f} {m('cpu_p50'):8.2f}")


def cpu_table(out, labels):
    print("\nCPU ms (medians): main = the frame thread's CPU per frame, rt = the render thread's; spans of the frame thread")
    print(f"{'rd':>3} {'side':10} {'main':>7} {'rt':>7} " + " ".join(f"{k:>8}" for k in CPU_SPANS))
    for v in sorted({v for (_, v) in out}):
        for l in labels:
            rs = out.get((l, v))
            if rs:
                m = lambda k: statistics.median(r[k] for r in rs)  # noqa: E731
                print(f"{v:3d} {l:10} {m('main_cpu'):7.3f} {m('rt_cpu'):7.3f} " + " ".join(f"{m(k):8.3f}" for k in CPU_SPANS))


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run")
    r.add_argument("--run", action="append", required=True, help="LABEL@EXE@KEY=VAL,KEY=VAL")
    r.add_argument("--views", default="16,24,32")
    r.add_argument("--size", default="1920x1080")
    r.add_argument("--proxy", default="none", help="none | 4k (3840x2160) | locked (you locked the clocks yourself)")
    r.add_argument("--rounds", type=int, default=2)
    r.add_argument("--warm", type=int, default=900)
    r.add_argument("--spin", type=int, default=400)
    r.add_argument("--still", action="store_true", help="CLIENT-PERF-6: the measured window stands still instead of spinning (camera, world and section states do not change)")
    r.add_argument("--timeout", type=int, default=1800)
    r.add_argument("--env", action="append", default=[], help="KEY=VALUE for the client")
    sub.add_parser("lock-help")
    a = ap.parse_args()
    if a.cmd == "lock-help":
        print(LOCK_HELP)
        return
    run(a)


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    main()
