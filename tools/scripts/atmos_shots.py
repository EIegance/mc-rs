"""Screenshots of the biome atmosphere (ATM-2; docs/extensions/studio/ATM-IMPL.md section 4).

    python -I tools/scripts/atmos_shots.py --exe EXE --world WORLD_DIR --out DIR [--eye X,Y,Z] [--quality high] [--only SUBSTR]

WORLD_DIR is the world `crates/mc-server/tests/atmos_scene.rs` wrote (`WG_ATM_SCENE_DIR`; its `scene.txt` has the spawn's x,y,z, the default eye
is 2 blocks over it). For every place one client run through the bench path (`MC_BENCH_SPEC`: the eye pinned, a look given by yaw / pitch), on the PC's
GPU in the background (bgproc: no focus): `<place>-before.png` with the defaults (the atmosphere is off) and `<place>-after.png` with
`MC_GFX_BIOME_ATMOSPHERE=1`, the quality pinned (never `auto`, so the pictures do not depend on the PC's device) and `MC_ATMOS_SEED=1`.
`--at NAME:X:Y:Z:YAW:PITCH[:ENV=V...]` replaces the standard places.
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
    game = pb.WORK / f"game-atm-{label}"
    if game.exists():
        shutil.rmtree(game)
    pb.write_options(game, {"viewDistance": "0"})
    shutil.copytree(a.world, game / "saves" / "atm")
    (game / "rust-graphics.txt").write_text(
        f"renderer=vulkan\nrender_distance={a.render_distance}\nclient_relight=off\nterrain_path=native\nparticle_path=native\n", encoding="utf-8")
    warm = a.warm
    spec = pb.WORK / f"spec-atm-{label}.txt"
    spec.write_text(f"x={x}\ny={y}\nz={z}\nyaw={yaw}\npitch={pitch}\nwarm={warm}\nspin=0\nfly=0\ntail=80\nmode=bench\n")
    shot = Path(a.out) / f"{name}.png"
    shot.parent.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, MC_BENCH_SPEC=str(spec), MC_NO_FOCUS="1", MC_INTEGRATED_VIEW=str(min(15, a.render_distance)),
               MC_SHOT_AGES=f"{SETTLE + warm + 30}:{shot}", **env_extra)
    cmd = [a.exe, "--jar", str(s.GAME / "client.jar"), "--gameDir", str(game), "--integrated", str(game / "saves" / "atm"),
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
    ap.add_argument("--eye", default="", help="X,Y,Z of the eye (default: 2 blocks over scene.txt's spawn)")
    ap.add_argument("--yaw", type=float, default=0.0)
    ap.add_argument("--pitch", type=float, default=8.0)
    ap.add_argument("--quality", default="high", help="atmos_particles for the after pictures (low / medium / high)")
    ap.add_argument("--render-distance", type=int, default=12)
    ap.add_argument("--width", type=int, default=1280)
    ap.add_argument("--height", type=int, default=720)
    ap.add_argument("--warm", type=int, default=500)
    ap.add_argument("--timeout", type=int, default=600)
    ap.add_argument("--only", default="", help="a substring of the picture names to make")
    ap.add_argument("--at", action="append", default=[], help="an extra place NAME:X:Y:Z:YAW:PITCH[:ENV=V] (instead of the standard one)")
    a = ap.parse_args()
    if a.eye:
        x, y, z = (float(v) for v in a.eye.split(","))
    else:
        sx, sy, sz = (float(v) for v in (Path(a.world).parent / "scene.txt").read_text().splitlines()[0].split(","))
        x, y, z = sx + 0.5, sy + 2.0, sz + 0.5
    places = [("spawn", {}, x, y, z, a.yaw, a.pitch)]
    if a.at:
        places = []
        for spec in a.at:
            f = spec.split(":")
            places.append((f[0], dict(kv.split("=", 1) for kv in f[6:]), *(float(v) for v in f[1:6])))
    jobs = []
    for name, env, px, py, pz, yaw, pitch in places:
        jobs.append((f"{name}-before", env, px, py, pz, yaw, pitch))
        jobs.append((f"{name}-after", {"MC_GFX_BIOME_ATMOSPHERE": "1", "MC_GFX_ATMOS_PARTICLES": a.quality, "MC_ATMOS_SEED": "1", **env}, px, py, pz, yaw, pitch))
    ok = True
    for i, (name, env, px, py, pz, yaw, pitch) in enumerate(jobs):
        if a.only and a.only not in name:
            continue
        ok &= run_one(a, name, env, px, py, pz, yaw, pitch, f"{i}")
        time.sleep(1)
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
