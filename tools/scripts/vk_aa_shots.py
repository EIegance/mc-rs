"""The anti-aliasing crossroads pictures (slice F2, docs/CLIENT_PERF_VULKAN.md section 4): the same scenes with the Vulkan renderer without
anti-aliasing (vanilla look), with MSAA 2x / 4x / 8x (alpha-to-coverage for the cut-outs) and with FXAA, plus zoomed crops side by side.

    python -I tools/scripts/vk_aa_shots.py [--exe EXE] [--out DIR] [--scenes aa_cross,aa_trees] [--validation] [--only NAME,NAME]
                                           [--crop name:scene:x0,y0,x1,y1 ...] [--check-default] [--scale 4]

Renders each scene with the Rust client and writes `<out>/<scene>_<variant>.png` (default `docs/reports/vk-choices/f2-aa`) for the variants `gl` (the GL
renderer, the reference), `off` (Vulkan, default options), `msaa2`, `msaa4`, `msaa8`, `fxaa` (`MC_GFX_ANTIALIASING`). With `--validation` the Khronos layer runs and
every Vulkan render must report 0 errors and 0 warnings. Prints per picture the share of pixels that differ from `off`; `--check-default` also renders
`off` once more with the key spelled out and requires the two pictures to be byte-identical. Each `--crop` writes `<out>/<scene>_crop_<name>.png`: the
region of `off`, `msaa4`, `msaa8` and `fxaa` side by side, enlarged `--scale` times (nearest neighbour).
"""
import argparse
import os
import re
import shutil
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import screendiff  # noqa: E402
import screens  # noqa: E402
import setup_reference as s  # noqa: E402

# name -> (renderer, MC_GFX_* options)
VARIANTS = {
    "gl": ("gl", {}),
    "off": ("vulkan", {}),
    "msaa2": ("vulkan", {"ANTIALIASING": "msaa2"}),
    "msaa4": ("vulkan", {"ANTIALIASING": "msaa4"}),
    "msaa8": ("vulkan", {"ANTIALIASING": "msaa8"}),
    "fxaa": ("vulkan", {"ANTIALIASING": "fxaa"}),
    "smaa": ("vulkan", {"ANTIALIASING": "smaa"}),
}
CROP_VARIANTS = ["off", "msaa4", "fxaa", "smaa"]

LAYER_DIR = Path("U:/mcwt/n1-vklayer/x/Library/bin")  # the Khronos validation layer from conda-forge (1.4.357), see docs/decisions/pending/vk5-vulkan-device.md


def render(scene, exe, renderer, opts, validation):
    if validation and "VK_LAYER_PATH" not in os.environ and LAYER_DIR.exists():
        os.environ["VK_LAYER_PATH"] = str(LAYER_DIR)
    for k in [k for k in os.environ if k.startswith("MC_GFX_")]:
        del os.environ[k]
    os.environ["MC_GFX_RENDERER"] = renderer
    for k, v in opts.items():
        os.environ["MC_GFX_" + k] = v
    if validation and renderer == "vulkan":
        os.environ["MC_VK_VALIDATION"] = "1"
    else:
        os.environ.pop("MC_VK_VALIDATION", None)
    screens.render_rust(scene, Path(exe))
    run = screens.RUN / scene
    log = (run / "rust.log").read_text(encoding="utf-8", errors="replace")
    return run / "rust.png", log


def crop_strip(paths, box, scale, out):
    x0, y0, x1, y1 = box
    cw, ch = x1 - x0 + 1, y1 - y0 + 1
    gap = 4
    out_w = (cw * scale) * len(paths) + gap * (len(paths) - 1)
    data = bytearray(out_w * ch * scale * 3)
    for k, p in enumerate(paths):
        w, _, px = screendiff.read_png(p)
        for y in range(ch):
            row = bytearray()
            for x in range(cw):
                o_ = ((y0 + y) * w + x0 + x) * 3
                row += bytes(px[o_:o_ + 3]) * scale
            for sy in range(scale):
                q = ((y * scale + sy) * out_w + k * (cw * scale + gap)) * 3
                data[q:q + len(row)] = row
    screendiff.write_png(out, out_w, ch * scale, data)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")))
    ap.add_argument("--scenes", default="aa_cross,aa_trees")
    ap.add_argument("--out", default=str(s.ROOT / "docs" / "reports" / "vk-choices" / "f2-aa"))
    ap.add_argument("--validation", action="store_true")
    ap.add_argument("--only", default="")
    ap.add_argument("--check-default", action="store_true")
    ap.add_argument("--crop", action="append", default=[])
    ap.add_argument("--scale", type=int, default=4)
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    names = [n for n in a.only.split(",") if n] or list(VARIANTS)
    bad = False
    for scene in [x for x in a.scenes.split(",") if x]:
        base = None
        names_run = ["off", "off_explicit", *[n for n in names if n != "off"]] if a.check_default else names
        for name in names_run:
            if name == "off_explicit":
                renderer, opts = "vulkan", {"ANTIALIASING": "off"}
            else:
                renderer, opts = VARIANTS[name]
            png, log = render(scene, a.exe, renderer, opts, a.validation)
            dst = out / f"{scene}_{name}.png"
            shutil.copyfile(png, dst)
            note = ""
            if a.validation and renderer == "vulkan":
                m = re.findall(r"\[render-vk\] validation: (\d+) errors, (\d+) warnings", log)
                if not m or m[-1] != ("0", "0"):
                    bad = True
                note = f" validation {m[-1][0]}/{m[-1][1]}" if m else " validation: no line"
                if bad:
                    ls = log.splitlines()
                    for i, l in enumerate(ls):
                        if "VUID" in l:
                            for k in range(max(0, i - 14), i + 1):
                                print("    " + ls[k][:600])
                            break
            aa = re.findall(r"\[client\] anti-aliasing: (.*)", log)
            if aa:
                note += f" [{aa[-1]}]"
            share = ""
            if name == "off":
                base = dst
            elif base is not None:
                w, h, A = screendiff.read_png(base)
                _, _, B = screendiff.read_png(dst)
                diff = sum(1 for i in range(0, w * h * 3, 3) if A[i:i + 3] != B[i:i + 3])
                share = f"  differs from off in {100.0 * diff / (w * h):.3f} % of the pixels"
                if name == "off_explicit" and diff != 0:
                    bad = True
                    share += "  <-- DEFAULTS NOT IDENTICAL"
            print(f"{scene:10} {name:13} -> {dst}{note}{share}", flush=True)
    for spec in a.crop:
        cname, scene, box = spec.split(":")
        paths = [out / f"{scene}_{v}.png" for v in CROP_VARIANTS]
        if all(p.exists() for p in paths):
            dst = out / f"{scene}_crop_{cname}.png"
            crop_strip(paths, tuple(int(v) for v in box.split(",")), a.scale, dst)
            print(f"crop {cname}: {' | '.join(CROP_VARIANTS)} -> {dst}")
        else:
            print(f"crop {cname}: missing pictures, skipped")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
