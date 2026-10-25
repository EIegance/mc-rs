"""The anisotropic filtering seam pictures: the scene `af_seams` (strips of planks, water, leaves, glass and grass seen at a grazing angle; `--scene af_walls`:
a corridor between a wall of planks and a wall of water and glass) with the
Vulkan terrain at no mipmaps (vanilla), 4 mip levels, and 4 levels with 2 / 4 / 8 / 16x anisotropic filtering.

    python -I tools/scripts/af_seam_shots.py [--exe EXE] [--out DIR] [--only NAME,NAME] [--check-default]

Writes `<out>/af_seams_<variant>.png` (default `.gib/new-screens/af-fix`) and prints the share of pixels that differ from `off`. `--check-default` renders
`off` again with the options spelled out as off and requires the two pictures to be byte-identical. The synthetic world is built on first use into the
scene's capture dir (`screens.GOLD`); there is no oracle capture of this scene.
"""
import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import screendiff  # noqa: E402
import screens  # noqa: E402
import setup_reference as s  # noqa: E402
import vk_mip_shots  # noqa: E402

SCENES = {"af_seams": "afseams", "af_walls": "afwalls",
          # AF-2: ceilings seen from below (glass with / without connected textures, stone, planks) and cutout sprites at a grazing angle
          "af_up_glass": "afup", "af_up_ctm": "afup", "af_up_stone": "afup", "af_up_planks": "afup",
          "af_cut_meadow": "afcut", "af_cut_torches": "afcut", "af_cut_walls": "afcut"}  # scene -> its synthetic world (tools/screens/build_world.py)
VARIANTS = {
    "off": {},
    "l4": {"MIPMAP_LEVELS": "4"},
    "l4_af2": {"MIPMAP_LEVELS": "4", "ANISOTROPIC": "2"},
    "l4_af4": {"MIPMAP_LEVELS": "4", "ANISOTROPIC": "4"},
    "l4_af8": {"MIPMAP_LEVELS": "4", "ANISOTROPIC": "8"},
    "l4_af16": {"MIPMAP_LEVELS": "4", "ANISOTROPIC": "16"},
}


def ensure_world(scene):
    gold = screens.GOLD / scene
    if (gold / "world").exists() and (gold / "chunks.txt").exists():
        return
    shutil.rmtree(gold, ignore_errors=True)
    gold.mkdir(parents=True)
    subprocess.run([sys.executable, "-I", str(screens.SRC / "build_world.py"), SCENES[scene], str(gold / "world")], check=True)
    # (the chunks the strips touch and the ring around them: x 4..31, z 0..140)
    chunks = [(cx, cz) for cx in range(-2, 5) for cz in range(-2, 11)]
    (gold / "chunks.txt").write_text("".join(f"{cx} {cz}\n" for cx, cz in chunks), encoding="utf-8")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")))
    ap.add_argument("--out", default=str(s.ROOT / ".gib" / "new-screens" / "af-fix"))
    ap.add_argument("--scene", default="af_seams", help="one or more (comma separated) of " + ", ".join(SCENES))
    ap.add_argument("--only", default="")
    ap.add_argument("--check-default", action="store_true")
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    rc = 0
    for scene in a.scene.split(","):
        if scene not in SCENES:
            raise SystemExit(f"unknown scene {scene}")
        rc |= one_scene(a, scene, out)
    return rc


def one_scene(a, scene, out):
    ensure_world(scene)
    names = [n for n in a.only.split(",") if n] or list(VARIANTS)
    run = (["off", "off_explicit"] if a.check_default else []) + [n for n in names if not (a.check_default and n == "off")]
    base, bad = None, False
    for name in run:
        opts = {"MIPMAP_LEVELS": "0", "ANISOTROPIC": "off"} if name == "off_explicit" else VARIANTS[name]
        png, _ = vk_mip_shots.render(scene, a.exe, "vulkan", opts, False)
        dst = out / f"{scene}_{name}.png"
        shutil.copyfile(png, dst)
        share = ""
        if name == "off":
            base = dst
        elif base is not None:
            w, h, A = screendiff.read_png(base)
            _, _, B = screendiff.read_png(dst)
            diff = sum(1 for i in range(0, w * h * 3, 3) if A[i:i + 3] != B[i:i + 3])
            share = f"  differs from off in {100.0 * diff / (w * h):.3f} % of the pixels"
            if name == "off_explicit" and diff:
                bad = True
                share += "  <-- DEFAULTS NOT IDENTICAL"
        print(f"{name:13} -> {dst}{share}", flush=True)
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
