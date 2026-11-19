"""SOD-6's benchmark: the section graph off and on, interleaved, with the Vulkan renderer on the perf bench world (perf_bench.py).

    python -I tools/scripts/graph_bench.py [--exe EXE] [--rounds 2] [--views 16,24,32] [--places surface,cave,mountain] [--renderer vulkan]

Each run is `perf_bench.py run rust` at a place of the bench world (seed 4242: `surface` is the bench's own start, 100 blocks up, spin and
fly; `cave` stands in a cave 50 blocks under the ground and looks round; `mountain` stands at the foot of the hills south-west of the spawn and
looks round) with the render distance `MC_GFX_RENDER_DISTANCE`, `MC_GPU_TIMER=1` and `MC_GFX_SECTION_GRAPH=off|on` and `MC_GFX_VK_WATERTIGHT_SEAMS`; the rounds alternate the settings' order. Printed per place, view and setting (medians over the rounds of the measured phase's means): frame ms (wall), main-thread CPU ms,
GPU ms, the sections the opaque pass drew (`#terrain_drawn`), the main thread's graph span (ms) and the sections the walks visited. `block` runs the graph
with `vk_watertight_seams=on` (SOD-6b: the quads at the section seams block, exact because the seams cannot crack); `exact` is the graph under the original's matrices.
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
    "surface": (0.5, 100.0, 0.5, 900, 200, 400),
    "cave": (-55.5, 21.5, 169.5, 900, 300, 0),
    "mountain": (-35.5, 63.5, 256.5, 900, 300, 0),
}


def phase_means(tag, warm, spin, fly):
    """Means over the measured phase (spin, and fly when there is one) of the frame log's columns."""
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
        "cpu": col("cpu_total"),
        "gpu": col("#gpu_us") / 1000.0,
        "drawn": col("#terrain_drawn"),
        "graph": col("graph"),
        "visited": col("#graph_visited"),
    }


def wait_idle(limit_s=900):
    """Waits (up to `limit_s`) until no other game client runs on this PC (the GPU is shared): returns the seconds waited, or -1 when it gave up."""
    if os.name != "nt":
        return 0
    t0 = time.time()
    while True:
        out = subprocess.run(["tasklist"], capture_output=True, text=True).stdout.lower()
        if "mc-client.exe" not in out and "java.exe" not in out and "javaw.exe" not in out:
            return int(time.time() - t0)
        if time.time() - t0 > limit_s:
            return -1
        time.sleep(5)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(pb.s.ROOT / "target" / "release" / "mc-client.exe"))
    ap.add_argument("--rounds", type=int, default=2)
    ap.add_argument("--views", default="16,24,32")
    ap.add_argument("--places", default="surface,cave,mountain")
    ap.add_argument("--renderer", default="vulkan")
    ap.add_argument("--settings", default="off,exact,block,wt", help="off: no graph, the original's matrices (vk_watertight_seams=off); exact: the graph on those matrices "
                    "(the faces on a section's box do not block); block: the graph with watertight seams (the default); wt: watertight seams, no graph")
    a = ap.parse_args()
    res = {}
    for rnd in range(a.rounds):
        for place in a.places.split(","):
            x, y, z, warm, spin, fly = PLACES[place]
            for view in map(int, a.views.split(",")):
                order = a.settings.split(",") if rnd % 2 == 0 else a.settings.split(",")[::-1]
                for setting in order:
                    tag = f"sg-{place}-{view}-{setting}-{rnd}"
                    key = "MC_GFX_SECTION_GRAPH" if a.renderer == "vulkan" else "MC_GFX_SECTION_GRAPH_GL"
                    cmd = [sys.executable, "-I", str(HERE / "perf_bench.py"), "run", "rust", "--exe", a.exe, "--tag", tag, "--view", "15", "--render", "0",
                           "--x", str(x), "--y", str(y), "--z", str(z), "--warm", str(warm), "--spin", str(spin), "--fly", str(fly), "--timeout", "900",
                           "--env", f"MC_GFX_RENDERER={a.renderer}", "--env", f"MC_GFX_RENDER_DISTANCE={view}", "--env", "MC_GPU_TIMER=1",
                           "--env", f"{key}={'on' if setting in ('exact', 'block') else 'off'}"]
                    if a.renderer == "vulkan":
                        cmd += ["--env", f"MC_GFX_VK_WATERTIGHT_SEAMS={'on' if setting in ('block', 'wt') else 'off'}"]
                    waited = wait_idle()
                    if waited:
                        print(f"{tag}: waited {waited} s for another client to finish" if waited > 0 else f"{tag}: another client still runs, measured anyway", flush=True)
                    r = subprocess.run(cmd, capture_output=True, text=True)
                    m = phase_means(tag, warm, spin, fly) if (pb.RESULTS / f"{tag}.frames").exists() else None
                    if m is None:
                        print(f"{tag}: no result\n{r.stdout[-1500:]}{r.stderr[-1500:]}", flush=True)
                        continue
                    res.setdefault((place, view, setting), []).append(m)
                    print(f"{tag}: {m['frames']} frames, wall {m['wall']:.3f} ms, cpu {m['cpu']:.3f}, gpu {m['gpu']:.3f}, drawn {m['drawn']:.0f}, "
                          f"graph {m['graph']:.3f} ms, visited {m['visited']:.0f}", flush=True)
    print()
    print(f"{'place':9} {'view':>4} {'graph':5} {'frame ms':>9} {'fps':>7} {'cpu ms':>7} {'gpu ms':>7} {'drawn':>7} {'walk ms':>8} {'visited':>8}")
    for (place, view, setting), ms in sorted(res.items()):
        med = lambda k: statistics.median(m[k] for m in ms)  # noqa: E731
        print(f"{place:9} {view:4d} {setting:5} {med('wall'):9.3f} {1000 / med('wall'):7.1f} {med('cpu'):7.3f} {med('gpu'):7.3f} {med('drawn'):7.0f} "
              f"{med('graph'):8.3f} {med('visited'):8.0f}")


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    main()
