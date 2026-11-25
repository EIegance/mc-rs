"""Screenshots for VOX places P5 (docs/decisions/pending/vox-places-p5.md): what the counted places look like in the world, posed in the synthetic world `voxplaces` of
tools/screens/build_world.py and rendered by `mc-client --scene --screenshot` through bgproc (a background window, MC_NO_FOCUS=1, low power, one game session at a time).
The poses are the ones the place rules give (the unit tests of places_p5_tests.rs assert them on the simulation): one farmer per field cell, one fisherman per shore spot,
at most eight children at one play place (the ninth wanders off).

    python -I tools/scripts/voxplaces_shots.py OUTDIR --exe path/to/mc-client.exe [--renderer vulkan|gl] [--views field,shore,play]
"""
import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402
from voxlook_shots import meta  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
SCRATCH = Path("D:/mc-offload/scratch/agent-a66c6b12be37ebfe9")


def vil(k, x, z, yaw, **kw):
    sp = {"profession": 0, "vox": meta("unemployed"), "voxact": 0}
    sp.update(kw)
    extra = " ".join(f"{a}={b}" for a, b in sp.items())
    return f"e{k}=villager {x:.2f} 4 {z:.2f} yaw={yaw} head={yaw} {extra}"


def farmer(k, x, z, yaw):
    return vil(k, x, z, yaw, profession=0, vox=meta("farmer"), voxact=1, held=292)


def fisher(k, x, z, yaw):
    return vil(k, x, z, yaw, profession=0, vox=meta("fisherman"), voxact=1, held=346)


def kid(k, x, z, yaw):
    return vil(k, x, z, yaw, age=-24000)


# view -> (camera (x, y, z, yaw, pitch), entity lines)
VIEWS = {
    # three farmers, three field cells (the crop cell above the farmland they claimed), the rest of the field open
    "field": ((12.5, 6.6, 16.5, 0, 24), [farmer(1, 9.5, 21.5, 180), farmer(2, 12.5, 21.5, 200), farmer(3, 15.5, 21.5, 160)]),
    # three fishermen on three bank spots, each with a stretch of water of its own
    "shore": ((18.0, 6.2, 19.0, 270, 20), [fisher(1, 23.5, 15.5, 270), fisher(2, 23.5, 19.5, 270), fisher(3, 23.5, 23.5, 270)]),
    # eight children at one play place, the ninth wandering off alone
    "play": ((11.5, 6.8, 3.5, 0, 24), [kid(k + 1, 9.2 + 1.1 * (k % 4) + 0.3 * (k // 4), 9.4 + 1.6 * (k // 4), 180 - 40 * (k % 3)) for k in range(8)] + [kid(9, 17.0, 6.5, 90)]),
}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("out")
    ap.add_argument("--exe", required=True)
    ap.add_argument("--renderer", default="vulkan")
    ap.add_argument("--views", default=",".join(VIEWS))
    ap.add_argument("--jar", default=str(ROOT / "vendor-private" / "1.6.4" / "client.jar"))
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    for view in a.views.split(","):
        (x, y, z, yaw, pitch), ents = VIEWS[view]
        game = SCRATCH / "game" / view
        if game.exists():
            shutil.rmtree(game)
        (game / "saves").mkdir(parents=True)
        subprocess.run([sys.executable, "-I", str(ROOT / "tools" / "screens" / "build_world.py"), "voxplaces", str(game / "saves" / "scene")], check=True)
        (game / "chunks.txt").write_text("".join(f"{cx} {cz}\n" for cx in range(0, 3) for cz in range(0, 2)), encoding="utf-8")
        opts = {"music": "0.0", "sound": "0.0", "pauseOnLostFocus": "false", "bobView": "false", "fov": "0.0", "gamma": "0.0", "viewDistance": "2",
                "guiScale": "0", "particles": "2", "fancyGraphics": "true", "ao": "2", "clouds": "false", "fpsLimit": "1",
                "enableVsync": "false", "difficulty": "0", "skin": "Default", "lang": "en_US"}
        (game / "options.txt").write_text("".join(f"{k}:{v}\n" for k, v in opts.items()), encoding="utf-8")
        scene = game / "scene.txt"
        lines = ["seed=1", f"x={x}", f"y={y}", f"z={z}", f"yaw={yaw}", f"pitch={pitch}", "time=6000", "weather=clear", "wait=60"] + ents
        scene.write_text("\n".join(lines) + "\n", encoding="utf-8")
        png_out = out / f"places_p5_{view}_{a.renderer}.png"
        env = {**os.environ, "MC_NO_FOCUS": "1", "MC_GFX_RENDERER": a.renderer, "MC_SCENE_FBO": "1"}
        cmd = [a.exe, "--jar", a.jar, "--gameDir", str(game), "--scene", str(scene), "--screenshot", str(png_out), "--width", "1280", "--height", "720"]
        r = bgproc.run_background(cmd, cwd=game, env=env, timeout=300, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
        (SCRATCH / f"{view}.log").write_text(r.stdout or "", encoding="utf-8")
        print(view, "ok" if png_out.exists() else f"NO PNG (exit {r.returncode}): {(r.stdout or '')[-400:]}", flush=True)


if __name__ == "__main__":
    main()
