"""SOD-10's GPU bench: the opaque terrain pass with all quads alpha-tested (`vk_solid_split=off`) and the solid quads without `discard` (`on`).

    python -I tools/scripts/solid_split_bench.py [--exe EXE] [--rounds 3] [--frames 600] [--sizes 1920x1080,3840x2160] [--var NAME] [--a off] [--b on] SCENE...

Each run is a screens scene drawn offscreen (`MC_SCENE_FBO=1`) at the asked size through the normal frame path with `--screenshot --frames N`, with
`MC_GPU_TIMER=1`, `MC_GPU_PASS=1` and `MC_FRAME_LOG` (the frame log's `#g_l_terrain` is the GPU time of the opaque terrain pass, `#gpu_us` the whole frame's, both
in microseconds). Means are taken over the frames after the first `--skip`; the setting's value is the median over the rounds. The rounds alternate the
order of the two settings (A/B then B/A), and every run waits until no other game client runs on the PC (the GPU is shared).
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
import screens  # noqa: E402
import setup_reference as s  # noqa: E402


def run_scene(name, exe, size, setting, tag, frames, extra_env, var):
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
    if setting is not None:
        env[var] = setting
    env.update({k[4:]: v for k, v in keys.items() if k.startswith("env.")})
    env.update(extra_env)
    r = bgproc.run_background(cmd, cwd=game, env=env, timeout=900, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
    shutil.rmtree(game, ignore_errors=True)
    if not log.exists():
        print(r.stdout[-1500:])
        return None
    return log


def means(log, skip):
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
    rows = rows[skip:]
    if not rows:
        return None
    # (the pass columns were `#g_l_terrain`; since the sampled-timestamp rework they are `#gp_terrain`)
    tk = "#gp_terrain" if "#gp_terrain" in names else "#g_l_terrain"
    col = lambda k:statistics.fmean(r[1].get(k, 0.0) for r in rows)  # noqa: E731
    med = lambda k: statistics.median(r[1].get(k, 0.0) for r in rows)  # noqa: E731
    return {"frames": len(rows), "terrain": col(tk) / 1000.0, "terrain_med": med(tk) / 1000.0, "gpu": col("#gpu_us") / 1000.0}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(s.ROOT / "target" / "release" / "mc-client.exe"))
    ap.add_argument("--rounds", type=int, default=3)
    ap.add_argument("--frames", type=int, default=600)
    ap.add_argument("--skip", type=int, default=150, help="frames dropped at the start (the terrain appears and the caches fill)")
    ap.add_argument("--sizes", default="1920x1080,3840x2160")
    ap.add_argument("--var", default="MC_GFX_VK_SOLID_SPLIT", help="the environment variable that switches the feature")
    ap.add_argument("--a", default="off", help="the setting A (the variable is unset for the value 'unset')")
    ap.add_argument("--b", default="on", help="the setting B")
    ap.add_argument("--wait", action="store_true", help="wait (up to 15 min per run) until no other game client runs; default: measure anyway and say so (the user may be playing)")
    ap.add_argument("--env", action="append", default=[], help="NAME=value for the client")
    ap.add_argument("scenes", nargs="+")
    a = ap.parse_args()
    extra = dict(e.split("=", 1) for e in a.env)
    res = {}
    for rnd in range(a.rounds):
        for name in a.scenes:
            for size in a.sizes.split(","):
                w, h = (int(v) for v in size.split("x"))
                order = [a.a, a.b] if rnd % 2 == 0 else [a.b, a.a]
                for setting in order:
                    tag = f"ss-{size}-{setting}-{rnd}"
                    waited = gb.wait_idle(900 if a.wait else 0)
                    if waited:
                        print(f"{name} {tag}: waited {waited} s for another client to finish" if waited > 0 else f"{name} {tag}: another client still runs, measured anyway", flush=True)
                    log = run_scene(name, a.exe, (w, h), None if setting == "unset" else setting, tag, a.frames, extra, a.var)
                    m = means(log, a.skip) if log else None
                    if m is None:
                        print(f"{name} {tag}: no result", flush=True)
                        continue
                    res.setdefault((name, size, setting), []).append(m)
                    print(f"{name} {tag}: {m['frames']} frames, terrain {m['terrain']:.3f} ms (median {m['terrain_med']:.3f}), frame gpu {m['gpu']:.3f} ms", flush=True)
                    time.sleep(1)
    print()
    print(f"{'scene':14} {'size':10} {'mode':5} {'terrain mean':>12} {'terrain med':>11} {'frame gpu ms':>13}   per-round terrain mean ms")
    for (name, size, setting), ms in sorted(res.items()):
        print(f"{name:14} {size:10} {setting:5} {statistics.median(m['terrain'] for m in ms):12.3f} {statistics.median(m['terrain_med'] for m in ms):11.3f} {statistics.median(m['gpu'] for m in ms):13.3f}   "
              + " ".join(f"{m['terrain']:.3f}" for m in ms))
    print()
    for name in a.scenes:
        for size in a.sizes.split(","):
            off, on = res.get((name, size, a.a)), res.get((name, size, a.b))
            if off and on:
                o, n = statistics.median(m["terrain"] for m in off), statistics.median(m["terrain"] for m in on)
                om, nm = statistics.median(m["terrain_med"] for m in off), statistics.median(m["terrain_med"] for m in on)
                print(f"{name:14} {size:10} terrain mean {o:.3f} -> {n:.3f} ms ({(n / o - 1) * 100:+.1f} %), median {om:.3f} -> {nm:.3f} ms ({(nm / om - 1) * 100:+.1f} %)" if o and om else f"{name} {size}: no terrain time")


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    main()
