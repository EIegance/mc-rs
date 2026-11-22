"""gpucost_survey.py - GPU ms per pass in three scenes (forest, village, plains) at a stand-in resolution, A/B interleaved (branch gpu-cost-1).

    python -I tools/scripts/gpucost_survey.py gen --exe EXE --scenes forest,village,plains
    python -I tools/scripts/gpucost_survey.py run --run A@EXE@key=val,.. --run B@EXE2@.. [--scenes ..] [--views 12,32] [--size 2560x1440] [--rounds 3] [--passes]
                                                  [--env K=V] [--shots DIR]

Scenes are the screens-harness coordinates (seed, eye, aim), a bench path standing still (`--still`, a fixed camera: pictures compare pixel by pixel) or looking round.
Each side runs the client with `MC_GPU_TIMER=1` (frame GPU time and the GP-0 pass columns `#gp_*`), with `--passes` also `MC_GPU_PASS=1` (`#g_<lap>` columns: sky, clouds,
terrain, entities, particles, water, hand, GUI laps; extra flushes, so use it for the breakdown only). Sides interleave (round, scene, view, side).
Exclusive PC bench (bgproc.mark_bench). Work dir: D:/mc-offload/scratch/agent-ad17e4edccceef087.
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
ROOT = Path(os.environ.get("GPUCOST_DIR", "D:/mc-offload/scratch/agent-addf8867473ffc759/gs"))
os.environ.setdefault("MC_CI_DIR", str(ROOT / "ci"))
os.environ.setdefault("MC_SEAM_DIR", str(ROOT / "ci"))
import chunk_insert_bench as cb  # noqa: E402
import perf_bench as pb  # noqa: E402
import setup_reference as s  # noqa: E402

# name: (seed, x, y, z, yaw, pitch) - tools/screens/scenes forest.txt, sod9_village.txt (sg_village), plains.txt
SCENES = {
    "forest": (13, 60.5, 75.0, 136.5, 0.0, 15.0),
    "village": (60, 179.5, 71.62, 0.5, 30.0, 10.0),
    "plains": (13, 156.5, 71.0, 300.5, 180.0, 8.0),
    "river": (13, 128.5, 66.0, 230.5, 0.0, 30.0),
    "mountains": (25, -248.5, 84.0, 275.5, 170.0, 0.0),
}


def _other_clients():
    """Other agents' game clients (the user's installed game, `U:/Minecraft 1.6.4 RS`, idles in the tray and is not waited for; its load is noted)."""
    try:
        out = subprocess.run(["wmic", "process", "where", "name='mc-client.exe'", "get", "ExecutablePath"], capture_output=True, text=True, timeout=30).stdout
    except Exception:  # noqa: BLE001
        return 0
    return sum(1 for l in out.splitlines() if l.strip().lower().endswith("mc-client.exe") and "minecraft 1.6.4 rs" not in l.lower())


cb.clients_running = _other_clients
PASSES = ["#gp_terrain", "#gp_lod", "#gp_water", "#gp_ent", "#gp_part"]
QUADS = ["#lod_res_quads", "#lod_drawn_quads", "#lod_all_quads"]


def world_dir(scene):
    return ROOT / "worlds" / scene


def gen(a):
    import lod_seam_shots as ss  # noqa: F401
    for name in a.scenes.split(","):
        seed, x, y, z, yaw, pitch = SCENES[name]
        wd = world_dir(name)
        game = ROOT / f"gen-{name}"
        shutil.rmtree(game, ignore_errors=True)
        pb.write_options(game, {"viewDistance": "0"})
        res = ROOT / "results"
        res.mkdir(parents=True, exist_ok=True)
        sp = ROOT / f"spec-gen-{name}.txt"
        sp.write_text(cb.spec(x, y, z, 60))
        log = res / f"gen0-{name}.log"
        cb.run_client(cb.client_cmd(a.exe, game) + ["--open", f"new:{seed}"], cb.env_for(sp, res / "gen0.frames", 4, ["MC_INTEGRATED_VIEW=4"]), log, game, 300)
        saves = list((game / "saves").glob("Preview*"))
        if not saves:
            raise SystemExit("no preview save: " + log.read_text(errors="replace")[-1500:])
        save = game / "saves" / "bench"
        shutil.copytree(saves[0], save)
        sp.write_text(cb.spec(x, y, z, a.warm))
        log = res / f"gen1-{name}.log"
        t = time.time()
        cb.run_client(cb.client_cmd(a.exe, game) + ["--integrated", str(save)], cb.env_for(sp, res / "gen1.frames", 32, ["MC_INTEGRATED_VIEW=32"]), log, game, 3600)
        n = sum(1 for _ in (save / "region").glob("*.mca"))
        print(f"{name}: seed {seed}, {n} region files, {time.time() - t:.0f} s", flush=True)
        shutil.rmtree(wd, ignore_errors=True)
        wd.parent.mkdir(parents=True, exist_ok=True)
        shutil.copytree(save, wd)
        shutil.rmtree(game, ignore_errors=True)


def parse_run(text):
    parts = text.split("@", 2)
    keys = dict(kv.split("=", 1) for kv in (parts[2].split(",") if len(parts) > 2 and parts[2] else []))
    return parts[0], parts[1], keys


def one(a, label, exe, keys, scene, view, rnd, shot=None):
    import lod_seam_shots as ss
    seed, x, y, z, yaw, pitch = SCENES[scene]
    cb.WORLD = world_dir(scene)
    g = ROOT / f"game-{label}-{scene}-{view}"  # the LOD cache of this folder is kept between rounds (the warm of the first run fills it)
    pb.write_options(g, {"viewDistance": "0"})
    ss.fresh_world(g)
    gfx = {"renderer": "vulkan", "render_distance": str(view), "lod_distance": str(min(256, view + 24)), "client_relight": "off", "terrain_path": "native"}
    gfx.update({k: v for k, v in keys.items() if not k.startswith("env.")})
    (g / "rust-graphics.txt").write_text("".join(f"{k}={v}\n" for k, v in gfx.items()), encoding="utf-8")
    spec = ROOT / f"spec-{label}-{scene}-{view}.txt"
    body = f"x={x}\ny={y}\nz={z}\nyaw={yaw}\npitch={pitch}\nwarm={a.warm}\nspin={a.spin if a.spin_mode else 0}\nfly=0\ntail={0 if a.spin_mode else a.spin}\ndaytime=6000\nclear=1\n"
    spec.write_text(body)
    frames = ROOT / "results" / f"{label}-{scene}-{view}-{rnd}.frames"
    frames.parent.mkdir(parents=True, exist_ok=True)
    frames.unlink(missing_ok=True)
    w, h = a.size
    extra = [f"MC_INTEGRATED_VIEW={view}", "MC_GPU_TIMER=1"]
    if a.passes:
        extra.append("MC_GPU_PASS=1")
    env = cb.env_for(spec, frames, view, extra)
    env.update(dict(kv.split("=", 1) for kv in a.env))
    env.update({k[4:]: v.replace(";", ",") for k, v in keys.items() if k.startswith("env.")})  # a side's own environment: env.NAME=value (commas separate keys, so no commas in values)
    cmd = [exe, "--jar", str(s.GAME / "client.jar"), "--gameDir", str(g), "--integrated", str(g / "saves" / "bench"), "--graphics", str(g / "rust-graphics.txt"),
           "--username", "Bench", "--no-tips", "--width", str(w), "--height", str(h)]
    cb.run_client(cmd, env, ROOT / "results" / f"{label}-{scene}-{view}-{rnd}.log", g, a.timeout)
    if not frames.exists():
        print(f"  {label} {scene} rd{view}: no frame log")
        return None
    rows = [(wall, c) for wall, c in cb.read_frames(frames) if a.warm <= c.get("#bt", 0) <= a.warm + a.spin]
    if len(rows) < 30:
        print(f"  {label} {scene} rd{view}: only {len(rows)} frames in the window")
        return None
    col = lambda k: [c.get(k, 0.0) / 1000.0 for _, c in rows if k in c]  # noqa: E731
    r = {"frames": len(rows), "gpu_p50": cb.q(col("#gpu_us"), 0.5), "wall_p50": cb.q([w_ for w_, _ in rows], 0.5)}
    for k in PASSES + QUADS:
        r[k] = cb.q(col(k), 0.5)
    r["rest"] = max(0.0, r["gpu_p50"] - sum(r[k] for k in PASSES))
    r["drawn"] = cb.q([c.get("#terrain_drawn", 0.0) for _, c in rows], 0.5)
    names = {k for _, c in rows for k in c if k.startswith("#g_")}
    for k in sorted(names):
        r[k] = cb.q(col(k), 0.5)
    return r


def run(a):
    sizes = a.size.split(",")
    for sz in sizes:
        a.size = sz
        run1(a)


def run1(a):
    a.size = tuple(int(v) for v in a.size.split("x"))
    a.spin_mode = not a.still
    sides = [parse_run(t) for t in a.run]
    out = {}
    for rnd in range(a.rounds):
        for scene in a.scenes.split(","):
            for view in map(int, a.views.split(",")):
                for label, exe, keys in sides:
                    cb.wait_idle(120)
                    r = one(a, label, exe, keys, scene, view, rnd)
                    if r:
                        out.setdefault((label, scene, view), []).append(r)
                        print(f"  r{rnd} {scene:8} rd{view:2d} {label:8} gpu {r['gpu_p50']:6.2f} wall {r['wall_p50']:6.2f} " + " ".join(f"{k[4:]} {r[k]:.3f}" for k in PASSES[:2]) + f" quads res {r['#lod_res_quads'] / 1e3:.2f}M drawn {r['#lod_drawn_quads'] / 1e3:.2f}M all {r['#lod_all_quads'] / 1e3:.2f}M", flush=True)
    print(f"\nmedians over {a.rounds} round(s), {a.size[0]}x{a.size[1]}, GPU ms")
    print(f"{'scene':8} {'rd':>3} {'side':8} {'gpu':>7} {'terrain':>8} {'lod':>6} {'water':>6} {'ent':>6} {'part':>6} {'rest':>6}  rounds(gpu)")
    summary = {}
    for (label, scene, view), rs in sorted(out.items(), key=lambda kv: (kv[0][1], kv[0][2], kv[0][0])):
        m = lambda k: statistics.median(r[k] for r in rs)  # noqa: E731
        print(f"{scene:8} {view:3d} {label:8} {m('gpu_p50'):7.3f} {m('#gp_terrain'):8.3f} {m('#gp_lod'):6.3f} {m('#gp_water'):6.3f} {m('#gp_ent'):6.3f} {m('#gp_part'):6.3f} {m('rest'):6.3f} q {m('#lod_res_quads') / 1e3:6.2f}M {m('#lod_drawn_quads') / 1e3:5.2f}M {m('#lod_all_quads') / 1e3:5.2f}M lod-rounds "
              + " ".join(f"{r['#gp_lod']:.3f}" for r in rs))
        summary[f"{label}/{scene}/{view}"] = {k: m(k) for k in rs[0] if isinstance(rs[0][k], float) and all(k in r for r in rs)}
    if a.passes:
        for (label, scene, view), rs in sorted(out.items(), key=lambda kv: (kv[0][1], kv[0][2], kv[0][0])):
            ks = [k for k in rs[0] if k.startswith("#g_")]
            print(f"  {scene} rd{view} {label} laps: " + " ".join(f"{k[3:]} {statistics.median(r.get(k, 0.0) for r in rs):.3f}" for k in ks if statistics.median(r.get(k, 0.0) for r in rs) >= 0.02))
    res = ROOT / "results" / f"lodgpu-{a.size[0]}x{a.size[1]}-{time.strftime('%Y%m%d-%H%M%S')}.json"
    res.write_text(json.dumps(summary, indent=1), encoding="utf-8")
    print("results:", res)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    g = sub.add_parser("gen")
    g.add_argument("--exe", required=True)
    g.add_argument("--scenes", default="forest,village,plains")
    g.add_argument("--warm", type=int, default=1800)
    r = sub.add_parser("run")
    r.add_argument("--run", action="append", required=True)
    r.add_argument("--scenes", default="forest,village,plains")
    r.add_argument("--views", default="12,32")
    r.add_argument("--size", default="2560x1440")
    r.add_argument("--keep-quads", action="store_true")
    r.add_argument("--rounds", type=int, default=3)
    r.add_argument("--warm", type=int, default=900)
    r.add_argument("--spin", type=int, default=400)
    r.add_argument("--still", action="store_true")
    r.add_argument("--passes", action="store_true")
    r.add_argument("--timeout", type=int, default=1800)
    r.add_argument("--env", action="append", default=[])
    a = ap.parse_args()
    gen(a) if a.cmd == "gen" else run(a)


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()
    main()
