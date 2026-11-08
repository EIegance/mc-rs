"""BEACON-LOOK screenshots (2026-11-08): the beam close up, the beam through red and blue stained glass, and the same with `bp_beacon_tint` off.
Runs the Rust client (a build from `cross_build.py`, no cargo here) on the PC's GPU, in the background (`MC_NO_FOCUS=1`, `bgproc`).

    python -I tools/scripts/beacon_look_shots.py OUTDIR --exe PATH/mc-client.exe [--renderer gl|vulkan] [--partial 0.0] [--time 0] [--views close,tint,notint]

One PNG per view: OUTDIR/<view>_<renderer>_p<partial>.png. The world is `blook` of tools/screens/build_world.py (three active beacons)."""
import argparse
import os
import shutil
import struct
import subprocess
import sys
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402

COLOURS = ["white", "orange", "magenta", "light_blue", "yellow", "lime", "pink", "gray", "silver", "cyan", "purple", "blue", "brown", "green", "red", "black"]
RGB = [(255, 255, 255), (216, 127, 51), (178, 76, 216), (102, 153, 216), (229, 229, 51), (127, 204, 25), (242, 127, 165), (76, 76, 76),
       (153, 153, 153), (76, 127, 153), (127, 63, 178), (51, 76, 178), (102, 76, 51), (102, 127, 51), (153, 51, 51), (25, 25, 25)]

# view -> (x, y, z, yaw, pitch, env)
VIEWS = {
    "close": (8.5, 6.2, 13.0, 0, -4, {}),              # the plain beam 3 blocks away, level with the beacon's top
    "near": (8.5, 7.0, 14.6, 0, 0, {}),                # the beam 1.4 blocks away (it fills the middle of the screen)
    "close2": (8.5, 8.0, 12.0, 0, -20, {}),            # the beam from a little higher and further, looking up along it
    "tint": (16.5, 7.0, 4.0, 0, -28, {}),              # white, red (glass y 10), then red and blue mixed (pane y 14)
    "notint": (16.5, 7.0, 4.0, 0, -28, {"MC_OPT_BP_BEACON_TINT": "off"}),
    "vanilla_glass": (24.5, 7.0, 4.0, 0, -28, {}),     # vanilla glass and stone in the column: no tint
    "all": (16.5, 9.0, 4.0, 0, -8, {}),                # the three beams side by side, from far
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
    ap.add_argument("--exe", required=True)
    ap.add_argument("--renderer", default="vulkan")
    ap.add_argument("--partial", default="0.0")
    ap.add_argument("--views", default="close,close2,tint,notint,vanilla_glass,all")
    ap.add_argument("--jar", default=str(ROOT / "vendor-private" / "1.6.4" / "client.jar"))
    ap.add_argument("--tag", default="")
    ap.add_argument("--world-time", default="", help="level.dat Time of the world in ticks (an old server's world: 5e7 .. 5e8)")
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    for view in a.views.split(","):
        x, y, z, yaw, pitch, extra = VIEWS[view]
        game = out / f"game_{a.tag}{view}"
        if game.exists():
            shutil.rmtree(game)
        (game / "saves").mkdir(parents=True)
        subprocess.run([sys.executable, "-I", str(ROOT / "tools" / "screens" / "build_world.py"), "blook", str(game / "saves" / "scene")], check=True, env={**os.environ, "BLOOK_TIME": a.world_time})
        (game / "chunks.txt").write_text("".join(f"{cx} {cz}\n" for cx in range(0, 3) for cz in range(0, 2)), encoding="utf-8")
        opts = {"music": "0.0", "sound": "0.0", "pauseOnLostFocus": "false", "bobView": "false", "fov": "0.0", "gamma": "0.0", "viewDistance": "1",
                "guiScale": "0", "particles": "2", "fancyGraphics": "true", "ao": "2", "clouds": "false", "fpsLimit": "1",
                "enableVsync": "false", "difficulty": "0", "skin": "Default", "lang": "en_US"}
        (game / "options.txt").write_text("".join(f"{k}:{v}\n" for k, v in opts.items()), encoding="utf-8")
        write_textures(game)
        scene = game / "scene.txt"
        scene.write_text(f"seed=1\nx={x}\ny={y}\nz={z}\nyaw={yaw}\npitch={pitch}\ntime=6000\nweather=clear\nwait=200\npartial={a.partial}\n", encoding="utf-8")
        png_out = out / f"{a.tag}{view}_{a.renderer}_p{a.partial}.png"
        env = {**os.environ, "MC_NO_FOCUS": "1", "MC_OPT_BACKPORTS": "on", "MC_OPT_BP_STAINED_GLASS": "on", "MC_GFX_RENDERER": a.renderer, "MC_SCENE_FBO": "1", **({"MC_SCENE_WORLD_TIME": a.world_time} if a.world_time else {}), **extra}
        cmd = [a.exe, "--jar", a.jar, "--gameDir", str(game), "--scene", str(scene), "--screenshot", str(png_out), "--width", "854", "--height", "480"]
        r = bgproc.run_background(cmd, cwd=game, env=env, timeout=300, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
        (out / f"{a.tag}{view}_{a.renderer}.log").write_text(r.stdout, encoding="utf-8")
        print(view, a.renderer, "ok" if png_out.exists() else f"NO PNG (exit {r.returncode}): {r.stdout[-600:]}", flush=True)


if __name__ == "__main__":
    main()
