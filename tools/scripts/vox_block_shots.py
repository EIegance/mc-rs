"""Looks at the VOX workstation blocks with the user's own textures (VOX WP-B) without an oracle capture: builds the synthetic world `voxblocks` of
tools/screens/build_world.py and renders it with `mc-client --scene --screenshot` through bgproc (a background window, MC_NO_FOCUS=1).

    python -I tools/scripts/vox_block_shots.py OUTDIR --exe path/to/mc-client.exe [--renderer vulkan|gl]

One PNG per view: OUTDIR/<view>_<renderer>.png (left, right: the row of blocks in two halves, kiln: the kiln and the barrels from above, with `bp_vox_blocks` on; off: the left half with the switch
off, the vanilla look). The files come from vendor-private/backports/ (run `backport_assets.py` first)."""
import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]

# view -> (x, y, z, yaw, pitch, switch on)
VIEWS = {
    "left": (15.0, 5.7, 14.0, 0, 12, True),
    "right": (31.0, 5.7, 14.0, 0, 12, True),
    "off": (15.0, 5.7, 14.0, 0, 12, False),
    # from above: the kiln's lava and the barrels' openings
    "kiln": (16.5, 7.4, 17.0, 0, 52, True),
    # the six facings of the barrel (world `voxbarrels`): the top and the north faces towards the viewer
    "barrels": (13.0, 7.2, 15.5, 0, 38, True),
    "barrels_below": (13.0, 3.9, 15.5, 0, -25, True),
}
# one close view per facing (barrel0 .. barrel5: metadata k at x 8 + 2k), the camera straight in front of it, a little above
for _k in range(6):
    VIEWS[f"barrel{_k}"] = (8.5 + 2 * _k, 6.6, 17.6, 0, 35, True)
WORLD_OF = {v: "voxbarrels" for v in VIEWS if v.startswith("barrel")}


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
        x, y, z, yaw, pitch, on = VIEWS[view]
        game = out / f"game_{view}"
        if game.exists():
            shutil.rmtree(game)
        (game / "saves").mkdir(parents=True)
        subprocess.run([sys.executable, "-I", str(ROOT / "tools" / "screens" / "build_world.py"), WORLD_OF.get(view, "voxblocks"), str(game / "saves" / "scene")], check=True)
        (game / "chunks.txt").write_text("".join(f"{cx} {cz}\n" for cx in range(0, 3) for cz in range(0, 2)), encoding="utf-8")
        opts = {"music": "0.0", "sound": "0.0", "pauseOnLostFocus": "false", "bobView": "false", "fov": "0.0", "gamma": "0.0", "viewDistance": "1",
                "guiScale": "0", "particles": "2", "fancyGraphics": "true", "ao": "2", "clouds": "false", "fpsLimit": "1",
                "enableVsync": "false", "difficulty": "0", "skin": "Default", "lang": "en_US"}
        (game / "options.txt").write_text("".join(f"{k}:{v}\n" for k, v in opts.items()), encoding="utf-8")
        scene = game / "scene.txt"
        scene.write_text(f"seed=1\nx={x}\ny={y}\nz={z}\nyaw={yaw}\npitch={pitch}\ntime=6000\nweather=clear\nwait=60\n", encoding="utf-8")
        png_out = out / f"{view}_{a.renderer}.png"
        env = {**os.environ, "MC_NO_FOCUS": "1", "MC_GFX_RENDERER": a.renderer, "MC_SCENE_FBO": "1"}
        env.update({"MC_OPT_BACKPORTS": "on", "MC_OPT_BP_VOX_BLOCKS": "on" if on else "off"})
        cmd = [a.exe, "--jar", a.jar, "--gameDir", str(game), "--scene", str(scene), "--screenshot", str(png_out), "--width", "1280", "--height", "720"]
        r = bgproc.run_background(cmd, cwd=game, env=env, timeout=300, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
        (out / f"{view}_{a.renderer}.log").write_text(r.stdout or "", encoding="utf-8")
        print(view, a.renderer, "ok" if png_out.exists() else f"NO PNG (exit {r.returncode}): {(r.stdout or '')[-400:]}", flush=True)


if __name__ == "__main__":
    main()
