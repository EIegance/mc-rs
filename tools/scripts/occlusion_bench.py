"""The GPU bench of `vk_gpu_occlusion` (two-phase occlusion culling of the opaque terrain): off against on, same scene, same render distance.

    python -I tools/scripts/occlusion_bench.py [--exe EXE] [--rounds 3] [--frames 600] [--rds 12,16,24,32] [--size 1920x1080] SCENE...

Each run is a screens scene drawn offscreen (`MC_SCENE_FBO=1`) with `--screenshot --frames N`, `MC_GPU_TIMER=1`, `MC_GPU_PASS=1`, `MC_FRAME_LOG` and
`MC_VK_TERRAIN_LOG=1`. The table has, per scene, render distance and setting: the whole frame's GPU time (`#gpu_us`), the opaque terrain pass' (`#g_l_terrain`),
the wall-clock frame (mean fps, p99 frame ms) and what the culling did (sections drawn first / candidates / candidates found hidden, share of quads hidden, from
the terrain log). Means are over the frames after `--skip`; a setting's figure is the median over the rounds, and the rounds alternate the order (A/B, B/A).
The setting is `MC_VK_TERRAIN_OCCLUSION=0|1` (`1` = the product's Auto: on while it hides enough) or `always` with `--always`.
"""
import argparse
import os
import re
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


def run_scene(name, exe, size, rd, setting, tag, frames, extra_env):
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
    env = {**os.environ, "MC_NO_FOCUS": "1", "MC_SCENE_FBO": "1", "MC_GFX_RENDERER": "vulkan", "MC_GPU_TIMER": "1", "MC_GPU_PASS": "1", "MC_FRAME_LOG": str(log),
           "MC_VK_TERRAIN_LOG": "1", "MC_GFX_RENDER_DISTANCE": str(rd), "MC_VK_TERRAIN_OCCLUSION": setting}
    env.update({k[4:]: v for k, v in keys.items() if k.startswith("env.")})
    env.update(extra_env)
    r = bgproc.run_background(cmd, cwd=game, env=env, timeout=900, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
    shutil.rmtree(game, ignore_errors=True)
    if not log.exists():
        print(r.stdout[-1500:])
        return None, ""
    return log, r.stdout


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
    col = lambda k: statistics.fmean(r[1].get(k, 0.0) for r in rows)  # noqa: E731
    walls = sorted(r[0] for r in rows)
    return {
        "frames": len(rows),
        "gpu": col("#gpu_us") / 1000.0,
        "terrain": col("#g_l_terrain") / 1000.0,
        "fps": 1000.0 / statistics.fmean(walls),
        "p99": walls[int((len(walls) - 1) * 0.99)],
    }


def occ_figures(stdout):
    """The last `[terrain-log] occlusion` line: sections drawn first / candidates / visible of the last result, and the hidden share of quads."""
    last = None
    for l in stdout.splitlines():
        if "[terrain-log] occlusion" in l:
            last = l
    if last is None:
        return None
    g = lambda k: int(re.search(rf"{k}: (\d+)", last).group(1))  # noqa: E731
    share = float(re.search(r"hidden ([\d.]+) %", last).group(1))
    on = "on: true" in last
    return {"first": g("last_first"), "cand": g("last_candidates"), "vis": g("last_visible"), "share": share, "on": on}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(s.ROOT / "target" / "release" / "mc-client.exe"))
    ap.add_argument("--rounds", type=int, default=3)
    ap.add_argument("--frames", type=int, default=600)
    ap.add_argument("--skip", type=int, default=200, help="frames dropped at the start (the terrain appears, the culling's flags are made)")
    ap.add_argument("--rds", default="12,16,24,32", help="render distances in chunks")
    ap.add_argument("--size", default="1920x1080")
    ap.add_argument("--always", action="store_true", help="the 'on' setting is MC_VK_TERRAIN_OCCLUSION=always (no self-disable)")
    ap.add_argument("--wait", action="store_true", help="wait (up to 15 min per run) until no other game client runs; default: measure anyway and say so")
    ap.add_argument("--env", action="append", default=[], help="NAME=value for the client")
    ap.add_argument("scenes", nargs="+")
    a = ap.parse_args()
    extra = dict(e.split("=", 1) for e in a.env)
    w, h = (int(v) for v in a.size.split("x"))
    on_value = "always" if a.always else "1"
    res, figs = {}, {}
    for rnd in range(a.rounds):
        for name in a.scenes:
            for rd in (int(v) for v in a.rds.split(",")):
                order = ["0", on_value] if rnd % 2 == 0 else [on_value, "0"]
                for setting in order:
                    tag = f"occ-rd{rd}-{'off' if setting == '0' else 'on'}-{rnd}"
                    waited = gb.wait_idle(900 if a.wait else 0)
                    if waited:
                        print(f"{name} {tag}: waited {waited} s for another client to finish" if waited > 0 else f"{name} {tag}: another client still runs, measured anyway", flush=True)
                    log, out = run_scene(name, a.exe, (w, h), rd, setting, tag, a.frames, extra)
                    m = means(log, a.skip) if log else None
                    if m is None:
                        print(f"{name} {tag}: no result", flush=True)
                        continue
                    key = (name, rd, "off" if setting == "0" else "on")
                    res.setdefault(key, []).append(m)
                    if setting != "0":
                        f = occ_figures(out)
                        if f:
                            figs.setdefault(key, []).append(f)
                    print(f"{name} {tag}: {m['frames']} frames, gpu {m['gpu']:.3f} ms, terrain pass {m['terrain']:.3f} ms, {m['fps']:.0f} fps, p99 {m['p99']:.2f} ms", flush=True)
                    time.sleep(1)
    print()
    print(f"| scene | RD | culling | GPU frame ms | terrain pass ms | fps | p99 ms | drawn first / candidates / hidden (sections) | quads hidden |")
    print("|---|---|---|---|---|---|---|---|---|")
    for (name, rd, setting), ms in sorted(res.items()):
        med = lambda k: statistics.median(m[k] for m in ms)  # noqa: E731
        f = figs.get((name, rd, setting))
        occ = ""
        share = ""
        if f:
            last = f[-1]
            occ = f"{last['first']} / {last['cand']} / {last['cand'] - last['vis']}" + ("" if last["on"] else " (self-disabled)")
            share = f"{last['share']:.0f} %"
        print(f"| {name} | {rd} | {setting} | {med('gpu'):.3f} | {med('terrain'):.3f} | {med('fps'):.0f} | {med('p99'):.2f} | {occ} | {share} |")
    print()
    for name in a.scenes:
        for rd in (int(v) for v in a.rds.split(",")):
            off, on = res.get((name, rd, "off")), res.get((name, rd, "on"))
            if off and on:
                o, n = statistics.median(m["gpu"] for m in off), statistics.median(m["gpu"] for m in on)
                print(f"{name} RD {rd}: frame GPU {o:.3f} -> {n:.3f} ms ({(n / o - 1) * 100:+.1f} %)" if o else f"{name} RD {rd}: no GPU time")


if __name__ == "__main__":
    main()
