"""Looks at the user's own textures in the game (stained glass, panes, sponges) without an oracle capture: builds the synthetic world `bptex` of
tools/screens/build_world.py and renders it with `mc-client --scene --screenshot` through bgproc (a background window), once with Fancy and once with Fast
graphics, and once with the switches off (the vanilla look).

    python -I tools/scripts/bp_tex_shots.py OUTDIR --exe path/to/mc-client.exe [--renderer vulkan|gl]

One PNG per view: OUTDIR/<view>_<renderer>.png (fancy, fast, off, sponge_on, sponge_off). The real files come from vendor-private/backports/ through the
jar's folder (the backports' resource root), so run `backport_assets.py` first."""
import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]

# view -> (x, y, z, yaw, pitch, fancy, switches on)
VIEWS = {
    "fancy": (15.5, 6.2, 8.0, 0, 6, True, True),
    "fast": (15.5, 6.2, 8.0, 0, 6, False, True),
    "off": (15.5, 6.2, 8.0, 0, 6, True, False),
    "sponge_on": (15.5, 5.6, 12.5, 0, 25, True, True),
    "sponge_off": (15.5, 5.6, 12.5, 0, 25, True, False),
    "panes_top": (15.5, 10.0, 15.5, 0, 52, True, True),
    "ctm_on": (35.0, 6.4, 12.0, 0, 4, True, True),
    "ctm_off": (35.0, 6.4, 12.0, 0, 4, True, True),
    "sponge_close": (16.5, 5.4, 14.0, 0, 20, True, True),
    "sponge_close_off": (16.5, 5.4, 14.0, 0, 20, True, False),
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
        x, y, z, yaw, pitch, fancy, on = VIEWS[view]
        game = out / f"game_{view}"
        if game.exists():
            shutil.rmtree(game)
        (game / "saves").mkdir(parents=True)
        subprocess.run([sys.executable, "-I", str(ROOT / "tools" / "screens" / "build_world.py"), "bptex", str(game / "saves" / "scene")], check=True)
        (game / "chunks.txt").write_text("".join(f"{cx} {cz}\n" for cx in range(0, 3) for cz in range(0, 2)), encoding="utf-8")
        opts = {"music": "0.0", "sound": "0.0", "pauseOnLostFocus": "false", "bobView": "false", "fov": "0.0", "gamma": "0.0", "viewDistance": "1",
                "guiScale": "0", "particles": "2", "fancyGraphics": "true" if fancy else "false", "ao": "2", "clouds": "false", "fpsLimit": "1",
                "enableVsync": "false", "difficulty": "0", "skin": "Default", "lang": "en_US"}
        (game / "options.txt").write_text("".join(f"{k}:{v}\n" for k, v in opts.items()), encoding="utf-8")
        scene = game / "scene.txt"
        scene.write_text(f"seed=1\nx={x}\ny={y}\nz={z}\nyaw={yaw}\npitch={pitch}\ntime=6000\nweather=clear\nwait=60\n", encoding="utf-8")
        png_out = out / f"{view}_{a.renderer}.png"
        env = {**os.environ, "MC_NO_FOCUS": "1", "MC_GFX_RENDERER": a.renderer, "MC_SCENE_FBO": "1"}
        v = "on" if on else "off"
        env.update({"MC_OPT_BACKPORTS": "on", "MC_OPT_BP_STAINED_GLASS": v, "MC_OPT_BP_SPONGE": v})
        env["MC_GFX_CONNECTED_TEXTURES"] = "off" if view == "ctm_off" else "on"
        cmd = [a.exe, "--jar", a.jar, "--gameDir", str(game), "--scene", str(scene), "--screenshot", str(png_out), "--width", "1280", "--height", "720"]
        r = bgproc.run_background(cmd, cwd=game, env=env, timeout=300, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
        (out / f"{view}_{a.renderer}.log").write_text(r.stdout or "", encoding="utf-8")
        print(view, a.renderer, "ok" if png_out.exists() else f"NO PNG (exit {r.returncode}): {(r.stdout or '')[-400:]}", flush=True)


if __name__ == "__main__":
    main()
