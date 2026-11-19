"""LOWEND-FOG's GPU bench: variants of the fog (env switches) A/B interleaved, per pass GPU time at 4K offscreen (the weak-iGPU stand-in).

    python -I tools/scripts/fog_bench.py [--exe EXE] [--rounds 3] [--size 3840x2160] [--views 8,16,32] \\
        [--variant NAME:ENV=v,ENV=v ...] [--places surface,mountain] [--scenes view_water,forest]

Two kinds of run, both drawn through the normal frame path with `MC_SCENE_FBO=1` (offscreen at the asked size), `MC_GPU_TIMER=1` and `MC_GPU_PASS=1`:
  * `--places`: the live bench world (perf_bench.py, seed 4242) at a place of graph_bench.PLACES with the render distance `MC_GFX_RENDER_DISTANCE`
    (the views; far terrain exists, so the fog culling has something to cull); the measured phase is the spin (and the fly);
  * `--scenes`: a screens scene (screens.py) rendered for `--frames` frames; the scene's own world has few chunks, so the view does not matter there.
Each variant is `NAME:ENV=value,ENV=value` (the first is the baseline); the rounds alternate the order of the variants. Printed per run
and then the medians over the rounds, per pass: the GPU ms of every `#g_<lap>` segment, the frame's `#gpu_us`, the sections drawn.

The debug switch `MC_DEBUG_NO_FOG=1` (render-vk `debug_no_fog`) draws every pass without fog: that is the "fog-off" baseline of the measurement.
"""
import argparse
import os
import shutil
import statistics
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import bgproc  # noqa: E402
import graph_bench as gb  # noqa: E402
import perf_bench as pb  # noqa: E402
import screens  # noqa: E402
import setup_reference as s  # noqa: E402


def read_frames(log):
    lines = log.read_text(encoding="utf-8").splitlines()
    ni = next(i for i, l in enumerate(lines) if l.startswith("names "))
    names = lines[ni].split()[1:]
    rows = []
    for l in lines[ni + 1:]:
        p = l.split()
        v = p[2:]
        if len(v) < len(names):
            v += ["0"] * (len(names) - len(v))
        rows.append((float(p[1]), dict(zip(names, map(float, v)))))
    return rows


def summarize(rows):
    """Means over the rows: every `#g_` column in ms, the frame GPU ms, the sections drawn, the wall ms."""
    if not rows:
        return None
    keys = sorted({k for _, r in rows for k in r if k.startswith("#g_")})
    out = {"frames": len(rows), "wall": statistics.fmean(r[0] for r in rows)}
    for k in keys + ["#gpu_us"]:
        out[k] = statistics.fmean(r.get(k, 0.0) for _, r in rows) / 1000.0
    out["drawn"] = statistics.fmean(r.get("#terrain_drawn", 0.0) for _, r in rows)
    return out


def run_place(exe, place, view, size, tag, variant_env, timeout):
    x, y, z, warm, spin, fly = gb.PLACES[place]
    w, h = size
    cmd = [sys.executable, "-I", str(HERE / "perf_bench.py"), "run", "rust", "--exe", str(exe), "--tag", tag, "--view", "15", "--render", "0",
           "--x", str(x), "--y", str(y), "--z", str(z), "--warm", str(warm), "--spin", str(spin), "--fly", str(fly), "--timeout", str(timeout),
           "--width", str(w), "--height", str(h),
           "--env", "MC_GFX_RENDERER=vulkan", "--env", f"MC_GFX_RENDER_DISTANCE={view}", "--env", "MC_GPU_TIMER=1", "--env", "MC_GPU_PASS=1",
           "--env", "MC_SCENE_FBO=1"]
    for k, v in variant_env.items():
        cmd += ["--env", f"{k}={v}"]
    r = subprocess.run(cmd, capture_output=True, text=True)
    log = pb.RESULTS / f"{tag}.frames"
    if not log.exists():
        print(r.stdout[-1500:], r.stderr[-1500:])
        return None
    lines = log.read_text(encoding="utf-8").splitlines()
    ni = next(i for i, l in enumerate(lines) if l.startswith("names "))
    names = lines[ni].split()[1:]
    ib = names.index("#bt")
    rows = [(float(l.split()[1]), dict(zip(names, map(float, (l.split()[2:] + ["0"] * len(names))[:len(names)])))) for l in lines[ni + 1:]]
    rows = [r for r in rows if warm <= r[1]["#bt"] < warm + spin + fly]
    return summarize(rows)


def run_scene(exe, name, size, tag, variant_env, frames, skip, view):
    path, keys, opts = screens.load_scene(name)
    gold = screens.gold_dir(name)
    game = screens.RUN / name / f"game-{tag}"
    if game.exists():
        shutil.rmtree(game)
    screens.write_options(game, opts)
    shutil.copytree(gold / "world", game / "saves" / keys.get("save", "scene"))
    shutil.copy(gold / "chunks.txt", game / "chunks.txt")
    out = screens.RUN / name / f"{tag}.png"
    log = screens.RUN / name / f"{tag}.frames"
    for p in (out, log):
        if p.exists():
            p.unlink()
    w, h = size
    cmd = [str(exe), "--jar", str(s.GAME / "client.jar"), "--gameDir", str(game), "--scene", str(path), "--screenshot", str(out), "--frames", str(frames),
           "--width", str(w), "--height", str(h)]
    env = {**os.environ, "MC_NO_FOCUS": "1", "MC_SCENE_FBO": "1", "MC_GFX_RENDERER": "vulkan", "MC_GPU_TIMER": "1", "MC_GPU_PASS": "1", "MC_FRAME_LOG": str(log)}
    env.update({k[4:]: v for k, v in keys.items() if k.startswith("env.")})
    if view:
        env["MC_GFX_RENDER_DISTANCE"] = str(view)
    env.update(variant_env)
    r = bgproc.run_background(cmd, cwd=game, env=env, timeout=900, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
    shutil.rmtree(game, ignore_errors=True)
    if not log.exists():
        print(r.stdout[-1500:])
        return None
    return summarize(read_frames(log)[skip:])


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(s.ROOT / "target" / "release" / "mc-client.exe"))
    ap.add_argument("--rounds", type=int, default=3)
    ap.add_argument("--size", default="3840x2160")
    ap.add_argument("--views", default="8,16,32")
    ap.add_argument("--places", default="")
    ap.add_argument("--scenes", default="")
    ap.add_argument("--frames", type=int, default=600)
    ap.add_argument("--skip", type=int, default=150)
    ap.add_argument("--timeout", type=int, default=900)
    ap.add_argument("--variant", action="append", default=[], help="NAME:ENV=v,ENV=v (the first one is the baseline; use ; between the pairs when a value holds commas)")
    ap.add_argument("--wait", action="store_true", help="wait until no other game client runs")
    a = ap.parse_args()
    a.exe = str(Path(a.exe).resolve())
    variants = []
    for v in a.variant or ["fog:", "nofog:MC_DEBUG_NO_FOG=1"]:
        name, _, envs = v.partition(":")
        variants.append((name, dict(kv.split("=", 1) for kv in envs.split(";" if ";" in envs else ",") if kv)))
    size = tuple(int(v) for v in a.size.split("x"))
    jobs = [("place", p, int(vw)) for p in a.places.split(",") if p for vw in a.views.split(",")]
    jobs += [("scene", sc, 0) for sc in a.scenes.split(",") if sc]
    res = {}
    for rnd in range(a.rounds):
        for kind, name, view in jobs:
            order = variants if rnd % 2 == 0 else variants[::-1]
            for vname, venv in order:
                tag = f"fog-{kind}-{name}-{view}-{vname}-{rnd}"
                waited = gb.wait_idle(900 if a.wait else 0)
                if waited:
                    print(f"{tag}: waited {waited} s" if waited > 0 else f"{tag}: another client still runs, measured anyway", flush=True)
                if kind == "place":
                    m = run_place(a.exe, name, view, size, tag, venv, a.timeout)
                else:
                    m = run_scene(a.exe, name, size, tag, venv, a.frames, a.skip, None)
                if m is None:
                    print(f"{tag}: no result", flush=True)
                    continue
                res.setdefault((kind, name, view, vname), []).append(m)
                print(f"{tag}: {m['frames']} frames, gpu {m['#gpu_us']:.3f} ms, drawn {m['drawn']:.0f}, wall {m['wall']:.3f}", flush=True)
                time.sleep(1)
    print()
    for kind, name, view in jobs:
        print(f"== {kind} {name} view {view or '-'} @ {a.size}, medians of {a.rounds} rounds (GPU ms per pass)")
        cols = sorted({k for (kd, n, vw, _), ms in res.items() if (kd, n, vw) == (kind, name, view) for m in ms for k in m if k.startswith("#g_")})
        print(f"{'variant':10} {'frame gpu':>9} {'drawn':>6} " + " ".join(f"{c[3:]:>10}" for c in cols))
        for vname, _ in variants:
            ms = res.get((kind, name, view, vname))
            if not ms:
                continue
            med = lambda k: statistics.median(m.get(k, 0.0) for m in ms)  # noqa: E731
            print(f"{vname:10} {med('#gpu_us'):9.3f} {med('drawn'):6.0f} " + " ".join(f"{med(c):10.3f}" for c in cols))
        base = variants[0][0]
        for vname, _ in variants[1:]:
            b, v = res.get((kind, name, view, base)), res.get((kind, name, view, vname))
            if b and v:
                bm = statistics.median(m["#gpu_us"] for m in b)
                vm = statistics.median(m["#gpu_us"] for m in v)
                print(f"  {vname} vs {base}: frame gpu {bm:.3f} -> {vm:.3f} ms ({(vm / bm - 1) * 100 if bm else 0:+.1f} %)")
        print()


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    main()
