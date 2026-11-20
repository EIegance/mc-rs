"""lodload_run.py: the LOD load-in rig (lod-loadin): the real game on a copy of the bench world80, default LOD settings, one fixed camera, a join
(few warm ticks) with pictures at chosen game ticks, and the time-to-detailed from the `[lod-ttd]` lines (MC_LOD_LOG). Runs through the PC gate (bgproc, MC_NO_FOCUS=1).

    python -I tools/scripts/lodload_run.py run --exe EXE --tag base --spot plains --view 12 [--cold] [--shots 100,240,440] [--ticks 1500] [--y 120]
Game folder (and its LOD cache, kept between runs; `--cold` wipes it first): D:/mc-offload/scratch/agent-a3d4d3468ec7db7d8/game-<spot>. Pictures:
OUT/<tag>-<spot>-rd<view>-t<tick>.png, log OUT/<tag>-<spot>-rd<view>.log, numbers on stdout (and OUT/numbers.txt).
"""
import argparse
import os
import re
import shutil
import site
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.append(site.getusersitepackages())
sys.path.insert(0, str(HERE))
SCR = Path("D:/mc-offload/scratch/agent-a3d4d3468ec7db7d8")
os.environ.setdefault("MC_CI_DIR", str(SCR / "work"))
os.environ.setdefault("MC_SEAM_DIR", str(SCR / "work"))
import chunk_insert_bench as cb  # noqa: E402
import lod_seam_shots as ls  # noqa: E402
import perf_bench as pb  # noqa: E402
import rig_creative  # noqa: E402
import setup_reference as s  # noqa: E402

SRC_WORLD = Path("D:/mc-offload/scratch/stress/rdx/world80")
OUT = Path(os.environ.get("MC_LODLOAD_OUT", "U:/mcwt/reports/lod-loadin-shots"))
SETTLE = ls.SETTLE
SPOTS = {
    "plains": (232.0, 648.0, -90.0),
    "village": (143.9, 1330.9, 135.0),
    "taiga": (-280.0, 1288.0, 90.0),
}


def rows(text):
    out = []
    for line in text.splitlines():
        if not line.startswith("[lod-ttd] "):
            continue
        f = line.split()
        try:
            out.append({f[i]: int(f[i + 1]) for i in range(1, len(f) - 1, 2)})
        except ValueError:
            pass
    return out


def ttd(rs):
    """Ticks (the log's `age`, game ticks since joining) until the view is settled: first row from which view_waiting, fallback_view are 0 and stay 0."""
    last_bad = None
    for r in rs:
        if r.get("view_waiting", 0) > 0 or r.get("fallback_view", 0) > 0:
            last_bad = r["age"]
    first = rs[0]["age"] if rs else 0
    return (last_bad if last_bad is not None else first), len(rs)


def run(a):
    x, z, yaw = SPOTS[a.spot]
    if a.x is not None:
        x, z = a.x, a.z
    if a.yaw is not None:
        yaw = a.yaw
    import lod_spots as sp
    an = sp.Anvil(SRC_WORLD)
    top = max((an.collide_top(int(x) + dx, int(z) + dz) or 0) for dx in (-1, 0, 1) for dz in (-1, 0, 1))
    y = max(a.y, float(top + 3))
    g = SCR / f"game-{a.spot}"
    pb.write_options(g, {"viewDistance": "0", "hideGui": "true"})
    for name in ("rust-extensions.txt", "rust-extensions.txt.old", "rust-graphics.txt.old"):
        (g / name).unlink(missing_ok=True)
    if a.cold:
        shutil.rmtree(g / "lodcache", ignore_errors=True)
    save = g / "saves" / "survey"
    if not save.exists():
        shutil.copytree(SRC_WORLD, save)
        (save / "session.lock").unlink(missing_ok=True)
        rig_creative.creative_world(save)
        (save / "lod-world-id.txt").write_text("loadin-" + a.spot + "\n" + "%016x\n" % 0x5EA11C0DE, encoding="utf-8")
    (g / "rust-graphics.txt").write_text(f"renderer=vulkan\nrender_distance={a.view}\nlod=on\n", encoding="utf-8")
    shots = [int(t) for t in a.shots.split(",") if t]
    spec = SCR / "work" / f"spec-{a.tag}-{a.spot}-{a.view}.txt"
    spec.parent.mkdir(parents=True, exist_ok=True)
    # (warm = the stand; the run ends warm ticks after the join: it must cover the last picture and the ttd window)
    spec.write_text(ls.spec_text(x, y, z, a.ticks, yaw, a.pitch, fly=a.fly, speed=a.speed, flyyaw=yaw, extra={"daytime": 6000, "clear": 1, "tail": 0}))
    OUT.mkdir(parents=True, exist_ok=True)
    plan = [(t, OUT / f"{a.tag}-{a.spot}-rd{a.view}-t{t:04d}.png") for t in shots]
    for _, f in plan:
        f.unlink(missing_ok=True)
    env = dict(os.environ, MC_BENCH_SPEC=str(spec), MC_NO_FOCUS="1", MC_INTEGRATED_VIEW=str(a.view), MC_LOD_LOG="1",
               MC_SHOT_AGES=",".join(f"{t}:{f}" for t, f in plan), **dict(k.split("=", 1) for k in cb.GFX))
    for kv in a.env:
        k, v = kv.split("=", 1)
        env[k] = v
    cmd = [str(a.exe), "--jar", str(s.GAME / "client.jar"), "--gameDir", str(g), "--integrated", str(save), "--graphics", str(g / "rust-graphics.txt"),
           "--username", "Bench", "--no-tips", "--width", str(a.width), "--height", str(a.height)]
    log = OUT / f"{a.tag}-{a.spot}-rd{a.view}.log"
    cb.run_client(cmd, env, log, g, a.timeout)
    rs = rows(log.read_text(errors="replace"))
    t, n = ttd(rs)
    made = sum(f.exists() for _, f in plan)
    line = f"{a.tag} {a.spot} rd{a.view} {'cold' if a.cold else 'warm'}: ttd_age {t} ticks ({t / 20:.0f} s) rows {n} pictures {made}/{len(plan)} camera ({x},{y},{z})"
    if rs:
        for r in rs[:: max(1, len(rs) // 12)]:
            line += f"\n   age {r['age']:5} wanted {r['wanted']} waiting {r['waiting']} queued {r['queued']} resident {r['resident']} view_waiting {r['view_waiting']} fb_leaves {r['fallback_leaves']} fb_view {r['fallback_view']}"
    print(line, flush=True)
    with open(OUT / "numbers.txt", "a", encoding="utf-8") as fh:
        fh.write(line + "\n")


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    p = sub.add_parser("run")
    p.add_argument("--exe", required=True, type=Path)
    p.add_argument("--tag", required=True)
    p.add_argument("--spot", default="plains", choices=list(SPOTS))
    p.add_argument("--view", type=int, default=12)
    p.add_argument("--y", type=float, default=120.0)
    p.add_argument("--pitch", type=float, default=6.0)
    p.add_argument("--yaw", type=float)
    p.add_argument("--x", type=float)
    p.add_argument("--z", type=float)
    p.add_argument("--cold", action="store_true")
    p.add_argument("--fly", type=int, default=0)  # (ticks of flight after the --ticks stand; the pictures are taken at game ticks as in --shots)
    p.add_argument("--speed", type=float, default=1.2)
    p.add_argument("--shots", default="100,240,440")
    p.add_argument("--ticks", type=int, default=1200)
    p.add_argument("--env", action="append", default=[])
    p.add_argument("--width", type=int, default=1920)
    p.add_argument("--height", type=int, default=1080)
    p.add_argument("--timeout", type=int, default=1500)
    p.set_defaults(fn=run)
    a = ap.parse_args()
    a.fn(a)


if __name__ == "__main__":
    import bgproc  # noqa: E402,F401
    main()
