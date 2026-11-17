"""Screenshots of the built-in ruins (STRUCTURES-1, docs/extensions/worldgen/STRUCTURES-1.md).

    python -I tools/scripts/ruins_shots.py --exe mc-client.exe --serve mc_serve.exe --out DIR --work DIR \
        --at NAME:X:Y:Z:YAW:PITCH [--at ...] [--seed 20261112] [--render-distance 10]

Makes the world once with the cross-built dedicated server (`server.properties`: the seed, worldgen on, the tall height, surface and deep
ruins on; stopped once it says Done), then one background client run per picture through the bench path (`MC_BENCH_SPEC`: the eye pinned
at X Y Z looking along YAW / PITCH) on the PC's GPU (bgproc: no focus), `MC_SHOT_AGES` taking the picture. The sites of a seed come from
the test `the_doc_seed_has_every_ruin_near_the_origin` (`--nocapture`).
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


def make_world(a, world):
    files = world.parent / "files"
    files.mkdir(parents=True, exist_ok=True)
    (files / "server.properties").write_text(
        f"level-seed={a.seed}\nserver-ip=127.0.0.1\nserver-port={a.port}\nonline-mode=false\nworldgen=true\nworldgen-preset=vanilla\n"
        "worldgen-height=tall\nsurface-ruins=true\ndeep-ruins=true\nview-distance=4\nspawn-monsters=false\n",
        encoding="utf-8",
    )
    log = world.parent / "server.log"
    cmd = [a.serve, "--files", str(files), "--world", str(world), "--port", str(a.port), "--host", "127.0.0.1"]
    with open(log, "w", encoding="utf-8") as lf:
        proc = bgproc.popen_game(cmd, cwd=str(files), stdin=subprocess.PIPE, stdout=lf, stderr=subprocess.STDOUT)
        t = time.time()
        try:
            while time.time() - t < a.timeout:
                if proc.poll() is not None:
                    break
                if "Done" in log.read_text(encoding="utf-8", errors="replace"):
                    break
                time.sleep(1)
            if proc.poll() is None:
                proc.stdin.write(b"stop\n")
                proc.stdin.flush()
                proc.wait(timeout=120)
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait()
    if not (world / "level.dat").exists():
        print(log.read_text(encoding="utf-8", errors="replace")[-3000:])
        raise SystemExit("the server made no world")
    print("world made:", world, flush=True)


def patch_level_spawn(level_dat, x, y, z):
    """`SpawnX` / `SpawnY` / `SpawnZ` of a gzipped level.dat (int tags) set to x, y, z (as tools/scripts/screens.py does)."""
    import gzip
    raw = bytearray(gzip.decompress(Path(level_dat).read_bytes()))
    for name, v in (("SpawnX", x), ("SpawnY", y), ("SpawnZ", z)):
        key = b"\x03\x00\x06" + name.encode()
        at = raw.find(key)
        if at < 0:
            raise SystemExit(f"{level_dat}: no {name} tag")
        raw[at + len(key):at + len(key) + 4] = int(v).to_bytes(4, "big", signed=True)
    Path(level_dat).write_bytes(gzip.compress(bytes(raw)))


def run_one(a, world, name, x, y, z, yaw, pitch):
    game = Path(a.work) / f"game-{name}"
    if game.exists():
        shutil.rmtree(game)
    pb.write_options(game, {"viewDistance": "0", "gamma": "1.0"})
    shutil.copytree(world, game / "saves" / "ruins")
    # the world spawn moves to the site: the server makes the spawn area there before the player stands (a fresh chunk ring 256 blocks
    # from the spawn would not be generated in time) and a deep site has its columns before the band loads under the pinned player
    patch_level_spawn(game / "saves" / "ruins" / "level.dat", int(x), 64, int(z))
    (game / "rust-graphics.txt").write_text(f"renderer=vulkan\nrender_distance={a.render_distance}\nclient_relight=off\nterrain_path=native\n", encoding="utf-8")
    spec = game / "spec.txt"
    spec.write_text(f"x={x}\ny={y}\nz={z}\nyaw={yaw}\npitch={pitch}\nwarm={a.warm}\nspin=0\nfly=0\ntail=80\nmode=bench\n")
    shot = Path(a.out) / f"{name}.png"
    shot.parent.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, MC_BENCH_SPEC=str(spec), MC_NO_FOCUS="1", MC_INTEGRATED_VIEW=str(min(15, a.render_distance)),
               MC_SHOT_AGES=f"{SETTLE + a.warm + 30}:{shot}")
    cmd = [a.exe, "--jar", str(s.GAME / "client.jar"), "--gameDir", str(game), "--integrated", str(game / "saves" / "ruins"),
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
    ap.add_argument("--exe", required=True, help="the cross-built mc-client.exe")
    ap.add_argument("--serve", required=True, help="the cross-built mc_serve.exe (makes the world)")
    ap.add_argument("--out", required=True)
    ap.add_argument("--work", required=True, help="scratch folder (the world, one game folder per picture)")
    ap.add_argument("--seed", type=int, default=20261112)
    ap.add_argument("--port", type=int, default=25599)
    ap.add_argument("--at", action="append", default=[], help="a picture NAME:X:Y:Z:YAW:PITCH")
    ap.add_argument("--render-distance", type=int, default=10)
    ap.add_argument("--width", type=int, default=1280)
    ap.add_argument("--height", type=int, default=720)
    ap.add_argument("--warm", type=int, default=400)
    ap.add_argument("--timeout", type=int, default=600)
    a = ap.parse_args()
    world = Path(a.work) / "server" / "world"
    if not (world / "level.dat").exists():
        make_world(a, world)
    ok = True
    for spec in a.at:
        name, x, y, z, yaw, pitch = spec.split(":")
        ok &= run_one(a, world, name, float(x), float(y), float(z), float(yaw), float(pitch))
    raise SystemExit(0 if ok else 1)


if __name__ == "__main__":
    main()
