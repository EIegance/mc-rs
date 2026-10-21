"""The pictures of the slab shading fix (slice VK-S, docs/CLIENT_PERF_VULKAN.md).

    python -I tools/scripts/vk_slab_shots.py [--exe EXE] [--out DIR] [--scenes a,b] [--renderers gl,vulkan]

Renders the `slabfix_*` scenes (world `slabs`: a ceiling of top slabs in a closed room, a slab floor in the open, a slab floor in a closed room) with
`MC_GFX_SLAB_SHADING_FIX=0` and `1` on each renderer (`--exe` must be a client built with `--features vulkan`), and writes into DIR
(default `docs/reports/vk-choices/vk-s`):

  <scene>_<renderer>_off.png, <scene>_<renderer>_on.png   the frames
  <scene>_vanilla.png                                      the original client's frame (oracle/golden/screens/<scene>/vanilla.png)
  <scene>_grid.png                                         off | on for the first renderer above, the second renderer's off | on below it

and prints the mismatch of each `off` frame against the original's (the GL one must be 0.000 %).
"""
import argparse
import os
import shutil
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import screendiff  # noqa: E402
import screens  # noqa: E402
import setup_reference as s  # noqa: E402

SCENES = ["slabfix_ceiling", "slabfix_ceiling_wall", "slabfix_floor", "slabfix_floor_room"]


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
    ap.add_argument("--out", default=str(s.ROOT / "docs" / "reports" / "vk-choices" / "vk-s"))
    ap.add_argument("--scenes", default=",".join(SCENES))
    ap.add_argument("--renderers", default="gl,vulkan")
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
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
                if not fix:
                    gold = screens.gold_dir(scene) / "vanilla.png"
                    r = screendiff.compare(str(gold), str(dst))
                    print(f"{scene} {renderer} off vs the original: mismatch {r['mismatch']:.3f} %", flush=True)
                else:
                    r = screendiff.compare(str(made[-2]), str(dst))
                    print(f"{scene} {renderer} on vs off: {r['mismatch']:.3f} % of the pixels differ", flush=True)
        shutil.copyfile(screens.gold_dir(scene) / "vanilla.png", out / f"{scene}_vanilla.png")
        if len(made) >= 2:
            grid(made, out / f"{scene}_grid.png")
        print(f"{scene} -> {out}", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
