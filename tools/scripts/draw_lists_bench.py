"""PERF-1 / PERF-2's benchmark: the per-layer draw lists and the lazy F3 counts off and on, interleaved (`draw_lists=off|on`), on the perf bench world (perf_bench.py).

    python -I tools/scripts/draw_lists_bench.py [--exe EXE] [--rounds 3] [--views 8,16,32] [--places surface,cave] [--renderer vulkan]

Each run is `perf_bench.py run rust` at a place of the bench world (seed 4242, as graph_bench.py) with the render distance `MC_GFX_RENDER_DISTANCE`
and `MC_GFX_DRAW_LISTS=off|on`; the rounds alternate the two settings' order. Printed per place, view and setting (medians over the rounds of the measured phase's
means): wall ms, the main thread's CPU ms per frame, its `cull` span (vanilla's `cullChunks` and the frustum), the `count` lap (`l_count`) and `pre` laps.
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
        "cull": col("cull"),
        "terrain": col("terrain"),
        "water": col("l_water"),
        "count": col("l_count"),
        "blockent": col("l_blockent"),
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
    ap.add_argument("--rounds", type=int, default=3)
    ap.add_argument("--views", default="8,16,32")
    ap.add_argument("--places", default="surface,cave")
    ap.add_argument("--renderer", default="vulkan")
    ap.add_argument("--sview", type=int, default=15, help="the server's view distance of the bench world (chunks kept loaded)")
    ap.add_argument("--knob", default="draw_lists", choices=["draw_lists", "be_cache"],
                    help="draw_lists: PERF-1/2 (MC_GFX_DRAW_LISTS); be_cache: PERF-3 alone (MC_BE_LIST_CACHE=0|1, draw_lists on)")
    ap.add_argument("--wait", type=int, default=900, help="seconds to wait for other game clients before measuring anyway")
    a = ap.parse_args()
    res = {}
    settings = ["off", "on"]
    for rnd in range(a.rounds):
        for place in a.places.split(","):
            x, y, z, warm, spin, fly = PLACES[place]
            for view in map(int, a.views.split(",")):
                for setting in (settings if rnd % 2 == 0 else settings[::-1]):
                    tag = f"dl-{place}-{view}-{setting}-{rnd}"
                    cmd = [sys.executable, "-I", str(HERE / "perf_bench.py"), "run", "rust", "--exe", a.exe, "--tag", tag, "--view", str(a.sview), "--render", "0",
                           "--x", str(x), "--y", str(y), "--z", str(z), "--warm", str(warm), "--spin", str(spin), "--fly", str(fly), "--timeout", "900",
                           "--env", f"MC_GFX_RENDERER={a.renderer}", "--env", f"MC_GFX_RENDER_DISTANCE={view}", "--env", (f"MC_GFX_DRAW_LISTS={setting}" if a.knob == "draw_lists" else f"MC_BE_LIST_CACHE={'1' if setting == 'on' else '0'}"),
                           "--env", "MC_GFX_FPS_LIMIT=unlimited"]
                    if a.renderer == "vulkan":
                        cmd += ["--env", "MC_GFX_VK_TIER=modern"]
                    waited = wait_idle(a.wait)
                    if waited:
                        print(f"{tag}: waited {waited} s for another client to finish" if waited > 0 else f"{tag}: another client still runs, measured anyway", flush=True)
                    r = subprocess.run(cmd, capture_output=True, text=True)
                    m = phase_means(tag, warm, spin, fly) if (pb.RESULTS / f"{tag}.frames").exists() else None
                    if m is None:
                        print(f"{tag}: no result - {r.stdout[-1500:]}{r.stderr[-1500:]}", flush=True)
                        continue
                    res.setdefault((place, view, setting), []).append(m)
                    print(f"{tag}: {m['frames']} frames, wall {m['wall']:.3f} ms, cpu {m['cpu']:.3f}, terrain {m['terrain']:.3f}, water {m['water']:.3f}, count {m['count']:.3f}, blockent {m['blockent']:.3f}", flush=True)
    print()
    print(f"{'place':9} {'view':>4} {'lists':5} {'frame ms':>9} {'cpu ms':>7} {'terrain':>8} {'water':>8} {'count ms':>8} {'blockent':>8}")
    for (place, view, setting), ms in sorted(res.items()):
        med = lambda k: statistics.median(m[k] for m in ms)  # noqa: E731
        print(f"{place:9} {view:4d} {setting:5} {med('wall'):9.3f} {med('cpu'):7.3f} {med('terrain'):8.3f} {med('water'):8.3f} {med('count'):8.3f} {med('blockent'):8.3f}")


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    main()
