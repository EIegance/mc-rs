"""SOD-7's benchmark: the translucent pass made on the CPU and on the GPU (`vk_gpu_translucent` off / on), interleaved, Vulkan renderer, perf bench world.

    python -I tools/scripts/translucent_bench.py [--exe EXE] [--rounds 3] [--views 16,24] [--places surface,...] [--emu-thread on|off]

Each run is `perf_bench.py run rust` at a place of the bench world (seed 4242) with the render distance `MC_GFX_RENDER_DISTANCE`, `MC_GPU_TIMER=1` and
`MC_GFX_VK_GPU_TRANSLUCENT=off|on`; the rounds alternate the settings' order and a run waits until no other game client runs on the PC (the GPU is shared).
Printed per place, view and setting (medians over the rounds of the measured phase's means): frame ms (wall), main-thread CPU ms (`cpu_total`), the
emulator worker's CPU ms (`emu_worker_cpu`: the render thread that records the passes), the terrain passes' recording ms (`#terrain_record_us`, the part of that
thread the setting moves), draw calls, GPU ms (`#gpu_us`, timestamps of the whole frame), and the translucent sections the blended passes listed per frame and
how many of them the GPU made the commands of. `--probe` prints only the translucent sections per frame of one short run per place (to find water).
"""
import argparse
import statistics
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import graph_bench as gb  # noqa: E402
import perf_bench as pb  # noqa: E402

# x, y, z (the eye), warm, spin, fly
PLACES = {
    "surface": (0.5, 100.0, 0.5, 900, 200, 400),
    "low": (0.5, 75.0, 0.5, 900, 300, 0),
}


def phase_means(tag, warm, spin, fly):
    """Means over the measured phase of the frame log's columns, plus the translucent counters' growth per frame."""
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
    grown = lambda k: (rows[-1][1].get(k, 0.0) - rows[0][1].get(k, 0.0)) / max(n - 1, 1)  # noqa: E731
    return {
        "frames": n,
        "wall": sum(r[0] for r in rows) / n,
        "cpu": col("cpu_total"),
        "worker": col("emu_worker_cpu"),
        "record": col("#terrain_record_us") / 1000.0,
        "calls": col("#terrain_calls"),
        "gpu": col("#gpu_us") / 1000.0,
        "listed": grown("#translucent_listed"),
        "ordered": grown("#translucent_ordered"),
    }


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(pb.s.ROOT / "target" / "release" / "mc-client.exe"))
    ap.add_argument("--rounds", type=int, default=3)
    ap.add_argument("--views", default="16,24")
    ap.add_argument("--places", default="surface")
    ap.add_argument("--place", action="append", default=[], help="NAME=x,y,z,warm,spin,fly (adds a place)")
    ap.add_argument("--emu-thread", choices=["on", "off"], default="on")
    ap.add_argument("--probe", action="store_true")
    ap.add_argument("--tag", default="tb")
    ap.add_argument("--wait", type=int, default=20, help="seconds to wait for another game client to finish before measuring anyway (the PC's GPU is shared; the load is noted)")
    a = ap.parse_args()
    for spec in a.place:
        name, vals = spec.split("=", 1)
        x, y, z, warm, spin, fly = vals.split(",")
        PLACES[name] = (float(x), float(y), float(z), int(warm), int(spin), int(fly))
    res = {}
    settings = ["off", "on"]
    for rnd in range(1 if a.probe else a.rounds):
        for place in a.places.split(","):
            x, y, z, warm, spin, fly = PLACES[place]
            if a.probe:
                spin, fly = 60, 0
            for view in map(int, a.views.split(",")):
                for setting in (settings if rnd % 2 == 0 else settings[::-1]):
                    if a.probe and setting == "off":
                        continue
                    tag = f"{a.tag}-{place}-{view}-{setting}-{rnd}"
                    cmd = [sys.executable, "-I", str(HERE / "perf_bench.py"), "run", "rust", "--exe", a.exe, "--tag", tag, "--view", "15", "--render", "0",
                           "--x", str(x), "--y", str(y), "--z", str(z), "--warm", str(warm), "--spin", str(spin), "--fly", str(fly), "--timeout", "900",
                           "--env", "MC_GFX_RENDERER=vulkan", "--env", f"MC_GFX_RENDER_DISTANCE={view}", "--env", "MC_GPU_TIMER=1",
                           "--env", f"MC_GFX_EMU_THREAD={a.emu_thread}", "--env", f"MC_GFX_VK_GPU_TRANSLUCENT={setting}"]
                    waited = gb.wait_idle(a.wait)
                    if waited:
                        print(f"{tag}: waited {waited} s for another client to finish" if waited > 0 else f"{tag}: another client still runs, measured anyway", flush=True)
                    r = subprocess.run(cmd, capture_output=True, text=True)
                    m = phase_means(tag, warm, spin, fly) if (pb.RESULTS / f"{tag}.frames").exists() else None
                    if m is None:
                        print(f"{tag}: no result\n{r.stdout[-1500:]}{r.stderr[-1500:]}", flush=True)
                        continue
                    res.setdefault((place, view, setting), []).append(m)
                    print(f"{tag}: {m['frames']} frames, wall {m['wall']:.3f} ms, cpu {m['cpu']:.3f}, worker {m['worker']:.3f}, record {m['record']:.3f}, calls {m['calls']:.0f}, "
                          f"gpu {m['gpu']:.3f}, translucent {m['listed']:.0f} (GPU {m['ordered']:.0f}) per frame", flush=True)
    if a.probe:
        return
    print()
    print(f"{'place':8} {'view':>4} {'gpu tr':6} {'frame ms':>9} {'fps':>7} {'cpu ms':>7} {'worker':>7} {'record':>7} {'calls':>6} {'gpu ms':>7} {'tr/frame':>9}")
    for (place, view, setting), ms in sorted(res.items()):
        med = lambda k: statistics.median(m[k] for m in ms)  # noqa: E731
        print(f"{place:8} {view:4d} {setting:6} {med('wall'):9.3f} {1000 / med('wall'):7.1f} {med('cpu'):7.3f} {med('worker'):7.3f} {med('record'):7.3f} {med('calls'):6.0f} "
              f"{med('gpu'):7.3f} {med('listed'):9.0f}")


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    main()
