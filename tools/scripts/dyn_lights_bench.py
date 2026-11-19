"""GFXFIX-3's cost bench: Dynamic Lights with 0 / 1 / 8 (/ 32) lights, A/B interleaved, GPU ms and main-thread CPU ms at 1080p and 4K offscreen.

    python -I tools/scripts/dyn_lights_bench.py [--exe EXE] [--rounds 3] [--sizes 1920x1080,3840x2160] [--scenes forest,sg_cave] [--places surface] \\
        [--lights 1,8] [--frames 600] [--skip 150] [--wait]

It drives `fog_bench.py`'s runs (a screens scene, or the live bench world, drawn offscreen with `MC_SCENE_FBO=1`, `MC_GPU_TIMER=1`, `MC_GPU_PASS=1`) with
these variants, the first being the baseline:
  * `off`    the option off (the shipped frame);
  * `idle`   the option on (`fancy`) with nothing near: the gather runs, no light is sent;
  * `n1`, `n8` ... the option on with N level 14 lights on a ring of 4 blocks round the camera (`MC_GFX_DYN_PROBE=near:N`: every vertex of the sections
    the spheres touch pays the per-light loop; the worst case of a crowd of torch carriers).
Per variant (medians over the rounds of the measured frames' means): the frame's GPU ms, the terrain pass' GPU ms (`#g_l_terrain`: the GPU time from the
previous mark to the end of the terrain lap), the main thread's CPU ms (`cpu_total`) and the gather's own span (`dynlight`). Run it with the game idle,
or say "user game running" next to the numbers (`--wait` waits for other clients).
"""
import argparse
import statistics
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import fog_bench as fb  # noqa: E402
import graph_bench as gb  # noqa: E402
import setup_reference as s  # noqa: E402

_summarize = fb.summarize


def summarize(rows):
    """fog_bench's means, plus the main thread's CPU ms per frame and the dynamic light gather's lap."""
    out = _summarize(rows)
    if out is None:
        return None
    n = len(rows)
    out["cpu"] = sum(r.get("cpu_total", 0.0) for _, r in rows) / n
    out["dynlight"] = sum(r.get("dynlight", 0.0) for _, r in rows) / n
    out["terrain_gpu"] = sum(r.get("#g_l_terrain", 0.0) for _, r in rows) / n / 1000.0
    return out


fb.summarize = summarize


def variants(lights):
    v = [("off", {"MC_GFX_DYNAMIC_LIGHTS": "off"}), ("idle", {"MC_GFX_DYNAMIC_LIGHTS": "fancy"})]
    for n in lights:
        v.append((f"n{n}", {"MC_GFX_DYNAMIC_LIGHTS": "fancy", "MC_GFX_DYN_PROBE": f"near:{n}"}))
    return v


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(s.ROOT / "target" / "release" / "mc-client.exe"))
    ap.add_argument("--rounds", type=int, default=3)
    ap.add_argument("--sizes", default="1920x1080,3840x2160")
    ap.add_argument("--scenes", default="forest")
    ap.add_argument("--places", default="")
    ap.add_argument("--views", default="16")
    ap.add_argument("--lights", default="1,8")
    ap.add_argument("--frames", type=int, default=600)
    ap.add_argument("--skip", type=int, default=150)
    ap.add_argument("--timeout", type=int, default=900)
    ap.add_argument("--wait", action="store_true", help="wait until no other game client runs")
    a = ap.parse_args()
    exe = str(Path(a.exe).resolve())
    vs = variants([int(n) for n in a.lights.split(",") if n])
    sizes = [tuple(int(v) for v in z.split("x")) for z in a.sizes.split(",")]
    jobs = [("scene", sc, 0) for sc in a.scenes.split(",") if sc] + [("place", p, int(vw)) for p in a.places.split(",") if p for vw in a.views.split(",")]
    res = {}
    for rnd in range(a.rounds):
        for size in sizes:
            for kind, name, view in jobs:
                for vname, venv in (vs if rnd % 2 == 0 else vs[::-1]):
                    tag = f"dl-{kind}-{name}-{view}-{size[0]}-{vname}-{rnd}"
                    waited = gb.wait_idle(900 if a.wait else 0)
                    if waited:
                        print(f"{tag}: waited {waited} s" if waited > 0 else f"{tag}: another client still runs, measured anyway", flush=True)
                    if kind == "place":
                        m = fb.run_place(exe, name, view, size, tag, venv, a.timeout)
                    else:
                        m = fb.run_scene(exe, name, size, tag, venv, a.frames, a.skip, None)
                    if m is None:
                        print(f"{tag}: no result", flush=True)
                        continue
                    res.setdefault((size, kind, name, view, vname), []).append(m)
                    print(f"{tag}: {m['frames']} frames, gpu {m['#gpu_us']:.3f} ms, terrain gpu {m['terrain_gpu']:.3f}, cpu {m['cpu']:.3f}, gather {m['dynlight']:.4f}", flush=True)
                    time.sleep(1)
    print()
    for size in sizes:
        for kind, name, view in jobs:
            print(f"== {kind} {name} view {view or '-'} @ {size[0]}x{size[1]} offscreen, medians of {a.rounds} rounds (user game running unless idle was waited for)")
            print(f"{'variant':8} {'frame gpu':>10} {'terrain gpu':>12} {'cpu ms':>8} {'gather ms':>10} {'drawn':>6}")
            base = None
            for vname, _ in vs:
                ms = res.get((size, kind, name, view, vname))
                if not ms:
                    continue
                med = lambda k: statistics.median(m.get(k, 0.0) for m in ms)  # noqa: E731
                row = (med("#gpu_us"), med("terrain_gpu"), med("cpu"), med("dynlight"), med("drawn"))
                print(f"{vname:8} {row[0]:10.3f} {row[1]:12.3f} {row[2]:8.3f} {row[3]:10.4f} {row[4]:6.0f}")
                if base is None:
                    base = row
                else:
                    print(f"{'':8} {row[0] - base[0]:+10.3f} {row[1] - base[1]:+12.3f} {row[2] - base[2]:+8.3f}   (vs {vs[0][0]})")
            print()


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    main()
