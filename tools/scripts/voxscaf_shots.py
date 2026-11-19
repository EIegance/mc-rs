"""Looks at the masons' scaffold (VOX-SCAFFOLD) in the real client: renders the two moments of the headless end-to-end test
(`mc-core` `world::vox::scaffold_tests`, which ticks a real mason through the schedule, the goal tick and the entity physics) with
`mc-client --scene --screenshot` through bgproc (a background window, MC_NO_FOCUS=1).

    python -I tools/scripts/voxscaf_shots.py OUTDIR --exe path/to/mc-client.exe --snap-dir DIR [--renderer vulkan|gl]

DIR holds `a_on_pillar.json` and `b_finished.json`: the `SNAP <name> <json>` lines the test prints (the per-test log of the VM:
`fetch` writes them, see `--fetch LOGFILE`). One PNG per moment: OUTDIR/a_on_pillar.png (the mason on its dirt pillar, the wall's hole open),
OUTDIR/b_finished.png (the wall repaired, the pillar gone). The scene is a static render of the blocks and the mason's position of the
simulation at that tick (a scene does not tick): where the mason stands and which blocks exist come from the game's own code."""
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
# test world (x, y, z) -> scene world: the ground's top is y 3 in a scene (the test's stone top is y 60), the wall (z 10) at z 26
DX, DY, DZ = 24, -57, 16
# the camera: on the mason's side of the wall, a little to the east, looking at the hole's column
CAM = (26.2, 8.0, 21.2)
TARGET = (24.5, 8.2, 26.0)


def fetch(log, out):
    """Writes the SNAP lines of a test log (a file) to OUT/<name>.json."""
    out.mkdir(parents=True, exist_ok=True)
    for line in Path(log).read_text(encoding="utf-8", errors="replace").splitlines():
        i = line.find("SNAP ")
        if i < 0:
            continue
        _, name, rest = line[i:].split(" ", 2)
        (out / f"{name}.json").write_text(rest, encoding="utf-8")
        print("snapshot", name)


def build(snap, dest):
    import build_world as bw
    w = bw.World()
    w.fill(0, 3, 0, 47, 3, 47, 1)  # stone ground like the test's
    for x, y, z, b in snap["blocks"]:
        w.set(x + DX, y + DY, z + DZ, b, 0)
    # the headless world's wall is 7 high from y 61 (scene 4): nothing else is needed
    w.write(dest, (24, 4, 20))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("out")
    ap.add_argument("--exe")
    ap.add_argument("--snap-dir", required=True)
    ap.add_argument("--fetch", help="a test log: write its SNAP lines to --snap-dir first")
    ap.add_argument("--renderer", default="vulkan")
    ap.add_argument("--names", default="a_on_pillar,b_finished", help="comma list of snapshot names (round 2: c_abandoned,d_cleaned,d_crumbled)")
    ap.add_argument("--jar", default=str(ROOT / "vendor-private" / "1.6.4" / "client.jar"))
    a = ap.parse_args()
    if a.fetch:
        fetch(a.fetch, Path(a.snap_dir))
        if not a.exe:
            return
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    dx, dz = TARGET[0] - CAM[0], TARGET[2] - CAM[2]
    yaw = -math.degrees(math.atan2(dx, dz))
    for name in a.names.split(","):
        snap = json.loads((Path(a.snap_dir) / f"{name}.json").read_text(encoding="utf-8"))
        game = out / f"game_{name}"
        if game.exists():
            shutil.rmtree(game)
        (game / "saves").mkdir(parents=True)
        build(snap, game / "saves" / "scene")
        (game / "chunks.txt").write_text("".join(f"{cx} {cz}\n" for cx in range(0, 3) for cz in range(0, 3)), encoding="utf-8")
        opts = {"music": "0.0", "sound": "0.0", "pauseOnLostFocus": "false", "bobView": "false", "fov": "0.0", "gamma": "0.0", "viewDistance": "2",
                "guiScale": "0", "particles": "2", "fancyGraphics": "true", "ao": "2", "clouds": "false", "fpsLimit": "1",
                "enableVsync": "false", "difficulty": "0", "skin": "Default", "lang": "en_US"}
        (game / "options.txt").write_text("".join(f"{k}:{v}\n" for k, v in opts.items()), encoding="utf-8")
        # ("mason": null: nobody on the picture, an abandoned pillar)
        mason = ""
        if snap["mason"] is not None:
            mx, my, mz = snap["mason"]
            mason = f"e1=villager {mx + DX:.3f} {my + DY:.3f} {mz + DZ:.3f} yaw=0 profession=0 vox=269\n"
        (game / "scene.txt").write_text(
            f"seed=1\nx={CAM[0]}\ny={CAM[1]}\nz={CAM[2]}\nyaw={yaw:.2f}\npitch=0\ntime=6000\nweather=clear\nwait=60\nwidth=1920\nheight=1080\n{mason}", encoding="utf-8")
        png = out / f"{name}.png"
        env = {**os.environ, "MC_NO_FOCUS": "1", "MC_GFX_RENDERER": a.renderer, "MC_SCENE_FBO": "1"}
        cmd = [a.exe, "--jar", a.jar, "--gameDir", str(game), "--scene", str(game / "scene.txt"), "--screenshot", str(png), "--width", "1920", "--height", "1080"]
        r = bgproc.run_background(cmd, cwd=game, env=env, timeout=300, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
        (out / f"{name}.log").write_text(r.stdout or "", encoding="utf-8")
        print(name, "ok" if png.exists() else f"NO PNG (exit {r.returncode}): {(r.stdout or '')[-400:]}", flush=True)


if __name__ == "__main__":
    main()
