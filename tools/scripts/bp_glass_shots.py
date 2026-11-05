"""Stained glass render checks without an oracle capture (backport bugs 2026-11-04): builds the synthetic world `bpglass` of
tools/screens/build_world.py, stand-in 1.12-style stained glass textures (a translucent tint with a more opaque border ring), and renders
views with `mc-client --scene --screenshot` (run it under xvfb on the Azure VM: lavapipe draws).

    python3 tools/scripts/bp_glass_shots.py OUTDIR [--exe target/release/mc-client] [--renderer gl|vulkan] [--views ctm,water,under,side]

One PNG per view and per `connected_textures` setting: OUTDIR/<tag><view>_<ctm>_<renderer>.png. Never run it on the user's PC."""
import argparse
import os
import shutil
import struct
import subprocess
import sys
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
COLOURS = ["white", "orange", "magenta", "light_blue", "yellow", "lime", "pink", "gray", "silver", "cyan", "purple", "blue", "brown", "green", "red", "black"]
RGB = [(255, 255, 255), (216, 127, 51), (178, 76, 216), (102, 153, 216), (229, 229, 51), (127, 204, 25), (242, 127, 165), (76, 76, 76),
       (153, 153, 153), (76, 127, 153), (127, 63, 178), (51, 76, 178), (102, 76, 51), (102, 127, 51), (153, 51, 51), (25, 25, 25)]

# view -> (x, y, z, yaw, pitch)
VIEWS = {
    "ctm": (12.0, 5.6, 4.5, 0, 5),      # the two walls against the white backdrop
    "front": (9.5, 5.5, 6.0, 0, 0),    # the blue wall straight on
    "back": (9.5, 5.5, 12.8, 180, 0),  # its back side (between the wall and the backdrop)
    "water": (32.5, 5.6, 4.5, 0, 8),    # the wall of blue glass in front of the water block
    "side": (24.0, 6.0, 15.0, -90, 10),  # from the west: the water block with the glass wall at its side (glass seen along its plane)
    "under": (54.5, 6.7, 9.5, 0, 0),    # inside the deep water block, looking at the glass in it
    "outside": (54.0, 6.0, 3.5, 0, 12),  # outside the deep water block, looking through its side at the glass in it
    "single": (21.5, 6.8, 7.2, 0, 25),   # the single light blue block in the open, from above in front
    "above": (55.0, 11.5, 8.5, 0, 45),   # above the deep water block, looking down at the glass in it
    "panes": (69.0, 7.0, 8.0, 0, 35),    # the stained panes standing in the shallow pool
    "pane_front": (76.5, 5.3, 20.5, 0, 8),    # the lone pane (x 75) and the row with the T (x 77..79), straight on
    "pane_angle": (72.5, 5.8, 20.5, -35, 10),  # the same from the west at an angle
    "pane_behind": (76.5, 5.3, 26.9, 180, 8),  # the same from the other side (between the panes and the backdrop)
    # ice and water (the frozen pond at x 84..93, z 2..11 and the tank of water at x 84..93, y 4..8, z 18..27)
    "pond_above": (88.5, 8.0, 0.0, 0, 55),   # the pond from above: checkerboard, sheet with a hole, ice over water
    "pond_low": (88.5, 4.7, 14.0, 180, 12),  # from the shore, across the pond at a low angle
    "pond_under": (91.5, 2.6, 4.5, 0, -50),  # inside the water under the sheet, looking up at the hole and the ice
    "tank_side": (89.0, 6.5, 15.0, 0, 0),    # outside the tank, looking through its side at the ice cube and the ice in the top layer
    "tank_in": (87.0, 6.5, 19.5, 0, 0),      # inside the tank, looking at the ice cube
    "shelf_low": (36.0, 6.0, 25.0, -90, 22),  # the shelf pond (x 40..49) from the west at a shallow angle: air pocket under the shelf, notch in the wall
    "shelf_high": (44.5, 12.0, 25.0, 0, 70),  # the same from high above
    "tank_top": (88.5, 13.0, 14.0, 0, 50),   # above the tank: ice in the top layer and a block above the water
}


def png(path, w, h, px):
    raw = b"".join(b"\x00" + b"".join(struct.pack("BBBB", *px(x, y)) for x in range(w)) for y in range(h))

    def chunk(t, d):
        c = struct.pack(">I", len(d)) + t + d
        return c + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)

    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))


def write_textures(game):
    d = game / "vendor-private" / "backports" / "textures" / "blocks"
    d.mkdir(parents=True, exist_ok=True)
    for name, (r, g, b) in zip(COLOURS, RGB):
        png(d / f"bp_glass_{name}.png", 16, 16, lambda x, y, r=r, g=g, b=b: (r, g, b, 0xC8) if x in (0, 15) or y in (0, 15) else (r, g, b, 0x80))
        png(d / f"bp_glass_pane_top_{name}.png", 16, 16, lambda x, y, r=r, g=g, b=b: (r, g, b, 0xC8))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("out")
    ap.add_argument("--exe", default=str(ROOT / "target" / "release" / "mc-client"))
    ap.add_argument("--renderer", default="gl")
    ap.add_argument("--views", default=",".join(VIEWS))
    ap.add_argument("--tag", default="")
    ap.add_argument("--ctm", default="off,on")
    ap.add_argument("--jar", default=str(ROOT / "vendor-private" / "1.6.4" / "client.jar"))
    ap.add_argument("--fast", action="store_true", help="fast graphics (no depth-only water pass)")
    ap.add_argument("--env", action="append", default=[], help="KEY=VALUE for the game (e.g. MC_GFX_TRANSLUCENT_SORT=off)")
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    for view in a.views.split(","):
        for ctm in a.ctm.split(","):
            game = out / f"game_{a.tag}{view}_{ctm}"
            if game.exists():
                shutil.rmtree(game)
            (game / "saves").mkdir(parents=True)
            subprocess.run([sys.executable, str(ROOT / "tools" / "screens" / "build_world.py"), "bpglass", str(game / "saves" / "scene")], check=True)
            (game / "chunks.txt").write_text("".join(f"{cx} {cz}\n" for cx in range(0, 6) for cz in range(0, 2)), encoding="utf-8")
            opts = {"music": "0.0", "sound": "0.0", "pauseOnLostFocus": "false", "bobView": "false", "fov": "0.0", "gamma": "0.0", "viewDistance": "1",
                    "guiScale": "0", "particles": "2", "fancyGraphics": "false" if a.fast else "true", "ao": "2", "clouds": "false", "fpsLimit": "1",
                    "enableVsync": "false", "difficulty": "0", "skin": "Default", "lang": "en_US"}
            (game / "options.txt").write_text("".join(f"{k}:{v}\n" for k, v in opts.items()), encoding="utf-8")
            write_textures(game)
            x, y, z, yaw, pitch = VIEWS[view]
            scene = game / "scene.txt"
            scene.write_text(f"seed=1\nx={x}\ny={y}\nz={z}\nyaw={yaw}\npitch={pitch}\ntime=6000\nweather=clear\nwait=60\n", encoding="utf-8")
            png_out = out / f"{a.tag}{view}_{ctm}_{a.renderer}.png"
            env = {**os.environ, "MC_NO_FOCUS": "1", "MC_OPT_BACKPORTS": "on", "MC_OPT_BP_STAINED_GLASS": "on", "MC_GFX_CONNECTED_TEXTURES": ctm,
                   "MC_GFX_RENDERER": a.renderer, "MC_SCENE_FBO": "1", **dict(e.split("=", 1) for e in a.env)}
            cmd = ["xvfb-run", "-a", a.exe, "--jar", a.jar, "--gameDir", str(game), "--scene", str(scene), "--screenshot", str(png_out), "--width", "854", "--height", "480"]
            r = subprocess.run(cmd, cwd=game, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace", timeout=600)
            (out / f"{a.tag}{view}_{ctm}_{a.renderer}.log").write_text(r.stdout, encoding="utf-8")
            print(view, ctm, a.renderer, "ok" if png_out.exists() else f"NO PNG (exit {r.returncode}): {r.stdout[-400:]}", flush=True)


if __name__ == "__main__":
    main()
