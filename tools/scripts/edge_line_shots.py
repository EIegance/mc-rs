"""Texture edge lines (docs/decisions/pending/texture-edge-lines.md): pictures of the synthetic world `edgelines` (tools/screens/build_world.py) with the Vulkan terrain,
to see a white or dark line along block edges: distant redstone ore at night with the emissive glow (`el_redstone`), a wall of dirt at an angle (`el_dirt_a/b/c`, three
camera places, "in motion") and a field of cactus (`el_cactus`, `el_cactus_b`), each with mip levels / anisotropic filtering / glow switched as the variant says.

    python -I tools/scripts/edge_line_shots.py [--exe EXE] [--out DIR] [--scenes a,b] [--only NAME,NAME]

Writes `<out>/<scene>_<variant>.png` (default `.gib/new-screens/edge-lines`). The synthetic world is built on first use into the scene's capture dir.
"""
import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import screens  # noqa: E402
import setup_reference as s  # noqa: E402
import vk_mip_shots  # noqa: E402

GLOW = {"SHINE_EMISSIVE": "on"}
VARIANTS = {
    "off": {},
    "l1": {"MIPMAP_LEVELS": "1"},
    "l2": {"MIPMAP_LEVELS": "2"},
    "l4": {"MIPMAP_LEVELS": "4"},
    "l1_af16": {"MIPMAP_LEVELS": "1", "ANISOTROPIC": "16"},
    "l4_af16": {"MIPMAP_LEVELS": "4", "ANISOTROPIC": "16"},
    "glow": GLOW,
    "glow_l4": {**GLOW, "MIPMAP_LEVELS": "4"},
    "glow_l4_af16": {**GLOW, "MIPMAP_LEVELS": "4", "ANISOTROPIC": "16"},
}
DEFAULT_VARIANTS = {
    "el_redstone": ["off", "glow", "glow_l4", "glow_l4_af16"],
}
OTHER = ["off", "l4", "l4_af16"]
WORLD_OF = {"el_redstone": "edgelinesn"}  # scene -> its world (default `edgelines`)


def ensure_world(scene):
    gold = screens.GOLD / scene
    if (gold / "world").exists() and (gold / "chunks.txt").exists():
        return
    shutil.rmtree(gold, ignore_errors=True)
    gold.mkdir(parents=True)
    subprocess.run([sys.executable, "-I", str(screens.SRC / "build_world.py"), WORLD_OF.get(scene, "edgelines"), str(gold / "world")], check=True)
    chunks = [(cx, cz) for cx in range(-2, 6) for cz in range(-2, 9)]
    (gold / "chunks.txt").write_text("".join(f"{cx} {cz}\n" for cx, cz in chunks), encoding="utf-8")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")))
    ap.add_argument("--out", default=str(s.ROOT / ".gib" / "new-screens" / "edge-lines"))
    ap.add_argument("--scenes", default="el_redstone,el_dirt_a,el_dirt_b,el_dirt_c,el_cactus,el_cactus_b")
    ap.add_argument("--only", default="")
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    for scene in a.scenes.split(","):
        ensure_world(scene)
        names = [n for n in a.only.split(",") if n] or DEFAULT_VARIANTS.get(scene, OTHER)
        for name in names:
            png, _ = vk_mip_shots.render(scene, a.exe, "vulkan", VARIANTS[name], False)
            dst = out / f"{scene}_{name}.png"
            shutil.copyfile(png, dst)
            print(f"{scene:12} {name:13} -> {dst}", flush=True)


if __name__ == "__main__":
    sys.exit(main())
