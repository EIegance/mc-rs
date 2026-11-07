"""CTM-BARS screenshots (2026-11-06): columns and runs of iron bars (free posts, in a wall gap, against a wall, a run with a corner) and of glass
panes, with the real textures, through `mc-client --scene --screenshot` in a background window (tools/scripts/bgproc.py: no focus, no cursor).

    python -I tools/scripts/ctm_bars_shots.py OUTDIR TAG --exe PATH/mc-client.exe [--renderer gl|vulkan] [--views a,b]

One PNG per view: OUTDIR/<TAG>_<view>.png. The world is `ctmbars` of tools/screens/build_world.py."""
import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "scripts"))
import bgproc  # noqa: E402

# view -> (x, y, z, yaw, pitch)
VIEWS = {
    "post_col": (10.5, 6.5, 5.5, 0, 0),      # a column of 6 bars standing free (posts)
    "gap_col": (16.5, 6.5, 5.5, 0, 0),       # a column in the gap of a stone brick wall (arms to both sides)
    "wall_col": (22.5, 6.5, 6.5, 0, 0),      # a column against the backdrop (one arm)
    "run": (28.5, 5.5, 6.0, 0, 5),           # a run of 6 x 2 bars with a corner
    "run_side": (34.0, 6.0, 8.0, 40, 10),    # the corner from the side
    "panes": (36.5, 6.5, 5.5, 0, 0),         # a column of glass panes (posts)
    "mixed": (41.0, 6.5, 5.5, 0, 0),         # bars and panes in a stone gap
    "user": (17.2, 8.2, 8.0, 12, 28),        # the gap column from above and the side, like the user's screenshot
}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("out")
    ap.add_argument("tag")
    ap.add_argument("--exe", default=str(ROOT / "target" / "preland" / "release" / "mc-client.exe"))
    ap.add_argument("--renderer", default="gl")
    ap.add_argument("--views", default=",".join(VIEWS))
    ap.add_argument("--jar", default=str(ROOT / "vendor-private" / "1.6.4" / "client.jar"))
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    scratch = Path(os.environ.get("TEMP", ".")) / f"acbb86-ctmbars-{a.tag}"
    for view in a.views.split(","):
        game = scratch / view
        if game.exists():
            shutil.rmtree(game)
        (game / "saves").mkdir(parents=True)
        subprocess.run([sys.executable, "-I", str(ROOT / "tools" / "screens" / "build_world.py"), "ctmbars", str(game / "saves" / "scene")], check=True)
        (game / "chunks.txt").write_text("".join(f"{cx} {cz}\n" for cx in range(0, 3) for cz in range(0, 2)), encoding="utf-8")
        opts = {"music": "0.0", "sound": "0.0", "pauseOnLostFocus": "false", "bobView": "false", "fov": "0.0", "gamma": "0.0", "viewDistance": "1",
                "guiScale": "0", "particles": "2", "fancyGraphics": "true", "ao": "2", "clouds": "false", "fpsLimit": "1",
                "enableVsync": "false", "difficulty": "0", "skin": "Default", "lang": "en_US"}
        (game / "options.txt").write_text("".join(f"{k}:{v}\n" for k, v in opts.items()), encoding="utf-8")
        x, y, z, yaw, pitch = VIEWS[view]
        (game / "scene.txt").write_text(f"seed=1\nx={x}\ny={y}\nz={z}\nyaw={yaw}\npitch={pitch}\ntime=6000\nweather=clear\nwait=60\n", encoding="utf-8")
        png = out / f"{a.tag}_{view}.png"
        env = {**os.environ, "MC_NO_FOCUS": "1", "MC_OPT_BACKPORTS": "on", "MC_OPT_BP_PANE_POST": "on", "MC_GFX_CONNECTED_TEXTURES": os.environ.get("CTM_SWITCH", "on"),
               "MC_GFX_RENDERER": a.renderer, "MC_SCENE_FBO": "1", "MC_BACKPORTS": str(ROOT / "vendor-private" / "backports")}
        cmd = [a.exe, "--jar", a.jar, "--gameDir", str(game), "--scene", str(game / "scene.txt"), "--screenshot", str(png), "--width", "854", "--height", "480"]
        r = bgproc.run_background(cmd, cwd=str(game), env=env, timeout=600, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
        (out / f"{a.tag}_{view}.log").write_text(r.stdout or "", encoding="utf-8")
        print(view, "ok" if png.exists() else f"NO PNG (exit {r.returncode}): {(r.stdout or '')[-400:]}", flush=True)
    shutil.rmtree(scratch, ignore_errors=True)


if __name__ == "__main__":
    main()
