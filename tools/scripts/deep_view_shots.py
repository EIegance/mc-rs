"""Screenshots of the Deep's fog edge and of a hole down into the Deep (DEEP-FOG-EDGE, DEEP-HOLE-VIEW; docs/decisions/pending/deep-render.md).

    python -I tools/scripts/deep_view_shots.py --exe EXE --world WORLD_DIR --out DIR [--shaft X,Z,SURFACE] [--render-distance 12]

WORLD_DIR is the world `crates/mc-server/tests/deep_view_scene.rs` wrote (`WG_DV_SCENE_DIR`; it prints the shaft's coordinates). For every
picture one client run, through the bench path (`MC_BENCH_SPEC`: the eye pinned, a look given by `yaw` / `pitch`), on the PC's GPU in the background (bgproc: no
focus), once with `MC_DEEP_VIEW=0` (before: the original look of a Deep world) and once without (after). Pictures: `hole-before|after.png` (60 blocks over
the shaft, looking down into it), `fog-<y>-before|after.png` (down the tunnel from its end at eye height y).
"""
import argparse
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402
import perf_bench as pb  # noqa: E402
import setup_reference as s  # noqa: E402

SETTLE = 40


def run_one(a, name, env_extra, x, y, z, yaw, pitch, label):
    game = pb.WORK / f"game-dv-{label}"
    if game.exists():
        shutil.rmtree(game)
    pb.write_options(game, {"viewDistance": "0"})
    shutil.copytree(a.world, game / "saves" / "dv")
    (game / "rust-graphics.txt").write_text(f"renderer=vulkan\nrender_distance={a.render_distance}\nclient_relight=off\nterrain_path=native\n", encoding="utf-8")
    warm = a.warm
    spec = pb.WORK / f"spec-dv-{label}.txt"
    spec.write_text(f"x={x}\ny={y}\nz={z}\nyaw={yaw}\npitch={pitch}\nwarm={warm}\nspin=0\nfly=0\ntail=80\nmode=bench\n")
    shot = Path(a.out) / f"{name}.png"
    shot.parent.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, MC_BENCH_SPEC=str(spec), MC_NO_FOCUS="1", MC_INTEGRATED_VIEW=str(min(15, a.render_distance)),
               MC_SHOT_AGES=f"{SETTLE + warm + 30}:{shot}", **env_extra)
    cmd = [a.exe, "--jar", str(s.GAME / "client.jar"), "--gameDir", str(game), "--integrated", str(game / "saves" / "dv"),
           "--graphics", str(game / "rust-graphics.txt"), "--username", "Shot", "--no-tips", "--width", str(a.width), "--height", str(a.height)]
    log = Path(a.out) / f"{name}.log"
    proc = None
    try:
        with open(log, "w", encoding="utf-8") as lf:
            proc = bgproc.popen_background(cmd, cwd=game, env=env, stdout=lf, stderr=subprocess.STDOUT)
            proc.wait(timeout=a.timeout)
    finally:
        if proc is not None and proc.poll() is None:
            proc.kill()
            proc.wait()
        shutil.rmtree(game, ignore_errors=True)
    print(name, "ok" if shot.exists() else "NO PICTURE", flush=True)
    return shot.exists()


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--exe", required=True)
    ap.add_argument("--world", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--shaft", default="104,40,70", help="X,Z,SURFACE of the shaft (the scene's printout)")
    ap.add_argument("--tunnel-z", type=float, default=8.5)
    ap.add_argument("--render-distance", type=int, default=12)
    ap.add_argument("--width", type=int, default=1280)
    ap.add_argument("--height", type=int, default=720)
    ap.add_argument("--warm", type=int, default=500)
    ap.add_argument("--timeout", type=int, default=600)
    ap.add_argument("--only", default="", help="a substring of the picture names to make")
    ap.add_argument("--at", action="append", default=[], help="an extra picture NAME:X:Y:Z:YAW:PITCH[:ENV=V] (instead of the standard ones)")
    a = ap.parse_args()
    hx, hz, top = (float(v) for v in a.shaft.split(","))
    jobs = []
    for side, env in (("before", {"MC_DEEP_VIEW": "0"}), ("after", {})):
        # 60 blocks over the surface, 24 blocks north of the shaft, looking at it (atan(60 / 24) = 68 degrees down)
        jobs.append((f"hole-{side}", env, hx + 0.5, top + 60.0, hz + 0.5 - 24.0, 0.0, 68.0))
        for y in (-95.0, -99.9, -100.1):
            jobs.append((f"fog{int(abs(y) * 10)}-{side}", env, -6.5, y, a.tunnel_z, -90.0, 0.0))
    if a.at:
        jobs = []
        for spec in a.at:
            f = spec.split(":")
            jobs.append((f[0], dict(kv.split("=", 1) for kv in f[6:]), *(float(v) for v in f[1:6])))
    ok = True
    for i, (name, env, x, y, z, yaw, pitch) in enumerate(jobs):
        if a.only and a.only not in name:
            continue
        ok &= run_one(a, name, env, x, y, z, yaw, pitch, f"{i}")
        time.sleep(1)
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
