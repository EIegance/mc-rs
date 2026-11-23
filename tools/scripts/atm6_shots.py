"""Screenshots of ATM-6 (live apply of an atmosphere pack from the World Studio to a running world).

    python -I tools/scripts/atm6_shots.py --exe EXE --scene SCENE_DIR --out DIR [--render-distance 12]

SCENE_DIR is what `tools/scripts/atm6_scene.py` fetched (`crates/mc-server/tests/atm6_scene.rs`): `world` (pack A, a green haze, in its content folder),
`pack_b.mcsp` (the same pack id with a thicker orange haze) and `scene.txt`. One client run through the bench path (the eye pinned), on the PC's GPU in the
background (bgproc: no focus), the master `biome_atmosphere` on, the particles off:
  1-before.png   the world as it was joined: pack A's green haze
  2-after.png    after this script published pack B on the World Studio's admin socket (the protocol of `live.rs`: `content_publish`), no rejoin
  3-removed.png  after the pack was removed over the same socket: the game's own fog
The three shots are scheduled by game tick (`MC_SHOT_AGES`); the script publishes when the first one is on disk and removes when the second is. The client's
log (`run.log`) shows the swap (`MCRS|Content` notes, `atmosphere:` lines).
"""
import argparse
import base64
import json
import os
import shutil
import socket
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402
import perf_bench as pb  # noqa: E402
import setup_reference as s  # noqa: E402

SETTLE = 40
GAP = 300  # game ticks between two shots (15 s)


class Admin:
    """The World Studio's admin protocol (crates/mc-worldgen-config/src/admin.rs): JSON lines over 127.0.0.1."""

    def __init__(self, info_file, timeout=120):
        end = time.time() + timeout
        while not info_file.exists():
            if time.time() > end:
                raise SystemExit(f"no {info_file}: the world's admin socket did not open")
            time.sleep(0.5)
        time.sleep(0.5)
        info = json.loads(info_file.read_text())
        self.sock = socket.create_connection(("127.0.0.1", info["port"]), timeout=60)
        self.f = self.sock.makefile("rwb")
        self.n = 0
        self.call("hello", token=info["token"], versions=[1], app="atm6-shots")

    def call(self, cmd, **args):
        req = {"id": self.n, "cmd": cmd, **args}
        self.n += 1
        self.f.write((json.dumps(req) + "\n").encode())
        self.f.flush()
        reply = json.loads(self.f.readline())
        if not reply.get("ok"):
            raise SystemExit(f"{cmd}: {reply}")
        return reply


def wait_for(path, proc, timeout):
    end = time.time() + timeout
    while not path.exists():
        if proc.poll() is not None or time.time() > end:
            raise SystemExit(f"{path.name} did not appear (the client {'exited' if proc.poll() is not None else 'is too slow'})")
        time.sleep(0.2)
    time.sleep(1.0)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--exe", required=True)
    ap.add_argument("--scene", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--render-distance", type=int, default=12)
    ap.add_argument("--width", type=int, default=1280)
    ap.add_argument("--height", type=int, default=720)
    ap.add_argument("--warm", type=int, default=500)
    ap.add_argument("--timeout", type=int, default=900)
    ap.add_argument("--yaw", type=float, default=0.0)
    ap.add_argument("--pitch", type=float, default=4.0)
    a = ap.parse_args()
    scene = Path(a.scene)
    eye_line, file_line = scene.joinpath("scene.txt").read_text().splitlines()[:2]
    x, y, z = (float(v) for v in eye_line.split())
    pack_a_file = file_line.split(None, 1)[1]
    pack_b = base64.b64encode(scene.joinpath("pack_b.mcsp").read_bytes()).decode()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    game = pb.WORK / "game-atm6"
    if game.exists():
        shutil.rmtree(game)
    pb.write_options(game, {"viewDistance": "0"})
    world = game / "saves" / "atm6"
    shutil.copytree(scene / "world", world)
    (game / "rust-graphics.txt").write_text(
        f"renderer=vulkan\nrender_distance={a.render_distance}\nclient_relight=off\nterrain_path=native\nparticle_path=native\n", encoding="utf-8")
    spec = pb.WORK / "spec-atm6.txt"
    spec.write_text(f"x={x}\ny={y}\nz={z}\nyaw={a.yaw}\npitch={a.pitch}\nwarm={a.warm}\nspin=0\nfly=0\ntail={2 * GAP + 150}\nmode=bench\n")
    t0 = SETTLE + a.warm + 30
    shots = [out / "1-before.png", out / "2-after.png", out / "3-removed.png"]
    for p in shots:
        p.unlink(missing_ok=True)
    ages = ",".join(f"{t0 + i * GAP}:{p}" for i, p in enumerate(shots))
    env = dict(os.environ, MC_BENCH_SPEC=str(spec), MC_NO_FOCUS="1", MC_INTEGRATED_VIEW=str(min(15, a.render_distance)), MC_SHOT_AGES=ages,
               MC_GFX_BIOME_ATMOSPHERE="1", MC_GFX_ATMOS_PARTICLES="off", MC_ATMOS_SEED="1")
    cmd = [a.exe, "--jar", str(s.GAME / "client.jar"), "--gameDir", str(game), "--integrated", str(world),
           "--graphics", str(game / "rust-graphics.txt"), "--username", "Shot", "--no-tips", "--width", str(a.width), "--height", str(a.height)]
    proc = None
    try:
        with open(out / "run.log", "w", encoding="utf-8") as lf:
            proc = bgproc.popen_background(cmd, cwd=game, env=env, stdout=lf, stderr=subprocess.STDOUT)
            info = world / "worldgen" / "admin.json"
            wait_for(shots[0], proc, a.timeout)
            # (a connection per command: the Studio's own session lasts, but this script idles for a minute between two)
            r = Admin(info).call("content_publish", data=pack_b)
            print("published pack B:", json.dumps({k: r.get(k) for k in ("name", "replaced", "summary", "notes")}), flush=True)
            wait_for(shots[1], proc, a.timeout)
            r = Admin(info).call("content_remove", file=pack_a_file)
            print("removed", pack_a_file, flush=True)
            wait_for(shots[2], proc, a.timeout)
            proc.wait(timeout=a.timeout)
    finally:
        if proc is not None and proc.poll() is None:
            proc.kill()
            proc.wait()
        shutil.rmtree(game, ignore_errors=True)
    for p in shots:
        print(p.name, "ok" if p.exists() else "NO PICTURE", flush=True)
    return 0 if all(p.exists() for p in shots) else 1


if __name__ == "__main__":
    sys.exit(main())
