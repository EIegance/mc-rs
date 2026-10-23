"""EXT-SKINA look check (docs/decisions/pending/ext-skina.md): the players' semi-transparent skin pixels, option off / on, both renderers.

    python -I tools/scripts/check_skina.py [--exe EXE] [--out DIR] [--renderers gl,vulkan] [--no-crop]

The test skins are made here, at run time (nothing is committed): a 64x32 sheet with a semi-transparent hat layer (a red veil, stripes of alpha 255, holes
of alpha 0), semi-transparent bands on the head, body, arm and leg (base layers), a patch under alpha 10 % and holes of alpha 0, and its
`holes` twin (every alpha 1..254 made 255: only the holes are left). The scene (a rust-only `--scene` on the saved world of `p712_fz01`) has
two players in the skin one behind the other and a cow behind them, drawn after them; the `hand` scene is the first person arm (both scenes, both renderers).

For each renderer it checks:
  steve     no skin file: option off and on are the same bytes (the default skin has alpha 0 and 255 only);
  holes     the `holes` skin: off and on are the same bytes (alpha 0 stays invisible, alpha 255 stays as it is);
  semi      the `semi` skin: off and on differ;
  and, when both renderers ran, that the `semi` / on pictures of the two agree.
The pictures (full and a 4x crop of the players) go to --out (default .gib/skina next to the main checkout). Last line `SKINA OK ...`.
"""
import argparse
import os
import shutil
import struct
import subprocess
import sys
import zlib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402
import screendiff  # noqa: E402
import screens  # noqa: E402
import setup_reference as s  # noqa: E402

# name -> (the scene whose saved world is used, the scene text)
SCENES = {}
SCENES["players"] = ("p712_fz01", """# EXT-SKINA check scene (tools/scripts/check_skina.py): two players in the profile's skin, a cow behind them
world=ents
seed=1
x=16.5
y=5.62
z=16.5
yaw=90
pitch=6
time=6000
weather=clear
wait=200
view=0
nametags=1
e1=player 13.6 4 16.9 yaw=82 name=Oracle
e2=player 12.5 4 15.9 yaw=104 name=Oracle
e3=cow 11.4 4 16.6 yaw=250
""")
# the first person arm: the arm mid swing, over the world of the hand scenes
SCENES["hand"] = ("hand_empty", """# EXT-SKINA check scene: the first person arm in the profile's skin
world=ents_torch
seed=1
x=16.5
y=5.62
z=-1.0
yaw=0
pitch=5
time=6000
weather=clear
wait=200
hand=0
swing=0.4
""")


def png_bytes(w, h, rgba):
    raw = b"".join(b"\x00" + bytes(rgba[y * w * 4:(y + 1) * w * 4]) for y in range(h))

    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body) & 0xFFFFFFFF)

    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw, 6)) + chunk(b"IEND", b"")


def make_skin(holes_only):
    """The 64x32 test skin as RGBA bytes."""
    w, h = 64, 32
    px = bytearray(w * h * 4)

    def put(x, y, rgb, a):
        o = (y * w + x) * 4
        px[o:o + 4] = bytes((*rgb, a))

    for y in range(h):
        for x in range(w):
            if y < 16 and x < 32:  # head (base)
                a = 255
                if 11 <= y <= 12 and 8 <= x < 16:
                    a = 128  # a semi-transparent band across the face
                if 8 <= x < 11 and 8 <= y < 10:
                    a = 0  # a deleted corner
                put(x, y, (214, 160, 118), a)
            elif y < 16 and x >= 32:  # hat
                if y % 4 == 0:
                    put(x, y, (245, 235, 40), 255)  # opaque stripes
                elif (x // 2 + y // 2) % 3 == 0:
                    put(x, y, (0, 0, 0), 0)  # deleted blocks
                else:
                    put(x, y, (230, 30, 30), 110)  # the red veil
            elif y >= 16 and 16 <= x < 40:  # body
                a = 255
                if 22 <= y <= 25:
                    a = 128
                if 21 <= x < 24 and 26 <= y < 29:
                    a = 0
                if 29 <= x < 33 and 17 <= y < 20:
                    a = 12  # under alpha 10 %: the old alpha test dropped it
                put(x, y, (40, 70, 220), a)
            elif y >= 16 and 40 <= x < 56:  # arms
                put(x, y, (50, 180, 70), 90 if 24 <= y < 28 else 255)
            elif y >= 16 and x < 16:  # legs
                put(x, y, (90, 90, 105), 200 if x < 8 else 255)
    if holes_only:
        for o in range(0, len(px), 4):
            if px[o + 3] != 0:
                px[o + 3] = 255
    return png_bytes(w, h, px)


def crop_zoom(src, dst, box, k=4):
    w, h, rgb = screendiff.read_png(src)
    x0, y0, x1, y1 = box
    out = bytearray()
    for y in range(y0, y1):
        row = bytearray()
        for x in range(x0, x1):
            row += bytes(rgb[(y * w + x) * 3:(y * w + x) * 3 + 3]) * k
        out += bytes(row) * k
    screendiff.write_png(dst, (x1 - x0) * k, (y1 - y0) * k, out)


def render(exe, work, tag, renderer, on, skin_path, scene_name):
    game = work / f"game_{tag}"
    if game.exists():
        shutil.rmtree(game)
    base, text = SCENES[scene_name]
    path, keys, opts = screens.load_scene(base)
    screens.write_options(game, opts)
    gold = screens.gold_dir(base)
    shutil.copytree(gold / "world", game / "saves" / keys.get("save", "scene"))
    shutil.copy(gold / "chunks.txt", game / "chunks.txt")
    scene = work / f"scene_{tag}.txt"
    scene.write_text(text, encoding="utf-8")
    out = work / f"{tag}.png"
    if out.exists():
        out.unlink()
    cmd = [str(exe), "--jar", str(s.GAME / "client.jar"), "--gameDir", str(game), "--scene", str(scene), "--screenshot", str(out),
           "--width", "854", "--height", "480", "--username", "Oracle", "--skin-transparency", "on" if on else "off"]
    if skin_path:
        cmd += ["--skin", str(skin_path)]
    env = {k: v for k, v in os.environ.items() if not k.startswith("MC_GFX_")}
    env.update({"MC_NO_FOCUS": "1", "MC_GFX_RENDERER": renderer, "MC_SKIN_TRANSPARENCY": "1" if on else "0"})
    if "# offscreen" in (gold / "chunks.txt").read_text(encoding="utf-8"):
        env["MC_SCENE_FBO"] = "1"
    r = bgproc.run_background(cmd, cwd=game, env=env, timeout=600, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
    (work / f"{tag}.log").write_text(r.stdout, encoding="utf-8")
    if not out.exists():
        print(r.stdout[-3000:])
        raise SystemExit(f"{tag}: no picture (exit {r.returncode})")
    return out


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--exe", default=None)
    ap.add_argument("--out", default=None)
    ap.add_argument("--renderers", default="gl,vulkan")
    ap.add_argument("--no-crop", action="store_true")
    a = ap.parse_args(argv)
    exe = Path(a.exe) if a.exe else s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")
    common = subprocess.run(["git", "rev-parse", "--git-common-dir"], cwd=s.ROOT, capture_output=True, text=True).stdout.strip()
    main_root = (s.ROOT / common).resolve().parent if common else s.ROOT
    out_dir = Path(a.out) if a.out else main_root / ".gib" / "skina"
    out_dir.mkdir(parents=True, exist_ok=True)
    work = s.ROOT / "run" / "skina"
    work.mkdir(parents=True, exist_ok=True)
    skins = {"semi": work / "skin_semi.png", "holes": work / "skin_holes.png"}
    skins["semi"].write_bytes(make_skin(False))
    skins["holes"].write_bytes(make_skin(True))
    shutil.copy(skins["semi"], out_dir / "test_skin_semi.png")
    shutil.copy(skins["holes"], out_dir / "test_skin_holes.png")
    bad = []
    shots = {}
    renderers = a.renderers.split(",")
    for scene in SCENES:
        for renderer in renderers:
            for skin in ("steve", "holes", "semi"):
                for on in (False, True):
                    tag = f"{scene}_{renderer}_{skin}_{'on' if on else 'off'}"
                    shots[tag] = render(exe, work, tag, renderer, on, skins.get(skin), scene)
            for skin in ("steve", "holes"):
                off, on = shots[f"{scene}_{renderer}_{skin}_off"], shots[f"{scene}_{renderer}_{skin}_on"]
                r = screendiff.compare(off, on, work / f"{scene}_{renderer}_{skin}_diff.png")
                ok = r["pixels"] == 0
                print(f"{scene:7} {renderer:7} {skin:6} off vs on: {'identical' if ok else 'DIFFERS ' + str(r['pixels']) + ' px, max ' + str(r['max'])}")
                if not ok:
                    bad.append(f"{scene}/{renderer}/{skin}")
            r = screendiff.compare(shots[f"{scene}_{renderer}_semi_off"], shots[f"{scene}_{renderer}_semi_on"], work / f"{scene}_{renderer}_semi_diff.png")
            ok = r["pixels"] > 0
            print(f"{scene:7} {renderer:7} semi   off vs on: {r['pixels']} px differ, max {r['max']}, boxes {r['boxes'][:3]}")
            if not ok:
                bad.append(f"{scene}/{renderer}/semi-same")
        if len(renderers) == 2:
            for side in ("on", "off"):
                r = screendiff.compare(shots[f"{scene}_gl_semi_{side}"], shots[f"{scene}_vulkan_semi_{side}"], work / f"{scene}_gl_vs_vulkan_semi_{side}.png", tol=2)
                print(f"{scene:7} gl vs vulkan, semi / {side}: {r['pixels']} px differ over 2 ({r['mismatch']:.3f} %), max {r['max']}")
                if side == "on":
                    on_px = r["pixels"]
                else:
                    if on_px > r["pixels"] + 50:
                        bad.append(f"{scene}/gl-vs-vulkan")
    for tag, p in shots.items():
        shutil.copy(p, out_dir / f"{tag}.png")
        if not a.no_crop and "semi" in tag and tag.startswith("players"):
            crop_zoom(p, out_dir / f"{tag}_crop.png", (250, 60, 650, 420), 2)
    if bad:
        print(f"SKINA FAILED: {' '.join(bad)}")
        return 1
    print(f"SKINA OK {len(shots)} pictures in {out_dir}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
