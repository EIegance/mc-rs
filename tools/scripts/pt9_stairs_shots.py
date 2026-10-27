"""The pictures of the slab shading fix on stairs (PT9-STAIRS).

    python -I tools/scripts/pt9_stairs_shots.py [--exe EXE] [--out DIR] [--scenes a,b] [--renderers gl,vulkan]

Renders the `stairfix_*` scenes (world `stairs` of tools/screens/build_world.py; a Rust-only world: its golden dir is made here from the build
script, with the chunk list of `slabfix_stairs`, no original client is run) with `MC_GFX_SLAB_SHADING_FIX=0` and `1` on each renderer
(`--exe` must be a client built with `--features vulkan`) and writes into DIR (default `docs/reports/vk-choices/pt9-stairs`):

  <scene>_<renderer>_off.png, <scene>_<renderer>_on.png   the frames
  <scene>_grid.png                                         off | on for the first renderer, the second renderer's off | on below it

and prints how many pixels `on` changes against `off`.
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

SCENES = ["stairfix_wall", "stairfix_cornice", "stairfix_floor", "stairfix_garden", "stairfix_stack", "stairfix_niche"]
GOLDEN = "pt9_stairs"


def make_golden(rebuild=False):
    """screens/<GOLDEN>: the saved world of build_world.py's `stairs`, the chunk list and options of `slabfix_stairs`."""
    out = screens.GOLD / GOLDEN
    if not rebuild and (out / "world").exists() and (out / "chunks.txt").exists():
        return
    if out.exists():
        shutil.rmtree(out)
    out.mkdir(parents=True)
    subprocess.run([sys.executable, "-I", str(screens.SRC / "build_world.py"), "stairs", str(out / "world")], check=True)
    src = screens.gold_dir("slabfix_stairs")
    shutil.copy(src / "chunks.txt", out / "chunks.txt")
    shutil.copy(src / "options.txt", out / "options.txt")


def grid(paths, out):
    imgs = [screendiff.read_png(p) for p in paths]
    w, h = imgs[0][0], imgs[0][1]
    rows = []
    for r in range(len(paths) // 2):
        a, b = imgs[2 * r][2], imgs[2 * r + 1][2]
        for y in range(h):
            rows.append(bytes(a[y * w * 3:(y + 1) * w * 3]) + bytes(b[y * w * 3:(y + 1) * w * 3]))
    screendiff.write_png(out, w * 2, h * (len(paths) // 2), b"".join(rows))


def main():
    ap = argparse.ArgumentParser()
    exe = s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")
    ap.add_argument("--exe", default=str(exe))
    ap.add_argument("--out", default=str(s.ROOT / "docs" / "reports" / "vk-choices" / "pt9-stairs"))
    ap.add_argument("--scenes", default=",".join(SCENES))
    ap.add_argument("--renderers", default="gl,vulkan")
    ap.add_argument("--rebuild", action="store_true", help="make the world again (after a change of world_stairs)")
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    make_golden(a.rebuild)
    renderers = a.renderers.split(",")
    for scene in a.scenes.split(","):
        made = []
        for renderer in renderers:
            for fix in (0, 1):
                for k in [k for k in os.environ if k.startswith("MC_GFX_")]:
                    del os.environ[k]
                os.environ["MC_GFX_RENDERER"] = renderer
                os.environ["MC_GFX_SLAB_SHADING_FIX"] = str(fix)
                screens.render_rust(scene, Path(a.exe))
                dst = out / f"{scene}_{renderer}_{'on' if fix else 'off'}.png"
                shutil.copyfile(screens.RUN / scene / "rust.png", dst)
                made.append(dst)
                if fix:
                    r = screendiff.compare(str(made[-2]), str(dst))
                    print(f"{scene} {renderer} on vs off: {r['mismatch']:.3f} % of the pixels differ", flush=True)
        if len(made) >= 2:
            grid(made, out / f"{scene}_grid.png")
        print(f"{scene} -> {out}", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
