"""Screenshots of the guard shifts (VOX, branch vox-guard-shifts): the synthetic world `bed4` (four beds on flat grass) with two guards lying in their beds and two geared
guards on the grass, drawn by `mc-client --scene --screenshot` through bgproc (a background window, MC_NO_FOCUS=1, one game session at a time).
The frames are static: they show the look of the two moments the tests prove (`world/vox/shift_tests.rs`), they do not run the server.

    python -I tools/scripts/voxshift_shots.py OUTDIR --exe path/to/mc-client.exe [--renderer vulkan] [--scenes night,morning]

night:   14500, the night watch out (a patrol in its march, geared), the day watch asleep in its beds, ungeared.
morning: 2500, the night watch asleep in its beds (ungeared), the day watch up, geared, standing its rounds at the posts.
"""
import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]

# bed facing -> (head block x, z, the offset foot -> head, the bed orientation in degrees (BED_YAW)); the world `bed4`
BEDS = {0: ((10, 9), (0, 1), 90.0), 1: ((16, 8), (-1, 0), 0.0), 2: ((22, 7), (0, -1), 270.0), 3: ((29, 8), (1, 0), 180.0)}
BED_TOP = 4.5625
SLEEPING = 1 << 12  # `vox_ext::view` metadata 17: the sleeping bit
GUARD = 15  # profession 15 (the guard)


def vox(level=1, rank=0, sleeping=False):
    return GUARD | (level << 8) | (rank << 14) | (SLEEPING if sleeping else 0)


def middle(f):
    (hx, hz), (ox, oz), _ = BEDS[f]
    return hx + 0.5 - ox * 0.5, hz + 0.5 - oz * 0.5


def sleeper(n, f):
    mx, mz = middle(f)
    ang = BEDS[f][2]
    return f"e{n}=villager {mx} {BED_TOP} {mz} yaw={ang} head={ang} profession=3 vox={vox(sleeping=True)}"


def geared(n, x, z, yaw, march, rank=0):
    arm = " voxact=8 swing=1.5 amount=0.9" if march else ""
    return f"e{n}=villager {x} 4 {z} yaw={yaw} profession=3 vox={vox(2, rank)}{arm} held=272 helmet=298 chest=299 legs=300 boots=301"


def scenes():
    cam = "x=19.5\ny=5.9\nz=18.0\nyaw=180\npitch=12\n"
    night = cam + "\n".join([
        sleeper(1, 1), sleeper(2, 2),
        geared(3, 14.0, 12.5, 0, True, 3), geared(4, 25.5, 12.5, 0, True, 1),
    ])
    morning = cam + "\n".join([
        sleeper(1, 1), sleeper(2, 2),
        geared(3, 14.0, 12.5, 0, False, 3), geared(4, 25.5, 12.5, 0, False, 1),
    ])
    return {"night": night, "morning": morning}


# the time of day of each frame (the scene reads it from the save's level.dat)
TIMES = {"night": 13400, "morning": 2500}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("out")
    ap.add_argument("--exe", required=True)
    ap.add_argument("--renderer", default="vulkan")
    ap.add_argument("--scenes", default="night,morning")
    ap.add_argument("--jar", default=str(ROOT / "vendor-private" / "1.6.4" / "client.jar"))
    ap.add_argument("--scratch", default="D:/mc-offload/scratch/agent-af1d07b6bbc1447a9")
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    table = scenes()
    for name in a.scenes.split(","):
        game = Path(a.scratch) / f"game_{name}"
        if game.exists():
            shutil.rmtree(game)
        (game / "saves").mkdir(parents=True)
        sys.path.insert(0, str(ROOT / "tools" / "screens"))
        import build_world  # noqa: E402

        world = build_world.world_bed4()
        world.day_time = TIMES[name]
        world.write(str(game / "saves" / "scene"), build_world.WORLDS["bed4"][1])
        (game / "chunks.txt").write_text("".join(f"{cx} {cz}\n" for cx in range(0, 3) for cz in range(0, 2)), encoding="utf-8")
        opts = {"music": "0.0", "sound": "0.0", "pauseOnLostFocus": "false", "bobView": "false", "fov": "0.0", "gamma": "0.0", "viewDistance": "1",
                "guiScale": "0", "particles": "2", "fancyGraphics": "true", "ao": "2", "clouds": "false", "fpsLimit": "1",
                "enableVsync": "false", "difficulty": "0", "skin": "Default", "lang": "en_US"}
        (game / "options.txt").write_text("".join(f"{k}:{v}\n" for k, v in opts.items()), encoding="utf-8")
        scene = game / "scene.txt"
        scene.write_text(f"seed=1\nweather=clear\nwait=60\n{table[name]}\n", encoding="utf-8")
        png = out / f"{name}.png"
        env = {**os.environ, "MC_NO_FOCUS": "1", "MC_GFX_RENDERER": a.renderer, "MC_SCENE_FBO": "1"}
        cmd = [a.exe, "--jar", a.jar, "--gameDir", str(game), "--scene", str(scene), "--screenshot", str(png), "--width", "1280", "--height", "720"]
        r = bgproc.run_background(cmd, cwd=game, env=env, timeout=300, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
        (Path(a.scratch) / f"{name}.log").write_text(r.stdout or "", encoding="utf-8")
        print(name, "ok" if png.exists() else f"NO PNG (exit {r.returncode}): {(r.stdout or '')[-400:]}", flush=True)


if __name__ == "__main__":
    main()
