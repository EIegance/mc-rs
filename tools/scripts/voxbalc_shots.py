"""Looks at the balcony house (VOX balcony fix) in the real client: renders the end of the headless runs of `mc-core` `world::vox::balcony_tests` (six farmers
upstairs in a two-storey house whose upper door opens onto a fenced balcony, their work 45 blocks east) with `mc-client --scene --screenshot` through bgproc (a
background window, MC_NO_FOCUS=1). A scene does not tick: the villagers stand where the simulation left them.

    python -I tools/scripts/voxbalc_shots.py OUTDIR --exe path/to/mc-client.exe --log TESTLOG [--renderer vulkan|gl] [--names before,after]

TESTLOG holds the `SNAP <name> <json>` lines the tests print (the VM's test log; `--log` may be given more than once). One PNG per name and view:
OUTDIR/<name>_balcony.png (the balcony from the east, a little above) and OUTDIR/<name>_work.png (the composters 45 blocks east)."""
import argparse
import json
import math
import os
import shutil
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "screens"))
import bgproc  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
# test world (x, y, z) -> scene world: the ground's top is y 3 in a scene (the test's stone top is y 60)
DX, DY, DZ = 16, -57, 8
# views: name -> (camera, target) in test coordinates
VIEWS = {
    "balcony": ((27.5, 69.0, 12.5), (16.5, 65.5, 2.0)),
    "work": ((37.0, 64.5, 17.0), (46.0, 61.5, 7.0)),
}


def snaps(logs):
    out = {}
    for log in logs:
        for line in Path(log).read_text(encoding="utf-8", errors="replace").splitlines():
            i = line.find("SNAP ")
            if i < 0:
                continue
            _, name, rest = line[i:].split(" ", 2)
            out[name] = json.loads(rest)
    return out


def build(snap, dest):
    import build_world as bw
    w = bw.World()
    for x, y, z, b, m in snap["blocks"]:
        w.set(x + DX, y + DY, z + DZ, b, m)
    w.write(dest, (24, 4, 20))


def pose(cam, tgt):
    dx, dz = tgt[0] - cam[0], tgt[2] - cam[2]
    yaw = -math.degrees(math.atan2(dx, dz))
    pitch = math.degrees(math.atan2(cam[1] - tgt[1], math.hypot(dx, dz)))
    return yaw, pitch


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("out")
    ap.add_argument("--exe", required=True)
    ap.add_argument("--log", action="append", required=True)
    ap.add_argument("--renderer", default="vulkan")
    ap.add_argument("--names", default="before,after")
    ap.add_argument("--jar", default=str(ROOT / "vendor-private" / "1.6.4" / "client.jar"))
    ap.add_argument("--scratch", default="D:/mc-offload/scratch/agent-a310b9c2e30a34b56")
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    data = snaps(a.log)
    for name in a.names.split(","):
        snap = data[name]
        for view, (cam, tgt) in VIEWS.items():
            game = Path(a.scratch) / f"game_{name}_{view}"
            if game.exists():
                shutil.rmtree(game)
            (game / "saves").mkdir(parents=True)
            build(snap, game / "saves" / "scene")
            (game / "chunks.txt").write_text("".join(f"{cx} {cz}\n" for cx in range(0, 5) for cz in range(0, 3)), encoding="utf-8")
            opts = {"music": "0.0", "sound": "0.0", "pauseOnLostFocus": "false", "bobView": "false", "fov": "0.0", "gamma": "0.0", "viewDistance": "1",
                    "guiScale": "0", "particles": "2", "fancyGraphics": "true", "ao": "2", "clouds": "false", "fpsLimit": "1",
                    "enableVsync": "false", "difficulty": "0", "skin": "Default", "lang": "en_US"}
            (game / "options.txt").write_text("".join(f"{k}:{v}\n" for k, v in opts.items()), encoding="utf-8")
            yaw, pitch = pose(cam, tgt)
            ents = "".join(f"e{i + 1}=villager {x + DX:.3f} {y + DY:.3f} {z + DZ:.3f} yaw={(37 * i) % 360} profession=0\n" for i, (x, y, z) in enumerate(snap["vill"]))
            (game / "scene.txt").write_text(
                f"seed=1\nx={cam[0] + DX}\ny={cam[1] + DY}\nz={cam[2] + DZ}\nyaw={yaw:.2f}\npitch={pitch:.2f}\ntime=6000\nweather=clear\nwait=60\nwidth=1920\nheight=1080\n{ents}",
                encoding="utf-8")
            png = out / f"{name}_{view}.png"
            env = {**os.environ, "MC_NO_FOCUS": "1", "MC_GFX_RENDERER": a.renderer, "MC_SCENE_FBO": "1"}
            cmd = [a.exe, "--jar", a.jar, "--gameDir", str(game), "--scene", str(game / "scene.txt"), "--screenshot", str(png), "--width", "1920", "--height", "1080"]
            r = bgproc.run_background(cmd, cwd=game, env=env, timeout=300, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
            (out / f"{name}_{view}.log").write_text(r.stdout or "", encoding="utf-8")
            print(name, view, "ok" if png.exists() else f"NO PNG (exit {r.returncode}): {(r.stdout or '')[-400:]}", flush=True)


if __name__ == "__main__":
    main()
