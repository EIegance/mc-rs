"""Screenshots of villagers asleep in beds (VOX playtest 1118, the lying pose): the synthetic world `bed4` (four beds, one of each direction, on flat grass) with a
villager lying in each, put where the server puts a sleeper (the middle of the two bed blocks, on the bed's top: `vox/sleep.rs`), drawn by `mc-client --scene
--screenshot` through bgproc (a background window, MC_NO_FOCUS=1, one game session at a time).

    python -I tools/scripts/voxbed_shots.py OUTDIR --exe path/to/mc-client.exe --tag before|after [--renderer vulkan|gl] [--views side0,top0,...]

One PNG per view: OUTDIR/<tag>_<side|top><facing 0..3>.png (side: from the side of the bed, a little above the mattress; top: straight down)."""
import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]

# facing -> (head block x, z, the offset foot -> head, the bed orientation in degrees (BED_YAW))
BEDS = {0: ((10, 9), (0, 1), 90.0), 1: ((16, 8), (-1, 0), 0.0), 2: ((22, 7), (0, -1), 270.0), 3: ((29, 8), (1, 0), 180.0)}
BED_TOP = 4.5625
SLEEPING = 1 << 12  # `vox_ext::view` metadata 17: the sleeping bit
LEVEL1 = 1 << 8


def middle(f):
    (hx, hz), (ox, oz), _ = BEDS[f]
    return hx + 0.5 - ox * 0.5, hz + 0.5 - oz * 0.5


def camera(f, kind):
    """(x, y, z, yaw, pitch): the side view looks across the bed's long axis (west / east / north / south by the facing), the top view straight down."""
    mx, mz = middle(f)
    (_, (ox, oz), _) = BEDS[f]
    if kind == "top":
        return mx, 6.6, mz, 0 if ox == 0 else 90, 90
    if ox == 0:
        # a bed along z: from the east (looking west: yaw 90)
        return mx + 3.2, 5.0, mz, 90, 11
    # a bed along x: from the south (looking north: yaw 180)
    return mx, 5.0, mz + 3.2, 180, 11


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("out")
    ap.add_argument("--exe", required=True)
    ap.add_argument("--tag", required=True)
    ap.add_argument("--renderer", default="vulkan")
    ap.add_argument("--views", default=",".join(f"{k}{f}" for k in ("side", "top") for f in range(4)))
    ap.add_argument("--jar", default=str(ROOT / "vendor-private" / "1.6.4" / "client.jar"))
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    scratch = Path("D:/mc-offload/scratch/agent-a0247ced79d1455bd") / f"game_{a.tag}"
    for view in a.views.split(","):
        kind, f = view[:-1], int(view[-1])
        game = scratch / view
        if game.exists():
            shutil.rmtree(game)
        (game / "saves").mkdir(parents=True)
        subprocess.run([sys.executable, "-I", str(ROOT / "tools" / "screens" / "build_world.py"), "bed4", str(game / "saves" / "scene")], check=True)
        (game / "chunks.txt").write_text("".join(f"{cx} {cz}\n" for cx in range(0, 3) for cz in range(0, 2)), encoding="utf-8")
        opts = {"music": "0.0", "sound": "0.0", "pauseOnLostFocus": "false", "bobView": "false", "fov": "0.0", "gamma": "0.0", "viewDistance": "1",
                "guiScale": "0", "particles": "2", "fancyGraphics": "true", "ao": "2", "clouds": "false", "fpsLimit": "1",
                "enableVsync": "false", "difficulty": "0", "skin": "Default", "lang": "en_US"}
        (game / "options.txt").write_text("".join(f"{k}:{v}\n" for k, v in opts.items()), encoding="utf-8")
        x, y, z, yaw, pitch = camera(f, kind)
        mx, mz = middle(f)
        ang = BEDS[f][2]
        # the villager as the server leaves it: on the bed's top, the middle of the two blocks, the yaw and the head yaw of the bed; the sleeping bit of metadata 17
        ent = f"e1=villager {mx} {BED_TOP} {mz} yaw={ang} head={ang} profession=0 vox={SLEEPING | LEVEL1}"
        scene = game / "scene.txt"
        scene.write_text(f"seed=1\nx={x}\ny={y}\nz={z}\nyaw={yaw}\npitch={pitch}\ntime=6000\nweather=clear\nwait=60\n{ent}\n", encoding="utf-8")
        png_out = out / f"{a.tag}_{view}.png"
        env = {**os.environ, "MC_NO_FOCUS": "1", "MC_GFX_RENDERER": a.renderer, "MC_SCENE_FBO": "1"}
        cmd = [a.exe, "--jar", a.jar, "--gameDir", str(game), "--scene", str(scene), "--screenshot", str(png_out), "--width", "1280", "--height", "720"]
        r = bgproc.run_background(cmd, cwd=game, env=env, timeout=300, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
        (scratch / f"{view}.log").write_text(r.stdout or "", encoding="utf-8")
        print(view, a.tag, "ok" if png_out.exists() else f"NO PNG (exit {r.returncode}): {(r.stdout or '')[-400:]}", flush=True)


if __name__ == "__main__":
    main()
