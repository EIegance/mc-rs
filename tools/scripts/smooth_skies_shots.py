"""SMOOTH-SKIES pictures: the real game on the bench world at render distance R, one fixed camera, one picture, Smooth Skies on or off, the distant terrain on or off.

    python -I tools/scripts/smooth_skies_shots.py shot --exe mc-client.exe --tag after --rd 32 --smooth on --lod off --out U:/mcwt/reports/smooth-skies-shots/x.png
                                                  [--yaw -90] [--pitch 0] [--y 100] [--warm 1500] [--time 6000]

The bench world is the one `chunk_insert_bench.py` makes (`MC_SMOOTH_DIR`, default D:/mc-offload/scratch/agent-a765ad03eb96ffeb5/work: a `world` folder and `spawn.txt`); it is
copied fresh for every picture (same sky: day time `--time`, clear weather). Each --tag has its own game folder. The game runs through bgproc (no focus, no cursor; one PC game
session at a time, the pc_gate holds the slot).
"""
import argparse
import os
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
WORK = Path(os.environ.get("MC_SMOOTH_DIR", "D:/mc-offload/scratch/agent-a765ad03eb96ffeb5/work"))
os.environ.setdefault("MC_CI_DIR", str(WORK))
os.environ.setdefault("MC_SEAM_DIR", str(WORK))
import chunk_insert_bench as cb  # noqa: E402
import lod_seam_shots as ls  # noqa: E402
import perf_bench as pb  # noqa: E402
import setup_reference as s  # noqa: E402


def shot(a):
    exe = str(Path(a.exe).resolve())
    g = WORK / f"game-{a.tag}-{a.rd}-{a.lod}"
    pb.write_options(g, {"viewDistance": "0"})
    ls.fresh_world(g)
    gfx = ["renderer=vulkan", f"render_distance={a.rd}", f"lod={a.lod}", f"lod_distance={min(256, a.rd + 24)}", "lod_quality=balanced", "client_relight=off", "terrain_path=native", "clouds=off"]
    if a.smooth_key:
        gfx.append(f"smooth_skies={a.smooth}")
    (g / "rust-graphics.txt").write_text("\n".join(gfx) + "\n", encoding="utf-8")
    x, z = cb.spawn()
    spec = WORK / f"spec-{a.tag}-{a.rd}-{a.lod}.txt"
    spec.write_text(ls.spec_text(x + a.dx, a.y, z + a.dz, a.warm, a.yaw, a.pitch, extra={"daytime": a.time, "clear": 1}))
    out = Path(a.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.unlink(missing_ok=True)
    env = dict(os.environ, MC_BENCH_SPEC=str(spec), MC_NO_FOCUS="1", MC_INTEGRATED_VIEW=str(a.rd), MC_SHOT_AGES=f"{ls.SETTLE + a.warm - 40}:{out}", **dict(x.split("=", 1) for x in cb.GFX))
    if not a.smooth_key:
        env["MC_OPT_SMOOTH_SKIES"] = a.smooth
    cmd = [exe, "--jar", str(s.GAME / "client.jar"), "--gameDir", str(g), "--integrated", str(g / "saves" / "bench"), "--graphics", str(g / "rust-graphics.txt"),
           "--username", "Bench", "--no-tips", "--width", str(a.width), "--height", str(a.height)]
    log = WORK / f"run-{a.tag}-{out.stem}.log"
    cb.run_client(cmd, env, log, g, a.timeout)
    print("picture:", out, "exists" if out.exists() else "MISSING", "log", log)


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    p = sub.add_parser("shot")
    p.add_argument("--exe", required=True)
    p.add_argument("--tag", required=True)
    p.add_argument("--rd", type=int, required=True)
    p.add_argument("--smooth", default="on", choices=["on", "off"])
    p.add_argument("--smooth-key", action="store_true", help="write smooth_skies into rust-graphics.txt instead of MC_OPT_SMOOTH_SKIES (the baseline build has no such use)")
    p.add_argument("--lod", default="off", choices=["on", "off"])
    p.add_argument("--dx", type=float, default=0.0)
    p.add_argument("--dz", type=float, default=0.0)
    p.add_argument("--y", type=float, default=100.0)
    p.add_argument("--yaw", type=float, default=-90.0)
    p.add_argument("--pitch", type=float, default=0.0)
    p.add_argument("--time", type=int, default=6000)
    p.add_argument("--warm", type=int, default=1500)
    p.add_argument("--width", type=int, default=1920)
    p.add_argument("--height", type=int, default=1080)
    p.add_argument("--timeout", type=int, default=1500)
    p.add_argument("--out", required=True)
    p.set_defaults(fn=shot)
    a = ap.parse_args()
    a.fn(a)


if __name__ == "__main__":
    main()
