"""HZ-5's A/B: two client builds (the old facing-bucket order and the new one), interleaved, on the perf bench world (perf_bench.py).

    python -I tools/scripts/hz5_bench.py --old OLD.exe --new NEW.exe [--rounds 2] [--views 12,16,24,32] [--place village]

The world is MC_PERF_DIR/world-4242: a copy of a screens scene's saved world (the server generates the rest of the terrain from its seed).

Per render distance and build: the main thread's wall ms per frame, the GPU ms of the whole frame (`#gpu_us`) and of the opaque terrain pass
(`g_l_terrain`) with the default `gpu_culling`, and in a run of its own with `gpu_culling=off` (the CPU draw path, which counts them) the indirect
commands (`#terrain_cmds`) and draw calls (`#terrain_calls`) of a frame. Means over the measured phase (spin), medians over the rounds.
"""
import argparse
import os
import statistics
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import perf_bench as pb  # noqa: E402

PLACES = {
    # x, y, z (the eye), warm, spin, fly
    # over the plains village of the screens scenes sg_village / sod9_village (seed 60): stairs, fences, glass, crops, plants; the rest is generated
    "village": (179.5, 100.0, 0.5, 900, 300, 0),
    "ground": (179.5, 74.0, 0.5, 900, 300, 0),
}


def phase_means(tag, warm, spin, fly):
    lines = (pb.RESULTS / f"{tag}.frames").read_text(encoding="utf-8").splitlines()
    ni = next(i for i, l in enumerate(lines) if l.startswith("names "))
    names = lines[ni].split()[1:]
    ib = names.index("#bt")
    lo, hi = warm, warm + spin + fly
    rows = []
    for l in lines[ni + 1:]:
        p = l.split()
        v = p[2:]
        if len(v) < len(names):
            v += ["0"] * (len(names) - len(v))
        if lo <= float(v[ib]) < hi:
            rows.append((float(p[1]), dict(zip(names, map(float, v)))))
    n = len(rows)
    if n == 0:
        return None
    col = lambda k: sum(r[1].get(k, 0.0) for r in rows) / n  # noqa: E731
    return {
        "frames": n,
        "wall": sum(r[0] for r in rows) / n,
        "gpu": col("#gpu_us") / 1000.0,
        "terrain": col("g_l_terrain") / 1000.0,
        "cmds": col("#terrain_cmds"),
        "calls": col("#terrain_calls"),
    }


def wait_idle(limit_s=900):
    if os.name != "nt":
        return 0
    t0 = time.time()
    while True:
        out = subprocess.run(["tasklist"], capture_output=True, text=True).stdout.lower()
        if "mc-client.exe" not in out and "java.exe" not in out and "javaw.exe" not in out and "mc-client-old.exe" not in out and "mc-client-new.exe" not in out:
            return int(time.time() - t0)
        if time.time() - t0 > limit_s:
            return -1
        time.sleep(5)


def run_one(exe, tag, view, place, cpu_path):
    x, y, z, warm, spin, fly = PLACES[place]
    warm_v = warm + (300 if view >= 24 else 0)
    cmd = [sys.executable, "-I", str(HERE / "perf_bench.py"), "run", "rust", "--exe", exe, "--tag", tag, "--view", str(view), "--render", "0",
           "--x", str(x), "--y", str(y), "--z", str(z), "--warm", str(warm_v), "--spin", str(spin), "--fly", str(fly), "--timeout", "1500",
           "--env", "MC_GFX_RENDERER=vulkan", "--env", f"MC_GFX_RENDER_DISTANCE={view}", "--env", "MC_GFX_FPS_LIMIT=unlimited",
           "--env", "MC_GFX_VK_TIER=modern", "--env", "MC_GPU_TIMER=1", "--env", "MC_GPU_PASS=1"]
    if cpu_path:
        cmd += ["--env", "MC_GFX_GPU_CULLING=off"]
    waited = wait_idle()
    if waited:
        print(f"{tag}: waited {waited} s for another client", flush=True)
    r = subprocess.run(cmd, capture_output=True, text=True)
    if not (pb.RESULTS / f"{tag}.frames").exists():
        print(f"{tag}: no result - {r.stdout[-1200:]}{r.stderr[-1200:]}", flush=True)
        return None
    m = phase_means(tag, warm_v, spin, fly)
    if m:
        print(f"{tag}: {m['frames']} frames, wall {m['wall']:.3f} ms, gpu {m['gpu']:.3f}, terrain {m['terrain']:.3f}, cmds {m['cmds']:.0f}, calls {m['calls']:.0f}", flush=True)
    return m


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--old", required=True)
    ap.add_argument("--new", required=True)
    ap.add_argument("--rounds", type=int, default=2)
    ap.add_argument("--views", default="12,16,24,32")
    ap.add_argument("--place", default="village")
    ap.add_argument("--no-cpu-path", action="store_true", help="skip the gpu_culling=off runs that count the commands")
    a = ap.parse_args()
    exes = {"old": a.old, "new": a.new}
    res = {}
    cpu = {}
    for view in map(int, a.views.split(",")):
        for rnd in range(a.rounds):
            for k in (["old", "new"] if rnd % 2 == 0 else ["new", "old"]):
                m = run_one(exes[k], f"hz5-{a.place}-{view}-{k}-{rnd}", view, a.place, False)
                if m:
                    res.setdefault((view, k), []).append(m)
        if not a.no_cpu_path:
            for k in ("old", "new"):
                m = run_one(exes[k], f"hz5-{a.place}-{view}-{k}-cpu", view, a.place, True)
                if m:
                    cpu[(view, k)] = m
    print()
    print(f"{'rd':>3} {'build':5} {'frame ms':>9} {'fps':>7} {'gpu ms':>7} {'terrain gpu ms':>14} {'cmds/frame':>10} {'calls/frame':>11}")
    for (view, k), ms in sorted(res.items()):
        med = lambda key: statistics.median(m[key] for m in ms)  # noqa: E731
        c = cpu.get((view, k))
        print(f"{view:3d} {k:5} {med('wall'):9.3f} {1000.0 / med('wall'):7.1f} {med('gpu'):7.3f} {med('terrain'):14.3f} {c['cmds'] if c else 0:10.0f} {c['calls'] if c else 0:11.0f}")


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    main()
