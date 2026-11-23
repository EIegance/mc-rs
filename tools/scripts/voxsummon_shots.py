"""Screenshots of the cleric summon (VOX-CLERIC-SUMMON): a master cleric casting (arms raised) behind its spectral minions, which face real zombies and a skeleton,
guards on the flanks. A static scene drawn by `mc-client --scene --screenshot` through bgproc (a background window, MC_NO_FOCUS=1, one game session at a time).

    python -I tools/scripts/voxsummon_shots.py OUTDIR --exe path/to/mc-client.exe [--renderer vulkan] [--scenes fight,cast,minions]

fight:   the whole line from the side.
cast:    the cleric close up, arms raised, the minions behind it.
minions: the spectral minions (brute, archer, spider) next to a real zombie, skeleton and spider for the tint to be judged against.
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
CLERIC = 7
CAST = 1 << 18
FIGHT = 1 << 17
GUARD = 15
Y = 4.0
Z = 40.5


def mob(n, kind, x, z, yaw, extra=""):
    return f"e{n}={kind} {x:.2f} {Y:.2f} {z:.2f} yaw={yaw:.0f} head={yaw:.0f} {extra}".rstrip()


def entities(kind):
    east, west = 270, 90  # yaw 270 faces +x, 90 faces -x
    out = []
    cleric_vox = CLERIC | (5 << 8) | CAST
    out.append(mob(1, "villager", 44.5, Z, east, f"profession=2 vox={cleric_vox}"))
    if kind == "minions":
        out = []
        # the spectral row (left) and the real ones (right), the same kinds, the same pose
        out.append(mob(1, "zombie", 46.5, 38.0, east, "minion=1 swing=0.0 amount=0.0"))
        out.append(mob(2, "skeleton", 46.5, 40.5, east, "minion=1 held=261"))
        out.append(mob(3, "spider", 46.5, 43.0, east, "minion=1"))
        out.append(mob(4, "zombie", 50.5, 38.0, west, "helmet=298"))
        out.append(mob(5, "skeleton", 50.5, 40.5, west, "held=261"))
        out.append(mob(6, "spider", 50.5, 43.0, west))
        return out
    out.append(mob(2, "zombie", 47.5, 38.8, east, "minion=1 swing=1.2 amount=0.6"))
    out.append(mob(3, "skeleton", 47.0, 41.6, east, "minion=1 held=261"))
    out.append(mob(4, "spider", 48.0, 40.2, east, "minion=1"))
    out.append(mob(5, "zombie", 51.5, 38.4, west, "helmet=298 swing=1.2 amount=0.6"))
    out.append(mob(6, "zombie", 52.0, 40.6, west, "helmet=298 swing=1.2 amount=0.6"))
    out.append(mob(7, "skeleton", 54.0, 42.4, west, "held=261"))
    guard = GUARD | (3 << 8) | FIGHT
    gear = "profession=3 held=267 helmet=306 chest=307 legs=308 boots=309 swing=1.6 amount=0.9"
    out.append(mob(8, "villager", 46.0, 36.0, east, f"vox={guard} {gear}"))
    out.append(mob(9, "villager", 46.0, 44.6, east, f"vox={guard} {gear}"))
    return out


def world():
    sys.path.insert(0, str(ROOT / "tools" / "screens"))
    import build_world  # noqa: E402

    w = build_world.World()
    w.set(30, 4, 20, 1)
    w.set(70, 4, 60, 1)
    return w


CAMS = {
    # the whole line, from the south side, a little up
    "fight": ("fight", "x=49.0\ny=6.6\nz=50.5\nyaw=180\npitch=16\n"),
    # the cleric close up from the front-left, the minions behind it
    "cast": ("fight", "x=47.5\ny=5.4\nz=45.5\nyaw=214\npitch=8\n"),
    # the two rows, side by side
    "minions": ("minions", "x=48.5\ny=5.2\nz=50.0\nyaw=180\npitch=8\n"),
}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("out")
    ap.add_argument("--exe", required=True)
    ap.add_argument("--renderer", default="vulkan")
    ap.add_argument("--scenes", default="fight,cast,minions")
    ap.add_argument("--jar", default=str(ROOT / "vendor-private" / "1.6.4" / "client.jar"))
    ap.add_argument("--scratch", default="D:/mc-offload/scratch/agent-ad8be0827f9f1a3ba")
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    for name in a.scenes.split(","):
        kind, cam = CAMS[name]
        game = Path(a.scratch) / f"game_{name}"
        if game.exists():
            shutil.rmtree(game)
        (game / "saves").mkdir(parents=True)
        w = world()
        w.day_time = 6000
        w.write(str(game / "saves" / "scene"), (48, 4, 40))
        (game / "chunks.txt").write_text("".join(f"{cx} {cz}\n" for cx in range(0, 6) for cz in range(0, 5)), encoding="utf-8")
        opts = {"music": "0.0", "sound": "0.0", "pauseOnLostFocus": "false", "bobView": "false", "fov": "0.0", "gamma": "1.0", "viewDistance": "2",
                "guiScale": "0", "particles": "2", "fancyGraphics": "true", "ao": "2", "clouds": "false", "fpsLimit": "1",
                "enableVsync": "false", "difficulty": "0", "skin": "Default", "lang": "en_US"}
        (game / "options.txt").write_text("".join(f"{k}:{v}\n" for k, v in opts.items()), encoding="utf-8")
        scene = game / "scene.txt"
        scene.write_text("seed=1\nweather=clear\nwait=60\n" + cam + "\n".join(entities(kind)) + "\n", encoding="utf-8")
        png = out / f"{name}.png"
        env = {**os.environ, "MC_NO_FOCUS": "1", "MC_GFX_RENDERER": a.renderer, "MC_SCENE_FBO": "1"}
        cmd = [a.exe, "--jar", a.jar, "--gameDir", str(game), "--scene", str(scene), "--screenshot", str(png), "--width", "1280", "--height", "720"]
        r = bgproc.run_background(cmd, cwd=game, env=env, timeout=300, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
        (Path(a.scratch) / f"{name}.log").write_text(r.stdout or "", encoding="utf-8")
        print(name, "ok" if png.exists() else f"NO PNG (exit {r.returncode}): {(r.stdout or '')[-400:]}", flush=True)


if __name__ == "__main__":
    main()
